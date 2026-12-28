//! Passage d'une save sur une version plus récente du jeu : ses mods sont d'abord chargés avec la
//! nouvelle version (test de `modtest`), puis le fichier est copié. Si le test échoue, la partie
//! reste sur la version qui l'a écrite en dernier et l'admin est prévenu.

use anyhow::{Context, Result, bail};
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Mutex;

use fmm_core::version::Version;

use crate::api::{ApiError, ApiResult, User};
use crate::game::Status;
use crate::headless;
use crate::modtest;
use crate::saves;
use crate::state::{App, Role, SaveRec, branch_of, now};

/// Nouvelle version refusée pour une save.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Blocked {
    /// Version qui a échoué.
    pub version: String,
    /// Version gardée à la place.
    pub from: String,
    /// Ensemble testé (mods, réglages, version) : un changement de mods permet un nouvel essai.
    pub key: String,
    pub text: String,
    pub culprits: Vec<String>,
    pub at: u64,
}

/// Échec du premier démarrage sur une nouvelle version, confirmé si l'ancienne, elle, démarre.
static SUSPECT: Mutex<Option<(String, Blocked)>> = Mutex::new(None);

fn newer(a: &str, b: &str) -> bool {
    match (a.parse::<Version>(), b.parse::<Version>()) {
        (Ok(a), Ok(b)) => a > b,
        _ => false,
    }
}

/// Version qui a écrit le fichier de la save ; rien pour une save jamais lancée ici.
fn written_by(app: &App, save: &SaveRec) -> Option<String> {
    save.last_played?;
    fmm_core::savefile::read(&saves::save_file(app, &save.id)).ok().map(|h| h.game_version)
}

/// La save doit-elle être vérifiée avant de passer de `from` à `to` ? Une version choisie
/// explicitement pour la save (migration comprise) est une décision de l'admin.
fn guarded(save: &SaveRec, from: &str, to: &str) -> bool {
    save.headless_version.is_none() && branch_of(from) == branch_of(to) && newer(to, from)
}

/// Le dernier essai avec exactement ces mods et cette version a-t-il échoué ?
pub fn is_blocked(app: &App, save: &SaveRec, version: &str) -> bool {
    save.upgrade_blocked.as_ref().is_some_and(|b| b.version == version && b.key == modtest::of_save(app, save, version).key())
}

/// Teste les mods de la save avec `to` ; `Some` : la version est refusée.
fn verify(app: &App, save: &SaveRec, from: &str, to: &str, job: u64) -> Option<Blocked> {
    if save.upgrade_accepted.as_deref() == Some(to) {
        return None;
    }
    let input = modtest::of_save(app, save, to);
    let key = input.key();
    // Échec connu, y compris au démarrage de la partie, que le test des mods ne voit pas.
    if let Some(b) = save.upgrade_blocked.as_ref().filter(|b| b.version == to && b.key == key) {
        return Some(b.clone());
    }
    let blocked = |text: String, culprits| Blocked { version: to.into(), from: from.into(), key: key.clone(), text, culprits, at: now() };
    match modtest::check(app, input, job) {
        Ok(r) if r.ok => None,
        Ok(r) => Some(blocked(r.text, r.culprits.into_iter().map(|c| c.name).collect())),
        Err(e) => Some(blocked(format!("Test impossible : {e:#}"), vec![])),
    }
}

/// Enregistre le refus et prévient, une seule fois par version et ensemble de mods.
fn record(app: &App, save: &SaveRec, b: Blocked) {
    let known = save.upgrade_blocked.as_ref().is_some_and(|o| o.version == b.version && o.key == b.key);
    let _ = app.update(|db| {
        if let Some(s) = db.saves.iter_mut().find(|s| s.id == save.id) {
            s.upgrade_blocked = Some(b.clone());
        }
    });
    app.game.push("error", format!("Factorio {} refusé pour « {} », la partie reste en {} : {}", b.version, save.name, b.from, b.text));
    if !known {
        let detail: String = b.text.lines().next().unwrap_or("").chars().take(300).collect();
        crate::notify::send(app, "upgrade_blocked", &[("save", &save.name), ("version", &b.version), ("from", &b.from), ("detail", &detail)]);
    }
}

