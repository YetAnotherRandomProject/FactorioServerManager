//! Pilotage du serveur de jeu : une seule partie à la fois, journal en direct, joueurs
//! connectés, arrêt propre.
//!
//! Faits vérifiés par le spike (tools/spike/RESULTS.md) :
//! - stdin doit rester ouvert, sinon le jeu ne lit plus la console ;
//! - SIGINT sauvegarde dans le fichier chargé puis quitte ; ne jamais envoyer deux fois le même
//!   signal (le second interrompt la sauvegarde) : délai, puis SIGKILL ;
//! - RCON n'est prêt qu'après « Starting RCON interface » ;
//! - PR_SET_PDEATHSIG=SIGINT : si le manager meurt, le jeu sauvegarde et s'arrête.

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::broadcast;

use crate::state::{App, now};

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Stopped,
    Starting,
    Running,
    Stopping,
}

#[derive(Clone, Debug, Serialize)]
pub struct GameState {
    pub status: Status,
    pub save_id: Option<String>,
    pub version: Option<String>,
    pub started_at: Option<u64>,
    pub players: Vec<String>,
    /// Mises à jour par seconde, mesurées par la sonde (0 : partie en pause) ; rien sans sonde.
    pub ups: Option<f32>,
    /// Dernier arrêt : code de sortie ou message.
    pub last_exit: Option<String>,
    #[serde(skip)]
    pub rcon: Option<(u16, String)>,
    /// Mods avec lesquels la partie a été lancée : ceux que le serveur distribue jusqu'à son
    /// arrêt, même si la liste de la save change entre-temps (effective au prochain démarrage).
    #[serde(skip)]
    pub mods: Option<Vec<crate::state::SaveMod>>,
    #[serde(skip)]
    pid: Option<u32>,
    #[serde(skip)]
    generation: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct LogLine {
    pub seq: u64,
    pub at: u64,
    /// log, chat, join, leave, error, manager
    pub kind: &'static str,
    pub text: String,
}

pub struct Game {
    state: Mutex<GameState>,
    stdin: Mutex<Option<ChildStdin>>,
    history: Mutex<VecDeque<LogLine>>,
    seq: Mutex<u64>,
    pub tx: broadcast::Sender<LogLine>,
    /// Events du jeu relayés par la sonde native (voir probe.rs), un objet JSON chacun.
    pub events: broadcast::Sender<Arc<serde_json::Value>>,
    /// Mesures des UPS envoyées par la sonde.
    updates: Mutex<Updates>,
    /// Écoute du socket de la sonde pour la partie en cours.
    probe: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

const HISTORY: usize = 2000;
/// Dates des relances automatiques récentes (pour limiter les boucles de plantage).
static AUTO_RESTARTS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Une mesure plus vieille que ça ne dit plus rien de la partie.
const UPS_FRESH: Duration = Duration::from_secs(5);

/// En dessous, les mesures coupées par une pause fausseraient la moyenne.
const MIN_PLAYED_MS: u64 = 15_000;

#[derive(Default)]
struct Updates {
    /// Dernières mesures : date, mises à jour, durée (ms).
    recent: VecDeque<(std::time::Instant, u64, u64)>,
    /// Cumul depuis le dernier relevé de l'historique, hors pauses (mesures sans mise à jour).
    updates: u64,
    ms: u64,
    paused_ms: u64,
}

impl Updates {
    fn add(&mut self, updates: u64, ms: u64) {
        self.recent.push_back((std::time::Instant::now(), updates, ms));
        while self.recent.len() > 3 {
            self.recent.pop_front();
        }
        if updates > 0 {
            self.updates += updates;
            self.ms += ms;
        } else {
            self.paused_ms += ms;
        }
    }

    /// UPS moyens hors pauses depuis le dernier appel ; 0 si la partie n'a presque pas tourné.
    fn take(&mut self) -> Option<f32> {
        let (updates, ms, paused) = (std::mem::take(&mut self.updates), std::mem::take(&mut self.ms), std::mem::take(&mut self.paused_ms));
        if ms < MIN_PLAYED_MS && paused > 0 {
            return Some(0.0);
        }
        per_second(updates, ms)
    }

