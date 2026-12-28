//! Fond de carte d'une save : une copie récente est ouverte dans un Factorio à part, où un petit mod
//! (`worldmap.lua`) lit les couleurs de carte de chaque surface. Les images sont ensuite découpées en
//! carrés de 256 pixels, à plusieurs échelles. Ni la partie ni sa save ne sont touchées, et tout le
//! terrain généré est dessiné, exploré ou non.

use anyhow::{Context, Result, anyhow, bail};
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io::BufRead;

use crate::api::{ApiError, ApiResult, User};
use crate::jobs::JobStatus;
use crate::state::{App, SaveRec, now};
use crate::{bench, headless, icons, modinfo, modtest, saves, surfaces};

const LUA: &str = include_str!("worldmap.lua");
const ICONS_LUA: &str = include_str!("worldmap-icons.lua");
/// Côté d'une image, en pixels ; 1 pixel = 1 case à l'échelle 0, 2 cases à l'échelle 1…
const SIDE: usize = 256;
const MAX_LEVEL: usize = 8;
/// Dessin automatique : délai minimal entre deux, et part maximale du temps passée à dessiner.
const AUTO_EVERY_S: u64 = 300;
const AUTO_SHARE: u64 = 20;
/// Rythme quand personne ne regarde la page.
const KEEP_EVERY_S: u64 = 900;
/// Avant de retenter après un échec en fond, ou des images indisponibles.
const RETRY_S: u64 = 6 * 3600;
/// Mémoire libre minimale pour ouvrir un second Factorio en fond.
const MIN_FREE: u64 = 1 << 30;
/// À augmenter quand le dessin change : les cartes plus anciennes sont refaites.
const FORMAT: u32 = 3;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Surface {
    pub id: u32,
    pub name: String,
    /// « planet », « platform » ou « other ».
    pub kind: String,
    /// Trop grande : seules les zones les plus proches du centre sont dessinées.
    #[serde(default)]
    pub truncated: bool,
    /// Nom à traduire, tel que le jeu le donne.
    #[serde(default, skip_serializing)]
    pub title: Value,
    /// Nom affiché, par langue ; absent : seul le nom technique est connu.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// Titre du mod qui a créé la surface, s'il est connu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Limites en cases : x0, y0, x1, y1 (exclus).
    #[serde(default)]
    pub bounds: [i32; 4],
    /// Images de chaque échelle : « x_y » → empreinte du contenu.
    #[serde(default)]
    pub levels: Vec<BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Map {
    pub at: u64,
    pub game: String,
    pub file: String,
    pub file_at: u64,
    /// Durée du dessin, en secondes.
    pub took: u64,
    pub surfaces: Vec<Surface>,
    /// Icônes citées dans les noms : « item/iron-plate » → fichier.
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
    /// Icônes du jeu manquantes : voir `icons::Built`.
    #[serde(default)]
    pub icons_issue: String,
    #[serde(default)]
    pub format: u32,
}

type Image = Vec<[u8; 4]>;

/// Une surface en cours de lecture.
#[derive(Default)]
struct Canvas {
    images: HashMap<(i32, i32), Image>,
    neutral: Vec<(u16, i32, i32, i32, i32)>,
    built: Vec<(u16, i32, i32, i32, i32)>,
    bounds: Option<[i32; 4]>,
}

impl Canvas {
    fn pixel(&mut self, x: i32, y: i32) -> Option<&mut [u8; 4]> {
        let s = SIDE as i32;
        let image = self.images.get_mut(&(x.div_euclid(s), y.div_euclid(s)))?;
        Some(&mut image[(y.rem_euclid(s) * s + x.rem_euclid(s)) as usize])
    }

    fn chunk(&mut self, cx: i32, cy: i32, runs: &[u8], palette: &[[u8; 4]]) -> Option<()> {
        let (x0, y0) = (cx.checked_mul(32)?, cy.checked_mul(32)?);
        let s = SIDE as i32;
        let image = self.images.entry((x0.div_euclid(s), y0.div_euclid(s))).or_insert_with(|| vec![[0; 4]; SIDE * SIDE]);
        let origin = (y0.rem_euclid(s) * s + x0.rem_euclid(s)) as usize;
        let mut i = 0;
        for run in runs.chunks_exact(3) {
            let color = palette.get((run[0].checked_sub(35)? as usize) * 90 + run[1].checked_sub(35)? as usize)?;
            for _ in 0..run[2].checked_sub(34)? {
                if i >= 1024 {
                    return None;
                }
                image[origin + (i / 32) * SIDE + i % 32] = [color[0], color[1], color[2], 255];
                i += 1;
            }
        }
        let b = self.bounds.get_or_insert([x0, y0, x0 + 32, y0 + 32]);
        *b = [b[0].min(x0), b[1].min(y0), b[2].max(x0 + 32), b[3].max(y0 + 32)];
        (i == 1024).then_some(())
    }

    /// Pose les entités sur le sol ; ce qui déborde sur une zone inexplorée est ignoré.
    fn entities(&mut self, palette: &[[u8; 4]]) {
        for (color, x, y, w, h) in std::mem::take(&mut self.neutral).into_iter().chain(std::mem::take(&mut self.built)) {
            let Some(&[r, g, b, a]) = palette.get(color as usize) else { continue };
            for py in y..y.saturating_add(h.min(64)) {
                for px in x..x.saturating_add(w.min(64)) {
                    if let Some(p) = self.pixel(px, py).filter(|p| p[3] > 0) {
                        let mix = |new: u8, old: u8| ((new as u32 * a as u32 + old as u32 * (255 - a as u32)) / 255) as u8;
                        *p = [mix(r, p[0]), mix(g, p[1]), mix(b, p[2]), 255];
                    }
                }
            }
        }
    }
}

/// Échelle suivante : quatre images en une, chaque pixel étant la moyenne des pixels explorés.
fn halve(images: &HashMap<(i32, i32), Image>) -> HashMap<(i32, i32), Image> {
    let mut out: HashMap<(i32, i32), Image> = HashMap::new();
    let half = SIDE / 2;
    for (&(x, y), image) in images {
        let target = out.entry((x.div_euclid(2), y.div_euclid(2))).or_insert_with(|| vec![[0; 4]; SIDE * SIDE]);
        let (ox, oy) = (x.rem_euclid(2) as usize * half, y.rem_euclid(2) as usize * half);
        for py in 0..half {
            for px in 0..half {
                let (mut sum, mut n) = ([0u32; 3], 0);
                for i in [0, 1, SIDE, SIDE + 1] {
                    let p = image[py * 2 * SIDE + px * 2 + i];
                    if p[3] > 0 {
                        n += 1;
                        (0..3).for_each(|k| sum[k] += p[k] as u32);
                    }
                }
                if n > 0 {
                    target[(oy + py) * SIDE + ox + px] = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255];
                }
            }
        }
    }
    out
}

