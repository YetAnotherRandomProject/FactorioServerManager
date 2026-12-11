//! Exécution des plugins `process` : lancement, supervision, JSON-RPC 2.0 sur stdin/stdout (une
//! ligne par message), bus d'events, hooks, commandes de chat et services entre plugins.

use anyhow::{Context, Result, anyhow};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Notify, broadcast, mpsc, oneshot};

use super::{data_dir, effective_settings, manifest, package_dir};
use crate::state::{App, now};

const LOG_LINES: usize = 500;
const MAX_LINE: usize = 16 << 20;
/// Arrêts sur cette fenêtre avant de renoncer à relancer le plugin.
const CRASH_LIMIT: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(600);
const BACKOFF: [u64; 4] = [1, 5, 30, 60];

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub name: String,
    pub data: Value,
    /// Millisecondes depuis l'epoch.
    pub at: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct PluginLog {
    pub at: u64,
    pub level: String,
    pub text: String,
}

/// Connexion à un plugin qui tourne.
pub(super) struct Conn {
    pub(super) id: String,
    out: mpsc::UnboundedSender<String>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, Value>>>>,
    next: AtomicU64,
    subs: Mutex<Vec<String>>,
    /// Commandes de chat (`!nom`) -> description.
    commands: Mutex<BTreeMap<String, String>>,
    services: Mutex<BTreeSet<String>>,
    lua_warned: AtomicBool,
    /// Routes HTTP/WebSocket montées sous `/api/ext/<id>`.
    pub(super) routes: Mutex<Vec<super::web::Route>>,
    /// WebSockets ouvertes vers ce plugin : identifiant -> envoi au client.
    pub(super) sockets: Mutex<HashMap<u64, mpsc::UnboundedSender<super::web::WsOut>>>,
}

impl Conn {
    fn send(&self, msg: Value) {
        let _ = self.out.send(msg.to_string());
    }

    pub(super) fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub(super) async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let r = tokio::time::timeout(timeout, rx).await;
        self.pending.lock().unwrap().remove(&id);
        match r {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(anyhow!("{}", e["message"].as_str().unwrap_or("erreur du plugin"))),
            Ok(Err(_)) => Err(anyhow!("plugin arrêté")),
            Err(_) => Err(anyhow!("pas de réponse du plugin « {} » à « {method} »", self.id)),
        }
    }

    fn subscribed(&self, name: &str) -> bool {
        self.subs.lock().unwrap().iter().any(|p| matches(p, name))
    }
}

/// Motif d'abonnement : nom exact ou préfixe suivi de `*`.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

/// Hôte des plugins, partagé par tout le manager.
pub struct Host {
    bus: broadcast::Sender<Arc<Event>>,
    running: Mutex<HashMap<String, Arc<Conn>>>,
    /// Supervision en cours : signal d'arrêt.
    stops: Mutex<HashMap<String, Arc<Notify>>>,
    states: Mutex<HashMap<String, &'static str>>,
    logs: Mutex<HashMap<String, VecDeque<PluginLog>>>,
    storage: Mutex<()>,
    next_socket: AtomicU64,
}

impl Default for Host {
    fn default() -> Self {
        Host {
            bus: broadcast::channel(4096).0,
            running: Mutex::default(),
            stops: Mutex::default(),
            states: Mutex::default(),
            logs: Mutex::default(),
            storage: Mutex::new(()),
            next_socket: AtomicU64::new(1),
        }
    }
}

impl Host {
    pub fn new() -> Host {
        Host::default()
    }