/// Copie de sécurité avant le premier lancement avec `to`, une seule fois par état de la save.
fn safety_copy(app: &App, save: &SaveRec, to: &str) -> Result<()> {
    let note = format!("Avant le passage à Factorio {to}");
    let written = std::fs::metadata(saves::save_file(app, &save.id))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    if saves::autosaves(app, &save.id).iter().any(|a| a.kind == "safety" && a.note == note && a.modified >= written) {
        return Ok(());
    }
    let name = saves::new_copy_name(app, &save.id, "safety");
    saves::copy_current(app, &save.id, &name)?;
    saves::set_file_meta(app, &save.id, &name, |m| m.note = note)?;
    app.game.push("manager", format!("Copie de sécurité avant le passage à Factorio {to} : {name}"));
    Ok(())
}

/// Version à lancer pour une partie arrêtée quand `to` est la plus récente : `to` si ses mods s'y
/// chargent, sinon la version actuelle de la save (réinstallée au besoin).
pub fn choose(app: &App, save: &SaveRec, to: String, job: u64) -> Result<String> {
    let Some(from) = written_by(app, save).filter(|from| guarded(save, from, &to)) else { return Ok(to) };
    app.game.push("manager", format!("Nouvelle version {to} : test des mods avant de quitter la {from}"));
    let refused = verify(app, save, &from, &to, job).or_else(|| {
        // Sans copie, un retour en arrière serait impossible une fois la save réécrite par `to`.
        let e = safety_copy(app, save, &to).err()?;
        let key = modtest::of_save(app, save, &to).key();
        Some(Blocked { version: to.clone(), from: from.clone(), key, text: format!("Copie de sécurité impossible : {e:#}"), culprits: vec![], at: now() })
    });
    let Some(b) = refused else { return Ok(to) };
    record(app, save, b);
    if headless::executable(app, &from).is_none() {
        app.game.push("manager", format!("Réinstallation de Factorio {from}"));
        headless::install(app, &from, |p, m| app.jobs.progress(job, p.map(|p| p * 0.8), m)).with_context(|| format!("réinstallation de Factorio {from}"))?;
    }
    Ok(from)
}

/// Le premier lancement avec `version` a échoué avant que la partie soit prête : version à
/// relancer à la place, ou rien si l'échec ne vient pas d'un changement de version.
pub fn fallback(app: &App, save_id: &str, version: &str, error: &str) -> Option<String> {
    let save = app.db().saves.iter().find(|s| s.id == save_id).cloned()?;
    let from = written_by(app, &save).filter(|from| guarded(&save, from, version))?;
    headless::executable(app, &from)?;
    let key = modtest::of_save(app, &save, version).key();
    let b = Blocked { version: version.into(), from: from.clone(), key, text: error.into(), culprits: vec![], at: now() };
    app.game.push("manager", format!("Échec du démarrage en {version} : retour à la {from}"));
    *SUSPECT.lock().unwrap() = Some((save_id.into(), b));
    Some(from)
}

/// La partie est prête : confirme ou lève le refus d'une version.
pub fn started(app: &App, save_id: &str, version: &str) {
    let suspect = SUSPECT.lock().unwrap().take().filter(|(id, b)| id == save_id && b.from == version);
    let Some(save) = app.db().saves.iter().find(|s| s.id == save_id).cloned() else { return };
    if let Some((_, b)) = suspect {
        let _ = app.update(|db| db.saves.iter_mut().filter(|s| s.id == save_id).for_each(|s| s.upgrade_accepted = None));
        record(app, &save, b);
    } else if save.upgrade_blocked.as_ref().is_some_and(|b| !newer(&b.version, version)) {
        let _ = app.update(|db| db.saves.iter_mut().filter(|s| s.id == save_id).for_each(|s| s.upgrade_blocked = None));
    }
}

/// Version sur laquelle la partie en cours redémarrerait, si elle change.
pub fn next_version(app: &App, save_id: &str, running: &str) -> Option<String> {
    let save = app.db().saves.iter().find(|s| s.id == save_id).cloned()?;
    headless::pick_installed(app, &save.game_version, save.headless_version.as_deref()).filter(|v| v != running)
}

