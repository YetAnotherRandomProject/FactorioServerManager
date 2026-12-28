//! Serveurs headless Factorio : catalogue des versions publiées, installation, choix de la
//! version pour une save.
//!
//! Le headless se télécharge sans compte (`get-download/<v>/headless/linux64`). Les sommes
//! SHA-256 officielles ne couvrent que les versions récentes (2.0.7 et plus) : quand elles
//! existent, l'archive est vérifiée.

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::state::{App, branch_of};
use fmm_core::version::Version;

const ARCHIVE_PAGE: &str = "https://www.factorio.com/download/archive/";
const LATEST: &str = "https://factorio.com/api/latest-releases";
const SHA256SUMS: &str = "https://factorio.com/download/sha256sums/";
const DOWNLOAD: &str = "https://factorio.com/get-download";

/// Plus ancienne version proposée : le serveur headless n'existe pas avant.
const OLDEST: Version = Version(0, 12, 0);

#[derive(Clone, Debug, Serialize)]
pub struct CatalogEntry {
    pub version: String,
    pub branch: String,
    /// Dernière version stable publiée de toute la série.
    pub latest_stable: bool,
    /// Dernière version expérimentale.
    pub latest_experimental: bool,
    pub installed: bool,
    /// Date de publication (s depuis 1970), lue dans le changelog du headless installé le plus
    /// récent ; absente pour les versions plus récentes que lui.
    pub released_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Catalog {
    pub stable: Option<String>,
    pub experimental: Option<String>,
    pub versions: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct Latest {
    stable: Option<Channel>,
    experimental: Option<Channel>,
}
#[derive(Deserialize)]
struct Channel {
    headless: Option<String>,
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(concat!("fmm-server/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(60 * 30))
        .connect_timeout(Duration::from_secs(20))
        .build()?)
}

/// Lit un fichier du cache s'il a moins de `max_age`, sinon le télécharge.
fn cached(app: &App, name: &str, url: &str, max_age: Duration) -> Result<String> {
    let path = app.cfg.cache_dir().join(name);
    if let Ok(meta) = std::fs::metadata(&path)
        && meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age < max_age)
    {
        return Ok(std::fs::read_to_string(&path)?);
    }
    let text = client()?.get(url).timeout(Duration::from_secs(30)).send()?.error_for_status()?.text()?;
    let _ = std::fs::write(&path, &text);
    Ok(text)
}

fn parse_archive_versions(html: &str) -> Vec<Version> {
    let mut out: Vec<Version> = html
        .split("/download/archive/")
        .skip(1)
        .filter_map(|s| {
            let v: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            (v.matches('.').count() == 2).then(|| v.parse().ok()).flatten()
        })
        .filter(|v| *v >= OLDEST)
        .collect();
    out.sort();
    out.dedup();
    out.reverse();
    out
}

/// Relit factorio.com sans attendre l'expiration du cache.
fn refresh(app: &App) -> Result<()> {
    cached(app, "latest-releases.json", LATEST, Duration::ZERO)?;
    cached(app, "archive.html", ARCHIVE_PAGE, Duration::ZERO)?;
    cached(app, "sha256sums.txt", SHA256SUMS, Duration::ZERO)?;
    Ok(())
}

/// Catalogue de toutes les versions publiées, de la plus récente à la plus ancienne.
pub fn catalog(app: &App) -> Result<Catalog> {
    let latest: Latest = serde_json::from_str(&cached(app, "latest-releases.json", LATEST, Duration::from_secs(600))?)?;
    let stable = latest.stable.and_then(|c| c.headless);
    let experimental = latest.experimental.and_then(|c| c.headless);
    let mut versions = parse_archive_versions(&cached(app, "archive.html", ARCHIVE_PAGE, Duration::from_secs(3600))?);
    for extra in [&stable, &experimental].into_iter().flatten() {
        if let Ok(v) = extra.parse::<Version>()
            && !versions.contains(&v)
        {
            versions.push(v);
        }
    }
    versions.sort_by(|a, b| b.cmp(a));
    let installed = installed(app);
    let dates = installed
        .first()
        .and_then(|i| std::fs::read_to_string(version_dir(app, &i.version).join("factorio").join("data").join("changelog.txt")).ok())
        .map(|c| changelog_dates(&c))
        .unwrap_or_default();
    Ok(Catalog {
        versions: versions
            .into_iter()
            .map(|v| {
                let s = v.to_string();
                CatalogEntry {
                    branch: branch_of(&s),
                    latest_stable: stable.as_deref() == Some(&s),
                    latest_experimental: experimental.as_deref() == Some(&s),
                    installed: installed.iter().any(|i| i.version == s),
                    released_at: dates.get(&s).copied(),
                    version: s,
                }
            })
            .collect(),
        stable,
        experimental,
    })
}

/// Dates de publication du changelog.txt du jeu : `Version: 2.1.25` suivi de `Date: 16. 11. 2026`.
fn changelog_dates(changelog: &str) -> std::collections::HashMap<String, u64> {
    let mut out = std::collections::HashMap::new();
    let mut current: Option<String> = None;
    for line in changelog.lines() {
        if let Some(v) = line.strip_prefix("Version:") {
            current = Some(v.trim().to_string());
        } else if let (Some(d), Some(v)) = (line.strip_prefix("Date:"), current.take()) {
            let parts: Vec<i64> = d.split('.').filter_map(|p| p.trim().parse().ok()).collect();
            if let [day, month, year] = parts[..] {
                out.insert(v, (days_from_civil(year, month, day) * 86_400) as u64);
            }
        }
    }
    out
}

/// Jours depuis le 1970-01-01 (algorithme de H. Hinnant).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Clone, Debug, Serialize)]
pub struct Installed {
    pub version: String,
    pub branch: String,
    pub size: u64,
    pub installed_at: u64,
}

fn version_dir(app: &App, version: &str) -> PathBuf {
    app.cfg.headless_dir().join(version)
}

/// Exécutable du jeu dans une installation (`bin/x64/factorio` ou `bin/arm64/factorio`).
pub fn executable(app: &App, version: &str) -> Option<PathBuf> {
    let bin = version_dir(app, version).join("factorio").join("bin");
    std::fs::read_dir(&bin).ok()?.flatten().map(|e| e.path().join("factorio")).find(|p| p.is_file())
}

/// Versions installées, de la plus récente à la plus ancienne (sans mesurer leur taille).
fn installed_versions(app: &App) -> Vec<Version> {
    let mut out: Vec<Version> = std::fs::read_dir(app.cfg.headless_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<Version>().ok())
        .filter(|v| executable(app, &v.to_string()).is_some())
        .collect();
    out.sort_by(|a, b| b.cmp(a));
    out
}

pub fn installed(app: &App) -> Vec<Installed> {
    let mut out: Vec<Installed> = std::fs::read_dir(app.cfg.headless_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let version = e.file_name().to_string_lossy().to_string();
            version.parse::<Version>().ok()?;
            executable(app, &version)?;
            let meta = e.metadata().ok()?;
            Some(Installed {
                branch: branch_of(&version),
                size: dir_size(&e.path()),
                installed_at: meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
                version,
            })
        })
        .collect();
    out.sort_by_key(|i| std::cmp::Reverse(i.version.parse::<Version>().unwrap_or_default()));
    out
}

fn dir_size(p: &Path) -> u64 {
    std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// Version installée à utiliser pour une save : celle demandée, sinon la plus récente de la
/// branche de la save qui n'est pas plus ancienne que la save.
pub fn pick_installed(app: &App, save_version: &str, wanted: Option<&str>) -> Option<String> {
    if let Some(w) = wanted {
        return executable(app, w).map(|_| w.to_string());
    }
    let save_v: Version = save_version.parse().ok()?;
    let branch = branch_of(save_version);
    // Version figée pour la branche, si installée et capable de charger la save.
    let pinned = app.db().settings.branches.get(&branch).and_then(|b| b.pinned.clone());
    if let Some(p) = pinned
        && p.parse::<Version>().is_ok_and(|v| v >= save_v)
        && executable(app, &p).is_some()
    {
        return Some(p);
    }
    installed_versions(app).into_iter().find(|v| *v >= save_v && branch_of(&v.to_string()) == branch).map(|v| v.to_string())
}

/// Version à installer pour une save : la plus récente publiée de sa branche.
pub fn latest_in_branch(app: &App, save_version: &str) -> Result<String> {
    let branch = branch_of(save_version);
    let cat = catalog(app)?;
    let stable: Option<Version> = cat.stable.as_deref().and_then(|s| s.parse().ok());
    let in_branch: Vec<String> = cat.versions.into_iter().filter(|e| e.branch == branch).map(|e| e.version).collect();
    // Les versions plus récentes que la dernière stable sont expérimentales : on les évite
    // sauf si la branche n'a que ça.
    let pref = app.db().settings.branches.get(&branch).cloned().unwrap_or_default();
    if let Some(p) = pref.pinned.filter(|p| in_branch.contains(p)) {
        return Ok(p);
    }
    if pref.experimental && let Some(v) = in_branch.first() {
        return Ok(v.clone());
    }
    in_branch
        .iter()
        .find(|v| stable.is_none_or(|s| v.parse::<Version>().is_ok_and(|v| v <= s)))
        .or(in_branch.first())
        .cloned()
        .ok_or_else(|| anyhow!("aucune version {branch}.x publiée"))
}

fn expected_sha256(app: &App, version: &str) -> Option<String> {
    let sums = cached(app, "sha256sums.txt", SHA256SUMS, Duration::from_secs(3600)).ok()?;
    let file = format!("factorio-headless_linux_{version}.tar.xz");
    sums.lines().find_map(|l| {
        let (hash, name) = l.split_once(char::is_whitespace)?;
        (name.trim() == file).then(|| hash.trim().to_lowercase())
    })
}

/// Télécharge, vérifie et installe une version (bloquant : à lancer dans spawn_blocking).
pub fn install(app: &App, version: &str, mut progress: impl FnMut(Option<f32>, String)) -> Result<()> {
    let v: Version = version.parse().map_err(|_| anyhow!("version invalide : {version}"))?;
    // Une installation à la fois : la vérification automatique et un admin peuvent viser la même version.
    static INSTALLING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    if executable(app, version).is_some() {
        return Ok(());
    }
    let dir = version_dir(app, version);
    let tmp = app.cfg.headless_dir().join(format!(".{v}.part"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let archive = tmp.join("archive");
    let result = (|| -> Result<()> {
        progress(Some(0.0), format!("Téléchargement de Factorio {version}"));
        let mut resp = client()?
            .get(format!("{DOWNLOAD}/{version}/headless/linux64"))
            .send()
            .with_context(|| format!("téléchargement de Factorio {version}"))?;
        if !resp.status().is_success() {
            bail!("Factorio {version} : pas de serveur headless téléchargeable (HTTP {})", resp.status());
        }
        let total = resp.content_length();
        let mut file = std::fs::File::create(&archive)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut done = 0u64;
        let mut last = 0u64;
        loop {
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            done += n as u64;
            if done - last > (4 << 20) {
                last = done;
                let p = total.map(|t| (done as f32 / t as f32) * 0.9);
                progress(p, format!("Téléchargement : {} Mio", done >> 20));
            }
        }
        file.flush()?;
        drop(file);
        if let Some(expected) = expected_sha256(app, version) {
            let got = hex::encode(hasher.finalize());
            if got != expected {
                bail!("empreinte SHA-256 incorrecte pour Factorio {version} : archive corrompue");
            }
        }
        progress(Some(0.92), "Extraction".into());
        let extract = tmp.join("x");
        std::fs::create_dir_all(&extract)?;
        // GNU tar reconnaît la compression (xz pour les versions récentes, gzip pour les anciennes).
        let out = std::process::Command::new("tar")
            .arg("--no-same-owner")
            .arg("--no-same-permissions")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&extract)
            .output()
            .context("lancement de tar")?;
        if !out.status.success() {
            bail!("extraction impossible : {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let root = extract.join("factorio");
        if !root.join("bin").is_dir() {
            bail!("archive inattendue : pas de dossier factorio/bin");
        }
        std::fs::create_dir_all(&dir)?;
        std::fs::rename(&root, dir.join("factorio"))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result?;
    if executable(app, version).is_none() {
        let _ = std::fs::remove_dir_all(&dir);
        bail!("installation de Factorio {version} incomplète : exécutable introuvable");
    }
    Ok(())
}

/// Raison de garder une version installée : une save ne pourrait plus se lancer sans elle.
pub fn needed(app: &App, version: &str) -> Option<String> {
    let (saves, pinned) = {
        let db = app.db();
        (db.saves.clone(), db.settings.branches.get(&branch_of(version)).and_then(|b| b.pinned.clone()))
    };
    if pinned.as_deref() == Some(version) {
        return Some(format!("la branche {} est épinglée sur cette version", branch_of(version)));
    }
    let v: Version = version.parse().ok()?;
    let others: Vec<Version> = installed_versions(app).into_iter().filter(|o| *o != v && branch_of(&o.to_string()) == branch_of(version)).collect();
    let users: Vec<String> = saves
        .into_iter()
        // Version gardée tant que la suivante est refusée.
        .filter(|s| s.upgrade_blocked.as_ref().is_some_and(|b| b.from == version) || match s.headless_version.as_deref() {
            Some(wanted) => wanted == version,
            None => {
                branch_of(&s.game_version) == branch_of(version)
                    && s.game_version.parse::<Version>().is_ok_and(|g| v >= g && !others.iter().any(|o| *o >= g))
            }
        })
        .map(|s| s.name)
        .collect();
    (!users.is_empty()).then(|| format!("encore nécessaire pour : {}", users.join(", ")))
}

pub fn uninstall(app: &App, version: &str) -> Result<()> {
    version.parse::<Version>().map_err(|_| anyhow!("version invalide"))?;
    let dir = version_dir(app, version);
    if !dir.is_dir() {
        bail!("Factorio {version} n'est pas installé");
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

// ------------------------------------------------------------- mises à jour automatiques

/// Intervalle entre deux vérifications de factorio.com.
const CHECK_EVERY: Duration = Duration::from_secs(3600);

/// Dernière vérification : date et erreur éventuelle.
pub static LAST_CHECK: std::sync::Mutex<Option<(u64, Option<String>)>> = std::sync::Mutex::new(None);

/// Résultat de la vérification d'une branche installée.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BranchCheck {
    pub branch: String,
    /// pinned, up_to_date, pending (installée, la partie tourne sur une plus ancienne) ou downloaded.
    pub result: &'static str,
    pub version: String,
    /// Version publiée dont l'empreinte manque encore : installée à une prochaine vérification.
    #[serde(rename = "noHash", skip_serializing_if = "Option::is_none")]
    pub no_hash: Option<String>,
}

/// Que faire d'une branche : `newest` est la plus récente installée, `latest` la plus récente
/// publiée sur son canal, `running` la version de la partie en cours si elle est de cette branche.
fn plan_branch(branch: &str, pinned: Option<&str>, newest: Version, latest: Version, running: Option<Version>, has_hash: bool) -> BranchCheck {
    let r = |result, version: String, no_hash| BranchCheck { branch: branch.into(), result, version, no_hash };
    if let Some(p) = pinned {
        return r("pinned", p.to_string(), None);
    }
    let up = latest > newest;
    if up && has_hash {
        return r("downloaded", latest.to_string(), None);
    }
    let result = if running.is_some_and(|v| v < newest) { "pending" } else { "up_to_date" };
    r(result, newest.to_string(), up.then(|| latest.to_string()))
}

/// Cherche les nouvelles versions des branches installées et lance leur téléchargement en
/// arrière-plan (bloquant le temps de lire factorio.com). Les branches figées sont ignorées.
pub fn check_updates(app: &App) -> Result<Vec<BranchCheck>> {
    let result = plan_updates(app);
    let err = result.as_ref().err().map(|e| format!("{e:#}"));
    *LAST_CHECK.lock().unwrap() = Some((crate::state::now(), err));
    let checks = result?;
    for c in checks.iter().filter(|c| c.result == "downloaded") {
        let (job, new) = app.jobs.start_once("install", format!("Installation de Factorio {}", c.version), &c.version);
        if !new {
            continue;
        }
        app.game.push("manager", format!("Nouvelle version du jeu : téléchargement de Factorio {}", c.version));
        app.audit(None, "headless.install", &c.version, serde_json::json!({ "auto": true }));
        let (app, version) = (app.clone(), c.version.clone());
        tokio::task::spawn_blocking(move || {
            let r = install(&app, &version, |p, m| app.jobs.progress(job, p, m));
            match &r {
                Ok(()) => {
                    app.game.push("manager", format!("Factorio {version} est installé"));
                    crate::notify::send(&app, "headless", &[("version", &version)]);
                }
                Err(e) => app.game.push("error", format!("Installation de Factorio {version} impossible : {e:#}")),
            }
            app.jobs.finish(job, &r);
        });
    }
    Ok(checks)
}

fn plan_updates(app: &App) -> Result<Vec<BranchCheck>> {
    refresh(app)?;
    let running: Option<Version> = Some(app.game.state())
        .filter(|s| s.status != crate::game::Status::Stopped)
        .and_then(|s| s.version)
        .and_then(|v| v.parse().ok());
    let mut out: Vec<BranchCheck> = Vec::new();
    for newest in installed_versions(app) {
        let branch = branch_of(&newest.to_string());
        if out.iter().any(|c| c.branch == branch) {
            continue;
        }
        let pinned = app.db().settings.branches.get(&branch).and_then(|b| b.pinned.clone());
        let latest: Version = match pinned {
            Some(_) => newest,
            None => latest_in_branch(app, &newest.to_string())?.parse().map_err(|_| anyhow!("version publiée illisible"))?,
        };
        // Les sommes officielles couvrent toutes les versions depuis la 2.0.7 : si celle d'une
        // version récente manque, elle vient d'être publiée et on attend.
        let has_hash = latest < Version(2, 0, 7) || expected_sha256(app, &latest.to_string()).is_some();
        let running = running.filter(|v| branch_of(&v.to_string()) == branch);
        out.push(plan_branch(&branch, pinned.as_deref(), newest, latest, running, has_hash));
    }
    Ok(out)
}

/// Vérifie factorio.com au démarrage du manager, puis toutes les heures.
pub fn spawn_checker(app: App) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(CHECK_EVERY);
        loop {
            tick.tick().await;
            let a = app.clone();
            match tokio::task::spawn_blocking(move || check_updates(&a)).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => tracing::warn!("vérification des versions du jeu : {e:#}"),
                Err(e) => tracing::warn!("vérification des versions du jeu : {e}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_branch_updates() {
        let v = |c| Version(2, 1, c);
        let plan = |pinned, newest, latest, running: Option<Version>, hash| {
            let c = plan_branch("2.1", pinned, newest, latest, running, hash);
            (c.result, c.version, c.no_hash)
        };
        assert_eq!(plan(None, v(25), v(28), Some(v(25)), true), ("downloaded", "2.1.28".into(), None));
        assert_eq!(plan(None, v(28), v(28), Some(v(25)), true), ("pending", "2.1.28".into(), None));
        assert_eq!(plan(None, v(28), v(28), Some(v(28)), true), ("up_to_date", "2.1.28".into(), None));
        // Expérimentale installée à la main, plus récente que la stable : on ne redescend pas.
        assert_eq!(plan(None, v(29), v(28), None, true), ("up_to_date", "2.1.29".into(), None));
        assert_eq!(plan(None, v(25), v(28), None, false), ("up_to_date", "2.1.25".into(), Some("2.1.28".into())));
        assert_eq!(plan(Some("2.1.25"), v(25), v(28), None, true), ("pinned", "2.1.25".into(), None));
    }

    #[test]
    fn reads_changelog_dates() {
        let c = "---
Version: 2.1.25
Date: 16. 11. 2026
  Bugfixes:
---
Version: 0.12.35
Date: 01. 06. 2016
";
        let d = changelog_dates(c);
        assert_eq!(d["2.1.25"], 1_794_787_200);
        assert_eq!(d["0.12.35"], 1_464_739_200);
        assert_eq!(days_from_civil(1970, 1, 1), 0);
    }

    #[test]
    fn parses_archive_page() {
        let html = r#"<a href="/download/archive/2.1.25">2.1.25</a> <a href="/download/archive/1.1.110">x</a>
            <a href="/download/archive/0.6.4">old</a> <a href="/download/archive/2.1.25">dup</a>"#;
        let v = parse_archive_versions(html);
        assert_eq!(v, vec![Version(2, 1, 25), Version(1, 1, 110)]);
    }
}