    /// `stopped`, `starting`, `running`, `restarting` ou `error`.
    pub fn state(&self, id: &str) -> &'static str {
        self.states.lock().unwrap().get(id).copied().unwrap_or("stopped")
    }

    fn set_state(&self, id: &str, s: &'static str) {
        self.states.lock().unwrap().insert(id.to_string(), s);
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.stops.lock().unwrap().contains_key(id)
    }

    pub fn logs(&self, id: &str) -> Vec<PluginLog> {
        self.logs.lock().unwrap().get(id).map(|l| l.iter().cloned().collect()).unwrap_or_default()
    }

    pub fn forget(&self, id: &str) {
        self.logs.lock().unwrap().remove(id);
        self.states.lock().unwrap().remove(id);
    }

    pub(super) fn log(&self, id: &str, level: &str, text: impl Into<String>) {
        let text = text.into();
        match level {
            "error" => tracing::error!("plugin {id} : {text}"),
            "warn" => tracing::warn!("plugin {id} : {text}"),
            _ => tracing::info!("plugin {id} : {text}"),
        }
        let mut logs = self.logs.lock().unwrap();
        let l = logs.entry(id.to_string()).or_default();
        l.push_back(PluginLog { at: now(), level: level.to_string(), text });
        while l.len() > LOG_LINES {
            l.pop_front();
        }
    }

    pub(super) fn next_socket(&self) -> u64 {
        self.next_socket.fetch_add(1, Ordering::Relaxed)
    }

    pub(super) fn conn(&self, id: &str) -> Option<Arc<Conn>> {
        self.running.lock().unwrap().get(id).cloned()
    }

    fn conns(&self) -> Vec<Arc<Conn>> {
        self.running.lock().unwrap().values().cloned().collect()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Publie un event à tous les plugins abonnés.
pub fn emit(app: &App, name: &str, data: Value) {
    let _ = app.plugins.bus.send(Arc::new(Event { name: name.to_string(), data, at: now_ms() }));
}

/// Hook annulable : renvoie la raison du premier plugin qui annule.
pub async fn hook(app: &App, name: &str, data: Value) -> Option<String> {
    for c in app.plugins.conns() {
        if !c.subscribed(name) {
            continue;
        }
        match c.request("hook", json!({ "name": name, "data": data }), Duration::from_secs(2)).await {
            Ok(v) if v["cancel"] == json!(true) => {
                let reason = v["reason"].as_str().unwrap_or("sans raison").to_string();
                return Some(format!("{} : {reason}", c.id));
            }
            Ok(_) => {}
            Err(e) => app.plugins.log(&c.id, "warn", format!("hook {name} ignoré : {e:#}")),
        }
    }
    None
}

/// Ligne de chat d'un joueur : event `manager.chat` et commandes `!nom`.
pub fn chat(app: &App, player: &str, message: &str) {
    emit(app, "manager.chat", json!({ "player": player, "message": message }));
    let Some(rest) = message.strip_prefix('!') else { return };
    let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let name = name.to_ascii_lowercase();
    for c in app.plugins.conns() {
        if c.commands.lock().unwrap().contains_key(&name) {
            c.notify("command", json!({ "name": name, "player": player, "args": args.trim() }));
        }
    }
}

/// `{arch}` -> architecture de la machine (x86_64, aarch64).
pub fn arch_path(main: &str) -> String {
    main.replace("{arch}", std::env::consts::ARCH)
}

/// Démarre les plugins activés (dépendances d'abord) et relaie les events de la sonde.
pub fn start_all(app: &App) {
    let a = app.clone();
    tokio::spawn(async move {
        let mut rx = a.game.events.subscribe();
        loop {
            match rx.recv().await {
                Ok(v) => {
                    let Some(ev) = v["ev"].as_str() else { continue };
                    let mut data = (*v).clone();
                    if let Some(o) = data.as_object_mut() {
                        o.remove("ev");
                    }
                    emit(&a, &format!("game.{ev}"), data);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    let enabled: Vec<String> = app.db().plugins.iter().filter(|(_, r)| r.enabled).map(|(id, _)| id.clone()).collect();
    let mut deps: HashMap<String, Vec<String>> = HashMap::new();
    for id in &enabled {
        match manifest(app, id) {
            Ok(m) => {
                deps.insert(id.clone(), m.depends.iter().chain(&m.optional_depends).filter(|d| enabled.contains(d)).cloned().collect());
            }
            Err(e) => app.plugins.log(id, "error", format!("{e:#}")),
        }
    }
    let mut started: Vec<String> = vec![];
    while started.len() < deps.len() {
        let next: Vec<String> = deps.iter().filter(|(id, d)| !started.contains(id) && d.iter().all(|x| started.contains(x) || !deps.contains_key(x))).map(|(id, _)| id.clone()).collect();
        if next.is_empty() {
            // Dépendances circulaires : le reste démarre dans l'ordre.
            started.extend(deps.keys().filter(|id| !started.contains(id)).cloned().collect::<Vec<_>>());
            break;
        }
        started.extend(next);
    }
    for id in started {
        start(app, &id);
    }
}

/// Lance la supervision d'un plugin (sans effet s'il tourne déjà).
pub fn start(app: &App, id: &str) {
    let stop = Arc::new(Notify::new());
    {
        let mut stops = app.plugins.stops.lock().unwrap();
        if stops.contains_key(id) {
            return;
        }
        stops.insert(id.to_string(), stop.clone());
    }
    app.plugins.set_state(id, "starting");
    let app = app.clone();
    let id = id.to_string();
    tokio::spawn(async move {
        supervise(&app, &id, stop).await;
        app.plugins.stops.lock().unwrap().remove(&id);
    });
}

/// Arrête un plugin et attend la fin de sa supervision (10 s au plus).
pub async fn stop(app: &App, id: &str) {
    let Some(stop) = app.plugins.stops.lock().unwrap().get(id).cloned() else { return };
    stop.notify_one();
    for _ in 0..100 {
        if !app.plugins.is_running(id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Arrête tous les plugins (arrêt du manager).
pub async fn stop_all(app: &App) {
    let ids: Vec<String> = app.plugins.stops.lock().unwrap().keys().cloned().collect();
    let tasks: Vec<_> = ids.into_iter().map(|id| {
        let app = app.clone();
        tokio::spawn(async move { stop(&app, &id).await })
    }).collect();
    for t in tasks {
        let _ = t.await;
    }
}

pub fn settings_changed(app: &App, id: &str, settings: Map<String, Value>) {
    if let Some(c) = app.plugins.conn(id) {
        c.notify("settings_changed", json!({ "settings": settings }));
    }
}

enum Outcome {
    Stopped,
    Exited(String),
}

async fn supervise(app: &App, id: &str, stop: Arc<Notify>) {
    let mut crashes: VecDeque<Instant> = VecDeque::new();
    loop {
        app.plugins.set_state(id, "starting");
        let outcome = match run_once(app, id, &stop).await {
            Ok(o) => o,
            Err(e) => Outcome::Exited(format!("{e:#}")),
        };
        let Outcome::Exited(why) = outcome else {
            app.plugins.set_state(id, "stopped");
            app.plugins.log(id, "info", "arrêté");
            return;
        };
        app.plugins.log(id, "error", format!("arrêté : {why}"));
        crashes.push_back(Instant::now());
        while crashes.front().is_some_and(|t| t.elapsed() > CRASH_WINDOW) {
            crashes.pop_front();
        }
        if crashes.len() >= CRASH_LIMIT {
            let msg = format!("{CRASH_LIMIT} arrêts en {} minutes, plugin plus relancé ; dernier : {why}", CRASH_WINDOW.as_secs() / 60);
            app.plugins.log(id, "error", &msg);
            app.plugins.set_state(id, "error");
            let _ = app.update(|db| {
                if let Some(r) = db.plugins.get_mut(id) {
                    r.error = Some(msg);
                }
            });
            app.game.push("error", format!("Plugin « {id} » arrêté après plusieurs plantages"));
            return;
        }
        let delay = BACKOFF[(crashes.len() - 1).min(BACKOFF.len() - 1)];
        app.plugins.set_state(id, "restarting");
        app.plugins.log(id, "info", format!("relance dans {delay} s"));
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(delay)) => {}
            _ = stop.notified() => {
                app.plugins.set_state(id, "stopped");
                return;
            }
        }
    }
}

async fn run_once(app: &App, id: &str, stop: &Notify) -> Result<Outcome> {
    let m = manifest(app, id)?;
    if m.kind != "process" {
        anyhow::bail!("type « {} » pas encore pris en charge", m.kind);
    }
    let package = package_dir(app, id);
    let data = data_dir(app, id);
    std::fs::create_dir_all(&data)?;
    let exe = package.join(arch_path(&m.main));
    let mut child = Command::new(&exe)
        .args(&m.args)
        .current_dir(&data)
        .env("FSM_PLUGIN_ID", id)
        .env("FSM_PLUGIN_DIR", &package)
        .env("FSM_DATA_DIR", &data)
        .env("FSM_API_VERSION", super::API.to_string())
        .env("FSM_MANAGER_VERSION", env!("CARGO_PKG_VERSION"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("lancement de {}", exe.display()))?;
    let mut stdin = child.stdin.take().context("stdin")?;
    let stdout = child.stdout.take().context("stdout")?;
    let stderr = child.stderr.take().context("stderr")?;
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let conn = Arc::new(Conn {
        id: id.to_string(),
        out: tx,
        pending: Mutex::default(),
        next: AtomicU64::new(1),
        subs: Mutex::default(),
        commands: Mutex::default(),
        services: Mutex::default(),
        lua_warned: AtomicBool::new(false),
        routes: Mutex::default(),
        sockets: Mutex::default(),
    });
    app.plugins.running.lock().unwrap().insert(id.to_string(), conn.clone());

    let writer = tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
    });
    let errs = {
        let app = app.clone();
        let id = id.to_string();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                app.plugins.log(&id, "stderr", line);
            }
        })
    };
    // Requêtes du plugin, traitées dans l'ordre d'arrivée (un `storage.set` suivi d'un
    // `storage.get` lit la nouvelle valeur).
    let (work_tx, mut work_rx) = mpsc::unbounded_channel::<Work>();
    let worker = {
        let app = app.clone();
        let conn = conn.clone();
        tokio::spawn(async move {
            while let Some(w) = work_rx.recv().await {
                handle(&app, &conn, w).await;
            }
        })
    };
    let reader = {
        let app = app.clone();
        let conn = conn.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match (&mut reader).take(MAX_LINE as u64).read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let line = String::from_utf8_lossy(&buf);
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(line) {
                    Ok(msg) => incoming(&app, &conn, &work_tx, msg),
                    Err(_) => app.plugins.log(&conn.id, "warn", format!("ligne non JSON ignorée : {}", line.chars().take(200).collect::<String>())),
                }
            }
        })
    };
    let events = {
        let conn = conn.clone();
        let app = app.clone();
        let mut rx = app.plugins.bus.subscribe();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        if conn.subscribed(&ev.name) {
                            conn.notify("event", json!({ "name": ev.name, "data": ev.data, "at": ev.at }));
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => app.plugins.log(&conn.id, "warn", format!("{n} events perdus (plugin trop lent)")),
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        })
    };

    let rec = app.db().plugins.get(id).cloned().unwrap_or_default();
    let init = json!({
        "api": super::API,
        "plugin": { "id": id, "version": m.version },
        "manager": { "version": env!("CARGO_PKG_VERSION") },
        "settings": effective_settings(&m, &rec),
        "data_dir": data,
        "http_base": format!("/api/ext/{id}"),
        "game": app.game.state(),
    });
    let outcome = tokio::select! {
        r = conn.request("initialize", init, Duration::from_secs(15)) => match r {
            Ok(v) => {
                if let Some(p) = v["subscribe"].as_array() {
                    conn.subs.lock().unwrap().extend(p.iter().filter_map(|x| x.as_str().map(String::from)));
                }
                app.plugins.set_state(id, "running");
                app.plugins.log(id, "info", format!("démarré (version {})", m.version));
                None
            }
            Err(e) => Some(Outcome::Exited(format!("initialisation : {e:#}"))),
        },
        s = child.wait() => Some(Outcome::Exited(exit_text(s))),
        _ = stop.notified() => Some(Outcome::Stopped),
    };
    let outcome = match outcome {
        Some(o) => o,
        None => tokio::select! {
            s = child.wait() => Outcome::Exited(exit_text(s)),
            _ = stop.notified() => Outcome::Stopped,
        },
    };
    if matches!(outcome, Outcome::Stopped) {
        let _ = conn.request("shutdown", json!({}), Duration::from_secs(3)).await;
        writer.abort();
        if tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err() {
            let _ = child.kill().await;
        }
    }
    app.plugins.running.lock().unwrap().remove(id);
    // Ferme les WebSockets du plugin (leur relais voit le canal se fermer).
    conn.sockets.lock().unwrap().clear();
    conn.routes.lock().unwrap().clear();
    for t in [&writer, &reader, &worker, &events, &errs] {
        t.abort();
    }
    for (_, tx) in conn.pending.lock().unwrap().drain() {
        let _ = tx.send(Err(json!({ "message": "plugin arrêté" })));
    }
    Ok(outcome)
}

