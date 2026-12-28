//! Test de chargement d'une liste de mods, sans toucher à la partie : le headless exécute les
//! étapes settings et data dans un dossier jetable (`--dump-data`, comme `modinfo`), et l'erreur
//! éventuelle du log est analysée pour retrouver les mods en cause.
//!
//! Recherche du mod fautif : par dichotomie, le mod qui, ajouté au mod en erreur, reproduit
//! l'erreur. La paire trouvée est mémorisée et signalée ensuite par `modcheck`.
//!
//! L'analyse du log et la dichotomie suivent celles du mod manager de bureau (`check.rs`).

use anyhow::{Result, anyhow, bail};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use fmm_core::version::is_builtin;

use crate::api::{ApiError, ApiResult, User};
use crate::extra::WantedMod;
use crate::headless;
use crate::jobs::JobStatus;
use crate::mediacheck::{self, MissingFile};
use crate::modinfo::{self, Input};
use crate::saves;
use crate::state::{App, FoundIncompatibility, Role, SaveRec, now};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Culprit {
    pub name: String,
    pub version: String,
}

/// Résultat d'un test, gardé sur disque sous la clé de l'ensemble testé.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub ok: bool,
    /// Message d'erreur du jeu.
    pub text: String,
    /// Mods cités, le plus probablement fautif en premier.
    pub culprits: Vec<Culprit>,
    /// Version du jeu utilisée.
    pub game: String,
    pub at: u64,
    pub seconds: u64,
    /// Conclusion de la recherche du mod fautif : `partner`, `alone`, `unknown` ou `cancelled`.
    #[serde(default)]
    pub search: Option<String>,
    /// Les deux mods incompatibles (si `search` vaut `partner`) ou le mod en erreur.
    #[serde(default)]
    pub pair: Vec<String>,
    /// Images et sons cités mais absents : sans effet ici, mais le jeu des joueurs peut refuser de démarrer.
    #[serde(default)]
    pub missing: Vec<MissingFile>,
    #[serde(default)]
    pub missing_total: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub text: String,
    pub culprits: Vec<String>,
}

// ------------------------------------------------------------------ analyse du log

/// Bloc entre « ------------- Error ------------- » et la ligne de tirets.
fn error_block(log: &str) -> Option<String> {
    const HEAD: &str = "------------- Error -------------";
    let body = &log[log.rfind(HEAD)? + HEAD.len()..];
    let end = body.find("\n---------------------------------").unwrap_or(body.len());
    Some(body[..end].trim().to_string())
}

/// Mods cités dans un message d'erreur. `known` : noms chargés ; `titles` : titre -> nom.
fn culprits(text: &str, known: &BTreeSet<String>, titles: &BTreeMap<String, String>) -> Vec<String> {
    let mut primary: Vec<String> = Vec::new();
    let mut secondary: Vec<String> = Vec::new();
    let resolve = |s: &str| -> Option<String> {
        let s = s.trim().trim_matches(|c| matches!(c, '"' | '.' | ',' | '(' | ')'));
        if known.contains(s) { Some(s.to_string()) } else { titles.get(s).cloned() }
    };
    let push = |list: &mut Vec<String>, name: Option<String>| {
        if let Some(n) = name.filter(|n| !list.contains(n)) {
            list.push(n);
        }
    };
    for line in text.lines() {
        if let Some(rest) = line.split("Failed to load mod \"").nth(1) {
            push(&mut primary, rest.split('"').next().and_then(resolve));
        }
        if let Some(rest) = line.split("removed by ").nth(1) {
            for part in rest.trim_end_matches('.').split([',', '&']).flat_map(|p| p.split(" and ")) {
                push(&mut primary, resolve(part));
            }
        }
        if let Some(rest) = line.trim_start().strip_prefix("Modifications:") {
            // Le dernier mod de la chaîne est celui qui a laissé le prototype dans cet état.
            for part in rest.split('›').rev() {
                push(&mut secondary, resolve(part));
            }
        }
        if let Some(rest) = line.strip_prefix("• ") {
            push(&mut primary, resolve(rest));
        }
        let mut cur = line;
        while let Some(i) = cur.find("__") {
            let after = &cur[i + 2..];
            let Some(j) = after.find("__") else { break };
            push(&mut secondary, resolve(&after[..j]));
            cur = &after[j + 2..];
        }
    }
    for s in secondary {
        push(&mut primary, Some(s));
    }
    primary
}

