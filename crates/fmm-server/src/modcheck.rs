//! Problèmes d'un ensemble de mods et façons de les résoudre : dépendances manquantes ou de
//! mauvaise version, incompatibilités, versions prévues pour un autre Factorio. Le calcul est fait
//! ici pour que tous les écrans donnent le même résultat ; il porte sur une liste voulue (un
//! brouillon de l'interface), sans rien enregistrer.
//!
//! Aussi : l'historique des mods de chaque save, et la mémoire des incompatibilités découvertes
//! par le test de chargement (`modtest`).

use anyhow::anyhow;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use fmm_core::portal::Portal;
use fmm_core::version::{DepKind, Dependency, Version, factorio_compatible, is_builtin};

use crate::api::{ApiError, ApiResult, User};
use crate::extra::WantedMod;
use crate::headless;
use crate::state::{App, FoundIncompatibility, Role, SaveMod, SaveRec, now};

// ------------------------------------------------------------------ catalogue

/// Une version d'un mod : ce qu'il faut savoir pour décider si elle convient.
#[derive(Clone, Debug)]
pub struct Rel {
    pub version: Version,
    pub factorio: String,
    pub deps: Vec<Dependency>,
}

/// Versions connues des mods : dépôt du serveur et portail.
pub trait Catalog {
    /// Versions présentes dans le dépôt du serveur.
    fn local(&self, name: &str) -> Vec<Rel>;
    /// Versions publiées ; liste vide si le mod n'existe pas, `None` si le portail est injoignable.
    fn remote(&self, name: &str) -> Option<Vec<Rel>>;

    fn find(&self, name: &str, v: &Version) -> Option<Rel> {
        let hit = |l: Vec<Rel>| l.into_iter().find(|r| r.version == *v);
        hit(self.local(name)).or_else(|| hit(self.remote(name)?))
    }

    /// Toutes les versions, la plus récente en premier.
    fn all(&self, name: &str) -> Vec<Rel> {
        let mut out = self.local(name);
        for r in self.remote(name).unwrap_or_default() {
            if !out.iter().any(|x| x.version == r.version) {
                out.push(r);
            }
        }
        out.sort_by(|a, b| b.version.cmp(&a.version));
        out
    }
}

type LocalCache = Mutex<HashMap<PathBuf, (Option<SystemTime>, Rel)>>;
type RemoteCache = Mutex<HashMap<String, (Instant, Vec<Rel>)>>;

fn local_cache() -> &'static LocalCache {
    static C: OnceLock<LocalCache> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn remote_cache() -> &'static RemoteCache {
    static C: OnceLock<RemoteCache> = OnceLock::new();
    C.get_or_init(Default::default)
}

const REMOTE_TTL: Duration = Duration::from_secs(10 * 60);

struct Repo<'a> {
    app: &'a App,
    portal: Option<Portal>,
    /// Le portail n'a pas répondu : on n'insiste pas pendant ce calcul.
    offline: Cell<bool>,
    seen: RefCell<HashMap<String, Vec<Rel>>>,
}

impl<'a> Repo<'a> {
    fn new(app: &'a App) -> Repo<'a> {
        let portal = Portal::new(app.cfg.cache_dir().join("portal")).ok();
        Repo { app, offline: Cell::new(portal.is_none()), portal, seen: Default::default() }
    }
}

impl Catalog for Repo<'_> {
    fn local(&self, name: &str) -> Vec<Rel> {
        if name.contains('/') || name.contains('\\') || name.contains("..") {
            return vec![];
        }
        if let Some(l) = self.seen.borrow().get(name) {
            return l.clone();
        }
        let mut out = Vec::new();
        for e in std::fs::read_dir(self.app.cfg.mods_dir().join(name)).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "zip") {
                continue;
            }
            let modified = e.metadata().ok().and_then(|m| m.modified().ok());
            let known = local_cache().lock().unwrap().get(&p).filter(|(m, _)| *m == modified).map(|(_, r)| r.clone());
            let rel = known.or_else(|| {
                let (info, _) = fmm_core::store::read_zip(&p, false).ok()?;
                let r = Rel { version: info.version, factorio: info.factorio_version.clone(), deps: info.deps() };
                local_cache().lock().unwrap().insert(p.clone(), (modified, r.clone()));
                Some(r)
            });
            out.extend(rel);
        }
        self.seen.borrow_mut().insert(name.to_string(), out.clone());
        out
    }

    fn remote(&self, name: &str) -> Option<Vec<Rel>> {
        if let Some((at, l)) = remote_cache().lock().unwrap().get(name)
            && at.elapsed() < REMOTE_TTL
        {
            return Some(l.clone());
        }
        if self.offline.get() {
            return None;
        }
        let list = match self.portal.as_ref()?.full(name) {
            Ok(f) => f.releases.iter().map(|r| Rel { version: r.ver(), factorio: r.factorio(), deps: r.deps() }).collect(),
            Err(e) if format!("{e:#}").contains("répondu 404") => vec![],
            Err(e) => {
                tracing::warn!("portail injoignable pour {name} : {e:#}");
                self.offline.set(true);
                return None;
            }
        };
        remote_cache().lock().unwrap().insert(name.to_string(), (Instant::now(), Vec::clone(&list)));
        Some(list)
    }
}

