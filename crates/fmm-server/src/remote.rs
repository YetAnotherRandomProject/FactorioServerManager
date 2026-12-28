//! Copies des saves hors du serveur : stockage compatible S3 ou serveur SFTP. À intervalle
//! régulier, la copie la plus récente de chaque save modifiée depuis le dernier envoi est envoyée,
//! et les plus anciens envois de cette save sont supprimés.
//!
//! S3 : requêtes signées ici (Signature V4). SFTP : commande `sftp` d'OpenSSH avec une clé créée
//! par le manager, dont seule la partie publique est affichée.

use anyhow::{Context, Result, anyhow, bail};
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use crate::api::{ApiError, ApiResult, User};
use crate::saves;
use crate::state::{App, Role, now, write_atomic};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RemoteSettings {
    pub enabled: bool,
    /// `s3` ou `sftp`.
    pub kind: String,
    pub every_h: u32,
    /// Envois gardés par save.
    pub keep: u32,
    pub s3: S3,
    pub sftp: Sftp,
}

impl Default for RemoteSettings {
    fn default() -> Self {
        RemoteSettings { enabled: false, kind: "s3".into(), every_h: 24, keep: 14, s3: S3::default(), sftp: Sftp::default() }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct S3 {
    /// `https://hôte[:port]`.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key: String,
    /// Jamais renvoyée à l'interface.
    pub secret_key: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sftp {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub path: String,
}

impl Default for Sftp {
    fn default() -> Self {
        Sftp { host: String::new(), port: 22, user: String::new(), path: "factorio".into() }
    }
}

fn safe_path(p: &str) -> bool {
    p.len() <= 200 && !p.split('/').any(|s| s == "..") && p.chars().all(|c| c.is_ascii_alphanumeric() || "/_-. ".contains(c))
}

impl RemoteSettings {
    pub fn check(&self) -> Result<()> {
        let word = |s: &str, extra: &str| !s.is_empty() && s.len() <= 255 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
        if self.kind == "s3" {
            let s = &self.s3;
            endpoint(&s.endpoint)?;
            if !word(&s.bucket, ".-_") {
                bail!("nom de bucket invalide");
            }
            if !s.region.is_empty() && !word(&s.region, "-_") {
                bail!("région invalide");
            }
            if !safe_path(&s.prefix) {
                bail!("dossier invalide : lettres, chiffres, espaces et / _ - . seulement");
            }
            if s.access_key.is_empty() || s.secret_key.is_empty() || !s.access_key.chars().all(|c| c.is_ascii_graphic()) {
                bail!("clés d'accès manquantes");
            }
        } else if self.kind == "sftp" {
            let s = &self.sftp;
            if !word(&s.host, ".-:") {
                bail!("hôte invalide");
            }
            if !word(&s.user, "._-") {
                bail!("utilisateur invalide");
            }
            if s.path.is_empty() || s.path.starts_with('-') || !safe_path(&s.path) {
                bail!("dossier invalide : lettres, chiffres, espaces et / _ - . seulement");
            }
        } else {
            bail!("type de stockage inconnu");
        }
        Ok(())
    }

    /// Dossier racine des envois.
    fn root(&self) -> &str {
        if self.kind == "s3" { self.s3.prefix.trim_matches('/') } else { self.sftp.path.trim_end_matches('/') }
    }
}

// ------------------------------------------------------------------ dates et signature

/// Date UTC : « 20261228T153000Z ».
fn stamp(t: u64) -> String {
    let (days, s) = ((t / 86400) as i64, t % 86400);
    // Jours depuis 1970 -> date civile (algorithme de Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// « 2026-12-28_153000.zip »
fn file_name(t: u64) -> String {
    let s = stamp(t);
    format!("{}-{}-{}_{}.zip", &s[..4], &s[4..6], &s[6..8], &s[9..15])
}

/// Seuls les fichiers nommés par `file_name` sont comptés et supprimés.
fn is_ours(name: &str) -> bool {
    const SHAPE: &[u8] = b"0000-00-00_000000.zip";
    name.len() == SHAPE.len() && name.bytes().zip(SHAPE).all(|(c, s)| if *s == b'0' { c.is_ascii_digit() } else { c == *s })
}

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new().chain_update(k.map(|b| b ^ 0x36)).chain_update(data).finalize();
    Sha256::new().chain_update(k.map(|b| b ^ 0x5c)).chain_update(inner).finalize().into()
}

fn encode(s: &str, keep_slash: bool) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b'/' if keep_slash => "/".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

struct Signed<'a> {
    method: &'a str,
    /// Chemin et requête déjà encodés, paramètres triés.
    path: &'a str,
    query: &'a str,
    /// En-têtes signés, triés par nom en minuscules.
    headers: &'a [(&'a str, &'a str)],
    payload: &'a str,
    date: &'a str,
}

fn authorization(s: &S3, region: &str, r: &Signed) -> String {
    let names = r.headers.iter().map(|h| h.0).collect::<Vec<_>>().join(";");
    let headers: String = r.headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let canonical = format!("{}\n{}\n{}\n{headers}\n{names}\n{}", r.method, r.path, r.query, r.payload);
    let scope = format!("{}/{region}/s3/aws4_request", &r.date[..8]);
    let to_sign = format!("AWS4-HMAC-SHA256\n{}\n{scope}\n{}", r.date, hex::encode(Sha256::digest(canonical)));
    let mut key = hmac(format!("AWS4{}", s.secret_key).as_bytes(), &r.date.as_bytes()[..8]);
    for part in [region, "s3", "aws4_request"] {
        key = hmac(&key, part.as_bytes());
    }
    format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={}", s.access_key, hex::encode(hmac(&key, to_sign.as_bytes())))
}

// ------------------------------------------------------------------ stockages

trait Store {
    fn put(&self, dir: &str, name: &str, file: &Path) -> Result<()>;
    fn list(&self, dir: &str) -> Result<Vec<String>>;
    fn delete(&self, dir: &str, names: &[String]) -> Result<()>;
}

fn endpoint(url: &str) -> Result<reqwest::Url> {
    let u = reqwest::Url::parse(url.trim()).map_err(|_| anyhow!("adresse S3 invalide"))?;
    let plain = matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.path() == "/" && u.query().is_none() && u.username().is_empty() && u.password().is_none();
    if !plain {
        bail!("adresse S3 invalide : https://hôte, sans le nom du bucket");
    }
    Ok(u)
}

fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let (mut h, mut buf, mut len) = (Sha256::new(), vec![0u8; 1 << 20], 0);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok((hex::encode(h.finalize()), len));
        }
        h.update(&buf[..n]);
        len += n as u64;
    }
}

