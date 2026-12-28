//! Analyse des performances d'une save : le headless rejoue une copie récente à pleine vitesse
//! (`--benchmark`) dans un dossier jetable et donne le temps passé par partie du jeu. La partie en
//! cours n'est pas touchée ; elle partage seulement le processeur, d'où la priorité basse.

use anyhow::{Context, Result, anyhow, bail};
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use crate::api::{ApiError, ApiResult, User};
use crate::jobs::JobStatus;
use crate::state::{App, Role, SaveRec, now};
use crate::{headless, modinfo, modtest, saves};

/// 20 secondes de jeu, après une seconde de mise en route non comptée.
const TICKS: usize = 1200;
const WARMUP: usize = 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    /// Millisecondes par mise à jour.
    pub ms: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub at: u64,
    pub game: String,
    /// Copie analysée et sa date.
    pub file: String,
    pub file_at: u64,
    pub ticks: usize,
    pub avg_ms: f64,
    pub max_ms: f64,
    pub groups: Vec<Part>,
    /// Mesures brutes du jeu, les plus longues d'abord.
    pub details: Vec<Part>,
    /// Mods ajoutés depuis cette copie : le jeu ne mesure pas leurs scripts.
    #[serde(default)]
    pub unmeasured: Vec<String>,
}

/// Mesures qui en contiennent d'autres : jamais dans le détail.
const TOTALS: [&str; 6] = ["wholeUpdate", "latencyUpdate", "gameUpdate", "planetsUpdate", "entityUpdate", "electricHeatFluidCircuitUpdate"];

/// Mesures contenues dans `electricHeatFluidCircuitUpdate`.
const NETWORKS: [&str; 3] = ["electricNetworkUpdate", "heatNetworkUpdate", "fluidFlowUpdate"];

fn group_of(column: &str) -> &'static str {
    match column {
        "transportLinesUpdate" => "belts",
        "electricNetworkUpdate" | "heatNetworkUpdate" | "fluidFlowUpdate" | "controlBehaviorUpdate" | "Pump" | "OffshorePump" | "Valve" | "Boiler" | "Generator" | "BurnerGenerator"
        | "Reactor" | "FusionGenerator" | "FusionReactor" | "HeatInterface" | "ElectricEnergyInterface" | "PowerSwitch" | "ProgrammableSpeaker" | "lightningUpdate" => "networks",
        "logisticManagerUpdate" | "constructionManagerUpdate" | "LogisticRobot" | "ConstructionRobot" | "Roboport" | "ItemRequestProxy" => "robots",
        "Inserter" | "Loader" => "inserters",
        "AssemblingMachine" | "Furnace" | "MiningDrill" | "Lab" | "AgriculturalTower" | "OldAgriculturalTower" | "RocketSilo" | "RocketSiloRocket" | "CargoPod" => "machines",
        "trains" | "trainPathFinder" | "Locomotive" | "CargoWagon" | "FluidWagon" | "ArtilleryWagon" | "InfinityCargoWagon" => "trains",
        "turretTargetAcquisition" | "pathFinder" | "commander" | "Unit" | "SpiderUnit" | "EnemySpawner" | "Turret" | "FluidTurret" | "ArtilleryTurret" | "ArtilleryProjectile" | "ArtilleryFlare"
        | "CombatRobot" | "CaptureRobot" | "Projectile" | "Beam" | "LandMine" | "FluidStream" | "Sticker" => "enemies",
        "scriptUpdate" | "luaGarbageIncremental" => "scripts",
        "spacePlatforms" | "collectorNavMesh" | "collectorNavMeshPathfinding" | "collectorNavMeshRaycast" | "Asteroid" | "AsteroidCollector" | "Thruster" => "space",
        "pollutionUpdate" | "tileHeatingUpdate" | "chartRefresh" | "chartUpdate" | "Radar" => "map",
        c if c.starts_with("mapGenerator") => "map",
        _ => "other",
    }
}

/// Lit les lignes « tick,timestamp,wholeUpdate,… » puis « t0,111,4148844,… » (nanosecondes).
#[derive(Default)]
struct Table {
    columns: Vec<String>,
    sums: Vec<f64>,
    max: f64,
    rows: usize,
}