fn encode(image: &Image) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, SIDE as u32, SIDE as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(image.as_flattened())?;
    Ok(out)
}

/// Écrit les images d'une surface terminée.
fn finish(mut canvas: Canvas, mut info: Surface, palette: &[[u8; 4]], dir: &std::path::Path) -> Result<Option<Surface>> {
    let Some(bounds) = canvas.bounds else { return Ok(None) };
    canvas.entities(palette);
    info.bounds = bounds;
    let mut images = canvas.images;
    loop {
        let level = info.levels.len();
        let folder = dir.join(info.id.to_string()).join(level.to_string());
        std::fs::create_dir_all(&folder)?;
        let mut names = BTreeMap::new();
        for ((x, y), image) in &images {
            let bytes = encode(image)?;
            use sha1::Digest;
            let name = format!("{x}_{y}");
            std::fs::write(folder.join(format!("{name}.png")), &bytes)?;
            names.insert(name, hex::encode(&sha1::Sha1::digest(&bytes)[..6]));
        }
        info.levels.push(names);
        if images.len() <= 4 || level >= MAX_LEVEL {
            return Ok(Some(info));
        }
        images = halve(&images);
    }
}

/// Dessine tout ce que le mod a écrit.
fn draw(input: impl BufRead, dir: &std::path::Path) -> Result<Vec<Surface>> {
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut current: Option<(Canvas, Surface)> = None;
    let mut out = Vec::new();
    for line in input.lines() {
        let line = line?;
        let (kind, rest) = line.split_once(' ').ok_or_else(|| anyhow!("ligne de carte illisible"))?;
        match (kind, &mut current) {
            ("P", _) => {
                let c: Vec<u8> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
                palette.push(c.try_into().map_err(|_| anyhow!("couleur illisible"))?);
            }
            ("S", _) => {
                if let Some((canvas, info)) = current.take() {
                    out.extend(finish(canvas, info, &palette, dir)?);
                }
                current = Some((Canvas::default(), serde_json::from_str(rest).context("surface illisible")?));
            }
            ("C", Some((canvas, _))) => {
                let mut p = rest.splitn(3, ' ');
                let mut int = || p.next()?.parse::<i32>().ok();
                let (x, y) = (int(), int());
                x.zip(y).zip(p.next()).and_then(|((x, y), runs)| canvas.chunk(x, y, runs.as_bytes(), &palette)).ok_or_else(|| anyhow!("zone de carte illisible"))?;
            }
            ("N" | "E", Some((canvas, _))) => {
                let list = if kind == "N" { &mut canvas.neutral } else { &mut canvas.built };
                for e in rest.split_terminator(';') {
                    let v: Vec<i32> = e.split(',').filter_map(|n| n.parse().ok()).collect();
                    if let [c, x, y, w, h] = v[..] {
                        list.push((c as u16, x, y, w, h));
                    }
                }
            }
            _ => bail!("ligne de carte inattendue"),
        }
    }
    if let Some((canvas, info)) = current {
        out.extend(finish(canvas, info, &palette, dir)?);
    }
    let rank = |s: &Surface| ["planet", "platform"].iter().position(|k| *k == s.kind).unwrap_or(2);
    out.sort_by_key(|s| (rank(s), s.id));
    Ok(out)
}