fn exit_text(s: std::io::Result<std::process::ExitStatus>) -> String {
    match s {
        Ok(s) => match s.code() {
            Some(c) => format!("le processus s'est terminé (code {c})"),
            None => format!("le processus s'est terminé ({s})"),
        },
        Err(e) => format!("attente du processus : {e}"),
    }
}

/// Requête ou notification d'un plugin à traiter.
struct Work {
    method: String,
    params: Value,
    /// Absent pour une notification.
    id: Option<Value>,
}

/// Message reçu d'un plugin : réponse à une requête du manager, ou requête/notification (mise en
/// file ; `services.call` part à côté, l'autre plugin pouvant rappeler celui-ci).
fn incoming(app: &App, conn: &Arc<Conn>, work: &mpsc::UnboundedSender<Work>, msg: Value) {
    let Some(method) = msg["method"].as_str().map(String::from) else {
        // Réponse.
        let Some(id) = msg["id"].as_u64() else { return };
        if let Some(tx) = conn.pending.lock().unwrap().remove(&id) {
            let r = match msg.get("error") {
                Some(e) if !e.is_null() => Err(e.clone()),
                _ => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(r);
        }
        return;
    };
    let w = Work { id: msg.get("id").cloned().filter(|v| !v.is_null()), params: msg.get("params").cloned().unwrap_or(json!({})), method };
    if w.method == "services.call" {
        let app = app.clone();
        let conn = conn.clone();
        tokio::spawn(async move { handle(&app, &conn, w).await });
    } else {
        let _ = work.send(w);
    }
}

async fn handle(app: &App, conn: &Arc<Conn>, w: Work) {
    let r = dispatch(app, conn, &w.method, &w.params).await;
    let Some(id) = w.id else {
        if let Err(e) = r {
            app.plugins.log(&conn.id, "warn", format!("{} : {}", w.method, e.message));
        }
        return;
    };
    conn.send(match r {
        Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": e.code, "message": e.message } }),
    });
}

pub(super) struct RpcError {
    pub(super) code: i64,
    pub(super) message: String,
}

pub(super) fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError { code: -32602, message: msg.into() }
}

