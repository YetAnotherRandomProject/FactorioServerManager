//! Icônes citées dans les noms de surfaces (« [item=iron-plate] Fer »). Celles des mods sont composées
//! depuis leurs zips ; celles du jeu, absentes du headless, viennent de son archive complète
//! (`gamefiles.rs`), à défaut du wiki officiel, et restent en cache. Sans image : affichée en texte.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::gamefiles::GameFiles;

/// Côté des images produites, en pixels.
const SIDE: usize = 64;
const MAX_ICONS: usize = 500;
const MAX_BYTES: u64 = 8 << 20;
/// Une image absente du wiki n'est redemandée qu'après ce délai.
const RETRY: Duration = Duration::from_secs(30 * 86_400);
const WIKI: &str = "https://wiki.factorio.com/images/";
/// Contenus fournis avec le jeu.
pub const GAME: [&str; 6] = ["base", "core", "space-age", "quality", "elevated-rails", "recycler"];

/// Icônes d'un nom, sous la forme « item/iron-plate » (même règle que `surfaces.ts`).
pub fn keys(name: &str) -> Vec<String> {
    name.split('[')
        .skip(1)
        .filter_map(|part| {
            let (tag, _) = part.split_once(']')?;
            let (kind, value) = tag.split_once('=')?;
            let value = value.split(',').next()?;
            let (kind, value) = if kind == "img" { value.split_once(['/', '.']).unwrap_or(("sprite", value)) } else { (kind, value) };
            let plain = !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
            (plain && !value.is_empty() && !["color", "font"].contains(&kind)).then(|| format!("{kind}/{value}"))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct Layer {
    path: String,
    size: f32,
    scale: f32,
    shift: [f32; 2],
    tint: [f32; 4],
}

/// Définitions lues dans le journal du jeu : « catégorie/nom » → couches.
#[derive(Default)]
pub struct Specs(HashMap<String, String>);

impl Specs {
    /// Vrai si la ligne décrivait une icône.
    pub fn take(&mut self, line: &str) -> bool {
        let Some((_, rest)) = line.split_once("fmm-icon\t") else { return false };
        let mut p = rest.splitn(3, '\t');
        if let (Some(category), Some(name), Some(layers)) = (p.next(), p.next(), p.next()) {
            self.0.insert(format!("{category}/{name}"), layers.to_string());
        }
        true
    }

    /// Mod qui fournit la première image d'une icône.
    pub fn owner(&self, key: &str) -> Option<String> {
        split_path(&self.layers(key)?.first()?.path).map(|p| p.0.to_string())
    }

    fn layers(&self, key: &str) -> Option<Vec<Layer>> {
        let (kind, name) = key.split_once('/')?;
        let category = match kind {
            "planet" => "space-location",
            "armor" => "item",
            k => k,
        };
        self.0.get(&format!("{category}/{name}"))?.split(';').map(layer).collect()
    }
}

fn layer(text: &str) -> Option<Layer> {
    let (path, numbers) = text.split_once('|')?;
    let n: Vec<f32> = numbers.split('|').map(|v| v.trim().parse().ok().filter(|f: &f32| f.is_finite())).collect::<Option<_>>()?;
    let [size, scale, dx, dy, r, g, b, a] = n[..] else { return None };
    (size >= 1.0 && scale > 0.0).then(|| Layer { path: path.into(), size, scale, shift: [dx, dy], tint: [r, g, b, a] })
}

/// « __mod__/graphics/a.png » → mod et chemin dans son archive.
fn split_path(path: &str) -> Option<(&str, String)> {
    let (name, rest) = path.strip_prefix("__")?.split_once("__/")?;
    let rest: Vec<&str> = rest.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    (!rest.contains(&"..")).then(|| (name, rest.join("/")))
}

/// Image carrée, en couleurs multipliées par leur opacité (0 à 1).
struct Picture {
    side: usize,
    pixels: Vec<[f32; 4]>,
}

/// Lit le carré en haut à gauche : les versions réduites sont rangées à sa droite.
fn decode(bytes: &[u8], size: Option<usize>) -> Result<Picture> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info()?;
    let mut data = vec![0; reader.output_buffer_size().ok_or_else(|| anyhow!("image trop grande"))?];
    let info = reader.next_frame(&mut data)?;
    let (width, height) = (info.width as usize, info.height as usize);
    let side = size.unwrap_or(usize::MAX).min(width).min(height);
    let step = info.color_type.samples();
    let mut pixels = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            let p = &data[(y * width + x) * step..][..step];
            let [r, g, b, a] = match *p {
                [l, a] => [l, l, l, a],
                [r, g, b, a] => [r, g, b, a],
                _ => bail!("format d'image inattendu"),
            }
            .map(|v| v as f32 / 255.0);
            pixels.push([r * a, g * a, b * a, a]);
        }
    }
    Ok(Picture { side, pixels })
}