fn dir(app: &App, id: &str) -> std::path::PathBuf {
    app.save_dir(id).join("map")
}

/// Compte factorio.com relié au serveur.
fn account(app: &App) -> Option<(String, String)> {
    let s = &app.db().settings;
    (!s.factorio_username.is_empty() && !s.factorio_token.is_empty()).then(|| (s.factorio_username.clone(), s.factorio_token.clone()))
}

fn load(app: &App, id: &str) -> Option<Map> {
    serde_json::from_slice(&std::fs::read(dir(app, id).join("map.json")).ok()?).ok()
}

fn run(app: &App, save: &SaveRec, version: &str, job: u64) -> Result<()> {
    let step = |p: Option<f32>, m: &str| app.jobs.progress(job, p, m.to_string());
    if headless::executable(app, version).is_none() {
        headless::install(app, version, |p, m| step(p, &m))?;
    }
    let exe = headless::executable(app, version).ok_or_else(|| anyhow!("Factorio {version} n'est pas installé"))?;
    step(None, "En attente de la fin d'un test");
    let _turn = modtest::turn();
    let started = std::time::Instant::now();
    let work = app.cfg.cache_dir().join("map").join(&save.id);
    let _ = std::fs::remove_dir_all(&work);
    let result = (|| {
        std::fs::create_dir_all(&work)?;
        let copy = work.join("map.zip");
        let (file, file_at) = saves::copy_newest(app, &save.id, &copy)?;
        let copy = copy.to_string_lossy().to_string();
        let input = modtest::of_save(app, save, version);
        let (mods_dir, config, _) = modinfo::prepare_work(app, &input, &work, &["fmm-map"])?;
        if input.settings.is_none() {
            // Save jamais lancée ici : ses réglages de mods sont dans son fichier.
            let (ok, last) = modinfo::run_factorio(&exe, &work, &mods_dir, &config, &["--sync-mods", &copy], &|m| step(None, &m))?;
            if !ok {
                bail!("lecture des réglages de mods : {last}");
            }
            // --sync-mods réécrit la liste d'après la save, sans notre mod.
            modinfo::prepare_work(app, &input, &work, &["fmm-map"])?;
        }
        let ours = mods_dir.join("fmm-map_1.0.0");
        std::fs::create_dir_all(&ours)?;
        // Après tous les autres, pour lire les icônes définitives.
        let mods = icons::mods_in(&mods_dir);
        let after: Vec<String> = mods.keys().map(|n| format!("(?) {n}")).collect();
        let info = json!({ "name": "fmm-map", "version": "1.0.0", "title": "fmm-map", "author": "fmm", "factorio_version": crate::state::branch_of(version), "dependencies": after });
        std::fs::write(ours.join("info.json"), info.to_string())?;
        std::fs::write(ours.join("control.lua"), LUA)?;
        std::fs::write(ours.join("data-final-fixes.lua"), ICONS_LUA)?;
        let settings = work.join("server-settings.json");
        let quiet = json!({ "name": "map", "description": "", "tags": [], "visibility": { "public": false, "lan": false }, "require_user_verification": false, "autosave_interval": 0 });
        std::fs::write(&settings, quiet.to_string())?;
        let settings = settings.to_string_lossy().to_string();

        let mut done = false;
        let mut specs = icons::Specs::default();
        let args = ["--start-server", copy.as_str(), "--server-settings", settings.as_str(), "--bind", "127.0.0.1", "--port", "0"];
        let (_, last) = modinfo::run_lines(&exe, &work, &mods_dir, &config, &args, &|m| step(None, &m), &mut |line| {
            if specs.take(line) {
                return true;
            }
            let Some((_, m)) = line.split_once(": fmm-map ").filter(|_| !done) else { return done };
            done = m.trim() == "fini";
            if let Ok(p) = m.trim().parse::<f32>() {
                step(Some(p / 100.0), "Lecture de la carte");
            }
            true
        })?;
        // Le mod arrête le jeu lui-même une fois la lecture finie : seul « fini » compte.
        if !done {
            bail!("la lecture de la carte a échoué : {last}");
        }
        step(None, "Dessin des images");
        let fresh = app.save_dir(&save.id).join("map.new");
        let _ = std::fs::remove_dir_all(&fresh);
        std::fs::create_dir_all(&fresh)?;
        let data = std::fs::File::open(work.join("script-output/fmm-map.txt")).context("résultat absent")?;
        let mut surfaces = draw(std::io::BufReader::new(data), &fresh).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&fresh);
        })?;
        step(None, "Lecture des icônes");
        surfaces::describe(&mut surfaces, &specs, &mods, &saves::data_dir(&exe));
        let wanted = surfaces
            .iter()
            .flat_map(|s| match s.kind.as_str() {
                "planet" => vec![format!("planet/{}", s.name)],
                "platform" => icons::keys(&s.name),
                _ => s.labels.values().flat_map(|l| icons::keys(l)).collect(),
            })
            .collect();
        let origin = icons::Origin { mods, data: saves::data_dir(&exe), cache: app.cfg.cache_dir().join("icons"), version: version.into(), account: account(app) };
        let built = icons::build(&specs, &wanted, origin, &fresh.join("icons"))?;
        let map = Map { at: now(), game: version.into(), file, file_at, took: started.elapsed().as_secs(), surfaces, icons: built.icons, icons_issue: built.issue, format: FORMAT };
        std::fs::write(fresh.join("map.json"), serde_json::to_vec(&map)?)?;
        let target = dir(app, &save.id);
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(&fresh, &target).context("remplacement de la carte")
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