// ------------------------------------------------------------------ ensemble de mods

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub version: Version,
    pub enabled: bool,
    pub pinned: bool,
}

/// Mods voulus d'une partie, avec l'état de ses mods intégrés et la version du jeu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Set {
    pub mods: BTreeMap<String, Entry>,
    pub builtins: BTreeMap<String, bool>,
    pub game: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Change {
    pub name: String,
    pub version: String,
    pub enabled: bool,
}

/// Façon de résoudre un problème.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Action {
    /// `add`, `enable`, `set_version`, `disable` ou `dlc` (à régler sur la save).
    pub kind: &'static str,
    pub name: String,
    pub version: String,
    /// Autres mods désactivés avec celui-ci, parce qu'ils en dépendent.
    pub also: Vec<String>,
    /// Peut être appliquée sans demander (« Tout corriger ») : ni désactivation, ni mod épinglé.
    pub auto: bool,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Issue {
    /// `missing`, `disabled`, `version`, `conflict`, `found_conflict`, `dlc_required`,
    /// `dlc_conflict`, `factorio`, `game` ou `unavailable`.
    pub kind: &'static str,
    #[serde(rename = "mod")]
    pub name: String,
    pub dep: String,
    pub requirement: String,
    pub found: String,
    pub is_new: bool,
    pub actions: Vec<Action>,
}

impl Issue {
    fn key(&self) -> (&'static str, String, String) {
        (self.kind, self.name.clone(), self.dep.clone())
    }
    fn is_conflict(&self) -> bool {
        matches!(self.kind, "conflict" | "found_conflict" | "dlc_conflict")
    }
}

impl Set {
    pub fn from_list(save: &SaveRec, list: &[WantedMod], game: String) -> Set {
        // Mods intégrés : l'interface ne les envoie pas toujours, la save fait foi.
        let mut builtins: BTreeMap<String, bool> =
            save.mods.iter().filter(|m| is_builtin(&m.name, &[])).map(|m| (m.name.clone(), m.enabled)).collect();
        let mut mods = BTreeMap::new();
        for w in list {
            if is_builtin(&w.name, &[]) {
                builtins.insert(w.name.clone(), w.enabled);
            } else if let Ok(version) = w.version.parse() {
                let pinned = w.pinned.unwrap_or_else(|| save.mods.iter().any(|m| m.name == w.name && m.pinned));
                mods.insert(w.name.clone(), Entry { version, enabled: w.enabled, pinned });
            }
        }
        Set { mods, builtins, game }
    }

    fn enabled(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.mods.iter().filter(|(_, e)| e.enabled)
    }

    /// `recycler` est activé tout seul au lancement quand un DLC en a besoin : jamais un problème.
    fn builtin_on(&self, name: &str) -> bool {
        matches!(name, "base" | "core" | "recycler") || self.builtins.get(name).copied().unwrap_or(false)
    }

    fn apply(&mut self, changes: &[Change]) {
        for c in changes {
            let Ok(version) = c.version.parse() else { continue };
            let pinned = self.mods.get(&c.name).is_some_and(|e| e.pinned);
            self.mods.insert(c.name.clone(), Entry { version, enabled: c.enabled, pinned });
        }
    }

    /// Ce qui a changé par rapport à `before`.
    fn diff(&self, before: &Set) -> Vec<Change> {
        self.mods
            .iter()
            .filter(|(n, e)| before.mods.get(*n).is_none_or(|b| b.version != e.version || b.enabled != e.enabled))
            .map(|(n, e)| Change { name: n.clone(), version: e.version.to_string(), enabled: e.enabled })
            .collect()
    }
}

/// Calcul des problèmes ; les dépendances de chaque mod ne sont lues qu'une fois.
pub struct Checker<'a> {
    cat: &'a dyn Catalog,
    found: &'a [FoundIncompatibility],
    infos: RefCell<HashMap<(String, Version), Option<Rel>>>,
}