    fn now(&self) -> Option<f32> {
        let fresh = || self.recent.iter().filter(|(at, ..)| at.elapsed() < UPS_FRESH);
        per_second(fresh().map(|m| m.1).sum(), fresh().map(|m| m.2).sum())
    }
}

fn per_second(updates: u64, ms: u64) -> Option<f32> {
    (ms > 0).then(|| updates as f32 * 1000.0 / ms as f32)
}

impl GameState {
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

pub struct Launch {
    pub exe: PathBuf,
    pub run_dir: PathBuf,
    pub save: PathBuf,
    pub save_id: String,
    pub version: String,
    pub game_port: u16,
}

impl Game {
    pub fn new() -> Game {
        Game {
            state: Mutex::new(GameState {
                status: Status::Stopped,
                save_id: None,
                version: None,
                started_at: None,
                players: vec![],
                ups: None,
                last_exit: None,
                rcon: None,
                mods: None,
                pid: None,
                generation: 0,
            }),
            stdin: Mutex::new(None),
            history: Mutex::new(VecDeque::new()),
            seq: Mutex::new(0),
            tx: broadcast::channel(1024).0,
            events: broadcast::channel(4096).0,
            updates: Mutex::new(Updates::default()),
            probe: Mutex::new(None),
        }
    }

    /// Remplace l'écoute de la sonde (celle d'une partie précédente est arrêtée).
    pub fn set_probe_task(&self, task: tokio::task::JoinHandle<()>) {
        if let Some(old) = self.probe.lock().unwrap().replace(task) {
            old.abort();
        }
    }

    fn stop_probe(&self) {
        if let Some(task) = self.probe.lock().unwrap().take() {
            task.abort();
        }
    }

    pub fn state(&self) -> GameState {
        let mut st = self.state.lock().unwrap().clone();
        if st.status == Status::Running {
            st.ups = self.updates.lock().unwrap().now();
        }
        st
    }

    /// Mesure de la sonde : `updates` mises à jour de la carte en `ms` millisecondes.
    pub fn add_updates(&self, updates: u64, ms: u64) {
        if self.state.lock().unwrap().status == Status::Running {
            self.updates.lock().unwrap().add(updates, ms);
        }
    }

    /// UPS moyens depuis le dernier appel, pour l'historique des ressources.
    pub fn take_ups(&self) -> Option<f32> {
        self.updates.lock().unwrap().take()
    }

    /// Ajoute ou retire un joueur connecté ; faux si la liste le disait déjà.
    pub fn set_player(&self, name: &str, joined: bool) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.status == Status::Stopped || st.players.iter().any(|p| p == name) == joined {
            return false;
        }
        if joined {
            st.players.push(name.to_string());
        } else {
            st.players.retain(|p| p != name);
        }
        true
    }

    pub fn history(&self) -> Vec<LogLine> {
        self.history.lock().unwrap().iter().cloned().collect()
    }

    /// Dernière erreur écrite par le jeu depuis son lancement.
    fn last_error(&self) -> Option<String> {
        let h = self.history.lock().unwrap();
        let since = h.iter().rposition(|l| l.kind == "manager" && l.text.starts_with("Démarrage de Factorio")).unwrap_or(0);
        let lines: Vec<&str> = h.iter().skip(since).filter(|l| l.kind != "manager").map(|l| l.text.as_str()).collect();
        error_text(&lines)
    }

    pub fn push(&self, kind: &'static str, text: impl Into<String>) {
        let seq = {
            let mut s = self.seq.lock().unwrap();
            *s += 1;
            *s
        };
        let line = LogLine { seq, at: now(), kind, text: mask_password(text.into()) };
        {
            let mut h = self.history.lock().unwrap();
            h.push_back(line.clone());
            while h.len() > HISTORY {
                h.pop_front();
            }
        }
        let _ = self.tx.send(line);
    }

    /// Réserve le serveur pour un démarrage (évite deux lancements simultanés).
    pub fn reserve(&self, save_id: &str) -> Result<()> {
        let mut st = self.state.lock().unwrap();
        if st.status != Status::Stopped {
            bail!("une partie est déjà en cours ({:?})", st.status);
        }
        st.status = Status::Starting;
        st.save_id = Some(save_id.to_string());
        st.players.clear();
        st.last_exit = None;
        Ok(())
    }