impl S3 {
    fn send(&self, method: &str, key: &str, query: &str, body: Option<&Path>) -> Result<String> {
        let base = endpoint(&self.endpoint)?;
        let host = format!("{}{}", base.host_str().unwrap_or(""), base.port().map(|p| format!(":{p}")).unwrap_or_default());
        let path = format!("/{}{}", self.bucket, if key.is_empty() { String::new() } else { format!("/{}", encode(key, true)) });
        let region = if self.region.is_empty() { "us-east-1" } else { &self.region };
        let (payload, len) = match body {
            Some(f) => sha256_file(f)?,
            None => (hex::encode(Sha256::digest(b"")), 0),
        };
        let date = stamp(now());
        let headers = [("host", host.as_str()), ("x-amz-content-sha256", payload.as_str()), ("x-amz-date", date.as_str())];
        let auth = authorization(self, region, &Signed { method, path: &path, query, headers: &headers, payload: &payload, date: &date });
        let url = format!("{}://{host}{path}{}{query}", base.scheme(), if query.is_empty() { "" } else { "?" });
        // Pas de limite globale : une grosse save peut prendre longtemps à partir.
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(body.is_none().then_some(Duration::from_secs(60)))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut req = client
            .request(method.parse()?, &url)
            .header("x-amz-content-sha256", &payload)
            .header("x-amz-date", &date)
            .header("authorization", auth);
        if let Some(f) = body {
            req = req.body(reqwest::blocking::Body::sized(std::fs::File::open(f)?, len));
        }
        let resp = req.send().context("stockage S3 injoignable")?;
        let status = resp.status();
        let text = resp.text().unwrap_or_default();
        if !status.is_success() {
            let detail = tag(&text, "Message").next().or_else(|| tag(&text, "Code").next()).unwrap_or_default();
            bail!("le stockage S3 a répondu {status} {}", detail.chars().take(200).collect::<String>());
        }
        Ok(text)
    }
}