impl<'a> Checker<'a> {
    pub fn new(cat: &'a dyn Catalog, found: &'a [FoundIncompatibility]) -> Checker<'a> {
        Checker { cat, found, infos: Default::default() }
    }

    fn info(&self, name: &str, v: &Version) -> Option<Rel> {
        let k = (name.to_string(), *v);
        if let Some(r) = self.infos.borrow().get(&k) {
            return r.clone();
        }
        let r = self.cat.find(name, v);
        self.infos.borrow_mut().insert(k, r.clone());
        r
    }

    /// Le jeu et ses DLC suffisent-ils à cette version ?
    fn fits_game(&self, set: &Set, rel: &Rel) -> bool {
        let game: Option<Version> = set.game.parse().ok();
        factorio_compatible(&rel.factorio, &set.game)
            && rel.deps.iter().filter(|d| is_builtin(&d.name, &[])).all(|d| match d.kind {
                DepKind::Incompatible => !set.builtin_on(&d.name),
                k if k.is_required() => set.builtin_on(&d.name) && game.is_none_or(|g| d.matches(&g)),
                _ => true,
            })
    }

    /// Exigences des mods activés sur la version de `name`.
    fn constraints(&self, set: &Set, name: &str) -> Vec<Dependency> {
        set.enabled()
            .filter(|(n, _)| *n != name)
            .filter_map(|(n, e)| self.info(n, &e.version))
            .flat_map(|r| r.deps)
            .filter(|d| d.name == name && d.kind != DepKind::Incompatible)
            .collect()
    }

    /// Version la plus récente de `name` acceptée par le jeu et par tous les mods activés.
    fn best(&self, set: &Set, name: &str, accept: impl Fn(&Rel) -> bool) -> Option<Version> {
        let wanted = self.constraints(set, name);
        self.cat
            .all(name)
            .into_iter()
            .find(|r| self.fits_game(set, r) && wanted.iter().all(|d| d.matches(&r.version)) && accept(r))
            .map(|r| r.version)
    }

    /// Mods activés qui ne peuvent pas se charger sans `name`, directement ou non.
    fn dependents(&self, set: &Set, name: &str) -> Vec<String> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        let mut stack = vec![name.to_string()];
        while let Some(n) = stack.pop() {
            for (m, e) in set.enabled() {
                if m == name || out.contains(m) {
                    continue;
                }
                if self.info(m, &e.version).is_some_and(|r| r.deps.iter().any(|d| d.kind.is_required() && d.name == n)) {
                    out.insert(m.clone());
                    stack.push(m.clone());
                }
            }
        }
        out.into_iter().collect()
    }

    fn disable(&self, set: &Set, name: &str) -> Action {
        let also = self.dependents(set, name);
        let changes = std::iter::once(name)
            .chain(also.iter().map(String::as_str))
            .filter_map(|n| set.mods.get(n).map(|e| Change { name: n.to_string(), version: e.version.to_string(), enabled: false }))
            .collect();
        let version = set.mods.get(name).map(|e| e.version.to_string()).unwrap_or_default();
        Action { kind: "disable", name: name.to_string(), version, also, auto: false, changes }
    }

    fn change(kind: &'static str, name: &str, version: &Version, auto: bool) -> Action {
        let version = version.to_string();
        Action {
            kind,
            name: name.to_string(),
            version: version.clone(),
            also: vec![],
            auto,
            changes: vec![Change { name: name.to_string(), version, enabled: true }],
        }
    }

    /// Autre version de `name` qui convient au jeu et aux autres mods.
    fn other_version(&self, set: &Set, name: &str) -> Option<Action> {
        let e = set.mods.get(name)?;
        let v = self.best(set, name, |r| r.version != e.version)?;
        Some(Self::change("set_version", name, &v, !e.pinned))
    }

    /// Problèmes de l'ensemble. `unknown` reçoit les mods dont on ne sait rien (portail injoignable).
    pub fn issues(&self, set: &Set, unknown: &mut BTreeSet<String>) -> Vec<Issue> {
        let mut out: Vec<Issue> = Vec::new();
        let mut pairs: BTreeSet<(String, String)> = BTreeSet::new();
        let pair = |a: &str, b: &str| if a < b { (a.to_string(), b.to_string()) } else { (b.to_string(), a.to_string()) };
        let issue = |kind, name: &str, dep: &str, requirement: String, found: String, actions| Issue {
            kind,
            name: name.to_string(),
            dep: dep.to_string(),
            requirement,
            found,
            is_new: false,
            actions,
        };
        for f in self.found {
            // Valable pour les versions testées : une mise à jour a pu corriger le conflit.
            let on = |n: &str, v: &str| set.mods.get(n).is_some_and(|e| e.enabled && e.version.to_string() == v);
            if on(&f.a, &f.a_version) && on(&f.b, &f.b_version) && pairs.insert(pair(&f.a, &f.b)) {
                let actions = vec![self.disable(set, &f.a), self.disable(set, &f.b)];
                out.push(issue("found_conflict", &f.a, &f.b, String::new(), f.b_version.clone(), actions));
            }
        }
        let game: Option<Version> = set.game.parse().ok();
        for (name, e) in set.enabled() {
            let with_other = |mut rest: Vec<Action>| {
                let mut a: Vec<Action> = self.other_version(set, name).into_iter().collect();
                a.append(&mut rest);
                a
            };
            let Some(info) = self.info(name, &e.version) else {
                if self.cat.remote(name).is_some() {
                    let a = with_other(vec![self.disable(set, name)]);
                    out.push(issue("unavailable", name, "", String::new(), e.version.to_string(), a));
                } else {
                    unknown.insert(name.clone());
                }
                continue;
            };
            if !factorio_compatible(&info.factorio, &set.game) {
                let a = with_other(vec![self.disable(set, name)]);
                out.push(issue("factorio", name, "", info.factorio.clone(), set.game.clone(), a));
                continue;
            }
            for d in &info.deps {
                let requirement = format!("{} {}", d.name, d.constraint_str()).trim().to_string();
                if is_builtin(&d.name, &[]) {
                    let on = set.builtin_on(&d.name);
                    let dlc = Action { kind: "dlc", name: d.name.clone(), version: String::new(), also: vec![], auto: false, changes: vec![] };
                    if d.kind == DepKind::Incompatible && on {
                        out.push(issue("dlc_conflict", name, &d.name, requirement, String::new(), vec![self.disable(set, name), dlc]));
                    } else if d.kind.is_required() && !on {
                        out.push(issue("dlc_required", name, &d.name, requirement, String::new(), vec![dlc, self.disable(set, name)]));
                    } else if d.kind.is_required() && game.is_some_and(|g| !d.matches(&g)) {
                        let a = with_other(vec![self.disable(set, name)]);
                        out.push(issue("game", name, &d.name, requirement, set.game.clone(), a));
                    }
                    continue;
                }
                let target = set.mods.get(&d.name);
                if d.kind == DepKind::Incompatible {
                    if let Some(t) = target.filter(|t| t.enabled)
                        && pairs.insert(pair(name, &d.name))
                    {
                        let a = vec![self.disable(set, name), self.disable(set, &d.name)];
                        out.push(issue("conflict", name, &d.name, requirement, t.version.to_string(), a));
                    }
                    continue;
                }
                let on = target.filter(|t| t.enabled);
                match (target, on) {
                    // Présent et activé : même une dépendance optionnelle doit avoir la bonne version.
                    (_, Some(t)) if !d.matches(&t.version) => {
                        let mut a = Vec::new();
                        if let Some(v) = self.best(set, &d.name, |_| true) {
                            a.push(Self::change("set_version", &d.name, &v, !t.pinned));
                        }
                        if !a.iter().any(|x| x.auto) {
                            // Version imposée ailleurs ou épinglée : une autre version du demandeur peut convenir.
                            let v = self.best(set, name, |r| {
                                r.version != e.version && r.deps.iter().all(|x| x.name != d.name || (x.kind != DepKind::Incompatible && x.matches(&t.version)))
                            });
                            a.extend(v.map(|v| Self::change("set_version", name, &v, !e.pinned)));
                        }
                        a.push(self.disable(set, name));
                        out.push(issue("version", name, &d.name, requirement, t.version.to_string(), a));
                    }
                    (Some(t), None) if d.kind.is_required() => {
                        let rel = self.info(&d.name, &t.version);
                        let keeps = rel.is_some_and(|r| self.fits_game(set, &r))
                            && self.constraints(set, &d.name).iter().all(|c| c.matches(&t.version));
                        let mut a = Vec::new();
                        if keeps {
                            a.push(Self::change("enable", &d.name, &t.version, true));
                        } else if let Some(v) = self.best(set, &d.name, |_| true) {
                            a.push(Self::change("enable", &d.name, &v, !t.pinned));
                        }
                        a.push(self.disable(set, name));
                        out.push(issue("disabled", name, &d.name, requirement, t.version.to_string(), a));
                    }
                    (None, _) if d.kind.is_required() => {
                        let mut a: Vec<Action> =
                            self.best(set, &d.name, |_| true).map(|v| Self::change("add", &d.name, &v, true)).into_iter().collect();
                        a.push(self.disable(set, name));
                        out.push(issue("missing", name, &d.name, requirement, String::new(), a));
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Applique les corrections qui ne demandent aucun choix, tant qu'il en reste. `only` limite
    /// aux problèmes de ces mods et de ceux qu'on ajoute pour eux. Une correction qui créerait une
    /// nouvelle incompatibilité, ou qui ramènerait à un état déjà vu, est laissée à l'admin.
    pub fn repair(&self, set: &mut Set, mut only: Option<BTreeSet<String>>) {
        let mut skipped = BTreeSet::new();
        let mut seen: Vec<Set> = vec![set.clone()];
        let conflicts = |l: &[Issue]| l.iter().filter(|i| i.is_conflict()).count();
        let mut current = self.issues(set, &mut BTreeSet::new());
        for _ in 0..500 {
            let next = current.iter().find_map(|i| {
                if skipped.contains(&i.key()) || only.as_ref().is_some_and(|o| !o.contains(&i.name)) {
                    return None;
                }
                i.actions.iter().find(|a| a.auto).map(|a| (i.key(), a.clone()))
            });
            let Some((key, action)) = next else { return };
            let mut after = set.clone();
            after.apply(&action.changes);
            let list = self.issues(&after, &mut BTreeSet::new());
            if seen.contains(&after) || conflicts(&list) > conflicts(&current) {
                skipped.insert(key);
                continue;
            }
            if let Some(o) = &mut only {
                o.insert(action.name.clone());
            }
            seen.push(after.clone());
            *set = after;
            current = list;
        }
    }
}

// ------------------------------------------------------------------ historique

/// Nombre d'états conservés par save.
const HISTORY_LEN: usize = 10;

/// Mods d'une save avant un changement.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    /// Numéro de cet état (l'état actuel porte le numéro suivant du dernier).
    pub revision: u32,
    /// Date et auteur du changement qui a suivi.
    pub at: u64,
    pub by: Option<String>,
    pub mods: Vec<SnapshotMod>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SnapshotMod {
    pub name: String,
    pub version: String,
    pub enabled: bool,
}

fn history_path(app: &App, id: &str) -> PathBuf {
    app.save_dir(id).join("mod-history.json")
}

pub fn history(app: &App, id: &str) -> Vec<Snapshot> {
    std::fs::read(history_path(app, id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn snapshot_mods(mods: &[SaveMod]) -> Vec<SnapshotMod> {
    mods.iter()
        .filter(|m| !is_builtin(&m.name, &[]))
        .map(|m| SnapshotMod { name: m.name.clone(), version: m.wanted().to_string(), enabled: m.enabled })
        .collect()
}

/// Garde l'état précédent si la liste (hors mods intégrés) a changé.
pub fn remember(app: &App, id: &str, by: Option<&str>, before: &[SaveMod], after: &[SaveMod]) {
    let mods = snapshot_mods(before);
    if mods == snapshot_mods(after) {
        return;
    }
    let mut list = history(app, id);
    push_snapshot(&mut list, mods, by);
    let r = serde_json::to_vec(&list).map_err(anyhow::Error::from).and_then(|b| crate::state::write_atomic(&history_path(app, id), &b));
    if let Err(e) = r {
        tracing::warn!("historique des mods de {id} non enregistré : {e:#}");
    }
}

fn push_snapshot(list: &mut Vec<Snapshot>, mods: Vec<SnapshotMod>, by: Option<&str>) {
    let revision = list.last().map(|s| s.revision + 1).unwrap_or(1);
    list.push(Snapshot { revision, at: now(), by: by.map(str::to_string), mods });
    let excess = list.len().saturating_sub(HISTORY_LEN);
    list.drain(..excess);
}

// ------------------------------------------------------------------ API

pub fn routes() -> Router<App> {
    Router::new()
        .route("/saves/{id}/modcheck/plan", post(plan))
        .route("/saves/{id}/modcheck/history", get(history_get))
        .route("/saves/{id}/modcheck/pin/{name}", post(pin))
        .route("/modcheck/forget", post(forget))
}

pub fn save_of(app: &App, id: &str) -> Result<SaveRec, ApiError> {
    app.db().saves.iter().find(|s| s.id == id).cloned().ok_or_else(|| ApiError::not_found("save"))
}

#[derive(Deserialize)]
struct PlanBody {
    mods: Vec<WantedMod>,
    /// Mod à ajouter avec ses dépendances obligatoires.
    #[serde(default)]
    add: Option<WantedMod>,
    /// Dépendances optionnelles à ajouter aussi.
    #[serde(default)]
    optional: Vec<String>,
    /// Appliquer toutes les corrections sans choix (« Tout corriger »).
    #[serde(default)]
    fix: bool,
}

async fn plan(State(app): State<App>, u: User, Path(id): Path<String>, Json(b): Json<PlanBody>) -> ApiResult {
    // Un simple calcul est ouvert à tous ; ajouter ou corriger mène à une modification.
    if b.add.is_some() || b.fix {
        u.require(Role::Admin)?;
    }
    let save = save_of(&app, &id)?;
    let v = tokio::task::spawn_blocking(move || compute(&app, &save, &b)).await.map_err(|e| anyhow!("{e}"))?;
    Ok(Json(v))
}

fn compute(app: &App, save: &SaveRec, b: &PlanBody) -> Value {
    let found = app.db().found_incompatibilities.clone();
    let repo = Repo::new(app);
    let checker = Checker::new(&repo, &found);
    let game = headless::pick_installed(app, &save.game_version, save.headless_version.as_deref()).unwrap_or(save.game_version.clone());
    let start = Set::from_list(save, &b.mods, game.clone());
    let mut set = start.clone();
    let mut optional = Vec::new();
    let mut baseline = None;
    if let Some(add) = &b.add
        && let Ok(version) = add.version.parse::<Version>()
    {
        baseline = Some(start.clone());
        set.mods.insert(add.name.clone(), Entry { version, enabled: true, pinned: false });
        let mut only = BTreeSet::from([add.name.clone()]);
        for name in &b.optional {
            if let Some(v) = checker.best(&set, name, |_| true) {
                let pinned = set.mods.get(name).is_some_and(|e| e.pinned);
                set.mods.insert(name.clone(), Entry { version: v, enabled: true, pinned });
                only.insert(name.clone());
            }
        }
        optional = optional_deps(app, &repo, &start, checker.info(&add.name, &version));
        checker.repair(&mut set, Some(only));
    }
    if b.fix {
        checker.repair(&mut set, None);
    }
    // « Nouveau » : absent de la liste de départ (ajout) ou de la liste enregistrée de la save.
    let baseline = baseline.unwrap_or_else(|| {
        let saved: Vec<WantedMod> = save
            .mods
            .iter()
            .map(|m| WantedMod { name: m.name.clone(), version: m.wanted().to_string(), enabled: m.enabled, pinned: None })
            .collect();
        Set::from_list(save, &saved, game)
    });
    let mut unknown = BTreeSet::new();
    let mut issues = checker.issues(&set, &mut unknown);
    let old: BTreeSet<_> = checker.issues(&baseline, &mut BTreeSet::new()).iter().map(Issue::key).collect();
    for i in &mut issues {
        i.is_new = !old.contains(&i.key());
    }
    json!({
        "issues": issues,
        "changes": set.diff(&start),
        "optional": optional,
        "unknown": unknown,
        "offline": repo.offline.get(),
    })
}

/// Dépendances optionnelles (non cachées) d'un mod, absentes de la liste et disponibles pour ce jeu.
fn optional_deps(app: &App, repo: &Repo, set: &Set, rel: Option<Rel>) -> Vec<Value> {
    let deps: Vec<Dependency> = rel
        .map(|r| r.deps)
        .unwrap_or_default()
        .into_iter()
        .filter(|d| matches!(d.kind, DepKind::Optional | DepKind::Recommended))
        .filter(|d| !is_builtin(&d.name, &[]) && !set.mods.get(&d.name).is_some_and(|e| e.enabled))
        .collect();
    if deps.is_empty() {
        return vec![];
    }
    let names: Vec<String> = deps.iter().map(|d| d.name.clone()).collect();
    let releases = Portal::new(app.cfg.cache_dir().join("portal")).and_then(|p| p.releases_for(&names)).unwrap_or_default();
    deps.iter()
        .filter_map(|d| {
            let published = releases.get(&d.name).into_iter().flatten().map(|r| (r.ver(), r.factorio()));
            let v = published
                .chain(repo.local(&d.name).into_iter().map(|r| (r.version, r.factorio)))
                .filter(|(v, factorio)| factorio_compatible(factorio, &set.game) && d.matches(v))
                .map(|(v, _)| v)
                .max()?;
            Some(json!({ "name": d.name, "version": v.to_string(), "recommended": d.kind == DepKind::Recommended }))
        })
        .collect()
}

async fn history_get(State(app): State<App>, _u: User, Path(id): Path<String>) -> ApiResult {
    save_of(&app, &id)?;
    Ok(Json(json!({ "history": history(&app, &id) })))
}

#[derive(Deserialize)]
struct PinBody {
    pinned: bool,
}

/// Épingle un mod : ses mises à jour ne sont plus cochées d'office. Ne change rien à la partie.
async fn pin(State(app): State<App>, u: User, Path((id, name)): Path<(String, String)>, Json(b): Json<PinBody>) -> ApiResult {
    u.require(Role::Admin)?;
    let save = app.update(|db| {
        let s = db.saves.iter_mut().find(|s| s.id == id)?;
        let m = s.mods.iter_mut().find(|m| m.name == name && !is_builtin(&m.name, &[]))?;
        m.pinned = b.pinned;
        Some(s.name.clone())
    })?;
    let save = save.ok_or_else(|| ApiError::not_found("mod"))?;
    let what = if b.pinned { "épinglé" } else { "désépinglé" };
    app.audit(Some(&u.0.username), "pack.change", save, json!({ "changes": format!("{name} {what}") }));
    Ok(Json(json!({ "pinned": b.pinned })))
}

#[derive(Deserialize)]
struct ForgetBody {
    a: String,
    b: String,
}

/// Oublie une incompatibilité découverte par un test de chargement.
async fn forget(State(app): State<App>, u: User, Json(b): Json<ForgetBody>) -> ApiResult {
    u.require(Role::Admin)?;
    app.update(|db| db.found_incompatibilities.retain(|f| !((f.a == b.a && f.b == b.b) || (f.a == b.b && f.b == b.a))))?;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        mods: HashMap<String, Vec<Rel>>,
        offline: bool,
    }

    impl Fake {
        fn with(mut self, name: &str, version: &str, factorio: &str, deps: &[&str]) -> Fake {
            self.mods.entry(name.into()).or_default().push(Rel {
                version: version.parse().unwrap(),
                factorio: factorio.into(),
                deps: deps.iter().filter_map(|d| Dependency::parse(d)).collect(),
            });
            self
        }
    }

    impl Catalog for Fake {
        fn local(&self, _: &str) -> Vec<Rel> {
            vec![]
        }
        fn remote(&self, name: &str) -> Option<Vec<Rel>> {
            (!self.offline).then(|| self.mods.get(name).cloned().unwrap_or_default())
        }
    }

    fn set(mods: &[(&str, &str)]) -> Set {
        Set {
            mods: mods
                .iter()
                .map(|(n, v)| (n.to_string(), Entry { version: v.parse().unwrap(), enabled: true, pinned: false }))
                .collect(),
            builtins: BTreeMap::from([("base".into(), true), ("space-age".into(), false)]),
            game: "2.1.25".into(),
        }
    }

    fn kinds(c: &Checker, s: &Set) -> Vec<&'static str> {
        c.issues(s, &mut BTreeSet::new()).iter().map(|i| i.kind).collect()
    }

    #[test]
    fn repair_adds_dependencies_recursively() {
        let cat = Fake::default()
            .with("a", "1.0.0", "2.1", &["base >= 2.1", "lib >= 0.2"])
            .with("lib", "0.3.0", "2.0", &["base"]) // autre Factorio : jamais choisie
            .with("lib", "0.2.5", "2.1", &["base", "deep"])
            .with("lib", "0.1.0", "2.1", &["base"])
            .with("deep", "1.0.0", "2.1", &["base"]);
        let c = Checker::new(&cat, &[]);
        let mut s = set(&[("a", "1.0.0")]);
        assert_eq!(kinds(&c, &s), ["missing"]);
        let before = s.clone();
        c.repair(&mut s, None);
        assert!(kinds(&c, &s).is_empty());
        let got: Vec<String> = s.diff(&before).iter().map(|c| format!("{} {}", c.name, c.version)).collect();
        assert_eq!(got, ["deep 1.0.0", "lib 0.2.5"]);
    }

    #[test]
    fn incompatibility_asks_and_tells_consequences() {
        let cat = Fake::default()
            .with("a", "1.0.0", "2.1", &["base", "! b"])
            .with("b", "1.0.0", "2.1", &["base", "! a"])
            .with("uses-b", "1.0.0", "2.1", &["b"])
            .with("uses-uses-b", "1.0.0", "2.1", &["uses-b"]);
        let c = Checker::new(&cat, &[]);
        let mut s = set(&[("a", "1.0.0"), ("b", "1.0.0"), ("uses-b", "1.0.0"), ("uses-uses-b", "1.0.0")]);
        let l = c.issues(&s, &mut BTreeSet::new());
        assert_eq!(l.len(), 1, "une seule entrée par paire");
        assert_eq!(l[0].actions[0].name, "a");
        assert!(l[0].actions[0].also.is_empty());
        assert_eq!(l[0].actions[1].also, ["uses-b", "uses-uses-b"]);
        let before = s.clone();
        c.repair(&mut s, None);
        assert_eq!(s, before, "rien n'est désactivé sans demander");
        s.apply(&l[0].actions[1].changes);
        assert!(kinds(&c, &s).is_empty());
    }

    #[test]
    fn pinned_version_is_kept() {
        let cat = Fake::default()
            .with("lib", "2.0.0", "2.1", &["base"])
            .with("lib", "1.0.0", "2.1", &["base"])
            .with("a", "2.0.0", "2.1", &["lib >= 2.0"])
            .with("a", "1.0.0", "2.1", &["lib >= 1.0"]);
        let c = Checker::new(&cat, &[]);
        let mut s = set(&[("a", "2.0.0"), ("lib", "1.0.0")]);
        c.repair(&mut s, None);
        assert_eq!(s.mods["lib"].version, Version(2, 0, 0));
        // Épinglé : c'est l'autre mod qui change de version.
        let mut s = set(&[("a", "2.0.0"), ("lib", "1.0.0")]);
        s.mods.get_mut("lib").unwrap().pinned = true;
        c.repair(&mut s, None);
        assert_eq!(s.mods["lib"].version, Version(1, 0, 0));
        assert_eq!(s.mods["a"].version, Version(1, 0, 0));
        // Les deux épinglés : au choix de l'admin.
        let mut s = set(&[("a", "2.0.0"), ("lib", "1.0.0")]);
        s.mods.values_mut().for_each(|e| e.pinned = true);
        let before = s.clone();
        c.repair(&mut s, None);
        assert_eq!(s, before);
        assert_eq!(kinds(&c, &s), ["version"]);
    }

    #[test]
    fn repair_never_creates_a_conflict_nor_loops() {
        let cat = Fake::default()
            .with("a", "1.0.0", "2.1", &["lib"])
            .with("lib", "1.0.0", "2.1", &["base"])
            .with("enemy", "1.0.0", "2.1", &["! lib"])
            // Exigences contradictoires : aucune version de x ne convient.
            .with("p", "1.0.0", "2.1", &["x >= 2.0"])
            .with("q", "1.0.0", "2.1", &["x < 2.0"])
            .with("x", "1.0.0", "2.1", &["base"])
            .with("x", "2.0.0", "2.1", &["base"]);
        let c = Checker::new(&cat, &[]);
        let mut s = set(&[("a", "1.0.0"), ("enemy", "1.0.0"), ("p", "1.0.0"), ("q", "1.0.0"), ("x", "1.0.0")]);
        let before = s.clone();
        c.repair(&mut s, None);
        assert_eq!(s, before);
        assert_eq!(kinds(&c, &s), ["missing", "version"]);
    }

    #[test]
    fn game_dlc_and_unavailable() {
        let cat = Fake::default()
            .with("old", "1.0.0", "2.0", &["base"])
            .with("old", "1.1.0", "2.1", &["base"])
            .with("space", "1.0.0", "2.1", &["space-age"])
            .with("future", "1.0.0", "2.1", &["base >= 2.1.99"])
            .with("gone", "1.0.5", "2.1", &["base"]);
        let c = Checker::new(&cat, &[]);
        let mut s = set(&[("old", "1.0.0"), ("space", "1.0.0"), ("future", "1.0.0"), ("gone", "1.0.0")]);
        assert_eq!(kinds(&c, &s), ["game", "unavailable", "factorio", "dlc_required"]);
        c.repair(&mut s, None);
        assert_eq!(kinds(&c, &s), ["game", "dlc_required"]);
        assert_eq!(s.mods["old"].version, Version(1, 1, 0));
        assert_eq!(s.mods["gone"].version, Version(1, 0, 5));
    }

    #[test]
    fn optional_dependency_must_match_when_present() {
        let cat = Fake::default().with("a", "1.0.0", "2.1", &["? lib >= 2.0", "? absent"]).with("lib", "1.0.0", "2.1", &["base"]);
        let c = Checker::new(&cat, &[]);
        assert_eq!(kinds(&c, &set(&[("a", "1.0.0"), ("lib", "1.0.0")])), ["version"]);
        assert!(kinds(&c, &set(&[("a", "1.0.0")])).is_empty());
    }

    #[test]
    fn offline_portal_is_not_a_problem() {
        let cat = Fake { offline: true, ..Default::default() };
        let mut unknown = BTreeSet::new();
        assert!(Checker::new(&cat, &[]).issues(&set(&[("a", "1.0.0")]), &mut unknown).is_empty());
        assert_eq!(unknown, BTreeSet::from(["a".to_string()]));
    }

    #[test]
    fn found_conflict_only_for_tested_versions() {
        let cat = Fake::default().with("a", "1.0.0", "2.1", &[]).with("b", "1.0.0", "2.1", &[]).with("b", "1.1.0", "2.1", &[]);
        let found = [FoundIncompatibility { a: "a".into(), a_version: "1.0.0".into(), b: "b".into(), b_version: "1.0.0".into(), at: 0 }];
        let c = Checker::new(&cat, &found);
        assert_eq!(kinds(&c, &set(&[("a", "1.0.0"), ("b", "1.0.0")])), ["found_conflict"]);
        assert!(kinds(&c, &set(&[("a", "1.0.0"), ("b", "1.1.0")])).is_empty());
    }

    #[test]
    fn history_keeps_ten_numbered_states() {
        let mut l = Vec::new();
        for _ in 0..13 {
            push_snapshot(&mut l, vec![], Some("bob"));
        }
        assert_eq!(l.len(), HISTORY_LEN);
        assert_eq!((l[0].revision, l[9].revision), (4, 13));
    }
}