    /// Annule une réservation si la préparation a échoué.
    pub fn release(&self, message: String) {
        let mut st = self.state.lock().unwrap();
        if st.status == Status::Starting && st.pid.is_none() {
            st.status = Status::Stopped;
            st.last_exit = Some(message.clone());
            drop(st);
            self.push("error", message);
        }
    }
}

/// Repère les grandes étapes du chargement de Factorio dans sa sortie, pour afficher
/// l'avancement d'un démarrage (plusieurs minutes avec un gros modpack) sans le détail.
#[derive(Default)]
pub struct Steps {
    last: Option<&'static str>,
}

impl Steps {
    /// Message à afficher quand une nouvelle étape commence.
    pub fn feed(&mut self, line: &str) -> Option<String> {
        let (key, msg) = step_of(line)?;
        if self.last == Some(key) {
            return None;
        }
        self.last = Some(key);
        Some(msg)
    }
}

fn step_of(line: &str) -> Option<(&'static str, String)> {
    let at = line.split_whitespace().next().and_then(|t| t.parse::<f64>().ok());
    let at = at.map(|t| format!(" ({t:.0} s)")).unwrap_or_default();
    let (key, msg): (&'static str, String) = if line.contains("Loading mod settings ") {
        ("settings", "lecture des réglages des mods".into())
    } else if line.contains("Loading mod ") && line.contains("(data.lua)") {
        ("data", "chargement des mods, étape data".into())
    } else if line.contains("Loading mod ") && line.contains("(data-updates.lua)") {
        ("updates", "chargement des mods, étape data-updates".into())
    } else if line.contains("Loading mod ") && line.contains("(data-final-fixes.lua)") {
        ("final", "chargement des mods, étape data-final-fixes".into())
    } else if line.contains("Checksum of ") {
        ("checksum", "calcul des sommes de contrôle des mods".into())
    } else if line.contains("Prototype list checksum") {
        ("protos", "prototypes prêts, préparation des sprites".into())
    } else if line.contains("Factorio initialised") {
        ("init", "Factorio initialisé".into())
    } else if let Some(rest) = line.split("Loading map ").nth(1) {
        let bytes = rest.rsplit(": ").next().and_then(|b| b.split_whitespace().next()).and_then(|b| b.parse::<f64>().ok());
        let size = bytes.map(|b| format!(" ({:.0} Mo)", b / 1e6)).unwrap_or_default();
        ("map", format!("chargement de la carte{size}"))
    } else if line.contains("Loading script.dat") {
        ("script", "chargement de l'état des scripts des mods".into())
    } else if line.contains("Starting RCON interface") {
        ("ready", "partie prête, les joueurs peuvent se connecter".into())
    } else {
        return None;
    };
    Some((key, format!("{msg}{at}")))
}

/// Numéro du dernier démarrage, pour arrêter le message périodique d'un démarrage précédent.
pub static LAUNCH_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Pendant tout le démarrage, rappelle toutes les 20 s qu'il est en cours et depuis combien de temps.
pub fn spawn_heartbeat(app: &App, started: std::time::Instant) {
    use std::sync::atomic::Ordering;
    let seq = LAUNCH_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            if LAUNCH_SEQ.load(Ordering::SeqCst) != seq || app.game.state().status != Status::Starting {
                break;
            }
            app.game.push("manager", format!("Démarrage toujours en cours ({} s)…", started.elapsed().as_secs()));
        }
    });
}

/// Dernière erreur d'un journal du jeu, avec ses lignes de détail (sans horodatage).
fn error_text(lines: &[&str]) -> Option<String> {
    let dated = |l: &str| l.split_whitespace().next().is_some_and(|w| w.parse::<f64>().is_ok());
    let i = lines.iter().rposition(|l| dated(l) && l.contains(" Error "))?;
    let first = lines[i].split_once(".cpp:").and_then(|(_, r)| r.split_once(": ")).map_or(lines[i].trim(), |(_, m)| m);
    let rest = lines[i + 1..].iter().take_while(|l| !dated(l)).take(12).copied();
    Some(std::iter::once(first).chain(rest).collect::<Vec<_>>().join("\n").trim().to_string())
}

fn free_port() -> Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

