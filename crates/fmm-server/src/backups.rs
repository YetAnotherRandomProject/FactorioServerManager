//! Copies manuelles et planifiées des parties (`fmm-manual-*.zip`, `fmm-scheduled-*.zip`).
//!
//! Partie en cours : `/server-save` par RCON, Factorio écrit la copie lui-même (fichier
//! cohérent). Partie arrêtée : simple copie du fichier de la save.

use anyhow::{Result, bail};
use std::time::Duration;

use crate::game::{self, Status};
use crate::saves;
use crate::state::{App, Schedule, now};

fn running_here(app: &App, id: &str) -> bool {
    let st = app.game.state();
    st.status == Status::Running && st.save_id.as_deref() == Some(id)
}

/// Fait une copie de la partie sous le nom `name` (`xxx.zip`).
pub async fn snapshot(app: &App, id: &str, name: &str) -> Result<()> {
    if !running_here(app, id) {
        let a = app.clone();
        let (id, name) = (id.to_string(), name.to_string());
        return tokio::task::spawn_blocking(move || saves::copy_current(&a, &id, &name)).await?;
    }
    let name = name.to_string();
    // Factorio écrit `/server-save <nom>` dans son dossier d'écriture : s'il manque, le serveur plante.
    std::fs::create_dir_all(app.save_dir(id).join("run").join("saves"))?;
    let stem = name.trim_end_matches(".zip");
    game::rcon(app, &format!("/server-save {stem}")).await?;
    // Factorio écrit la copie en arrière-plan : attendre qu'elle apparaisse et que sa taille se stabilise.
    let mut last = None;
    for _ in 0..240 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let size = saves::copy_dirs(app, id).iter().find_map(|d| std::fs::metadata(d.join(&name)).ok()).map(|m| m.len());
        if size.is_some() && size == last {
            return Ok(());
        }
        last = size;
    }
    bail!("Factorio n'a pas écrit la copie {name} dans le temps imparti")
}

/// Décalage local en minutes à l'instant `t` (secondes UTC), via le décalage fourni par le navigateur.
fn local_minutes(t: u64, offset_min: i32) -> i64 {
    (t as i64 / 60 + offset_min as i64).rem_euclid(24 * 60)
}

/// Une copie planifiée est-elle due maintenant ?
pub fn due(s: &Schedule, now: u64, last: Option<u64>, started_at: u64) -> bool {
    if !s.enabled {
        return false;
    }
    if s.mode == "hours" {
        let mins = local_minutes(now, s.tz_offset_min);
        let hour = (mins / 60) as u32;
        let hour_start = now - (mins % 60) as u64 * 60 - now % 60;
        s.hours.contains(&hour) && last.map_or(true, |l| l < hour_start)
    } else {
        let every = s.every_h.max(1) as u64 * 3600;
        now >= last.unwrap_or(started_at) + every
    }
}

/// Vérifie chaque minute si la partie en cours doit être copiée.
pub fn spawn_scheduler(app: App) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if let Err(e) = run_once(&app).await {
                tracing::warn!("sauvegarde planifiée : {e:#}");
                app.game.push("error", format!("Sauvegarde planifiée impossible : {e:#}"));
                let id = app.game.state().save_id.unwrap_or_default();
                crate::notify::send(&app, "backup_failed", &[("save", &crate::notify::save_name(&app, &id)), ("detail", &format!("{e:#}"))]);
            }
            switch_when_empty(&app).await;
            restart_when_empty(&app).await;
            crate::remote::run_due(&app);
        }
    });
}

async fn run_once(app: &App) -> Result<()> {
    let st = app.game.state();
    if st.status != Status::Running {
        return Ok(());
    }
    let Some(id) = st.save_id.clone() else { return Ok(()) };
    let Some(schedule) = app.db().saves.iter().find(|s| s.id == id).and_then(|s| s.schedule.clone()) else {
        return Ok(());
    };
    let last = saves::autosaves(app, &id).iter().filter(|a| a.kind == "scheduled").map(|a| a.modified).max();
    if !due(&schedule, now(), last, st.started_at.unwrap_or(0)) {
        return Ok(());
    }
    let file = saves::new_copy_name(app, &id, "scheduled");
    snapshot(app, &id, &file).await?;
    app.game.push("manager", format!("Sauvegarde planifiée : {file}"));
    crate::notify::send(app, "backup_ok", &[("save", &crate::notify::save_name(app, &id)), ("detail", &file)]);
    saves::prune_scheduled(app, &id, schedule.keep);
    Ok(())
}