// ------------------------------------------------------------------ API

pub fn routes() -> Router<App> {
    Router::new().route("/saves/{id}/map", get(status).post(start).put(configure)).route("/saves/{id}/map/icons/{file}", get(icon)).route("/saves/{id}/map/{surface}/{level}/{tile}", get(tile))
}

/// Rythme des dessins automatiques.
#[derive(Clone, Copy)]
struct Pace {
    every: u64,
    after_failure: u64,
}
/// Page ouverte, puis en fond.
const WATCHED: Pace = Pace { every: AUTO_EVERY_S, after_failure: AUTO_EVERY_S };
const KEPT: Pace = Pace { every: KEEP_EVERY_S, after_failure: RETRY_S };

/// La carte est dépassée (partie avancée, dessin d'une ancienne version, images enfin accessibles)
/// et le dernier dessin est assez ancien pour en refaire un.
fn due(map: Option<&Map>, newest: Option<u64>, failed: Option<u64>, now: u64, linked: bool, pace: Pace) -> bool {
    let Some(newest) = newest else { return false };
    if failed.is_some_and(|t| now < t + pace.after_failure) {
        return false;
    }
    let Some(m) = map.filter(|m| m.format == FORMAT) else { return true };
    let icons = match m.icons_issue.as_str() {
        "account" => linked,
        "offline" => now >= m.at + RETRY_S,
        _ => false,
    };
    (newest != m.file_at || icons) && now >= m.at + pace.every.max(m.took * AUTO_SHARE)
}

