//! Noms affichés des surfaces et mod qui les a créées. Le jeu donne un nom à traduire (LocalisedString) ;
//! les textes sont cherchés dans les fichiers de langue du jeu et des mods. Il ne dit pas quel mod a
//! créé une surface : on le déduit du nom affiché, sinon du code des mods.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::icons::{self, GAME, Specs};
use crate::worldmap::Surface;

const LANGS: [&str; 2] = ["en", "fr"];
const MAX_FILE: u64 = 4 << 20;

/// Clés de traduction citées dans un nom.
fn keys(value: &Value, out: &mut BTreeSet<String>) {
    let Some(list) = value.as_array() else { return };
    if let Some(k) = list.first().and_then(Value::as_str).filter(|k| !k.is_empty() && *k != "?") {
        out.insert(k.to_string());
    }
    list.iter().skip(1).for_each(|v| keys(v, out));
}

/// Texte d'un nom à traduire ; rien si une traduction manque.
fn render(value: &Value, text: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let list = match value {
        Value::String(s) => return Some(s.clone()),
        Value::Number(n) => return Some(n.to_string()),
        Value::Bool(b) => return Some(b.to_string()),
        Value::Array(list) => list,
        _ => return None,
    };
    let (key, params) = (list.first()?.as_str()?, &list[1..]);
    match key {
        "" => params.iter().map(|p| render(p, text)).collect(),
        "?" => params.iter().find_map(|p| render(p, text)),
        _ => {
            let mut out = text(key)?;
            for (i, p) in params.iter().enumerate() {
                let mark = format!("__{}__", i + 1);
                if out.contains(&mark) {
                    out = out.replace(&mark, &render(p, text)?);
                }
            }
            Some(out)
        }
    }
}

/// Traductions utiles : (langue, clé) → texte et mod qui la définit.
type Texts = HashMap<(&'static str, String), (String, String)>;

fn read_locale(text: &str, lang: &'static str, owner: &str, wanted: &BTreeSet<String>, out: &mut Texts) {
    let mut section = String::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        if let Some(s) = line.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = format!("{s}.");
        } else if let Some((k, v)) = line.split_once('=') {
            let key = format!("{section}{}", k.trim());
            if wanted.contains(&key) {
                out.insert((lang, key), (v.trim().to_string(), owner.to_string()));
            }
        }
    }
}

/// Appelle `take` pour chaque fichier retenu de l'archive (chemin sans le dossier racine).
fn each_file(zip: &Path, keep: &dyn Fn(&str) -> bool, take: &mut dyn FnMut(&str, String)) -> Option<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip).ok()?).ok()?;
    let names: Vec<String> = zip.file_names().filter(|n| n.split_once('/').is_some_and(|(_, p)| keep(p))).map(String::from).collect();
    for name in names {
        let mut bytes = Vec::new();
        if zip.by_name(&name).ok()?.take(MAX_FILE).read_to_end(&mut bytes).is_ok() {
            take(name.split_once('/')?.1, String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    Some(())
}

fn texts(wanted: &BTreeSet<String>, mods: &HashMap<String, PathBuf>, data: &Path) -> Texts {
    let mut out = Texts::new();
    if wanted.is_empty() {
        return out;
    }
    for lang in LANGS {
        for part in GAME {
            for file in std::fs::read_dir(data.join(part).join("locale").join(lang)).into_iter().flatten().flatten() {
                read_locale(&std::fs::read_to_string(file.path()).unwrap_or_default(), lang, part, wanted, &mut out);
            }
        }
    }
    let lang_of = |p: &str| LANGS.into_iter().find(|l| p.ends_with(".cfg") && p.strip_prefix("locale/").and_then(|p| p.strip_prefix(l)).is_some_and(|p| p.starts_with('/')));
    for (name, zip) in mods {
        each_file(zip, &|p| lang_of(p).is_some(), &mut |p, text| {
            if let Some(lang) = lang_of(p) {
                read_locale(&text, lang, name, wanted, &mut out);
            }
        });
    }
    out
}

/// Nom sans son numéro final : « factory-floor-12 » → « factory-floor ».
fn stem(name: &str) -> Option<&str> {
    let s = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['-', '_', ' ', '.']);
    (s.len() >= 5).then_some(s)
}

/// Mods dont le code crée des surfaces et cite ces noms ; un nom revendiqué par plusieurs reste sans mod.
fn creators(stems: &BTreeSet<&str>, mods: &HashMap<String, PathBuf>) -> HashMap<String, String> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    if stems.is_empty() {
        return HashMap::new();
    }
    let script = |p: &str| p.ends_with(".lua") && !["data", "settings", "prototypes/", "migrations/", "scenarios/"].iter().any(|x| p.starts_with(x));
    for (name, zip) in mods {
        let (mut creates, mut cited) = (false, BTreeSet::new());
        each_file(zip, &script, &mut |_, text| {
            creates |= text.contains("create_surface");
            cited.extend(stems.iter().filter(|s| ['"', '\''].iter().any(|q| text.contains(&format!("{q}{s}")) || text.contains(&format!("{s}{q}")))).copied());
        });
        if creates {
            cited.into_iter().for_each(|s| found.entry(s.to_string()).or_default().push(name.clone()));
        }
    }
    found.into_iter().filter_map(|(s, m)| (m.len() == 1).then(|| (s, m[0].clone()))).collect()
}