/// Contenu des balises `<name>` d'une réponse XML (clés sans caractère à échapper).
fn tag<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = &'a str> + use<'a> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    xml.split(&open).skip(1).filter_map(|p| p.find(&close).map(|i| &p[..i])).collect::<Vec<_>>().into_iter()
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.into() } else { format!("{dir}/{name}") }
}

impl Store for S3 {
    fn put(&self, dir: &str, name: &str, file: &Path) -> Result<()> {
        self.send("PUT", &join(dir, name), "", Some(file)).map(|_| ())
    }
    fn list(&self, dir: &str) -> Result<Vec<String>> {
        let prefix = join(dir, "");
        let xml = self.send("GET", "", &format!("list-type=2&prefix={}", encode(&prefix, false)), None)?;
        Ok(tag(&xml, "Key").filter_map(|k| k.strip_prefix(&prefix)).map(str::to_string).collect())
    }
    fn delete(&self, dir: &str, names: &[String]) -> Result<()> {
        names.iter().try_for_each(|n| self.send("DELETE", &join(dir, n), "", None).map(|_| ()))
    }
}

struct SftpStore {
    cfg: Sftp,
    key: PathBuf,
    known_hosts: PathBuf,
}

impl SftpStore {
    /// Exécute des commandes `sftp` ; un `-` en tête d'une commande ignore son échec.
    fn run(&self, commands: &str) -> Result<String> {
        let host = if self.cfg.host.contains(':') { format!("[{}]", self.cfg.host) } else { self.cfg.host.clone() };
        let mut child = Command::new("sftp")
            .args(["-F", "/dev/null", "-b", "-", "-P", &self.cfg.port.to_string(), "-i"])
            .arg(&self.key)
            .args(["-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=accept-new"])
            .args(["-o", "ConnectTimeout=15", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4"])
            .args(["-o", &format!("UserKnownHostsFile={}", self.known_hosts.display())])
            .arg(format!("{}@{host}", self.cfg.user))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { anyhow!("la commande sftp est absente : installez openssh-client") } else { e.into() })?;
        // Connexion refusée : sftp se ferme avant de lire ; son message d'erreur suffit.
        let _ = child.stdin.take().context("entrée de sftp")?.write_all(commands.as_bytes());
        let out = child.wait_with_output()?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let lines: Vec<&str> = err.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Connected to") && !l.starts_with("Warning: Permanently")).collect();
            bail!("SFTP : {}", lines[lines.len().saturating_sub(3)..].join(" "));
        }
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    }
}

impl Store for SftpStore {
    fn put(&self, dir: &str, name: &str, file: &Path) -> Result<()> {
        let mut cmd = String::new();
        for (i, _) in dir.match_indices('/').filter(|(i, _)| *i > 0).chain([(dir.len(), "")]) {
            cmd += &format!("-mkdir \"{}\"\n", &dir[..i]);
        }
        // Nom provisoire : un envoi interrompu n'est jamais pris pour une copie complète.
        cmd += &format!("cd \"{dir}\"\nput \"{}\" \"{name}.part\"\nrename \"{name}.part\" \"{name}\"\n", file.display());
        self.run(&cmd).map(|_| ())
    }
    fn list(&self, dir: &str) -> Result<Vec<String>> {
        let out = self.run(&format!("cd \"{dir}\"\nls -1\n"))?;
        Ok(out.lines().map(|l| l.trim().to_string()).filter(|l| !l.starts_with("sftp>")).collect())
    }
    fn delete(&self, dir: &str, names: &[String]) -> Result<()> {
        if names.is_empty() {
            return Ok(());
        }
        let rm: String = names.iter().map(|n| format!("rm \"{n}\"\n")).collect();
        self.run(&format!("cd \"{dir}\"\n{rm}")).map(|_| ())
    }
}