impl Table {
    /// Renvoie vrai si la ligne fait partie du tableau.
    fn feed(&mut self, line: &str) -> bool {
        if line.starts_with("tick,") {
            self.columns = line.split(',').map(|c| c.trim().to_string()).collect();
            self.sums = vec![0.0; self.columns.len()];
            return true;
        }
        let Some((tick, _)) = line.strip_prefix('t').and_then(|l| l.split_once(',')).and_then(|(n, r)| Some((n.parse::<usize>().ok()?, r))) else { return false };
        if self.columns.is_empty() {
            return false;
        }
        if tick >= WARMUP {
            for (i, v) in line.split(',').enumerate().skip(1).take(self.sums.len() - 1) {
                let ms = v.trim().parse::<f64>().unwrap_or(0.0) / 1e6;
                self.sums[i] += ms;
                if self.columns[i] == "wholeUpdate" {
                    self.max = self.max.max(ms);
                }
            }
            self.rows += 1;
        }
        true
    }

    fn report(&self) -> Result<Report> {
        if self.rows == 0 {
            bail!("le jeu n'a donné aucune mesure");
        }
        let avg: BTreeMap<&str, f64> = self.columns.iter().zip(&self.sums).filter(|(c, _)| !c.is_empty()).map(|(c, s)| (c.as_str(), s / self.rows as f64)).collect();
        let get = |k: &str| avg.get(k).copied().unwrap_or(0.0);
        let mut groups: BTreeMap<&str, f64> = BTreeMap::new();
        let mut details = Vec::new();
        // Réseaux : durée réelle de l'ensemble, dont les parties tournent en parallèle ou ne sont
        // pas toutes données. Entités : ce que le détail par type laisse de côté.
        let networks = get("electricHeatFluidCircuitUpdate");
        let parts: f64 = NETWORKS.iter().map(|c| get(c)).sum();
        let entities: f64 = avg.iter().filter(|(c, _)| c.starts_with(|c: char| c.is_ascii_uppercase())).map(|(_, ms)| ms).sum();
        groups.insert("networks", (networks - parts).max(0.0));
        groups.insert("other", (get("entityUpdate") - entities).max(0.0));
        if networks > parts {
            details.push(Part { id: "electricHeatFluidCircuitUpdate".into(), ms: networks });
        }
        for (c, ms) in &avg {
            if matches!(*c, "tick" | "timestamp") || TOTALS.contains(c) {
                continue;
            }
            *groups.entry(group_of(c)).or_default() += ms;
            details.push(Part { id: c.to_string(), ms: *ms });
        }
        let sorted = |mut v: Vec<Part>| {
            v.retain(|p| p.ms >= 0.0005);
            v.sort_by(|a, b| b.ms.total_cmp(&a.ms));
            v
        };
        let groups = sorted(groups.into_iter().map(|(id, ms)| Part { id: id.into(), ms }).collect());
        let mut details = sorted(details);
        details.truncate(20);
        Ok(Report { ticks: self.rows, avg_ms: get("wholeUpdate"), max_ms: self.max, groups, details, ..Default::default() })
    }
}

fn file(app: &App, id: &str) -> std::path::PathBuf {
    app.save_dir(id).join("bench.json")
}