/// Empile les couches ; comme en jeu, la première donne la taille de l'ensemble.
fn compose(layers: &[(Layer, Picture)]) -> Vec<[f32; 4]> {
    let mut out = vec![[0f32; 4]; SIDE * SIDE];
    let Some((first, _)) = layers.first() else { return out };
    let unit = SIDE as f32 / (first.size * first.scale);
    for (l, picture) in layers {
        let drawn = l.size * l.scale * unit;
        let ratio = picture.side as f32 / drawn;
        let origin = l.shift.map(|s| (SIDE as f32 - drawn) / 2.0 + s * unit);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let from = [(x as f32 - origin[0]) * ratio, (y as f32 - origin[1]) * ratio];
                if from.iter().any(|v| *v + ratio / 2.0 < 0.0 || *v + ratio / 2.0 >= picture.side as f32) {
                    continue;
                }
                // Moyenne des pixels couverts : reste net en agrandissant, lisse en réduisant.
                let range = |v: f32| {
                    let a = if ratio > 1.0 { v.max(0.0) as usize } else { (v + ratio / 2.0) as usize }.min(picture.side - 1);
                    let b = if ratio > 1.0 { ((v + ratio).ceil() as usize).clamp(a + 1, picture.side) } else { a + 1 };
                    a..b
                };
                let (mut sum, mut n) = ([0f32; 4], 0f32);
                for sy in range(from[1]) {
                    for sx in range(from[0]) {
                        let p = picture.pixels[sy * picture.side + sx];
                        (0..4).for_each(|k| sum[k] += p[k]);
                        n += 1.0;
                    }
                }
                let alpha = sum[3] / n * l.tint[3];
                let to = &mut out[y * SIDE + x];
                (0..3).for_each(|k| to[k] = (sum[k] / n * l.tint[k] + to[k] * (1.0 - alpha)).min(1.0));
                to[3] = (alpha + to[3] * (1.0 - alpha)).min(1.0);
            }
        }
    }
    out
}

fn encode(pixels: &[[f32; 4]]) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(pixels.len() * 4);
    for [r, g, b, a] in pixels {
        let c = |v: &f32| if *a > 0.0 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        data.extend([c(r), c(g), c(b), (a * 255.0).round() as u8]);
    }
    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, SIDE as u32, SIDE as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(&data)?;
    Ok(out)
}

/// Noms anglais du jeu, tels que le wiki les emploie : « item-name/iron-plate » → « Iron plate ».
fn game_names(data: &Path) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for part in GAME {
        for file in std::fs::read_dir(data.join(part).join("locale/en")).into_iter().flatten().flatten() {
            let mut section = String::new();
            for line in std::fs::read_to_string(file.path()).unwrap_or_default().lines() {
                if let Some(s) = line.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    section = s.to_string();
                } else if let Some((k, v)) = line.split_once('=').filter(|_| section.ends_with("-name")) {
                    out.insert(format!("{section}/{}", k.trim()), v.trim().to_string());
                }
            }
        }
    }
    out
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Pages du wiki où chercher une image du jeu, la plus probable d'abord.
fn wiki_names(names: &HashMap<String, String>, path: &str, name: Option<&str>) -> Vec<String> {
    let research = path.starts_with("graphics/technology/");
    let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".png");
    let dashed = stem.replace('_', "-");
    let sections: &[&str] = if research { &["technology-name"] } else { &["item-name", "entity-name", "fluid-name", "equipment-name", "space-location-name", "asteroid-chunk-name", "tile-name"] };
    let mut out: Vec<String> = Vec::new();
    for n in name.into_iter().chain([dashed.as_str()]) {
        out.extend(sections.iter().find_map(|s| names.get(&format!("{s}/{n}"))).map(|v| capital(&v.replace(' ', "_"))));
    }
    let titled = dashed.split('-').map(capital).collect::<Vec<_>>().join("-");
    out.extend(name.map(|n| capital(&n.replace('-', "_"))));
    out.extend([capital(&stem.replace('-', "_")), capital(&dashed), titled]);
    if research {
        out.iter_mut().for_each(|n| n.push_str("_(research)"));
    }
    let mut seen = BTreeSet::new();
    out.retain(|n| seen.insert(n.clone()));
    out
}