fn parse_failure(log: &str, known: &BTreeSet<String>, titles: &BTreeMap<String, String>) -> Failure {
    let text = error_block(log).unwrap_or_else(|| {
        // Pas de bloc reconnu : les lignes d'erreur, sinon la fin du log.
        // Le headless écrit « 0.261 Error Util.cpp:81: message » : seul le message est utile.
        let message = |l: &'_ str| l.split_once(".cpp:").and_then(|(_, r)| r.split_once(": ")).map_or(l.trim().to_string(), |(_, m)| m.to_string());
        let errors: Vec<String> = log.lines().filter(|l| l.contains(" Error ")).take(20).map(message).collect();
        if !errors.is_empty() {
            return errors.join("\n");
        }
        let lines: Vec<&str> = log.lines().collect();
        lines[lines.len().saturating_sub(15)..].join("\n")
    });
    Failure { culprits: culprits(&text, known, titles), text }
}

// ------------------------------------------------------------------ dichotomie

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// Le mod échoue même seul (avec ses dépendances).
    Alone,
    Partner(String),
    /// L'erreur ne se reproduit pas de façon stable.
    Unknown,
}

/// `requires` : dépendances obligatoires chargées de chaque mod.
type Requires = BTreeMap<String, Vec<String>>;

fn closure(names: impl IntoIterator<Item = String>, requires: &Requires) -> BTreeSet<String> {
    let mut stack: Vec<String> = names.into_iter().collect();
    let mut out: BTreeSet<String> = stack.iter().cloned().collect();
    while let Some(n) = stack.pop() {
        for d in requires.get(&n).into_iter().flatten().filter(|d| requires.contains_key(*d)) {
            if out.insert(d.clone()) {
                stack.push(d.clone());
            }
        }
    }
    out
}

/// Cherche le mod qui, ajouté à `culprit`, reproduit son erreur. `test(ensemble, étape, prévues)`
/// dit si l'erreur réapparaît ; `None` : recherche annulée.
fn bisect(culprit: &str, requires: &Requires, mut test: impl FnMut(&BTreeSet<String>, usize, usize) -> Result<Option<bool>>) -> Result<Option<Found>> {
    let keep = closure([culprit.to_string()], requires);
    let mut left: Vec<String> = requires.keys().filter(|n| !keep.contains(*n)).cloned().collect();
    let with = |extra: &[String]| closure(keep.iter().chain(extra).cloned(), requires);
    // Une étape pour le mod seul, log2(n) pour la dichotomie, une pour confirmer.
    let planned = 2 + (left.len().max(1) as f32).log2().ceil() as usize;
    let mut step = 1;
    match test(&keep, step, planned)? {
        None => return Ok(None),
        Some(true) => return Ok(Some(Found::Alone)),
        Some(false) => {}
    }
    while left.len() > 1 {
        step += 1;
        let b = left.split_off(left.len() / 2);
        match test(&with(&left), step, planned.max(step))? {
            None => return Ok(None),
            Some(true) => {}
            Some(false) => left = b,
        }
    }
    let Some(partner) = left.pop() else { return Ok(Some(Found::Unknown)) };
    Ok(match test(&with(std::slice::from_ref(&partner)), step + 1, planned.max(step + 1))? {
        None => None,
        Some(true) => Some(Found::Partner(partner)),
        Some(false) => Some(Found::Unknown),
    })
}

// ------------------------------------------------------------------ lancement