fn classify(line: &str) -> &'static str {
    let tag = crate::players::tagged(line).map(|(tag, _)| tag);
    if tag == Some("CHAT") {
        "chat"
    } else if tag == Some("JOIN") {
        "join"
    } else if tag == Some("LEAVE") {
        "leave"
    } else if line.contains("Error") || line.contains("error") {
        "error"
    } else {
        "log"
    }
}

/// « 2026-12-07 10:00:00 [CHAT] Alice: salut » -> (Alice, salut). Ignore le serveur (`<server>`).
fn chat_line(line: &str) -> Option<(String, String)> {
    let (_, rest) = crate::players::tagged(line).filter(|(tag, _)| *tag == "CHAT")?;
    let (player, message) = rest.split_once(": ")?;
    if player.starts_with('<') || player.contains(' ') {
        return None;
    }
    Some((player.to_string(), message.trim_end().to_string()))
}

/// Démarre le jeu (la réservation doit avoir été faite).
pub async fn start(app: &App, l: Launch) -> Result<()> {
    let game = &app.game;
    let port = free_port()?;
    let password = crate::auth::random_token(16);
    let config = l.run_dir.join("config.ini");
    std::fs::write(
        &config,
        format!("[path]\nread-data=__PATH__executable__/../../data\nwrite-data={}\n", l.run_dir.display()),
    )?;
    let mut cmd = Command::new(&l.exe);
    cmd.arg("--config")
        .arg(&config)
        .arg("--start-server")
        .arg(&l.save)
        .arg("--mod-directory")
        .arg(l.run_dir.join("mods"))
        .arg("--server-settings")
        .arg(l.run_dir.join("server-settings.json"))
        .arg("--port")
        .arg(l.game_port.to_string())
        .arg("--rcon-bind")
        .arg(format!("127.0.0.1:{port}"))
        .arg("--rcon-password")
        .arg(&password)
        .arg("--server-adminlist")
        .arg(l.run_dir.join("server-adminlist.json"))
        .arg("--server-banlist")
        .arg(l.run_dir.join("server-banlist.json"))
        .current_dir(&l.run_dir)
        .env_clear()
        .env("HOME", &l.run_dir)
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Si le manager meurt, le jeu reçoit SIGINT : il sauvegarde et s'arrête.
    // prctl n'existe que sous Linux (seule cible de production) ; ailleurs, rien.
    #[cfg(target_os = "linux")]
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT);
            Ok(())
        });
    }
    // Factorio refuse --server-whitelist sans --use-server-whitelist.
    if app.db().lists.whitelist_enabled {
        cmd.arg("--use-server-whitelist").arg("--server-whitelist").arg(l.run_dir.join("server-whitelist.json"));
    }
    // Sonde native : events du jeu sur un socket, sans mod (les succès restent actifs).
    for (k, v) in crate::probe::listen(app, &l.exe, &l.run_dir, &l.version).unwrap_or_default() {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().with_context(|| format!("lancement de {}", l.exe.display()))?;
    let launched_mods = app.db().saves.iter().find(|s| s.id == l.save_id).map(|s| s.mods.clone());
    let generation = {
        let mut st = game.state.lock().unwrap();
        st.generation += 1;
        st.pid = child.id();
        st.version = Some(l.version.clone());
        st.started_at = Some(now());
        st.rcon = Some((port, password));
        st.mods = launched_mods;
        st.generation
    };
    *game.stdin.lock().unwrap() = child.stdin.take();
    game.push("manager", format!("Démarrage de Factorio {} (save {})", l.version, l.save_id));

    if let Some(out) = child.stdout.take() {
        let app = app.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            let mut steps = Steps::default();
            while let Ok(Some(line)) = lines.next_line().await {
                // Liaisons du manager lui-même : sans intérêt, et nombreuses.
                if line.contains("New RCON connection from IP ADDR:({127.0.0.1:") {
                    continue;
                }
                let step = if app.game.state().status == Status::Starting { steps.feed(&line) } else { None };
                let kind = classify(&line);
                crate::players::on_line(&app, &line);
                if line.contains("Saving to _autosave") && crate::players::tagged(&line).is_none() {
                    crate::feed::push(&app, "autosave", serde_json::Value::Null);
                }
                if kind == "chat"
                    && let Some((player, message)) = chat_line(&line)
                {
                    crate::plugins::chat(&app, &player, &message);
                }
                let started = {
                    let mut st = app.game.state.lock().unwrap();
                    let started = line.contains("Starting RCON interface") && st.status == Status::Starting;
                    if started {
                        st.status = Status::Running;
                    }
                    started.then(|| (st.save_id.clone().unwrap_or_default(), st.version.clone().unwrap_or_default()))
                };
                if let Some((id, version)) = started {
                    crate::upgrade::started(&app, &id, &version);
                    crate::modinfo::spawn_apply_pending(&app, &id);
                    crate::notify::send(&app, "start", &[("save", &crate::notify::save_name(&app, &id)), ("version", &version)]);
                }
                app.game.push(kind, line);
                if let Some(m) = step {
                    app.game.push("manager", format!("Démarrage : {m}"));
                }
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let app = app.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                // Messages de la sonde native (chargement, hooks) : informatifs.
                let kind = if line.starts_with("[fmm-probe]") { "manager" } else { "error" };
                app.game.push(kind, line);
            }
        });
    }
    let app2 = app.clone();
    let save_id = l.save_id.clone();
    let version = l.version.clone();
    tokio::spawn(async move {
        let status = child.wait().await;
        let ok = matches!(&status, Ok(s) if s.success());
        let msg = match status {
            Ok(s) if s.success() => "Serveur arrêté (code 0)".to_string(),
            Ok(s) => format!("Serveur arrêté : {s}"),
            Err(e) => format!("Serveur arrêté : {e}"),
        };
        let (mut crashed, mut never_started) = (false, false);
        {
            let mut st = app2.game.state.lock().unwrap();
            if st.generation == generation {
                crashed = st.status == Status::Running && !ok;
                never_started = st.status == Status::Starting && !ok;
                st.status = Status::Stopped;
                st.pid = None;
                st.rcon = None;
                st.mods = None;
                st.players.clear();
                st.last_exit = Some(msg.clone());
            }
        }
        *app2.game.stdin.lock().unwrap() = None;
        if app2.game.state().generation == generation {
            app2.game.stop_probe();
        }
        let _ = app2.update(|db| {
            if let Some(s) = db.saves.iter_mut().find(|s| s.id == save_id) {
                s.last_played = Some(now());
            }
            // Joueurs encore connectés à l'arrêt : clôt leur session.
            for p in db.players.values_mut() {
                p.leave(now(), &save_id);
            }
        });
        app2.game.push("manager", msg.clone());
        let name = crate::notify::save_name(&app2, &save_id);
        if never_started {
            // Premier lancement sur une nouvelle version : la save, intacte, repart sur l'ancienne.
            let error = app2.game.last_error().unwrap_or_else(|| msg.clone());
            if let Some(old) = crate::upgrade::fallback(&app2, &save_id, &version, &error) {
                if let Err(e) = crate::api::launch_on(&app2, save_id, Some(old)) {
                    app2.game.push("error", format!("Relance impossible : {}", e.1));
                }
                return;
            }
        }
        if !crashed {
            crate::notify::send(&app2, "stop", &[("save", &name)]);
            return;
        }
        crate::notify::send(&app2, "crash", &[("save", &name), ("detail", &msg)]);
        let sd = app2.db().settings.shutdown.clone();
        if !sd.auto_restart {
            return;
        }
        let allowed = {
            let mut recent = AUTO_RESTARTS.lock().unwrap();
            let since = now().saturating_sub(sd.auto_restart_window_min as u64 * 60);
            recent.retain(|t| *t >= since);
            let ok = (recent.len() as u32) < sd.auto_restart_max;
            if ok {
                recent.push(now());
            }
            ok
        };
        if !allowed {
            app2.game.push("error", "Trop de plantages rapprochés : pas de relance automatique");
            return;
        }
        app2.game.push("manager", "Relance automatique après le plantage");
        tokio::time::sleep(Duration::from_secs(5)).await;
        if app2.game.state().status == Status::Stopped
            && let Err(e) = crate::api::launch_on(&app2, save_id, Some(version))
        {
            app2.game.push("error", format!("Relance impossible : {}", e.1));
        }
    });
    Ok(())
}