/// Archive du jeu : ouverte seulement si une image manque au cache.
enum Game {
    Closed { version: String, user: String, token: String },
    Open(Box<GameFiles>),
    /// Pas de compte, ou accès impossible.
    Off,
}

struct Source {
    mods: HashMap<String, PathBuf>,
    names: HashMap<String, String>,
    /// Images du wiki, puis celles du jeu, par branche.
    wiki: PathBuf,
    files: PathBuf,
    game: Game,
    client: Option<reqwest::blocking::Client>,
    /// Une panne a pu priver la carte d'images : à refaire plus tard.
    broken: bool,
    /// Une image du jeu manque ou a dû être remplacée.
    lacking: bool,
}

/// Fichier de cache : son contenu, vide si l'image n'existe pas ; rien s'il faut la demander.
fn cached(file: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(file).ok()?;
    let old = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > RETRY);
    (!bytes.is_empty() || !old).then_some(bytes)
}

fn cache_name(dir: &Path, key: &str) -> PathBuf {
    use sha1::Digest;
    dir.join(format!("{}.png", hex::encode(sha1::Sha1::digest(key.as_bytes()))))
}

fn remember(file: &Path, bytes: &[u8]) {
    let _ = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| crate::state::write_atomic(file, bytes).map_err(std::io::Error::other));
}

impl Source {
    fn from_mod(&self, name: &str, path: &str) -> Result<Vec<u8>> {
        let zip = self.mods.get(name).ok_or_else(|| anyhow!("mod {name} absent"))?;
        let mut zip = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
        let root = zip.name_for_index(0).and_then(|n| n.split('/').next()).unwrap_or_default().to_string();
        let mut out = Vec::new();
        zip.by_name(&format!("{root}/{path}"))?.take(MAX_BYTES).read_to_end(&mut out)?;
        Ok(out)
    }

    /// Image d'origine, lue dans l'archive du jeu. Une panne coupe les demandes jusqu'au prochain dessin.
    fn from_game(&mut self, part: &str, path: &str) -> Option<Vec<u8>> {
        let path = format!("{part}/{path}");
        let file = cache_name(&self.files, &path);
        if let Some(bytes) = cached(&file) {
            return (!bytes.is_empty()).then_some(bytes);
        }
        if let Game::Closed { version, user, token } = &self.game {
            self.game = match GameFiles::open(version, user, token) {
                Ok(g) => Game::Open(Box::new(g)),
                Err(e) => self.off(e),
            };
        }
        let Game::Open(game) = &mut self.game else { return None };
        match game.read(&path, MAX_BYTES) {
            Ok(bytes) => {
                remember(&file, bytes.as_deref().unwrap_or_default());
                bytes
            }
            Err(e) => {
                self.game = self.off(e);
                None
            }
        }
    }

    fn off(&mut self, e: anyhow::Error) -> Game {
        tracing::warn!("images du jeu indisponibles : {e:#}");
        self.broken = true;
        Game::Off
    }