fn title(zip: &Path) -> Option<String> {
    let mut out = None;
    each_file(zip, &|p| p == "info.json", &mut |_, text| {
        out = serde_json::from_str::<Value>(&text).ok().and_then(|v| Some(v["title"].as_str()?.trim().to_string())).filter(|t| !t.is_empty());
    });
    out
}

/// Complète les surfaces : nom affiché par langue, et mod d'origine pour celles hors planètes et vaisseaux.
pub fn describe(list: &mut [Surface], specs: &Specs, mods: &HashMap<String, PathBuf>, data: &Path) {
    let mut wanted = BTreeSet::new();
    list.iter().for_each(|s| keys(&s.title, &mut wanted));
    let texts = texts(&wanted, mods, data);
    let mut origins: HashMap<u32, String> = HashMap::new();
    for s in list.iter_mut() {
        for lang in LANGS {
            let text = |k: &str| texts.get(&(lang, k.to_string())).or_else(|| texts.get(&("en", k.to_string()))).map(|t| t.0.clone());
            if let Some(name) = render(&s.title, &text).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                s.labels.insert(lang.to_string(), name);
            }
        }
        if s.kind != "other" {
            continue;
        }
        let mut cited = BTreeSet::new();
        keys(&s.title, &mut cited);
        let from_text = cited.iter().find_map(|k| texts.get(&("en", k.clone())).map(|t| t.1.clone()).filter(|m| mods.contains_key(m)));
        // Raccourcis et images libres appartiennent au mod ; un objet pourrait venir de n'importe où.
        let icons = s.labels.values().flat_map(|l| icons::keys(l)).filter(|k| k.starts_with("shortcut/") || k.starts_with("sprite/"));
        let from_icon = || icons.filter_map(|k| specs.owner(&k)).find(|m| mods.contains_key(m));
        if let Some(m) = from_text.or_else(from_icon) {
            origins.insert(s.id, m);
        }
    }
    let unknown: BTreeSet<&str> = list.iter().filter(|s| s.kind == "other" && !origins.contains_key(&s.id)).filter_map(|s| stem(&s.name)).collect();
    let made = creators(&unknown, mods);
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    for s in list.iter_mut().filter(|s| s.kind == "other") {
        let Some(m) = origins.remove(&s.id).or_else(|| made.get(stem(&s.name)?).cloned()) else { continue };
        s.origin = Some(titles.entry(m.clone()).or_insert_with(|| title(&mods[&m]).unwrap_or(m)).clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn names_and_origins() {
        let dir = std::env::temp_dir().join(format!("fmm-surfaces-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, files: &[(&str, &str)]| {
            let path = dir.join(format!("{name}_1.0.0.zip"));
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            for (f, text) in files {
                zip.start_file(format!("{name}/{f}"), zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            (name.to_string(), path)
        };
        let mods = HashMap::from([
            make("labo", &[("info.json", r#"{"title":"Mon labo"}"#), ("locale/en/a.cfg", "[labo]\nname=Lab of __1__\n"), ("locale/fr/a.cfg", "[labo]\nname=Labo de __1__\n")]),
            make("usine", &[("info.json", "{}"), ("control.lua", "game.create_surface(\"factory-floor-\" .. n)")]),
            make("voisin", &[("control.lua", "if name == \"factory-floor\" then end")]),
            make("images", &[("info.json", r#"{"title":"Images"}"#)]),
        ]);
        let mut specs = Specs::default();
        specs.take("fmm-icon\tsprite\tim-joueur\t__images__/j.png|64|0.5|0|0|1|1|1|1");
        let s = |id: u32, name: &str, kind: &str, title: Value| Surface { id, name: name.into(), kind: kind.into(), title, ..Default::default() };
        let mut list = [
            s(1, "l-1", "other", json!(["labo.name", "Zoé"])),
            s(2, "factory-floor-12", "other", Value::Null),
            s(3, "x", "other", json!(["", "[img=im-joueur]", " ", 7])),
            s(4, "y", "other", json!(["?", ["absent.cle"], "Secours"])),
            s(5, "z", "other", json!(["absent.cle"])),
            s(6, "p", "planet", json!(["labo.name", "P"])),
        ];
        describe(&mut list, &specs, &mods, &dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let fr: Vec<_> = list.iter().map(|s| s.labels.get("fr").map(String::as_str)).collect();
        assert_eq!(fr, [Some("Labo de Zoé"), None, Some("[img=im-joueur] 7"), Some("Secours"), None, Some("Labo de P")]);
        assert_eq!(list[0].labels["en"], "Lab of Zoé");
        let from: Vec<_> = list.iter().map(|s| s.origin.as_deref()).collect();
        assert_eq!(from, [Some("Mon labo"), Some("usine"), Some("Images"), None, None, None]);
    }
}