/// Arrêt du manager (`docker stop`) : la partie a `grace` pour sauvegarder et quitter, puis elle
/// est coupée. Une sauvegarde interrompue laisse la précédente intacte (le jeu écrit à part).
pub async fn stop_now(app: &App, grace: Duration) {
    let Some(pid) = pid(app) else { return };
    let _ = stop(app);
    let deadline = tokio::time::Instant::now() + grace;
    let running = || app.game.state().status != Status::Stopped;
    while running() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if running() {
        tracing::warn!("la partie n'a pas fini de sauvegarder en {} s : arrêt forcé", grace.as_secs());
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
        for _ in 0..20 {
            if !running() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    // Laisse la fin de partie s'enregistrer (temps de jeu, dernière utilisation).
    tokio::time::sleep(Duration::from_millis(200)).await;
}

/// Demande l'arrêt : SIGINT (sauvegarde), puis SIGKILL si le jeu ne s'arrête pas à temps.
pub fn stop(app: &App) -> Result<()> {
    let (pid, generation) = {
        let mut st = app.game.state.lock().unwrap();
        match (st.status, st.pid) {
            (Status::Running | Status::Starting, Some(pid)) => {
                st.status = Status::Stopping;
                (pid, st.generation)
            }
            (Status::Stopping, _) => bail!("arrêt déjà en cours"),
            _ => bail!("aucune partie en cours"),
        }
    };
    app.game.push("manager", "Arrêt demandé : sauvegarde puis fermeture");
    unsafe {
        libc::kill(pid as i32, libc::SIGINT);
    }
    let app = app.clone();
    tokio::spawn(async move {
        let timeout = app.db().settings.shutdown.stop_timeout_s.clamp(10, 3600) as u64;
        tokio::time::sleep(Duration::from_secs(timeout)).await;
        let still = {
            let st = app.game.state.lock().unwrap();
            st.generation == generation && st.pid == Some(pid)
        };
        if still {
            app.game.push("error", "Le serveur ne s'est pas arrêté à temps : arrêt forcé (SIGKILL)");
            unsafe {
                libc::kill(pid as i32, libc::SIGKILL);
            }
        }
    });
    Ok(())
}

/// PID du jeu, s'il tourne.
pub fn pid(app: &App) -> Option<u32> {
    app.game.state.lock().unwrap().pid
}

/// Temps CPU cumulé (s) et mémoire résidente (octets) d'un processus, lus dans /proc.
pub fn proc_stats(pid: u32) -> Option<(f64, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Le nom du processus est entre parenthèses et peut contenir des espaces.
    let rest = stat.rsplit_once(')')?.1;
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64;
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let rss_kb: u64 = status.lines().find(|l| l.starts_with("VmRSS:"))?.split_whitespace().nth(1)?.parse().ok()?;
    Some((ticks as f64 / hz, rss_kb * 1024))
}

/// Mémoire totale de l'hôte (octets) et nombre de cœurs.
pub fn host_stats() -> (u64, usize) {
    let mem = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| m.lines().find(|l| l.starts_with("MemTotal:"))?.split_whitespace().nth(1)?.parse::<u64>().ok())
        .unwrap_or(0)
        * 1024;
    (mem, std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1))
}