fn wanted_now(app: &App, save: &SaveRec, map: Option<&Map>, pace: Pace) -> bool {
    let failed = app.jobs.list().into_iter().find(|j| j.kind == "map" && j.target == save.id).filter(|j| j.status == JobStatus::Error).and_then(|j| j.finished_at);
    save.ready() && !save.creating && due(map, saves::newest_copy(app, &save.id).map(|c| c.2), failed, now(), account(app).is_some(), pace)
}

fn launch(app: &App, save: SaveRec, version: String, auto: bool) -> (u64, bool) {
    let (job, fresh) = app.jobs.start_once("map", format!("Carte de « {} »", save.name), &save.id);
    if fresh {
        let app = app.clone();
        tokio::task::spawn_blocking(move || {
            let out = run(&app, &save, &version, job);
            app.jobs.finish(job, &out);
            if auto && out.is_ok() {
                app.jobs.forget(job);
            }
        });
    }
    (job, fresh)
}

/// Garde à jour, en fond, les cartes déjà dessinées une fois. Une seule à la fois, et jamais si la
/// mémoire libre ne suffit pas à ouvrir la partie une seconde fois.
pub fn spawn_keeper(app: App) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            tick.tick().await;
            if app.jobs.running("map") {
                continue;
            }
            let a = app.clone();
            let next = tokio::task::spawn_blocking(move || {
                let list: Vec<SaveRec> = a.db().saves.iter().filter(|s| !s.map_manual).cloned().collect();
                list.into_iter().find_map(|s| {
                    let map = load(&a, &s.id)?;
                    let active = a.game.state().save_id.as_deref() == Some(s.id.as_str());
                    let used = crate::game::pid(&a).filter(|_| active).and_then(crate::game::proc_stats).map_or(0, |p| p.1);
                    let version = wanted_now(&a, &s, Some(&map), KEPT).then(|| bench::version_for(&a, &s).ok()).flatten()?;
                    // Rien ne presse : pas de téléchargement de Factorio pour cela.
                    let room = crate::game::free_memory() > MIN_FREE.max(used + used / 4);
                    (room && headless::executable(&a, &version).is_some()).then_some((s, version))
                })
            });
            if let Ok(Some((save, version))) = next.await {
                launch(&app, save, version, true);
            }
        }
    });
}