fn run(app: &App, save: &SaveRec, version: &str, job: u64) -> Result<()> {
    let step = |p: Option<f32>, m: String| app.jobs.progress(job, p, m);
    if headless::executable(app, version).is_none() {
        headless::install(app, version, |p, m| step(p, m.to_string()))?;
    }
    let exe = headless::executable(app, version).ok_or_else(|| anyhow!("Factorio {version} n'est pas installé"))?;
    step(None, "En attente de la fin d'un test".into());
    let _turn = modtest::turn();
    let work = app.cfg.cache_dir().join("bench").join(&save.id);
    let _ = std::fs::remove_dir_all(&work);
    let result = (|| {
        std::fs::create_dir_all(&work)?;
        let copy = work.join("bench.zip");
        let (name, file_at) = saves::copy_newest(app, &save.id, &copy)?;
        let input = modtest::of_save(app, save, version);
        let known = fmm_core::savefile::read(&copy).map(|h| h.mods).unwrap_or_default();
        let unmeasured = input.mods.iter().filter(|m| m.2 && !known.is_empty() && !known.iter().any(|k| k.0 == m.0)).map(|m| m.0.clone()).collect();
        let (mods_dir, config, _) = modinfo::prepare_work(app, &input, &work, &[])?;
        let copy_arg = copy.to_string_lossy().to_string();
        if input.settings.is_none() {
            // Save jamais lancée ici : ses réglages de mods sont dans son fichier.
            let (ok, last) = modinfo::run_factorio(&exe, &work, &mods_dir, &config, &["--sync-mods", &copy_arg], &|m| step(None, m))?;
            if !ok {
                bail!("lecture des réglages de mods : {last}");
            }
        }
        let mut table = Table::default();
        let ticks = (TICKS + WARMUP).to_string();
        let args = ["--benchmark", copy_arg.as_str(), "--benchmark-ticks", ticks.as_str(), "--benchmark-verbose", "all"];
        let (ok, last) = modinfo::run_lines(&exe, &work, &mods_dir, &config, &args, &|m| step(None, m), &mut |line| {
            let mine = table.feed(line);
            if mine && table.rows == 1 {
                step(None, "Lecture des mesures".into());
            }
            mine
        })?;
        if !ok {
            bail!("le benchmark a échoué : {last}");
        }
        let report = Report { at: now(), game: version.into(), file: name, file_at, unmeasured, ..table.report()? };
        crate::state::write_atomic(&file(app, &save.id), &serde_json::to_vec(&report)?).context("écriture du résultat")
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

// ------------------------------------------------------------------ API

pub fn routes() -> Router<App> {
    Router::new().route("/saves/{id}/bench", get(status).post(start))
}

/// Version qui peut ouvrir une copie de la save : celle de la partie en cours, sinon la plus adaptée.
pub fn version_for(app: &App, save: &SaveRec) -> Result<String, ApiError> {
    if !save.ready() || save.creating {
        return Err(ApiError::conflict("des mods manquent encore pour cette save"));
    }
    let st = app.game.state();
    let running = st.version.filter(|_| st.save_id.as_deref() == Some(save.id.as_str()) && st.status == crate::game::Status::Running);
    match running.or_else(|| headless::pick_installed(app, &save.game_version, save.headless_version.as_deref())) {
        Some(v) => Ok(v),
        None => Err(ApiError::conflict("aucune version installée ne peut charger cette save")),
    }
}

async fn start(State(app): State<App>, u: User, Path(id): Path<String>) -> ApiResult {
    u.require(Role::Admin)?;
    let save = crate::modcheck::save_of(&app, &id)?;
    let version = version_for(&app, &save)?;
    let (job, fresh) = app.jobs.start_once("bench", format!("Analyse des performances de « {} »", save.name), &id);
    if fresh {
        app.audit(Some(&u.0.username), "save.bench", &save.name, json!({}));
        tokio::task::spawn_blocking(move || {
            let out = run(&app, &save, &version, job);
            app.jobs.finish(job, &out);
        });
    }
    Ok(Json(json!({ "job": job })))
}

async fn status(State(app): State<App>, _u: User, Path(id): Path<String>) -> ApiResult {
    crate::modcheck::save_of(&app, &id)?;
    let job = app.jobs.list().into_iter().find(|j| j.kind == "bench" && j.target == id);
    let is = |s: JobStatus| job.as_ref().is_some_and(|j| j.status == s);
    let report: Option<Value> = std::fs::read(file(&app, &id)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    Ok(Json(json!({
        "running": is(JobStatus::Running),
        "message": job.as_ref().map(|j| j.message.clone()).unwrap_or_default(),
        "error": if is(JobStatus::Error) { json!(job.as_ref().map(|j| j.message.clone())) } else { Value::Null },
        "report": report,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_timings() {
        let mut t = Table::default();
        assert!(!t.feed("t0,1,2"));
        assert!(t.feed("tick,timestamp,wholeUpdate,entityUpdate,LogisticRobot,Roboport,scriptUpdate,Mystery,electricHeatFluidCircuitUpdate,fluidFlowUpdate,"));
        assert!(t.feed("t0,1,900000000,0,0,0,0,0,0,0,"));
        assert!(t.feed("t60,1,10000000,7000000,4000000,2000000,1000000,1000000,5000000,3000000,"));
        assert!(t.feed("t61,1,20000000,7000000,4000000,2000000,3000000,1000000,5000000,3000000,"));
        assert!(!t.feed("  0.822 Goodbye"));
        assert!(!t.feed("total time 3,4"));
        let r = t.report().unwrap();
        // La mise en route (t0) ne compte pas.
        assert_eq!((r.ticks, r.avg_ms, r.max_ms), (2, 15.0, 20.0));
        let groups: Vec<(&str, f64)> = r.groups.iter().map(|g| (g.id.as_str(), g.ms)).collect();
        assert_eq!(groups, [("robots", 6.0), ("networks", 5.0), ("scripts", 2.0), ("other", 1.0)]);
        assert_eq!(r.details[1], Part { id: "LogisticRobot".into(), ms: 4.0 });
        assert!(Table::default().report().is_err());
    }
}