fn dir(app: &App) -> PathBuf {
    app.cfg.cache_dir().join("modtest")
}

fn report(app: &App, key: &str) -> Option<Report> {
    if key.len() != 24 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    serde_json::from_slice(&std::fs::read(dir(app).join(format!("{key}.json"))).ok()?).ok()
}

fn cancelled() -> &'static Mutex<HashSet<String>> {
    static C: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Un seul test à la fois : chacun occupe un cœur et beaucoup de mémoire.
static BUSY: Mutex<()> = Mutex::new(());

/// Attend la fin du test ou de l'analyse en cours.
pub fn turn() -> MutexGuard<'static, ()> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Charge les mods de `names` ; `None` : aucun problème. `media` reçoit les fichiers introuvables.
fn load(
    app: &App,
    input: &Input,
    names: &BTreeSet<String>,
    titles: &BTreeMap<String, String>,
    media: Option<&mut Vec<MissingFile>>,
    progress: &dyn Fn(String),
) -> Result<Option<Failure>> {
    let sub = Input {
        version: input.version.clone(),
        mods: input.mods.iter().map(|(n, v, e)| (n.clone(), v.clone(), *e && (is_builtin(n, &[]) || names.contains(n)))).collect(),
        settings: input.settings.clone(),
    };
    let exe = headless::executable(app, &input.version).ok_or_else(|| anyhow!("Factorio {} n'est pas installé", input.version))?;
    let work = dir(app).join(format!("work-{}", input.key()));
    let _ = std::fs::remove_dir_all(&work);
    let result = (|| {
        let (mods_dir, config, zips) = modinfo::prepare_work(app, &sub, &work, &[])?;
        let (ok, last) = modinfo::run_factorio(&exe, &work, &mods_dir, &config, &["--dump-data"], progress)?;
        let dump = work.join("script-output").join("data-raw-dump.json");
        if ok && dump.is_file() {
            if let Some(media) = media {
                progress("Recherche des images et sons manquants".into());
                // Contrôle en plus : une lecture impossible ne fait pas échouer un test réussi.
                match std::fs::File::open(&dump).map_err(Into::into).and_then(|f| mediacheck::missing(std::io::BufReader::new(f), &zips)) {
                    Ok(m) => *media = m,
                    Err(e) => tracing::warn!("contrôle des fichiers des mods : {e:#}"),
                }
            }
            return Ok(None);
        }
        let log = std::fs::read_to_string(work.join("factorio-current.log")).unwrap_or(last);
        Ok(Some(parse_failure(&log, names, titles)))
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

struct Run {
    key: String,
    input: Input,
    /// Mod en erreur dont on cherche le partenaire.
    search: Option<String>,
}

fn run(app: &App, r: &Run, job: u64) -> Result<()> {
    let step = |p: Option<f32>, m: String| app.jobs.progress(job, p, m);
    if headless::executable(app, &r.input.version).is_none() {
        headless::install(app, &r.input.version, |p, m| step(p, m.to_string()))?;
    }
    let mods: Vec<&(String, String, bool)> = r.input.mods.iter().filter(|(n, _, e)| *e && !is_builtin(n, &[])).collect();
    let fetch: Vec<(String, String)> = mods.iter().map(|(n, v, _)| (n.clone(), v.clone())).collect();
    saves::fetch_mods(app, &fetch, |p, m| step(p, format!("Téléchargement de {m}")))?;
    let _turn = {
        step(None, "En attente de la fin d'un autre test".into());
        turn()
    };
    let is_cancelled = || cancelled().lock().unwrap().contains(&r.key);

    let mut titles = BTreeMap::new();
    let mut requires = Requires::new();
    for (n, v, _) in &mods {
        let (info, _) = fmm_core::store::read_zip(&saves::mod_path(app, n, v), false)?;
        requires.insert(n.clone(), info.deps().into_iter().filter(|d| d.kind.is_required()).map(|d| d.name).collect());
        if !info.title.trim().is_empty() {
            titles.insert(info.title.trim().to_string(), n.clone());
        }
    }
    let version_of = |n: &str| mods.iter().find(|m| m.0 == n).map(|m| m.1.clone()).unwrap_or_default();
    let started = std::time::Instant::now();

    let mut out = match &r.search {
        None => {
            let all: BTreeSet<String> = requires.keys().cloned().collect();
            let mut media = Vec::new();
            let failure = load(app, &r.input, &all, &titles, Some(&mut media), &|m| step(None, m))?;
            let mut out = Report { ok: failure.is_none(), missing_total: media.len(), ..Default::default() };
            media.truncate(30);
            out.missing = media;
            if let Some(f) = failure {
                out.culprits = f.culprits.iter().map(|n| Culprit { name: n.clone(), version: version_of(n) }).collect();
                out.text = f.text;
            }
            out
        }
        Some(culprit) => {
            if !requires.contains_key(culprit) {
                bail!("{culprit} n'est pas dans la liste testée");
            }
            let mut out = report(app, &r.key).unwrap_or_default();
            let found = bisect(culprit, &requires, |set, n, planned| {
                if is_cancelled() {
                    return Ok(None);
                }
                let prefix = format!("Essai {n} sur {planned} environ ({} mods)", set.len());
                let p = (n - 1) as f32 / planned as f32;
                step(Some(p), prefix.clone());
                let f = load(app, &r.input, set, &titles, None, &|m| step(Some(p), format!("{prefix} : {m}")))?;
                Ok(Some(f.is_some_and(|f| f.culprits.contains(culprit))))
            })?;
            out.pair = vec![culprit.clone()];
            let what = match found {
                None => "cancelled",
                Some(Found::Alone) => "alone",
                Some(Found::Unknown) => "unknown",
                Some(Found::Partner(p)) => {
                    let f = FoundIncompatibility {
                        a: culprit.clone(),
                        a_version: version_of(culprit),
                        b: p.clone(),
                        b_version: version_of(&p),
                        at: now(),
                    };
                    app.update(|db| {
                        db.found_incompatibilities.retain(|x| !x.same_pair(&f));
                        db.found_incompatibilities.push(f);
                    })?;
                    out.pair.push(p);
                    "partner"
                }
            };
            out.search = Some(what.into());
            out
        }
    };
    out.game = r.input.version.clone();
    out.at = now();
    out.seconds = started.elapsed().as_secs();
    std::fs::create_dir_all(dir(app))?;
    crate::state::write_atomic(&dir(app).join(format!("{}.json", r.key)), &serde_json::to_vec(&out)?)?;
    Ok(())
}

/// Mods, réglages et version d'une save telle qu'elle serait lancée avec `version`.
pub fn of_save(app: &App, save: &SaveRec, version: &str) -> Input {
    let list: Vec<WantedMod> = save
        .mods
        .iter()
        .filter(|m| !is_builtin(&m.name, &[]))
        .map(|m| WantedMod { name: m.name.clone(), version: m.wanted().to_string(), enabled: m.enabled, pinned: None })
        .collect();
    Input { version: version.into(), ..input_of(app, save, &list) }
}

/// Résultat du test de `input`, gardé d'un appel à l'autre ; suit la tâche `job`.
pub fn check(app: &App, input: Input, job: u64) -> Result<Report> {
    let key = input.key();
    if let Some(r) = report(app, &key) {
        return Ok(r);
    }
    run(app, &Run { key: key.clone(), input, search: None }, job)?;
    report(app, &key).ok_or_else(|| anyhow!("résultat du test introuvable"))
}

pub fn forget(app: &App, key: &str) {
    let _ = std::fs::remove_file(dir(app).join(format!("{key}.json")));
}

// ------------------------------------------------------------------ API

pub fn routes() -> Router<App> {
    Router::new()
        .route("/saves/{id}/modcheck/test", post(test))
        .route("/modtest/{key}", get(status))
        .route("/modtest/{key}/cancel", post(cancel))
}

#[derive(Deserialize)]
struct TestBody {
    mods: Vec<WantedMod>,
    /// Chercher le mod incompatible avec celui-ci (cité par un test qui a échoué).
    #[serde(default)]
    search: Option<String>,
    /// Version du jeu à essayer (défaut : celle qui lancerait la save).
    #[serde(default)]
    version: Option<String>,
}

fn input_of(app: &App, save: &SaveRec, list: &[WantedMod]) -> Input {
    let mut mods: Vec<(String, String, bool)> = save
        .mods
        .iter()
        .filter(|m| m.name != "base" && is_builtin(&m.name, &[]) && !list.iter().any(|w| w.name == m.name))
        .map(|m| (m.name.clone(), m.version.clone(), m.enabled))
        .collect();
    mods.extend(list.iter().filter(|w| w.name != "base").map(|w| (w.name.clone(), w.version.clone(), w.enabled)));
    // Comme au lancement : les DLC actifs ont besoin de `recycler` (depuis la 2.1).
    let dlc = mods.iter().any(|m| m.2 && matches!(m.0.as_str(), "space-age" | "quality"));
    mods.iter_mut().filter(|m| dlc && m.0 == "recycler").for_each(|m| m.2 = true);
    // Les réglages startup changent les prototypes : on teste avec ceux de la save.
    let (settings, source) = modinfo::effective(app, save);
    Input { version: String::new(), mods, settings: source.map(|_| settings.to_bytes()) }
}

async fn test(State(app): State<App>, u: User, Path(id): Path<String>, Json(b): Json<TestBody>) -> ApiResult {
    u.require(Role::Admin)?;
    for w in b.mods.iter().filter(|w| !is_builtin(&w.name, &[])) {
        let bad_name = w.name.is_empty() || w.name.contains(['/', '\\']) || w.name.contains("..");
        if bad_name || w.version.parse::<fmm_core::version::Version>().is_err() {
            return Err(ApiError::bad(format!("mod invalide : {} {}", w.name, w.version)));
        }
    }
    let save = crate::modcheck::save_of(&app, &id)?;
    let mut input = input_of(&app, &save, &b.mods);
    let a = app.clone();
    let (game, wanted) = (save.game_version.clone(), save.headless_version.clone());
    if let Some(v) = &b.version
        && (crate::state::branch_of(v) != save.branch() || headless::executable(&app, v).is_none())
    {
        return Err(ApiError::bad(format!("Factorio {v} n'est pas installé ou n'est pas de la branche de la save")));
    }
    let asked = b.version.clone();
    input.version = tokio::task::spawn_blocking(move || match asked.or_else(|| headless::pick_installed(&a, &game, wanted.as_deref())) {
        Some(v) => Ok(v),
        None => headless::latest_in_branch(&a, &game),
    })
    .await
    .map_err(|e| anyhow!("{e}"))??;
    let key = input.key();
    let (job, fresh) = app.jobs.start_once("modtest", format!("Test des mods de « {} »", save.name), &key);
    if fresh {
        cancelled().lock().unwrap().remove(&key);
        let r = Run { key: key.clone(), input, search: b.search };
        tokio::task::spawn_blocking(move || {
            let out = run(&app, &r, job);
            app.jobs.finish(job, &out);
        });
    }
    Ok(Json(json!({ "key": key, "job": job })))
}

async fn status(State(app): State<App>, _u: User, Path(key): Path<String>) -> ApiResult {
    // Dernière tâche de cette clé : en cours, ou en échec (test impossible, rien d'enregistré).
    let job = app.jobs.list().into_iter().find(|j| j.kind == "modtest" && j.target == key);
    let running = job.as_ref().is_some_and(|j| j.status == JobStatus::Running);
    let error: Value = job.as_ref().filter(|j| j.status == JobStatus::Error).map(|j| json!(j.message)).unwrap_or(Value::Null);
    Ok(Json(json!({
        "running": running,
        "progress": job.as_ref().and_then(|j| j.progress),
        "message": job.as_ref().map(|j| j.message.clone()).unwrap_or_default(),
        "error": error,
        "report": report(&app, &key),
    })))
}

/// Arrête la recherche après l'essai en cours.
async fn cancel(State(app): State<App>, u: User, Path(key): Path<String>) -> ApiResult {
    u.require(Role::Admin)?;
    if app.jobs.list().iter().any(|j| j.kind == "modtest" && j.target == key && j.status == JobStatus::Running) {
        cancelled().lock().unwrap().insert(key);
    }
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_lua_error() {
        let log = "   0.300 Error Util.cpp:81: Failed to load mod \"modB\"\n\
------------- Error -------------\n\
Failed to load mod \"modB\": __modB__/data-updates.lua:1: attempt to index field 'x' (a nil value)\n\
stack traceback:\n\t__modB__/data-updates.lua:1: in main chunk\n\t__modA__/lib.lua:3: in function\n\
---------------------------------\n   0.40 Goodbye\n";
        let f = parse_failure(log, &known(&["modA", "modB"]), &BTreeMap::new());
        assert!(f.text.starts_with("Failed to load mod \"modB\""));
        assert!(!f.text.contains("Goodbye"));
        assert_eq!(f.culprits, ["modB", "modA"]);
    }

    #[test]
    fn parses_modifications_by_title() {
        let log = "------------- Error -------------\nError while loading entity prototype \"x\": bad\nModifications: Base mod › D title › E title\n---------------------------------\n";
        let titles = BTreeMap::from([("D title".to_string(), "modD".to_string()), ("E title".to_string(), "modE".to_string())]);
        assert_eq!(parse_failure(log, &known(&["modD", "modE"]), &titles).culprits, ["modE", "modD"]);
    }

    #[test]
    fn parses_headless_error() {
        let log = "   0.200 Loading mod modB\n   0.261 Error Util.cpp:81: Failed to load mod \"modB\": __modB__/data.lua:1: boom\n   0.262 Goodbye\n";
        let f = parse_failure(log, &known(&["modA", "modB"]), &BTreeMap::new());
        assert_eq!(f.text, "Failed to load mod \"modB\": __modB__/data.lua:1: boom");
        assert_eq!(f.culprits, ["modB"]);
    }

    #[test]
    fn unknown_error_keeps_the_end_of_the_log() {
        let f = parse_failure("a\nb\nc", &known(&[]), &BTreeMap::new());
        assert_eq!((f.text.as_str(), f.culprits.len()), ("a\nb\nc", 0));
    }

    #[test]
    fn bisect_finds_partner_with_dependencies() {
        let mut requires: Requires = ["a", "b", "c", "d", "e", "f", "g", "x", "lib"].iter().map(|n| (n.to_string(), vec![])).collect();
        requires.insert("x".into(), vec!["lib".into(), "base".into()]);
        requires.insert("e".into(), vec!["f".into()]);
        let mut runs = 0;
        let out = bisect("x", &requires, |set, _, _| {
            runs += 1;
            assert!(set.contains("lib") && !set.contains("base"));
            assert!(!set.contains("e") || set.contains("f"));
            Ok(Some(set.contains("e")))
        })
        .unwrap();
        assert_eq!(out, Some(Found::Partner("e".into())));
        assert!(runs <= 5, "{runs} essais");
        assert_eq!(bisect("x", &requires, |_, _, _| Ok(Some(true))).unwrap(), Some(Found::Alone));
        assert_eq!(bisect("x", &requires, |_, _, _| Ok(Some(false))).unwrap(), Some(Found::Unknown));
        assert_eq!(bisect("x", &requires, |_, _, _| Ok(None)).unwrap(), None);
    }
}
