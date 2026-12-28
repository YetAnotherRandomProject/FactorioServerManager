//! Joueurs connectés. Le jeu fait foi : les lignes `[JOIN]` et `[LEAVE]` de son journal
//! mettent la liste à jour tout de suite, puis `/players online` la confirme dès que la sonde
//! native signale un mouvement, et à intervalle régulier. Une ligne manquée (départ brutal,
//! expulsion) est ainsi rattrapée, et un message de chat imitant `[JOIN]` ne trompe personne.

use anyhow::{Context, Result, bail};
use serde_json::json;
use std::time::Duration;
use tokio::sync::Notify;

use crate::game::Status;
use crate::state::{App, now};

/// Contrôle régulier, en plus de ceux déclenchés par un mouvement.
const CHECK_EVERY: Duration = Duration::from_secs(10);
/// Laisse le jeu terminer l'action signalée avant de l'interroger.
const SETTLE: Duration = Duration::from_millis(400);

static MOVED: Notify = Notify::const_new();

/// Un joueur a pu arriver ou partir : la liste est revérifiée sans attendre.
pub fn moved() {
    MOVED.notify_one();
}

/// Étiquette d'une ligne de console datée : « 2026-12-07 10:00:00 [JOIN] Alice joined the game »
/// -> (JOIN, Alice joined the game).
pub fn tagged(line: &str) -> Option<(&str, &str)> {
    let mut parts = line.trim_start().splitn(3, ' ');
    let (date, time, rest) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |s: &str, sep: char| s.len() >= 8 && s.chars().all(|c| c.is_ascii_digit() || c == sep);
    if !digits(date, '-') || !digits(time, ':') {
        return None;
    }
    rest.strip_prefix('[')?.split_once("] ")
}

/// Réponse de `/players online`. Rien si elle n'a pas la forme attendue : on garde alors la liste.
fn parse_online(out: &str) -> Option<Vec<String>> {
    let mut lines = out.lines().map(str::trim).filter(|l| !l.is_empty());
    let count: usize = lines.next()?.strip_prefix("Online players (")?.strip_suffix("):")?.parse().ok()?;
    let names: Vec<String> = lines.map(|l| l.strip_suffix(" (online)").unwrap_or(l).to_string()).collect();
    (names.len() == count).then_some(names)
}

/// Prend en compte une ligne de console du jeu.
pub fn on_line(app: &App, line: &str) {
    let Some((tag, rest)) = tagged(line) else { return };
    let name = rest.split_whitespace().next().unwrap_or("");
    match tag {
        "JOIN" if !name.is_empty() => set(app, name, true),
        "LEAVE" if !name.is_empty() => set(app, name, false),
        "KICK" | "BAN" => {}
        _ => return,
    }
    moved();
}

/// Arrivée ou départ. Sans effet si la liste le dit déjà : chaque mouvement n'est compté et
/// annoncé qu'une fois, quelle que soit la source qui l'apprend en premier.
fn set(app: &App, name: &str, joined: bool) {
    if !app.game.set_player(name, joined) {
        return;
    }
    let t = now();
    let save = app.game.state().save_id.unwrap_or_default();
    let _ = app.update(|db| {
        let p = db.players.entry(name.to_string()).or_default();
        if p.first_seen == 0 {
            p.first_seen = t;
        }
        p.last_seen = t;
        if joined {
            p.sessions += 1;
            p.joined_at = Some(t);
        } else {
            p.leave(t, &save);
        }
    });
    let (arrow, event, kind) = if joined { ("➜", "manager.player_joined", "join") } else { ("⬅", "manager.player_left", "leave") };
    crate::notify::send(app, "players", &[("detail", &format!("{name} {arrow}"))]);
    crate::plugins::emit(app, event, json!({ "player": name }));
    crate::feed::push(app, kind, json!({ "player": name }));
}

/// Mort signalée par la sonde.
pub fn died(app: &App, name: &str, cause: Option<&str>) {
    let t = now();
    let _ = app.update(|db| {
        let p = db.players.entry(name.to_string()).or_default();
        if p.first_seen == 0 {
            p.first_seen = t;
        }
        p.last_seen = t;
        p.died(cause);
    });
}