#[derive(Deserialize)]
struct Configure {
    background: bool,
}

async fn configure(State(app): State<App>, u: User, Path(id): Path<String>, Json(req): Json<Configure>) -> ApiResult {
    u.require(crate::state::Role::Admin)?;
    crate::modcheck::save_of(&app, &id)?;
    app.update(|db| {
        if let Some(s) = db.saves.iter_mut().find(|s| s.id == id) {
            s.map_manual = !req.background;
        }
    })?;
    app.audit(Some(&u.0.username), "save.map_background", &id, json!({ "background": req.background }));
    Ok(Json(json!({})))
}

#[derive(Default, Deserialize)]
struct Start {
    /// Demande de la page ouverte : ignorée si la carte est assez récente.
    #[serde(default)]
    auto: bool,
}

async fn start(State(app): State<App>, u: User, Path(id): Path<String>, Json(req): Json<Start>) -> ApiResult {
    let save = crate::modcheck::save_of(&app, &id)?;
    if req.auto && !wanted_now(&app, &save, load(&app, &id).as_ref(), WATCHED) {
        return Ok(Json(json!({ "job": null })));
    }
    let version = bench::version_for(&app, &save)?;
    let name = save.name.clone();
    let (job, fresh) = launch(&app, save, version, req.auto);
    if fresh && !req.auto {
        app.audit(Some(&u.0.username), "save.map", &name, json!({}));
    }
    Ok(Json(json!({ "job": job })))
}

async fn status(State(app): State<App>, _u: User, Path(id): Path<String>) -> ApiResult {
    let save = crate::modcheck::save_of(&app, &id)?;
    let job = app.jobs.list().into_iter().find(|j| j.kind == "map" && j.target == id);
    let is = |s: JobStatus| job.as_ref().is_some_and(|j| j.status == s);
    let message = job.as_ref().map(|j| j.message.clone()).unwrap_or_default();
    Ok(Json(json!({
        "running": is(JobStatus::Running),
        "progress": job.as_ref().filter(|j| j.status == JobStatus::Running).and_then(|j| j.progress),
        "error": if is(JobStatus::Error) { json!(message) } else { Value::Null },
        "message": message,
        "map": load(&app, &id),
        "background": !save.map_manual,
    })))
}

async fn icon(State(app): State<App>, _u: User, Path((id, file)): Path<(String, String)>) -> ApiResult<Response> {
    crate::modcheck::save_of(&app, &id)?;
    let hash = file.strip_suffix(".png").filter(|h| !h.is_empty() && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(|| ApiError::not_found("image"))?;
    picture(dir(&app, &id).join(format!("icons/{hash}.png"))).await
}

/// Une image ; son adresse porte l'empreinte du contenu, le navigateur peut donc la garder.
async fn tile(State(app): State<App>, _u: User, Path((id, surface, level, tile)): Path<(String, u32, u8, String)>) -> ApiResult<Response> {
    crate::modcheck::save_of(&app, &id)?;
    let (x, y) = tile.strip_suffix(".png").and_then(|t| t.split_once('_')).and_then(|(x, y)| Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))).ok_or_else(|| ApiError::not_found("image"))?;
    picture(dir(&app, &id).join(format!("{surface}/{level}/{x}_{y}.png"))).await
}