    /// Image du wiki, ou rien s'il ne l'a pas. Une panne coupe les demandes jusqu'au prochain dessin.
    fn from_wiki(&mut self, page: &str) -> Option<Vec<u8>> {
        let file = cache_name(&self.wiki, page);
        if let Some(bytes) = cached(&file) {
            return (!bytes.is_empty()).then_some(bytes);
        }
        let client = self.client.as_ref()?;
        let ask = || -> Result<Vec<u8>> {
            let mut url = reqwest::Url::parse(WIKI)?;
            url.path_segments_mut().map_err(|_| anyhow!("adresse du wiki"))?.pop_if_empty().push(&format!("{page}.png"));
            let answer = client.get(url).send()?;
            if answer.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(Vec::new());
            }
            let mut bytes = Vec::new();
            answer.error_for_status()?.take(MAX_BYTES).read_to_end(&mut bytes)?;
            // Autre chose qu'une image : page de redirection, donc image absente.
            Ok(if bytes.starts_with(b"\x89PNG") { bytes } else { Vec::new() })
        };
        match ask() {
            Ok(bytes) => {
                remember(&file, &bytes);
                (!bytes.is_empty()).then_some(bytes)
            }
            Err(e) => {
                tracing::warn!("wiki de Factorio indisponible : {e:#}");
                self.client = None;
                self.broken = true;
                None
            }
        }
    }

    fn wiki_picture(&mut self, path: &str, name: Option<&str>) -> Option<Picture> {
        let pages = wiki_names(&self.names, path, name);
        let bytes = pages.iter().find_map(|p| self.from_wiki(p))?;
        decode(&bytes, None).ok()
    }

    fn picture(&mut self, l: &Layer) -> Result<Picture> {
        let (from, path) = split_path(&l.path).ok_or_else(|| anyhow!("chemin illisible : {}", l.path))?;
        if !GAME.contains(&from) {
            return self.from_mod(from, &path).and_then(|b| decode(&b, Some(l.size as usize))).with_context(|| l.path.clone());
        }
        if let Some(bytes) = self.from_game(from, &path) {
            return decode(&bytes, Some(l.size as usize)).with_context(|| l.path.clone());
        }
        self.wiki_picture(&path, None).ok_or_else(|| {
            self.lacking = true;
            anyhow!("{} introuvable", l.path)
        })
    }

    /// Compose les couches telles que les mods les ont laissées.
    fn icon(&mut self, key: &str, layers: Vec<Layer>) -> Result<Vec<u8>> {
        let mut found = Vec::new();
        let mut missing = None;
        for l in &layers {
            match self.picture(l) {
                Ok(p) => found.push((l.clone(), p)),
                Err(e) => {
                    // Sans le fond, l'icône serait trompeuse ; sans un détail, elle reste reconnaissable.
                    if found.is_empty() {
                        missing = Some(e);
                        break;
                    }
                    missing.get_or_insert(e);
                }
            }
        }
        if let Some(e) = missing {
            // Faute des images du jeu, le wiki a souvent l'icône complète sous le nom de l'objet.
            let name = key.split_once('/').map(|k| k.1).unwrap_or(key);
            let first = split_path(&layers[0].path).map(|p| p.1).unwrap_or_default();
            let original = layers.iter().all(|l| split_path(&l.path).is_some_and(|(m, _)| GAME.contains(&m)));
            if let Some(picture) = original.then(|| self.wiki_picture(&first, Some(name))).flatten() {
                let whole = Layer { size: 64.0, scale: 0.5, shift: [0.0; 2], tint: [1.0; 4], path: first };
                found = vec![(whole, picture)];
            }
            if found.is_empty() {
                return Err(e);
            }
        }
        encode(&compose(&found))
    }
}

/// Mods d'un dossier : nom → archive.
pub fn mods_in(dir: &Path) -> HashMap<String, PathBuf> {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    list.filter_map(|p| Some((p.file_name()?.to_str()?.strip_suffix(".zip")?.rsplit_once('_')?.0.to_string(), p))).collect()
}

/// D'où viennent les images.
pub struct Origin {
    pub mods: HashMap<String, PathBuf>,
    /// Dossier `data` du headless (noms anglais).
    pub data: PathBuf,
    pub cache: PathBuf,
    pub version: String,
    /// Compte factorio.com : utilisateur et token.
    pub account: Option<(String, String)>,
}

#[derive(Default)]
pub struct Built {
    /// « item/iron-plate » → nom de fichier (empreinte).
    pub icons: BTreeMap<String, String>,
    /// Ce qui a manqué : « account » (compte à relier), « offline » (panne ou refus), ou rien.
    pub issue: String,
}