/// Bascule de version différée : redémarre la partie dès qu'il n'y a plus de joueur.
async fn switch_when_empty(app: &App) {
    let st = app.game.state();
    if st.status != Status::Running || !st.players.is_empty() {
        return;
    }
    let Some(running) = st.version.clone() else { return };
    let branch = crate::state::branch_of(&running);
    let asked = crate::api::SWITCH_WHEN_EMPTY.lock().unwrap().contains(&branch);
    if !asked && !newer_ready(app, st.save_id.as_deref(), &running) {
        return;
    }
    let forget = || crate::api::SWITCH_WHEN_EMPTY.lock().unwrap().retain(|b| *b != branch);
    let save = app.db().saves.iter().find(|s| Some(&s.id) == st.save_id.as_ref()).cloned();
    let next = save.and_then(|s| crate::upgrade::next_version(app, &s.id, &running).map(|v| (s, v)));
    let Some((save, next)) = next else { return forget() };
    // Déjà refusée avec ces mods : nouvel essai seulement si les mods ou la version changent.
    if crate::upgrade::is_blocked(app, &save, &next) {
        return forget();
    }
    // Le jeu lui-même doit confirmer que personne n'est connecté.
    if !crate::players::confirmed_empty(app).await {
        return;
    }
    // En arrière-plan : le test des mods ne doit pas retarder les sauvegardes planifiées.
    tokio::spawn(crate::upgrade::switch(app.clone(), true));
}

/// Politique « dès que le serveur est vide » : une version plus récente que celle de la partie en
/// cours est-elle installée ?
fn newer_ready(app: &App, save_id: Option<&str>, running: &str) -> bool {
    let save = {
        let db = app.db();
        if !db.settings.switch_when_empty {
            return false;
        }
        db.saves.iter().find(|s| Some(s.id.as_str()) == save_id).cloned()
    };
    let version = |v: &str| v.parse::<fmm_core::version::Version>().ok();
    save.and_then(|s| crate::headless::pick_installed(app, &s.game_version, s.headless_version.as_deref()))
        .is_some_and(|next| version(&next) > version(running))
}

/// Réglages qui ne s'appliquent qu'au lancement : redémarre la partie dès qu'il n'y a plus de joueur.
async fn restart_when_empty(app: &App) {
    use std::sync::atomic::Ordering;
    let flag = &crate::api::RESTART_WHEN_EMPTY;
    let st = app.game.state();
    if st.status != Status::Running {
        // Partie arrêtée : le prochain lancement écrit déjà les nouveaux réglages.
        if st.status == Status::Stopped {
            flag.store(false, Ordering::SeqCst);
        }
        return;
    }
    if !st.players.is_empty() || !flag.load(Ordering::SeqCst) || !crate::players::confirmed_empty(app).await {
        return;
    }
    flag.store(false, Ordering::SeqCst);
    app.game.push("manager", "Serveur vide : redémarrage pour appliquer les nouveaux réglages".to_string());
    if let Err(e) = crate::api::restart_game(app) {
        app.game.push("error", format!("Redémarrage impossible : {}", e.1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sch(mode: &str) -> Schedule {
        Schedule { enabled: true, mode: mode.into(), every_h: 6, hours: vec![4, 16], keep: 10, tz_offset_min: 60 }
    }

    #[test]
    fn interval() {
        let s = sch("interval");
        assert!(!due(&s, 1000, None, 1000));
        assert!(due(&s, 1000 + 6 * 3600, None, 1000));
        assert!(!due(&s, 1000 + 6 * 3600, Some(1000 + 3600), 1000));
    }

    #[test]
    fn hours() {
        let s = sch("hours");
        // 03:10 UTC = 04:10 heure locale (UTC+1).
        let t = 3 * 3600 + 600;
        assert!(due(&s, t, None, 0));
        assert!(!due(&s, t, Some(t - 300), 0));
        assert!(due(&s, t, Some(t - 3600), 0));
        assert!(!due(&s, t + 3600, None, 0));
    }
}
