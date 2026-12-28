//! Derniers événements du serveur (tableau de bord) : ceux du manager (démarrages, sauvegardes,
//! versions) et ceux du jeu, relayés par la sonde native (morts, recherches, fusées…). Les
//! derniers sont gardés dans `events.json` pour survivre aux redémarrages.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;
use tokio::sync::broadcast::error::RecvError;

use crate::state::{App, now, write_atomic};

const KEEP: usize = 200;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub at: u64,
    pub kind: String,
    #[serde(default)]
    pub params: Map<String, Value>,
}

static FEED: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());

fn file(app: &App) -> std::path::PathBuf {
    app.cfg.data.join("events.json")
}

/// Du plus récent au plus ancien.
pub fn list() -> Vec<Entry> {
    FEED.lock().unwrap().iter().rev().cloned().collect()
}

pub fn push(app: &App, kind: &str, params: Value) {
    let params = match params {
        Value::Object(o) => o,
        _ => Map::new(),
    };
    // Le verrou couvre l'écriture : deux events simultanés utiliseraient le même fichier temporaire.
    let mut feed = FEED.lock().unwrap();
    let id = feed.back().map_or(1, |e| e.id + 1);
    feed.push_back(Entry { id, at: now(), kind: kind.into(), params });
    while feed.len() > KEEP {
        feed.pop_front();
    }
    if let Err(e) = serde_json::to_vec(&*feed).map_err(anyhow::Error::from).and_then(|b| write_atomic(&file(app), &b)) {
        tracing::warn!("écriture de events.json : {e:#}");
    }
}

/// Event de la sonde -> entrée du journal, ou rien s'il n'intéresse pas un administrateur ou si
/// la sonde n'a pas pu en lire les données.
fn from_probe(v: &Value) -> Option<(&'static str, Value)> {
    let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty());
    Some(match v["ev"].as_str()? {
        "player_died" => ("death", json!({ "player": text("player_name")?, "cause": text("cause") })),
        "research_finished" => ("research", json!({ "technology": text("technology")? })),
        "research_started" => ("research_started", json!({ "technology": text("technology")? })),
        "rocket_launch_ordered" => ("rocket", json!({})),
        "achievement_gained" => ("achievement", json!({ "achievement": text("achievement")?, "player": text("player_name") })),
        "player_kicked" => ("kicked", json!({ "player": text("player_name")?, "reason": text("reason") })),
        "player_banned" => ("banned", json!({ "player": text("player_name")?, "reason": text("reason") })),
        "player_unbanned" => ("unbanned", json!({ "player": text("player_name")? })),
        _ => return None,
    })
}

/// Recharge le journal et suit les events de la sonde.
pub fn spawn(app: App) {
    if let Some(v) = std::fs::read(file(&app)).ok().and_then(|b| serde_json::from_slice::<Vec<Entry>>(&b).ok()) {
        FEED.lock().unwrap().extend(v);
    }
    tokio::spawn(async move {
        let mut rx = app.game.events.subscribe();
        loop {
            match rx.recv().await {
                Ok(v) => {
                    if let Some((kind, params)) = from_probe(&v) {
                        if kind == "death" {
                            crate::players::died(&app, params["player"].as_str().unwrap_or_default(), params["cause"].as_str());
                        }
                        push(&app, kind, params);
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_events() {
        let (k, p) = from_probe(&json!({ "ev": "player_died", "player": 1, "player_name": "Alice", "cause": "small-biter" })).unwrap();
        assert_eq!((k, p["player"].as_str(), p["cause"].as_str()), ("death", Some("Alice"), Some("small-biter")));
        // Donnée illisible (autre version du jeu) ou event trop fréquent : rien.
        assert!(from_probe(&json!({ "ev": "research_finished", "technology": null })).is_none());
        assert!(from_probe(&json!({ "ev": "entity_died", "entity": "tree-01" })).is_none());
    }
}