pub(super) fn failed(e: impl std::fmt::Display) -> RpcError {
    RpcError { code: -32000, message: e.to_string() }
}

fn str_param<'a>(p: &'a Value, key: &str) -> Result<&'a str, RpcError> {
    p[key].as_str().ok_or_else(|| invalid(format!("paramètre « {key} » manquant")))
}

/// Nom de joueur Factorio (pas d'espace ni de caractère de commande).
fn player_param<'a>(p: &'a Value) -> Result<&'a str, RpcError> {
    let name = str_param(p, "player")?;
    if name.is_empty() || name.len() > 60 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) {
        return Err(invalid("nom de joueur invalide"));
    }
    Ok(name)
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

fn is_lua(cmd: &str) -> bool {
    let c = cmd.trim_start();
    ["/c ", "/command ", "/sc ", "/silent-command ", "/measured-command "].iter().any(|p| c.starts_with(p))
}

async fn rcon(app: &App, conn: &Conn, cmd: &str) -> Result<Value, RpcError> {
    if is_lua(cmd) && !conn.lua_warned.swap(true, Ordering::Relaxed) {
        app.game.push("manager", format!("Le plugin « {} » envoie des commandes Lua : les succès Steam sont désactivés pour cette partie", conn.id));
    }
    let shown = format!("[plugin {}] {}", conn.id, cmd.chars().take(300).collect::<String>());
    crate::game::rcon_shown(app, cmd, &shown).await.map(Value::String).map_err(|e| failed(format!("{e:#}")))
}