/// Mémoire encore libre (octets), limite du conteneur comprise.
pub fn free_memory() -> u64 {
    let read = |p: &str| std::fs::read_to_string(p).ok();
    let field = |text: &str, name: &str| text.lines().find_map(|l| l.strip_prefix(name))?.split_whitespace().next()?.parse::<u64>().ok();
    let host = read("/proc/meminfo").and_then(|m| field(&m, "MemAvailable:")).map_or(u64::MAX, |kb| kb * 1024);
    let group = "/sys/fs/cgroup";
    let limit = read(&format!("{group}/memory.max")).and_then(|v| v.trim().parse::<u64>().ok());
    let used = read(&format!("{group}/memory.current")).and_then(|v| v.trim().parse::<u64>().ok());
    // Le cache disque compte comme utilisé, mais le noyau le rend au besoin.
    let cache = read(&format!("{group}/memory.stat")).and_then(|v| field(&v, "inactive_file ")).unwrap_or(0);
    limit.zip(used).map_or(host, |(l, u)| host.min(l.saturating_sub(u.saturating_sub(cache))))
}

/// Commande RCON du manager lui-même (lecture des réglages…) : rien dans le journal de la partie.
pub async fn rcon_quiet(app: &App, command: &str) -> Result<String> {
    let (port, pw) = {
        let st = app.game.state.lock().unwrap();
        if st.status != Status::Running {
            bail!("la partie ne tourne pas");
        }
        st.rcon.clone().context("RCON indisponible")?
    };
    crate::rcon::exec(port, &pw, command).await
}