/// Partie en cours : teste les mods avec la version suivante, puis redémarre dessus. La partie
/// n'est arrêtée que si le test réussit (et, avec `only_empty`, s'il n'y a toujours personne).
pub async fn switch(app: App, only_empty: bool) {
    let st = app.game.state();
    let (Some(id), Some(running)) = (st.save_id.clone(), st.version.clone()) else { return };
    let Some(save) = app.db().saves.iter().find(|s| s.id == id).cloned() else { return };
    let Some(to) = next_version(&app, &id, &running) else { return };
    if guarded(&save, &running, &to) {
        let (job, fresh) = app.jobs.start_once("upgrade", format!("Test de « {} » avec Factorio {to}", save.name), &id);
        if !fresh {
            return;
        }
        let (a, s, from, target) = (app.clone(), save.clone(), running.clone(), to.clone());
        let refused = tokio::task::spawn_blocking(move || verify(&a, &s, &from, &target, job)).await;
        let result = match refused {
            Ok(None) => Ok(()),
            Ok(Some(b)) => {
                let e = anyhow::anyhow!("{}", b.text);
                record(&app, &save, b);
                Err(e)
            }
            Err(e) => Err(anyhow::anyhow!("{e}")),
        };
        app.jobs.finish(job, &result);
        if result.is_err() {
            forget_request(&running);
            return;
        }
    }
    if only_empty && !crate::players::confirmed_empty(&app).await {
        return;
    }
    // La partie a pu être arrêtée ou changée pendant le test.
    let after = app.game.state();
    if after.generation() != st.generation() || after.status != Status::Running {
        return;
    }
    forget_request(&running);
    app.game.push("manager", format!("Redémarrage sur Factorio {to}"));
    if let Err(e) = crate::api::restart_game(&app) {
        app.game.push("error", format!("Redémarrage impossible : {}", e.1));
    }
}

/// Bascule différée demandée par un admin : faite, ou abandonnée après un échec.
fn forget_request(running: &str) {
    let branch = branch_of(running);
    crate::api::SWITCH_WHEN_EMPTY.lock().unwrap().retain(|b| *b != branch);
}

// ------------------------------------------------------------------ API

pub fn routes() -> Router<App> {
    Router::new().route("/saves/{id}/upgrade", post(decide))
}

#[derive(Deserialize)]
struct DecideBody {
    /// `retry` : refaire le test ; `force` : accepter la version malgré l'échec.
    action: String,
}

async fn decide(State(app): State<App>, u: User, Path(id): Path<String>, Json(b): Json<DecideBody>) -> ApiResult {
    u.require(Role::Admin)?;
    let save = crate::modcheck::save_of(&app, &id)?;
    let Some(blocked) = save.upgrade_blocked.clone() else { return Err(ApiError::conflict("aucune version refusée pour cette save")) };
    app.audit(Some(&u.0.username), "save.upgrade", &save.name, json!({ "action": b.action, "version": blocked.version }));
    match b.action.as_str() {
        "force" => {
            app.update(|db| {
                for s in db.saves.iter_mut().filter(|s| s.id == id) {
                    s.upgrade_accepted = Some(blocked.version.clone());
                    s.upgrade_blocked = None;
                }
            })?;
        }
        "retry" => {
            let (job, fresh) = app.jobs.start_once("upgrade", format!("Test de « {} » avec Factorio {}", save.name, blocked.version), &id);
            if fresh {
                tokio::task::spawn_blocking(move || {
                    modtest::forget(&app, &modtest::of_save(&app, &save, &blocked.version).key());
                    let fresh = SaveRec { upgrade_blocked: None, ..save.clone() };
                    let result = match verify(&app, &fresh, &blocked.from, &blocked.version, job) {
                        None => app.update(|db| db.saves.iter_mut().filter(|s| s.id == save.id).for_each(|s| s.upgrade_blocked = None)).map(|_| ()),
                        Some(b) => (|| {
                            let text = b.text.clone();
                            record(&app, &save, b);
                            bail!("{text}")
                        })(),
                    };
                    app.jobs.finish(job, &result);
                });
            }
        }
        _ => return Err(ApiError::bad("action inconnue")),
    }
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("2.1.28", "2.1.9"));
        assert!(!newer("2.1.25", "2.1.25") && !newer("2.1.9", "2.1.28") && !newer("?", "2.1.1"));
    }
}
