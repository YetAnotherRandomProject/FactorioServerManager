//! Alertes de performances : UPS trop bas pendant plusieurs minutes, disque presque plein. Chaque
//! alerte est annoncée une fois (Discord, journal), puis reste affichée jusqu'au retour à la normale.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;

use crate::state::{App, now};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AlertSettings {
    pub ups_enabled: bool,
    pub ups_min: u32,
    /// Minutes consécutives sous le seuil avant l'alerte (et au-dessus avant sa fin).
    pub ups_minutes: u32,
    pub disk_enabled: bool,
    /// Place libre minimale, en % du disque.
    pub disk_free_pct: u32,
}

impl Default for AlertSettings {
    fn default() -> Self {
        AlertSettings { ups_enabled: true, ups_min: 45, ups_minutes: 5, disk_enabled: true, disk_free_pct: 10 }
    }
}

impl AlertSettings {
    pub fn clamped(mut self) -> Self {
        self.ups_min = self.ups_min.clamp(1, 60);
        self.ups_minutes = self.ups_minutes.clamp(1, 120);
        self.disk_free_pct = self.disk_free_pct.clamp(1, 50);
        self
    }
}

#[derive(Default)]
struct Watch {
    /// Dernières minutes jouées (pauses exclues).
    ups: VecDeque<f32>,
    /// Début et moyenne de l'alerte en cours.
    low: Option<(u64, f32)>,
    /// Début de l'alerte, place libre et taille du disque.
    disk: Option<(u64, u64, u64)>,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch { ups: VecDeque::new(), low: None, disk: None });

impl Watch {
    /// Relevé d'une minute ; `ups` : rien si la partie est arrêtée, 0 si elle est en pause.
    /// Renvoie la moyenne si l'alerte vient de commencer.
    fn ups(&mut self, s: &AlertSettings, ups: Option<f32>, at: u64) -> Option<f32> {
        let Some(ups) = ups.filter(|_| s.ups_enabled) else {
            self.ups.clear();
            self.low = None;
            return None;
        };
        if ups <= 0.0 {
            return None;
        }
        self.ups.push_back(ups);
        while self.ups.len() > s.ups_minutes as usize {
            self.ups.pop_front();
        }
        if self.ups.len() < s.ups_minutes as usize {
            return None;
        }
        let avg = self.ups.iter().sum::<f32>() / self.ups.len() as f32;
        if self.ups.iter().all(|u| *u < s.ups_min as f32) {
            let started = self.low.is_none();
            self.low = Some((self.low.map_or(at, |l| l.0), avg));
            return started.then_some(avg);
        }
        if self.ups.iter().all(|u| *u >= s.ups_min as f32) {
            self.low = None;
        }
        None
    }

    /// Renvoie vrai si l'alerte vient de commencer.
    fn disk(&mut self, s: &AlertSettings, free: u64, total: u64, at: u64) -> bool {
        let pct = if total == 0 { 100.0 } else { free as f64 * 100.0 / total as f64 };
        // Deux points de marge pour finir : la place libre oscille avec les autosaves.
        let limit = s.disk_free_pct as f64 + if self.disk.is_some() { 2.0 } else { 0.0 };
        if !s.disk_enabled || pct >= limit {
            self.disk = None;
            return false;
        }
        let started = self.disk.is_none();
        self.disk = Some((self.disk.map_or(at, |d| d.0), free, total));
        started
    }
}

/// Relevé de chaque minute (voir `metrics`).
pub fn sample(app: &App, ups: Option<f32>, free: u64, total: u64) {
    let s = app.db().settings.alerts.clone();
    let (low, full) = {
        let mut w = WATCH.lock().unwrap();
        (w.ups(&s, ups, now()), w.disk(&s, free, total, now()))
    };
    if let Some(avg) = low {
        let save = crate::notify::save_name(app, &app.game.state().save_id.unwrap_or_default());
        crate::notify::send(app, "ups_low", &[("save", &save), ("ups", &format!("{avg:.0}")), ("minutes", &s.ups_minutes.to_string())]);
    }
    if full {
        let gib = format!("{:.1}", free as f64 / (1u64 << 30) as f64);
        crate::notify::send(app, "disk_low", &[("free", &gib), ("percent", &format!("{:.0}", free as f64 * 100.0 / total.max(1) as f64))]);
    }
}

/// Alertes en cours, pour le tableau de bord.
pub fn current(app: &App) -> Vec<Value> {
    let mut out = Vec::new();
    let running = app.game.state().status == crate::game::Status::Running;
    {
        let w = WATCH.lock().unwrap();
        // Le relevé suivant l'effacera ; une partie arrêtée n'est déjà plus lente.
        if let Some((at, ups)) = w.low.filter(|_| running) {
            out.push(json!({ "kind": "ups_low", "at": at, "ups": ups }));
        }
        if let Some((at, free, total)) = w.disk {
            out.push(json!({ "kind": "disk_low", "at": at, "free": free, "total": total }));
        }
    }
    out.extend(crate::remote::alert(app));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_ups_needs_consecutive_minutes() {
        let s = AlertSettings { ups_minutes: 3, ..Default::default() };
        let mut w = Watch::default();
        assert_eq!(w.ups(&s, Some(30.0), 1), None);
        assert_eq!(w.ups(&s, Some(60.0), 2), None);
        assert_eq!(w.ups(&s, Some(30.0), 3), None);
        // Une pause ne compte pas, dans un sens ni dans l'autre.
        assert_eq!(w.ups(&s, Some(0.0), 4), None);
        assert_eq!(w.ups(&s, Some(30.0), 5), None);
        assert_eq!(w.ups(&s, Some(30.0), 6), Some(30.0));
        assert_eq!(w.ups(&s, Some(30.0), 7), None);
        // Un sursaut d'une minute ne termine pas l'alerte.
        w.ups(&s, Some(60.0), 8);
        assert_eq!(w.low.unwrap().0, 6);
        w.ups(&s, Some(60.0), 9);
        w.ups(&s, Some(60.0), 10);
        assert!(w.low.is_none());
        w.low = Some((1, 1.0));
        w.ups(&s, None, 11);
        assert!(w.low.is_none() && w.ups.is_empty());
    }

    #[test]
    fn disk_margin() {
        let s = AlertSettings::default();
        let mut w = Watch::default();
        assert!(!w.disk(&s, 10, 100, 1));
        assert!(w.disk(&s, 9, 100, 2));
        assert!(!w.disk(&s, 11, 100, 3) && w.disk.is_some());
        assert!(!w.disk(&s, 12, 100, 4) && w.disk.is_none());
        assert!(!w.disk(&s, 0, 0, 5));
    }
}