pub async fn rcon(app: &App, command: &str) -> Result<String> {
    rcon_shown(app, command, command).await
}

/// Comme `rcon`, mais le journal montre `shown` (pour ne pas y écrire un secret).
pub async fn rcon_shown(app: &App, command: &str, shown: &str) -> Result<String> {
    let (port, pw) = {
        let st = app.game.state.lock().unwrap();
        if st.status != Status::Running {
            bail!("la console n'est disponible que lorsque la partie tourne");
        }
        st.rcon.clone().context("RCON indisponible")?
    };
    app.game.push("manager", format!("> {shown}"));
    let out = crate::rcon::exec(port, &pw, command).await?;
    if !out.trim().is_empty() {
        app.game.push("log", out.trim_end().to_string());
    }
    Ok(out)
}

/// Masque la valeur de `/config set password …` : Factorio recopie la commande dans son
/// journal, et la console du manager l'affiche.
fn mask_password(text: String) -> String {
    const KEY: &str = "/config set password";
    match text.to_ascii_lowercase().find(KEY) {
        Some(i) if text.len() > i + KEY.len() => format!("{} ***", &text[..i + KEY.len()]),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_steps() {
        let mut s = Steps::default();
        assert_eq!(s.feed("   0.171 Loading mod settings Foo 1.2.1 (settings.lua)").as_deref(), Some("lecture des réglages des mods (0 s)"));
        assert_eq!(s.feed("   0.180 Loading mod settings Bar 1.0.0 (settings.lua)"), None);
        assert!(s.feed("   5.3 Loading mod Foo 1.0 (data.lua)").unwrap().contains("data"));
        assert_eq!(
            s.feed("  67.811 Loading map /data/saves/x/save.zip: 214611684 bytes.").as_deref(),
            Some("chargement de la carte (215 Mo) (68 s)")
        );
        assert_eq!(s.feed("hello"), None);
    }

    #[test]
    fn average_ups_ignores_pauses() {
        let mut u = Updates::default();
        assert_eq!(u.take(), None);
        // 10 mises à jour isolées dans une minute de pause.
        u.add(10, 1000);
        u.add(0, 59_000);
        assert_eq!(u.take(), Some(0.0));
        u.add(1200, 20_000);
        u.add(0, 40_000);
        assert_eq!(u.take(), Some(60.0));
        u.add(300, 10_000);
        assert_eq!(u.take(), Some(30.0));
    }

    #[test]
    fn reads_last_error() {
        let log = ["   0.1 Loading", "   0.5 Error Server.cpp:85: failed: \"x errored", "__x__/control.lua:1: boom", "", "   0.6 Goodbye"];
        assert_eq!(error_text(&log).unwrap(), "failed: \"x errored\n__x__/control.lua:1: boom");
        assert_eq!(error_text(&["   0.1 Loading"]), None);
    }

    #[test]
    fn masks_password() {
        assert_eq!(mask_password("2026 [CHAT] <server>: /config set password abc def".into()), "2026 [CHAT] <server>: /config set password ***");
        assert_eq!(mask_password("> /config set password".into()), "> /config set password");
        assert_eq!(mask_password("Server password changed.".into()), "Server password changed.");
    }

    #[test]
    fn parses_chat() {
        assert_eq!(chat_line("2026-12-11 10:00:00 [CHAT] Alice: !stats moi"), Some(("Alice".into(), "!stats moi".into())));
        assert_eq!(chat_line("2026-12-11 10:00:00 [CHAT] <server>: coucou"), None);
        assert_eq!(chat_line("2026-12-11 10:00:00 [JOIN] Alice joined the game"), None);
    }

    #[test]
    fn parses_players() {
        assert_eq!(classify("2026-12-07 10:00:00 [CHAT] Alice: salut"), "chat");
    }
}