/// Écrit les icônes demandées dans `out`.
pub fn build(specs: &Specs, wanted: &BTreeSet<String>, from: Origin, out: &Path) -> Result<Built> {
    use sha1::Digest;
    let branch = crate::state::branch_of(&from.version);
    let linked = from.account.is_some();
    let mut source = Source {
        mods: from.mods,
        names: game_names(&from.data),
        wiki: from.cache.join("wiki"),
        files: from.cache.join(branch),
        game: from.account.map_or(Game::Off, |(user, token)| Game::Closed { version: from.version, user, token }),
        client: reqwest::blocking::Client::builder().timeout(Duration::from_secs(10)).user_agent("fmm-server").build().ok(),
        broken: false,
        lacking: false,
    };
    let mut built = Built::default();
    std::fs::create_dir_all(out)?;
    for key in wanted.iter().take(MAX_ICONS) {
        let Some(layers) = specs.layers(key) else { continue };
        match source.icon(key, layers) {
            Ok(bytes) => {
                let hash = hex::encode(&sha1::Sha1::digest(&bytes)[..8]);
                std::fs::write(out.join(format!("{hash}.png")), bytes)?;
                built.icons.insert(key.clone(), hash);
            }
            Err(e) => tracing::info!("icône {key} : {e:#}"),
        }
    }
    built.issue = match (source.broken, source.lacking, linked) {
        (true, ..) => "offline",
        (_, true, false) => "account",
        _ => "",
    }
    .into();
    Ok(built)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_and_specs() {
        assert_eq!(keys("[color=red]A[/color] [item=iron-plate,quality=rare] [img=item/zz.b] [img=fluid.steam] [img=zz-libre] [x [virtual-signal=signal-A]"), ["item/iron-plate", "item/zz.b", "fluid/steam", "sprite/zz-libre", "virtual-signal/signal-A"]);
        let mut s = Specs::default();
        assert!(s.take(" 1.2 Script @__fmm-map__/data-final-fixes.lua:9: fmm-icon\tspace-location\tzz\t__m__/a//b.png|64|0.5|1|-2|1|1|1|0.5;__base__/c.png|32|1|0|0|1|1|1|1"));
        assert!(!s.take("autre ligne"));
        let l = s.layers("planet/zz").unwrap();
        assert_eq!((l.len(), l[0].shift, l[0].tint[3]), (2, [1.0, -2.0], 0.5));
        assert_eq!(split_path(&l[0].path), Some(("m", "a/b.png".into())));
        assert!(split_path("__m__/../x.png").is_none() && layer("a|0|1|0|0|1|1|1|1").is_none() && layer("a|64|nan|0|0|1|1|1|1").is_none());
        let names = HashMap::from([("item-name/iron-plate".to_string(), "Iron plate".to_string()), ("technology-name/steel-processing".into(), "Steel processing".into())]);
        assert_eq!(wiki_names(&names, "graphics/icons/iron-plate.png", None), ["Iron_plate", "Iron-plate", "Iron-Plate"]);
        assert_eq!(wiki_names(&names, "graphics/icons/signal/signal_green.png", None), ["Signal_green", "Signal-green", "Signal-Green"]);
        assert_eq!(wiki_names(&names, "graphics/technology/steel-processing.png", None)[0], "Steel_processing_(research)");
    }

    #[test]
    fn composes_layers() {
        let l = |size: f32, scale: f32, shift: [f32; 2], tint: [f32; 4]| Layer { path: String::new(), size, scale, shift, tint };
        let plain = |side: usize, c: [f32; 4]| Picture { side, pixels: vec![c; side * side] };
        // Fond rouge de 128 px, pastille blanche teintée en vert, moitié moins large, en bas à droite.
        let out = compose(&[(l(128.0, 0.25, [0.0; 2], [1.0; 4]), plain(128, [1.0, 0.0, 0.0, 1.0])), (l(32.0, 0.5, [8.0, 8.0], [0.0, 1.0, 0.0, 1.0]), plain(32, [1.0; 4]))]);
        let at = |x: usize, y: usize| out[y * SIDE + x];
        assert_eq!((at(0, 0), at(31, 31), at(32, 32), at(63, 63)), ([1.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0]));
        let bytes = encode(&out).unwrap();
        let back = decode(&bytes, Some(32)).unwrap();
        assert_eq!((back.side, back.pixels[0]), (32, [1.0, 0.0, 0.0, 1.0]));
        assert!(decode(b"rien", None).is_err());
    }
}