fn dir(app: &App) -> PathBuf {
    app.cfg.data.join("remote")
}

fn store(app: &App, s: &RemoteSettings) -> Result<Box<dyn Store>> {
    s.check()?;
    if s.kind == "s3" {
        return Ok(Box::new(s.s3.clone()));
    }
    public_key(app)?;
    Ok(Box::new(SftpStore { cfg: s.sftp.clone(), key: dir(app).join("id_ed25519"), known_hosts: dir(app).join("known_hosts") }))
}

/// Clé publique à autoriser sur le serveur SFTP ; la paire est créée au premier besoin.
fn public_key(app: &App) -> Result<String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let key = dir(app).join("id_ed25519");
    if !key.is_file() {
        std::fs::create_dir_all(dir(app))?;
        let out = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "factorio-server-manager", "-f"])
            .arg(&key)
            .stdin(Stdio::null())
            .output()
            .context("la commande ssh-keygen est absente : installez openssh-client")?;
        if !out.status.success() {
            bail!("création de la clé SSH : {}", String::from_utf8_lossy(&out.stderr).trim());
        }
    }
    Ok(std::fs::read_to_string(key.with_extension("pub"))?.trim().to_string())
}

// ------------------------------------------------------------------ envois

/// Dernier envoi d'une save (`remote.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Sent {
    /// Dossier distant, fixé au premier envoi (la save peut être renommée ensuite).
    dir: String,
    /// Dernier envoi réussi.
    at: u64,
    file: String,
    size: u64,
    /// Date de la copie envoyée : inutile de renvoyer une save qui n'a pas changé.
    source_at: u64,
    tried_at: u64,
    error: Option<String>,
}

static SENT: Mutex<Option<BTreeMap<String, Sent>>> = Mutex::new(None);