fn storage_path(app: &App, id: &str) -> std::path::PathBuf {
    super::root(app).join(id).join("storage.json")
}

fn storage<T>(app: &App, id: &str, f: impl FnOnce(&mut Map<String, Value>) -> (T, bool)) -> Result<T, RpcError> {
    let _guard = app.plugins.storage.lock().unwrap();
    let path = storage_path(app, id);
    let mut map: Map<String, Value> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (out, changed) = f(&mut map);
    if changed {
        let bytes = serde_json::to_vec(&map).map_err(failed)?;
        crate::state::write_atomic(&path, &bytes).map_err(failed)?;
    }
    Ok(out)
}

fn name_param(p: &Value) -> Result<String, RpcError> {
    let n = str_param(p, "name")?.trim_start_matches('!').to_ascii_lowercase();
    if n.is_empty() || n.len() > 64 || !n.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c)) {
        return Err(invalid("nom invalide (lettres, chiffres, _ - .)"));
    }
    Ok(n)
}

async fn dispatch(app: &App, conn: &Arc<Conn>, method: &str, p: &Value) -> Result<Value, RpcError> {
    let id = conn.id.as_str();
    let ok = Ok(json!({}));
    match method {
        "events.subscribe" | "events.unsubscribe" => {
            let patterns: Vec<String> = p["patterns"].as_array().ok_or_else(|| invalid("« patterns » attendu"))?.iter().filter_map(|x| x.as_str().map(String::from)).collect();
            let mut subs = conn.subs.lock().unwrap();
            if method == "events.subscribe" {
                for x in patterns {
                    if !subs.contains(&x) {
                        subs.push(x);
                    }
                }
            } else {
                subs.retain(|x| !patterns.contains(x));
            }
            ok
        }
        "events.emit" => {
            let name = name_param(p)?;
            emit(app, &format!("plugin.{id}.{name}"), p.get("data").cloned().unwrap_or(Value::Null));
            ok
        }
        "log" => {
            let level = match p["level"].as_str() {
                Some("warn") => "warn",
                Some("error") => "error",
                _ => "info",
            };
            app.plugins.log(id, level, str_param(p, "message")?);
            ok
        }
        "game.status" => Ok(json!(app.game.state())),
        "game.rcon" => rcon(app, conn, str_param(p, "command")?).await,
        "game.chat" => {
            let msg = one_line(str_param(p, "message")?);
            if msg.trim_start().starts_with('/') {
                return Err(invalid("un message de chat ne peut pas commencer par « / » (utilisez game.rcon)"));
            }
            rcon(app, conn, &msg).await
        }
        "game.whisper" => {
            let player = player_param(p)?;
            rcon(app, conn, &format!("/whisper {player} {}", one_line(str_param(p, "message")?))).await
        }
        "game.kick" | "game.ban" => {
            let player = player_param(p)?;
            let reason = one_line(p["reason"].as_str().unwrap_or(""));
            let verb = if method == "game.kick" { "kick" } else { "ban" };
            rcon(app, conn, format!("/{verb} {player} {reason}").trim_end()).await
        }
        "game.unban" => rcon(app, conn, &format!("/unban {}", player_param(p)?)).await,
        "game.start" => {
            let save_id = match p["save_id"].as_str() {
                Some(s) => s.to_string(),
                None => {
                    let db = app.db();
                    db.saves.iter().filter(|s| s.last_played.is_some()).max_by_key(|s| s.last_played).map(|s| s.id.clone()).ok_or_else(|| failed("aucune partie jouée récemment : précisez save_id"))?
                }
            };
            crate::api::launch(app, save_id.clone()).map_err(|e| failed(e.1))?;
            app.audit(None, "server.start", save_id, json!({ "plugin": id }));
            ok
        }
        "game.stop" => {
            crate::game::stop(app).map_err(failed)?;
            app.audit(None, "server.stop", "", json!({ "plugin": id }));
            ok
        }
        "game.restart" => {
            crate::api::restart_game(app).map_err(|e| failed(e.1))?;
            app.audit(None, "server.restart", "", json!({ "plugin": id }));
            ok
        }
        "saves.list" => {
            let st = app.game.state();
            let list: Vec<Value> = app
                .db()
                .saves
                .iter()
                .map(|s| {
                    json!({
                        "id": s.id, "name": s.name, "game_version": s.game_version, "size": s.size,
                        "last_played": s.last_played, "ready": s.ready(),
                        "active": st.save_id.as_deref() == Some(&s.id) && st.status != crate::game::Status::Stopped,
                    })
                })
                .collect();
            Ok(json!(list))
        }
        "saves.backup" => {
            let save_id = match p["save_id"].as_str() {
                Some(s) => s.to_string(),
                None => app.game.state().save_id.ok_or_else(|| failed("aucune partie en cours : précisez save_id"))?,
            };
            if !app.db().saves.iter().any(|s| s.id == save_id) {
                return Err(failed("save introuvable"));
            }
            let file = crate::saves::new_copy_name(app, &save_id, "manual");
            crate::backups::snapshot(app, &save_id, &file).await.map_err(|e| failed(format!("{e:#}")))?;
            let note: String = p["note"].as_str().unwrap_or("").chars().take(200).collect();
            crate::saves::set_file_meta(app, &save_id, &file, |m| {
                m.note = note;
                m.by = Some(format!("plugin:{id}"));
            })
            .map_err(failed)?;
            app.audit(None, "save.copy", &save_id, json!({ "file": file, "plugin": id }));
            Ok(json!({ "file": file }))
        }
        "storage.get" => {
            let key = str_param(p, "key")?;
            storage(app, id, |m| (m.get(key).cloned().unwrap_or(Value::Null), false))
        }
        "storage.set" => {
            let key = str_param(p, "key")?.to_string();
            let value = p.get("value").cloned().unwrap_or(Value::Null);
            storage(app, id, |m| {
                m.insert(key, value);
                ((), true)
            })?;
            ok
        }
        "storage.delete" => {
            let key = str_param(p, "key")?;
            storage(app, id, |m| ((), m.remove(key).is_some()))?;
            ok
        }
        "storage.keys" => storage(app, id, |m| (json!(m.keys().collect::<Vec<_>>()), false)),
        "settings.get" => {
            let m = manifest(app, id).map_err(failed)?;
            let rec = app.db().plugins.get(id).cloned().unwrap_or_default();
            Ok(Value::Object(effective_settings(&m, &rec)))
        }
        "commands.register" => {
            let name = name_param(p)?;
            if let Some(other) = app.plugins.conns().iter().find(|c| c.id != id && c.commands.lock().unwrap().contains_key(&name)) {
                return Err(failed(format!("la commande !{name} est déjà prise par le plugin « {} »", other.id)));
            }
            conn.commands.lock().unwrap().insert(name, p["description"].as_str().unwrap_or("").to_string());
            ok
        }
        "commands.unregister" => {
            conn.commands.lock().unwrap().remove(&name_param(p)?);
            ok
        }
        "services.register" => {
            conn.services.lock().unwrap().insert(name_param(p)?);
            ok
        }
        "services.call" => {
            let target = str_param(p, "plugin")?;
            let name = name_param(p)?;
            let other = app.plugins.conn(target).ok_or_else(|| failed(format!("le plugin « {target} » ne tourne pas")))?;
            if !other.services.lock().unwrap().contains(&name) {
                return Err(failed(format!("le plugin « {target} » ne fournit pas le service « {name} »")));
            }
            let params = json!({ "from": id, "name": name, "params": p.get("params").cloned().unwrap_or(Value::Null) });
            other.request("service", params, Duration::from_secs(10)).await.map_err(|e| failed(format!("{e:#}")))
        }
        "http.register" => super::web::register(conn, p),
        "http.unregister" => super::web::unregister(conn, p),
        "ws.send" => super::web::send(conn, p),
        "ws.close" => super::web::close(conn, p),
        "plugins.list" => {
            let recs = app.db().plugins.clone();
            Ok(json!(recs.iter().map(|(pid, r)| json!({ "id": pid, "version": r.version, "enabled": r.enabled, "state": app.plugins.state(pid) })).collect::<Vec<_>>()))
        }
        _ => Err(RpcError { code: -32601, message: format!("méthode inconnue « {method} »") }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert!(matches("*", "game.tick"));
        assert!(matches("game.*", "game.player_joined_game"));
        assert!(matches("manager.player_*", "manager.player_left"));
        assert!(!matches("game.*", "manager.start"));
        assert!(matches("manager.start", "manager.start"));
        assert!(!matches("manager.start", "manager.started"));
    }

    #[test]
    fn detects_lua() {
        assert!(is_lua("/c game.print(1)"));
        assert!(is_lua("  /sc x"));
        assert!(!is_lua("/kick bob"));
        assert!(!is_lua("/config"));
    }
}