async fn picture(path: std::path::PathBuf) -> ApiResult<Response> {
    let bytes = tokio::fs::read(path).await.map_err(|_| ApiError::not_found("image"))?;
    Ok(([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable")], bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zone d'une seule couleur : 1024 = 11 × 90 + 34.
    fn plain(x: i32, y: i32, color: u8) -> String {
        let c = (35 + color) as char;
        format!("C {x} {y} {}#{c}{}\n", format!("#{c}|").repeat(11), 68 as char)
    }

    #[test]
    fn draws_tiles_and_entities() {
        let dir = std::env::temp_dir().join(format!("fmm-map-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let text = ["P 10 20 30 255\nP 200 100 0 255\nP 110 120 130 127\n", "S {\"id\":2,\"name\":\"x\",\"kind\":\"platform\"}\n", &plain(0, 0, 0), "S {\"id\":1,\"name\":\"nauvis\",\"kind\":\"planet\"}\n", &plain(-1, -1, 0), &plain(8, 0, 1), "N 2,-2,-2,1,1;\nE 1,-1,-1,3,1;\n", "S {\"id\":3,\"name\":\"vide\",\"kind\":\"planet\"}\n"].concat();
        let out = draw(text.as_bytes(), &dir).unwrap();
        // La planète passe devant la plateforme ; une surface sans zone disparaît.
        assert_eq!(out.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(out[0].bounds, [-32, -32, 288, 32]);
        assert_eq!(out[0].levels[0].keys().collect::<Vec<_>>(), ["-1_-1", "1_0"]);
        assert_eq!(out[0].levels.len(), 1);
        let wide = HashMap::from([((-1, 0), vec![[10, 20, 30, 255]; SIDE * SIDE]), ((0, 0), vec![[0; 4]; SIDE * SIDE])]);
        let half = halve(&wide);
        assert_eq!((half[&(-1, 0)][SIDE - 1], half[&(-1, 0)][0], half[&(0, 0)][0]), ([10, 20, 30, 255], [0; 4], [0; 4]));
        let read = |p: &str| {
            let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join(p)).unwrap())).read_info().unwrap();
            let mut b = vec![0; r.output_buffer_size().unwrap()];
            r.next_frame(&mut b).unwrap();
            b
        };
        let b = read("1/0/-1_-1.png");
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&b[(y * SIDE + x) * 4..][..4]).unwrap();
        assert_eq!((at(0, 0), at(224, 224), at(255, 255)), ([0; 4], [10, 20, 30, 255], [200, 100, 0, 255]));
        assert_eq!(at(254, 254), [59, 69, 79, 255]);
        assert!(draw("C 0 0 ###\n".as_bytes(), &dir).is_err());
        assert!(draw("P 1 2 3 4\nS {\"id\":1,\"name\":\"\",\"kind\":\"\"}\nC 0 0 ##$\n".as_bytes(), &dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn redraws_only_when_useful() {
        let m = Map { at: 1000, file_at: 900, took: 60, format: FORMAT, ..Default::default() };
        let page = |m: Option<&Map>, newest, failed, now| due(m, newest, failed, now, false, WATCHED);
        assert!(page(None, Some(1), None, 0) && !page(None, None, None, 0));
        assert!(!page(Some(&m), Some(900), None, 99_999));
        assert!(!page(Some(&m), Some(950), None, 2100) && page(Some(&m), Some(950), None, 2200));
        assert!(!page(None, Some(1), Some(100), 200));
        // En fond : plus rare, et bien plus patient après un échec.
        let kept = Map { took: 1, ..m.clone() };
        assert!(!due(Some(&kept), Some(950), None, 1899, false, KEPT) && due(Some(&kept), Some(950), None, 1900, false, KEPT));
        assert!(!due(Some(&kept), Some(950), Some(1000), 9000, false, KEPT));
        // Même partie : refaite si le dessin a changé, si un compte vient d'être relié, ou après une panne.
        assert!(page(Some(&Map { format: 0, ..m.clone() }), Some(900), None, 1001));
        let no_account = Map { icons_issue: "account".into(), ..m.clone() };
        assert!(!due(Some(&no_account), Some(900), None, 99_999, false, WATCHED) && due(Some(&no_account), Some(900), None, 99_999, true, WATCHED));
        let offline = Map { icons_issue: "offline".into(), ..m };
        assert!(!page(Some(&offline), Some(900), None, 9000) && page(Some(&offline), Some(900), None, 1000 + RETRY_S));
    }
}
