//! Plugins du manager : paquets, installation (dépôt GitHub ou zip), réglages et API HTTP.
//! L'exécution et le protocole JSON-RPC sont dans `host.rs`. Voir docs/PLUGINS.md.

mod host;
mod web;

pub use host::{Host, chat, emit, hook, start_all, stop_all};

use anyhow::{Context, Result, anyhow, bail};
use axum::extract::{Multipart, Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::io::Read;
use std::path::PathBuf;

use crate::api::{ApiError, ApiResult, User};
use crate::state::{App, Role, now};

/// Version de l'API des plugins.
pub const API: u32 = 1;
const MAX_PACKAGE: u64 = 512 << 20;

/// `plugin.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: u32,
    #[serde(rename = "type")]
    pub kind: String,
    pub main: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub depends: Vec<String>,
    #[serde(default)]
    pub optional_depends: Vec<String>,
    /// Le plugin envoie des commandes Lua : la partie perd ses succès Steam.
    #[serde(default)]
    pub lua_console: bool,
    #[serde(default)]
    pub settings: Vec<SettingDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SettingDef {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub default: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Value>,
}

/// Plugin installé (dans `state.json`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginRec {
    pub version: String,
    /// Dépôt GitHub d'origine (`owner/repo`), absent pour un zip envoyé.
    pub repo: Option<String>,
    pub enabled: bool,
    pub settings: Map<String, Value>,
    pub installed_at: u64,
    pub updated_at: u64,
    /// Dernière erreur qui a arrêté le plugin (trop de plantages…).
    pub error: Option<String>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |s: Option<&str>| s.is_some_and(|s| !s.is_empty() && s.len() <= 100 && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && s != "." && s != "..");
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

pub fn root(app: &App) -> PathBuf {
    app.cfg.data.join("plugins")
}
pub fn package_dir(app: &App, id: &str) -> PathBuf {
    root(app).join(id).join("package")
}
pub fn data_dir(app: &App, id: &str) -> PathBuf {
    root(app).join(id).join("data")
}

pub fn manifest(app: &App, id: &str) -> Result<Manifest> {
    let path = package_dir(app, id).join("plugin.json");
    let bytes = std::fs::read(&path).with_context(|| format!("lecture de {}", path.display()))?;
    serde_json::from_slice(&bytes).context("plugin.json invalide")
}

fn check_manifest(m: &Manifest) -> Result<()> {
    if !valid_id(&m.id) {
        bail!("identifiant de plugin invalide « {} » (minuscules, chiffres, - et _)", m.id);
    }
    if m.api == 0 || m.api > API {
        bail!("le plugin vise l'API {} ; ce manager fournit l'API {API}", m.api);
    }
    if !["process", "lua", "wasm"].contains(&m.kind.as_str()) {
        bail!("type de plugin inconnu « {} »", m.kind);
    }
    if m.main.is_empty() || m.main.starts_with('/') || m.main.split('/').any(|p| p == "..") {
        bail!("chemin « main » invalide");
    }
    for d in m.depends.iter().chain(&m.optional_depends) {
        if !valid_id(d) || d == &m.id {
            bail!("dépendance invalide « {d} »");
        }
    }
    Ok(())
}

/// Réglages effectifs : valeurs enregistrées, sinon valeurs par défaut du manifeste.
pub fn effective_settings(m: &Manifest, rec: &PluginRec) -> Map<String, Value> {
    m.settings.iter().map(|d| (d.key.clone(), rec.settings.get(&d.key).cloned().unwrap_or_else(|| d.default.clone()))).collect()
}

/// Décompresse un paquet dans `plugins/<id>/package` et l'enregistre (désactivé s'il est nouveau).
/// Le plugin ne doit pas tourner.
fn install_zip(app: &App, zip_path: &std::path::Path, repo: Option<String>) -> Result<Manifest> {
    let file = std::fs::File::open(zip_path)?;
    let mut zip = zip::ZipArchive::new(file).context("zip illisible")?;
    // plugin.json à la racine, ou dans un unique dossier racine.
    let names: Vec<String> = zip.file_names().map(String::from).collect();
    let prefix = if names.iter().any(|n| n == "plugin.json") {
        String::new()
    } else {
        let found: Vec<&String> = names.iter().filter(|n| n.ends_with("/plugin.json") && n.matches('/').count() == 1).collect();
        match found.as_slice() {
            [one] => one.trim_end_matches("plugin.json").to_string(),
            _ => bail!("plugin.json introuvable à la racine du zip"),
        }
    };
    let m: Manifest = {
        let mut s = String::new();
        zip.by_name(&format!("{prefix}plugin.json"))?.read_to_string(&mut s)?;
        serde_json::from_str(&s).context("plugin.json invalide")?
    };
    check_manifest(&m)?;
    let dir = root(app).join(&m.id);
    let staging = dir.join("package.new");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(path) = entry.enclosed_name() else { continue };
        let Ok(rel) = path.strip_prefix(&prefix) else { continue };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = staging.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        total += entry.size();
        if total > MAX_PACKAGE {
            bail!("paquet trop gros (plus de {} Mo décompressés)", MAX_PACKAGE >> 20);
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut f)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
        }
    }
    if m.kind == "process" {
        let main = staging.join(host::arch_path(&m.main));
        if !main.is_file() {
            bail!("exécutable « {} » absent du paquet pour cette architecture ({})", host::arch_path(&m.main), std::env::consts::ARCH);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    let package = dir.join("package");
    let old = dir.join("package.old");
    let _ = std::fs::remove_dir_all(&old);
    if package.exists() {
        std::fs::rename(&package, &old)?;
    }
    std::fs::rename(&staging, &package)?;
    let _ = std::fs::remove_dir_all(&old);
    std::fs::create_dir_all(dir.join("data"))?;
    let t = now();
    let repo = repo.or_else(|| m.repository.clone().filter(|r| valid_repo(r)));
    app.update(|db| {
        let rec = db.plugins.entry(m.id.clone()).or_insert_with(|| PluginRec { installed_at: t, ..Default::default() });
        rec.version = m.version.clone();
        rec.repo = repo;
        rec.updated_at = t;
        rec.error = None;
    })?;
    Ok(m)
}

/// Télécharge le premier asset `.zip` de la dernière release d'un dépôt GitHub.
fn fetch_release(app: &App, repo: &str) -> Result<PathBuf> {
    if !valid_repo(repo) {
        bail!("dépôt invalide (attendu : propriétaire/nom)");
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("FactorioServerManager/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let rel: Value = client
        .get(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("accept", "application/vnd.github+json")
        .send()?
        .error_for_status()
        .with_context(|| format!("aucune release publiée sur {repo}"))?
        .json()?;
    let url = rel["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["name"].as_str().is_some_and(|n| n.ends_with(".zip")))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| anyhow!("la dernière release de {repo} n'a pas de paquet .zip"))?
        .to_string();
    let mut resp = client.get(&url).send()?.error_for_status()?;
    if resp.content_length().is_some_and(|l| l > MAX_PACKAGE) {
        bail!("paquet trop gros");
    }
    let dir = app.cfg.cache_dir().join("uploads");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("plugin-{}.zip", crate::saves::new_id()));
    let mut f = std::fs::File::create(&path)?;
    resp.copy_to(&mut f)?;
    Ok(path)
}

// ---------------------------------------------------------------- API HTTP

fn err(e: anyhow::Error) -> ApiError {
    ApiError::bad(format!("{e:#}"))
}

fn plugin_json(app: &App, id: &str, rec: &PluginRec) -> Value {
    let m = manifest(app, id).ok();
    let settings: Map<String, Value> = match &m {
        Some(m) => effective_settings(m, rec)
            .into_iter()
            .map(|(k, v)| {
                let secret = m.settings.iter().any(|d| d.key == k && d.kind == "secret");
                let shown = if secret { json!(v.as_str().is_some_and(|s| !s.is_empty())) } else { v };
                (k, shown)
            })
            .collect(),
        None => Map::new(),
    };
    json!({
        "id": id,
        "version": rec.version,
        "repo": rec.repo,
        "enabled": rec.enabled,
        "state": app.plugins.state(id),
        "error": rec.error,
        "installed_at": rec.installed_at,
        "updated_at": rec.updated_at,
        "manifest": m,
        "settings": settings,
    })
}

async fn list(State(app): State<App>, u: User) -> ApiResult {
    u.require(Role::Moderator)?;
    let recs = app.db().plugins.clone();
    let list: Vec<Value> = recs.iter().map(|(id, r)| plugin_json(&app, id, r)).collect();
    Ok(Json(json!({ "plugins": list, "api": API })))
}

/// Installe un paquet téléchargé ou envoyé ; arrête puis relance le plugin s'il tournait.
async fn install_from(app: &App, path: PathBuf, repo: Option<String>) -> ApiResult {
    let id = {
        let p = path.clone();
        tokio::task::spawn_blocking(move || -> Result<String> {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(&p)?)?;
            let name = zip.file_names().find(|n| *n == "plugin.json" || (n.ends_with("/plugin.json") && n.matches('/').count() == 1)).map(String::from);
            let name = name.ok_or_else(|| anyhow!("plugin.json introuvable à la racine du zip"))?;
            let mut s = String::new();
            zip.by_name(&name)?.read_to_string(&mut s)?;
            Ok(serde_json::from_str::<Manifest>(&s).context("plugin.json invalide")?.id)
        })
        .await
        .map_err(|e| anyhow!("{e}"))?
        .map_err(err)?
    };
    let was_running = app.plugins.is_running(&id);
    if was_running {
        host::stop(app, &id).await;
    }
    let a = app.clone();
    let p = path.clone();
    let result = tokio::task::spawn_blocking(move || install_zip(&a, &p, repo)).await.map_err(|e| anyhow!("{e}"))?;
    let _ = std::fs::remove_file(&path);
    let m = result.map_err(err)?;
    let enabled = app.db().plugins.get(&m.id).is_some_and(|r| r.enabled);
    if enabled {
        host::start(app, &m.id);
    }
    let rec = app.db().plugins.get(&m.id).cloned().unwrap_or_default();
    Ok(Json(plugin_json(app, &m.id, &rec)))
}

#[derive(Deserialize)]
struct InstallBody {
    repo: String,
}

async fn install(State(app): State<App>, u: User, Json(b): Json<InstallBody>) -> ApiResult {
    u.require(Role::Owner)?;
    let repo = b.repo.trim().trim_start_matches("https://github.com/").trim_end_matches('/').trim_end_matches(".git").to_string();
    let a = app.clone();
    let r = repo.clone();
    let path = tokio::task::spawn_blocking(move || fetch_release(&a, &r)).await.map_err(|e| anyhow!("{e}"))?.map_err(err)?;
    let out = install_from(&app, path, Some(repo.clone())).await?;
    app.audit(Some(&u.0.username), "plugin.install", out.0["id"].as_str().unwrap_or_default(), json!({ "repo": repo, "version": out.0["version"] }));
    Ok(out)
}

async fn upload(State(app): State<App>, u: User, mp: Multipart) -> ApiResult {
    u.require(Role::Owner)?;
    let (path, name) = crate::api::receive_file(&app, mp).await?;
    let out = install_from(&app, path, None).await?;
    app.audit(Some(&u.0.username), "plugin.install", out.0["id"].as_str().unwrap_or_default(), json!({ "file": name, "version": out.0["version"] }));
    Ok(out)
}

fn rec_of(app: &App, id: &str) -> Result<PluginRec, ApiError> {
    app.db().plugins.get(id).cloned().ok_or_else(|| ApiError::not_found("plugin"))
}

async fn update(State(app): State<App>, u: User, Path(id): Path<String>) -> ApiResult {
    u.require(Role::Owner)?;
    let rec = rec_of(&app, &id)?;
    let repo = rec.repo.ok_or_else(|| ApiError::bad("plugin installé depuis un zip : envoyez la nouvelle version"))?;
    let a = app.clone();
    let r = repo.clone();
    let path = tokio::task::spawn_blocking(move || fetch_release(&a, &r)).await.map_err(|e| anyhow!("{e}"))?.map_err(err)?;
    let out = install_from(&app, path, Some(repo)).await?;
    if out.0["id"] != json!(id) {
        return Err(ApiError::bad("le paquet de ce dépôt porte un autre identifiant"));
    }
    app.audit(Some(&u.0.username), "plugin.update", &id, json!({ "version": out.0["version"] }));
    Ok(out)
}

async fn enable(State(app): State<App>, u: User, Path(id): Path<String>) -> ApiResult {
    u.require(Role::Owner)?;
    rec_of(&app, &id)?;
    let m = manifest(&app, &id).map_err(err)?;
    if m.kind != "process" {
        return Err(ApiError::bad(format!("les plugins de type « {} » ne sont pas encore pris en charge", m.kind)));
    }
    let missing: Vec<&String> = m.depends.iter().filter(|d| !app.db().plugins.get(*d).is_some_and(|r| r.enabled)).collect();
    if !missing.is_empty() {
        return Err(ApiError::conflict(format!("activez d'abord : {}", missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))));
    }
    app.update(|db| {
        if let Some(r) = db.plugins.get_mut(&id) {
            r.enabled = true;
            r.error = None;
        }
    })?;
    host::start(&app, &id);
    emit(&app, "manager.plugin_enabled", json!({ "id": id }));
    app.audit(Some(&u.0.username), "plugin.enable", &id, json!({}));
    let rec = rec_of(&app, &id)?;
    Ok(Json(plugin_json(&app, &id, &rec)))
}

/// Plugins actifs qui dépendent de `id`.
fn dependents(app: &App, id: &str) -> Vec<String> {
    let recs = app.db().plugins.clone();
    recs.iter().filter(|(other, r)| r.enabled && *other != id && manifest(app, other).is_ok_and(|m| m.depends.iter().any(|d| d == id))).map(|(o, _)| o.clone()).collect()
}

async fn disable(State(app): State<App>, u: User, Path(id): Path<String>) -> ApiResult {
    u.require(Role::Owner)?;
    rec_of(&app, &id)?;
    let deps = dependents(&app, &id);
    if !deps.is_empty() {
        return Err(ApiError::conflict(format!("désactivez d'abord : {}", deps.join(", "))));
    }
    app.update(|db| {
        if let Some(r) = db.plugins.get_mut(&id) {
            r.enabled = false;
        }
    })?;
    host::stop(&app, &id).await;
    emit(&app, "manager.plugin_disabled", json!({ "id": id }));
    app.audit(Some(&u.0.username), "plugin.disable", &id, json!({}));
    let rec = rec_of(&app, &id)?;
    Ok(Json(plugin_json(&app, &id, &rec)))
}

fn check_value(d: &SettingDef, v: &Value) -> bool {
    match d.kind.as_str() {
        "string" | "text" | "secret" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64(),
        "boolean" => v.is_boolean(),
        "select" => d.options.iter().any(|o| o == v || o["value"] == *v),
        _ => true,
    }
}

async fn settings_put(State(app): State<App>, u: User, Path(id): Path<String>, Json(b): Json<Map<String, Value>>) -> ApiResult {
    u.require(Role::Admin)?;
    rec_of(&app, &id)?;
    let m = manifest(&app, &id).map_err(err)?;
    for (k, v) in &b {
        let d = m.settings.iter().find(|d| &d.key == k).ok_or_else(|| ApiError::bad(format!("réglage inconnu « {k} »")))?;
        if !v.is_null() && !check_value(d, v) {
            return Err(ApiError::bad(format!("valeur invalide pour « {k} » ({})", d.kind)));
        }
    }
    app.update(|db| {
        if let Some(r) = db.plugins.get_mut(&id) {
            for (k, v) in b {
                let secret = m.settings.iter().any(|d| d.key == k && d.kind == "secret");
                if secret && v.as_str() == Some("") {
                    continue;
                }
                if v.is_null() {
                    r.settings.remove(&k);
                } else {
                    r.settings.insert(k, v);
                }
            }
        }
    })?;
    let rec = rec_of(&app, &id)?;
    host::settings_changed(&app, &id, effective_settings(&m, &rec));
    app.audit(Some(&u.0.username), "plugin.settings", &id, json!({}));
    Ok(Json(plugin_json(&app, &id, &rec)))
}

async fn logs(State(app): State<App>, u: User, Path(id): Path<String>) -> ApiResult {
    u.require(Role::Moderator)?;
    rec_of(&app, &id)?;
    Ok(Json(json!({ "logs": app.plugins.logs(&id) })))
}

#[derive(Deserialize)]
struct DeleteQuery {
    #[serde(default)]
    keep_data: Option<String>,
}

async fn remove(State(app): State<App>, u: User, Path(id): Path<String>, Query(q): Query<DeleteQuery>) -> ApiResult {
    u.require(Role::Owner)?;
    rec_of(&app, &id)?;
    let deps = dependents(&app, &id);
    if !deps.is_empty() {
        return Err(ApiError::conflict(format!("désactivez d'abord : {}", deps.join(", "))));
    }
    host::stop(&app, &id).await;
    let dir = root(&app).join(&id);
    let keep = q.keep_data.as_deref().is_some_and(|v| v == "1" || v == "true");
    if keep {
        let _ = std::fs::remove_dir_all(dir.join("package"));
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
    app.update(|db| db.plugins.remove(&id))?;
    app.plugins.forget(&id);
    app.audit(Some(&u.0.username), "plugin.delete", &id, json!({ "keep_data": keep }));
    Ok(Json(json!({})))
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/plugins", get(list))
        .route("/plugins/install", post(install))
        .route("/plugins/upload", post(upload).layer(axum::extract::DefaultBodyLimit::max(MAX_PACKAGE as usize)))
        .route("/plugins/{id}", axum::routing::delete(remove))
        .route("/plugins/{id}/update", post(update))
        .route("/plugins/{id}/enable", post(enable))
        .route("/plugins/{id}/disable", post(disable))
        .route("/plugins/{id}/settings", put(settings_put))
        .route("/plugins/{id}/logs", get(logs))
        .route("/ext/{id}", axum::routing::any(web::handle))
        .route("/ext/{id}/", axum::routing::any(web::handle))
        .route("/ext/{id}/{*rest}", axum::routing::any(web::handle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_and_repos() {
        assert!(valid_id("hello-world_2"));
        assert!(!valid_id("Hello"));
        assert!(!valid_id("../x"));
        assert!(valid_repo("YetAnotherRandomProject/fsm-plugin-base"));
        assert!(!valid_repo("a/b/c"));
        assert!(!valid_repo("../b"));
        assert!(!valid_repo("a/.."));
    }

    #[test]
    fn checks_manifest() {
        let m: Manifest = serde_json::from_value(json!({
            "id": "hello", "name": "Hello", "version": "1.0.0", "api": 1, "type": "process", "main": "bin/{arch}/hello"
        }))
        .unwrap();
        assert!(check_manifest(&m).is_ok());
        let bad = Manifest { main: "../x".into(), ..m.clone() };
        assert!(check_manifest(&bad).is_err());
        let future = Manifest { api: API + 1, ..m };
        assert!(check_manifest(&future).is_err());
    }
}