/// Demande au jeu qui est connecté et corrige la liste ; renvoie le nombre de joueurs.
pub async fn check(app: &App, link: &mut Option<Link>) -> Result<usize> {
    let before = app.game.state();
    if before.status != Status::Running {
        *link = None;
        bail!("la partie ne tourne pas");
    }
    let (port, password) = before.rcon.clone().context("RCON indisponible")?;
    // Une seule liaison gardée ouverte : chaque connexion RCON écrit une ligne dans le journal du jeu.
    if link.as_ref().is_none_or(|l| l.generation != before.generation()) {
        *link = None;
        let session = crate::rcon::Session::open(port, &password).await?;
        *link = Some(Link { generation: before.generation(), session });
    }
    let l = link.as_mut().context("liaison RCON")?;
    let out = match l.session.exec("/players online").await {
        Ok(o) => o,
        Err(e) => {
            *link = None;
            return Err(e);
        }
    };
    let names = parse_online(&out).with_context(|| format!("réponse inattendue à /players online : {out:?}"))?;
    let after = app.game.state();
    // Un mouvement a été appris pendant la question : la réponse est peut-être déjà périmée.
    if after.generation() != before.generation() || after.players != before.players {
        moved();
        return Ok(after.players.len().max(names.len()));
    }
    for gone in after.players.iter().filter(|p| !names.contains(p)) {
        set(app, gone, false);
    }
    for new in &names {
        set(app, new, true);
    }
    Ok(names.len())
}

/// Liaison RCON avec la partie en cours.
pub struct Link {
    generation: u64,
    session: crate::rcon::Session,
}

/// Le jeu confirme-t-il qu'il n'y a personne ? À vérifier avant de redémarrer la partie.
pub async fn confirmed_empty(app: &App) -> bool {
    matches!(check(app, &mut None).await, Ok(0))
}

pub fn spawn(app: App) {
    let mut rx = app.game.events.subscribe();
    tokio::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        loop {
            match rx.recv().await {
                Ok(v) => {
                    if matches!(v["ev"].as_str(), Some("player_joined_game" | "player_left_game" | "player_kicked" | "player_banned" | "player_removed")) {
                        moved();
                    }
                }
                Err(RecvError::Lagged(_)) => moved(),
                Err(RecvError::Closed) => break,
            }
        }
    });
    tokio::spawn(async move {
        let mut link = None;
        let mut warned = 0;
        loop {
            if tokio::time::timeout(CHECK_EVERY, MOVED.notified()).await.is_ok() {
                tokio::time::sleep(SETTLE).await;
            }
            let st = app.game.state();
            if st.status != Status::Running {
                link = None;
                continue;
            }
            if let Err(e) = check(&app, &mut link).await
                && warned != st.generation()
                && app.game.state().status == Status::Running
            {
                warned = st.generation();
                tracing::warn!("contrôle des joueurs connectés : {e:#}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags() {
        assert_eq!(tagged("2026-12-07 10:00:00 [JOIN] Alice joined the game"), Some(("JOIN", "Alice joined the game")));
        assert_eq!(tagged("2026-12-07 10:00:00 [CHAT] Bob: [JOIN] Eve joined the game").unwrap().0, "CHAT");
        assert_eq!(tagged("  60.646 Info AppManager.cpp:313: Saving [JOIN] x"), None);
        assert_eq!(tagged("[JOIN] Eve joined the game"), None);
    }

    #[test]
    fn online_list() {
        assert_eq!(parse_online("Online players (0):\n"), Some(vec![]));
        assert_eq!(parse_online("Online players (2):\n  Alice (online)\n  Bob (online)"), Some(vec!["Alice".into(), "Bob".into()]));
        // Réponse tronquée ou inconnue : la liste actuelle est gardée.
        assert_eq!(parse_online("Online players (2):\n  Alice (online)"), None);
        assert_eq!(parse_online("Unknown command"), None);
        assert_eq!(parse_online(""), None);
    }
}