fn with_sent<T>(app: &App, f: impl FnOnce(&mut BTreeMap<String, Sent>) -> T) -> T {
    let mut g = SENT.lock().unwrap();
    f(g.get_or_insert_with(|| std::fs::read(dir(app).join("remote.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()))
}

fn save_sent(app: &App) {
    let bytes = with_sent(app, |m| serde_json::to_vec(m));
    let r = bytes.map_err(anyhow::Error::from).and_then(|b| {
        std::fs::create_dir_all(dir(app))?;
        write_atomic(&dir(app).join("remote.json"), &b)
    });
    if let Err(e) = r {
        tracing::warn!("écriture de remote.json : {e:#}");
    }
}

fn slug(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "save".into() } else { s.chars().take(40).collect() }
}

/// À supprimer : les plus anciens au-delà de `keep` (les noms sont des dates).
fn too_old(mut names: Vec<String>, keep: u32) -> Vec<String> {
    names.retain(|n| is_ours(n));
    names.sort();
    names.truncate(names.len().saturating_sub(keep.max(1) as usize));
    names
}

/// Une save doit-elle partir ? Après un échec, nouvel essai au bout d'une heure.
fn due(s: &Sent, newest: u64, every_h: u32, t: u64) -> bool {
    if newest <= s.source_at {
        return false;
    }
    let wait = if s.error.is_some() { 3600 } else { every_h.max(1) as u64 * 3600 };
    t >= s.tried_at + wait
}

/// Envoie la save ; renvoie l'envoi à noter, ou rien si elle n'a pas changé.
fn send_one(app: &App, cfg: &RemoteSettings, store: &dyn Store, id: &str, name: &str, last: &Sent) -> Result<Option<Sent>> {
    let tmp = app.cfg.cache_dir().join("remote");
    std::fs::create_dir_all(&tmp)?;
    let copy = tmp.join(format!("{id}.zip"));
    let result = (|| {
        let (_, source_at) = saves::copy_newest(app, id, &copy)?;
        if source_at <= last.source_at {
            return Ok(None);
        }
        let folder = if last.dir.is_empty() { format!("{}-{id}", slug(name)) } else { last.dir.clone() };
        let remote = join(cfg.root(), &folder);
        let file = file_name(now());
        store.put(&remote, &file, &copy)?;
        let old = too_old(store.list(&remote).context("copie envoyée, mais lecture du dossier distant impossible")?, cfg.keep);
        store.delete(&remote, &old).context("copie envoyée, mais suppression des anciennes impossible")?;
        Ok(Some(Sent { dir: folder, at: now(), file, size: std::fs::metadata(&copy)?.len(), source_at, tried_at: now(), error: None }))
    })();
    let _ = std::fs::remove_file(&copy);
    result
}

/// Envoie les saves de `ids`, une par une.
fn send_all(app: &App, ids: &[(String, String)], job: u64) -> Result<()> {
    let cfg = app.db().settings.remote.clone();
    let store = store(app, &cfg);
    let mut failed = Vec::new();
    for (i, (id, name)) in ids.iter().enumerate() {
        app.jobs.progress(job, Some(i as f32 / ids.len() as f32), format!("Envoi de « {name} »"));
        let last = with_sent(app, |m| m.get(id).cloned().unwrap_or_default());
        let result = match &store {
            Ok(s) => send_one(app, &cfg, s.as_ref(), id, name, &last),
            Err(e) => Err(anyhow!("{e:#}")),
        };
        let entry = match result {
            Ok(Some(s)) => s,
            Ok(None) => Sent { tried_at: now(), error: None, ..last.clone() },
            Err(e) => {
                let e = format!("{e:#}");
                tracing::warn!("copie externe de {name} : {e}");
                // Une seule notification par série d'échecs.
                if last.error.is_none() {
                    crate::notify::send(app, "remote_failed", &[("save", name), ("detail", &e)]);
                }
                failed.push(format!("{name} : {e}"));
                Sent { tried_at: now(), error: Some(e), ..last.clone() }
            }
        };
        with_sent(app, |m| m.insert(id.clone(), entry));
        save_sent(app);
    }
    if failed.is_empty() { Ok(()) } else { Err(anyhow!("{}", failed.join(" ; "))) }
}

fn start(app: &App, ids: Vec<(String, String)>) -> u64 {
    let (job, fresh) = app.jobs.start_once("remote", "Copie des saves hors du serveur", "");
    if fresh {
        let app = app.clone();
        tokio::task::spawn_blocking(move || {
            let r = send_all(&app, &ids, job);
            app.jobs.finish(job, &r);
        });
    }
    job
}

fn all_saves(app: &App) -> Vec<(String, String)> {
    app.db().saves.iter().filter(|s| !s.creating).map(|s| (s.id.clone(), s.name.clone())).collect()
}

/// Appelé chaque minute : lance les envois dus.
pub fn run_due(app: &App) {
    let cfg = app.db().settings.remote.clone();
    if !cfg.enabled || app.jobs.running("remote") {
        return;
    }
    let ids: Vec<(String, String)> = all_saves(app)
        .into_iter()
        .filter(|(id, _)| {
            let last = with_sent(app, |m| m.get(id).cloned().unwrap_or_default());
            saves::newest_copy(app, id).is_some_and(|(_, _, at)| due(&last, at, cfg.every_h, now()))
        })
        .collect();
    if !ids.is_empty() {
        start(app, ids);
    }
}

/// Alerte du tableau de bord : saves dont le dernier envoi a échoué.
pub fn alert(app: &App) -> Option<Value> {
    if !app.db().settings.remote.enabled {
        return None;
    }
    let names: BTreeMap<String, String> = all_saves(app).into_iter().collect();
    let failed: Vec<(String, u64, String)> =
        with_sent(app, |m| m.iter().filter_map(|(id, s)| Some((names.get(id)?.clone(), s.tried_at, s.error.clone()?))).collect());
    let (_, at, error) = failed.first()?.clone();
    Some(json!({ "kind": "remote_failed", "at": at, "saves": failed.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), "error": error }))
}

// ------------------------------------------------------------------ API

pub fn routes() -> Router<App> {
    Router::new()
        .route("/remote", get(read).put(write))
        .route("/remote/key", post(key))
        .route("/remote/test", post(test))
        .route("/remote/run", post(run_now))
}

fn json_of(app: &App) -> Value {
    let mut cfg = app.db().settings.remote.clone();
    let secret_set = !cfg.s3.secret_key.is_empty();
    cfg.s3.secret_key.clear();
    let mut v = serde_json::to_value(&cfg).unwrap_or_default();
    v["s3"]["secret_set"] = json!(secret_set);
    let sent = with_sent(app, |m| m.clone());
    v["saves"] = all_saves(app)
        .into_iter()
        .map(|(id, name)| {
            let s = sent.get(&id).cloned().unwrap_or_default();
            json!({ "id": id, "name": name, "at": s.at, "file": s.file, "dir": s.dir, "size": s.size, "tried_at": s.tried_at, "error": s.error })
        })
        .collect();
    v["public_key"] = json!(std::fs::read_to_string(dir(app).join("id_ed25519.pub")).ok().map(|k| k.trim().to_string()));
    v["running"] = json!(app.jobs.running("remote"));
    v
}

async fn read(State(app): State<App>, u: User) -> ApiResult {
    u.require(Role::Admin)?;
    Ok(Json(json_of(&app)))
}

/// Réglages reçus ; une clé secrète vide garde celle déjà enregistrée, sauf si l'adresse change :
/// elle ne doit jamais partir vers un autre serveur que celui pour lequel elle a été saisie.
fn merged(app: &App, mut new: RemoteSettings) -> Result<RemoteSettings> {
    let old = app.db().settings.remote.clone();
    if new.s3.secret_key.is_empty() {
        if new.kind == "s3" && !old.s3.secret_key.is_empty() && new.s3.endpoint != old.s3.endpoint {
            bail!("adresse modifiée : saisissez à nouveau la clé secrète");
        }
        if new.s3.endpoint == old.s3.endpoint {
            new.s3.secret_key = old.s3.secret_key;
        }
    }
    new.every_h = new.every_h.clamp(1, 24 * 30);
    new.keep = new.keep.clamp(1, 365);
    Ok(new)
}

async fn write(State(app): State<App>, u: User, Json(b): Json<RemoteSettings>) -> ApiResult {
    u.require(Role::Admin)?;
    let new = merged(&app, b).map_err(|e| ApiError::bad(e.to_string()))?;
    if new.enabled {
        new.check().map_err(|e| ApiError::bad(e.to_string()))?;
    }
    let old = app.db().settings.remote.clone();
    let moved = (&old.kind, &old.s3.endpoint, &old.s3.bucket, &old.sftp.host, old.root()) != (&new.kind, &new.s3.endpoint, &new.s3.bucket, &new.sftp.host, new.root());
    app.audit(Some(&u.0.username), "settings.update", "remote", json!({ "kind": new.kind, "enabled": new.enabled }));
    app.update(|db| db.settings.remote = new)?;
    if moved {
        // Autre destination : tout est à envoyer de nouveau.
        with_sent(&app, |m| m.clear());
        save_sent(&app);
    }
    Ok(Json(json_of(&app)))
}

/// Crée la clé SSH si besoin et renvoie sa partie publique.
async fn key(State(app): State<App>, u: User) -> ApiResult {
    u.require(Role::Admin)?;
    let k = tokio::task::spawn_blocking(move || public_key(&app)).await.map_err(|e| anyhow!("{e}"))??;
    Ok(Json(json!({ "public_key": k })))
}

/// Écrit, relit et supprime un petit fichier avec les réglages reçus, sans les enregistrer.
async fn test(State(app): State<App>, u: User, Json(b): Json<RemoteSettings>) -> ApiResult {
    u.require(Role::Admin)?;
    let cfg = merged(&app, b).map_err(|e| ApiError::bad(e.to_string()))?;
    let result = tokio::task::spawn_blocking(move || -> Result<()> {
        let s = store(&app, &cfg)?;
        let tmp = app.cfg.cache_dir().join(format!("remote-test-{}", crate::auth::random_token(4)));
        std::fs::create_dir_all(app.cfg.cache_dir())?;
        std::fs::write(&tmp, b"fmm-server")?;
        let name = "fmm-test.txt".to_string();
        let r = (|| {
            s.put(cfg.root(), &name, &tmp).context("écriture")?;
            if !s.list(cfg.root()).context("lecture du dossier")?.contains(&name) {
                bail!("le fichier de test n'apparaît pas dans le dossier");
            }
            s.delete(cfg.root(), &[name.clone()]).context("suppression")
        })();
        let _ = std::fs::remove_file(&tmp);
        r
    })
    .await
    .map_err(|e| anyhow!("{e}"))?;
    result.map_err(|e| ApiError::bad(format!("{e:#}")))?;
    Ok(Json(json!({})))
}

async fn run_now(State(app): State<App>, u: User) -> ApiResult {
    u.require(Role::Admin)?;
    if !app.db().settings.remote.enabled {
        return Err(ApiError::conflict("les copies externes sont désactivées"));
    }
    let job = start(&app, all_saves(&app));
    Ok(Json(json!({ "job": job })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(stamp(0), "19700101T000000Z");
        assert_eq!(stamp(951_782_400), "20000229T000000Z");
        assert_eq!(stamp(1_369_353_600), "20130524T000000Z");
        assert_eq!(file_name(1_369_353_600 + 3723), "2013-05-24_010203.zip");
        assert!(is_ours(&file_name(1)) && !is_ours("notes.zip") && !is_ours("2013-05-24_010203.zip.part"));
    }

    /// Exemple « GET Object » de la documentation AWS de la Signature V4.
    #[test]
    fn aws_signature() {
        let s = S3 { access_key: "AKIAIOSFODNN7EXAMPLE".into(), secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(), ..Default::default() };
        let empty = hex::encode(Sha256::digest(b""));
        let headers = [("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", &empty), ("x-amz-date", "20130524T000000Z")];
        let a = authorization(&s, "us-east-1", &Signed { method: "GET", path: "/test.txt", query: "", headers: &headers, payload: &empty, date: "20130524T000000Z" });
        assert!(a.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{a}");
    }

    #[test]
    fn retention_only_touches_our_files() {
        let names = ["2026-12-03_000000.zip", "autre.zip", "2026-12-01_000000.zip", "2026-12-02_000000.zip"].map(String::from).to_vec();
        assert_eq!(too_old(names.clone(), 2), ["2026-12-01_000000.zip"]);
        assert!(too_old(names, 5).is_empty());
    }

    #[test]
    fn when_to_send() {
        let sent = Sent { source_at: 100, tried_at: 100, ..Default::default() };
        assert!(!due(&sent, 100, 1, 1 << 30));
        assert!(!due(&sent, 200, 24, 100 + 3600));
        assert!(due(&sent, 200, 24, 100 + 24 * 3600));
        assert!(due(&Sent { error: Some("x".into()), ..sent }, 200, 24, 100 + 3600));
    }

    #[test]
    fn refuses_unsafe_settings() {
        let sftp = |host: &str, user: &str, path: &str| {
            RemoteSettings { kind: "sftp".into(), sftp: Sftp { host: host.into(), port: 22, user: user.into(), path: path.into() }, ..Default::default() }.check().is_ok()
        };
        assert!(sftp("nas.local", "bob", "/volume1/mes saves"));
        assert!(!sftp("-oProxyCommand=x", "bob", "a") && !sftp("nas", "-x", "a") && !sftp("nas", "bob", "a\"\nrm b") && !sftp("nas", "bob", "../x"));
        assert!(endpoint("https://s3.example.com").is_ok() && endpoint("http://minio:9000/").is_ok());
        assert!(endpoint("https://s3.example.com/bucket").is_err() && endpoint("ftp://x").is_err() && endpoint("https://a:b@x").is_err());
        assert_eq!((slug("Été & Co !").as_str(), slug("***").as_str()), ("t-co", "save"));
    }
}
