//! Images et sons cités par les prototypes mais absents des mods : le headless ne les charge pas,
//! alors que le jeu des joueurs s'arrête s'il en manque un. Suit le contrôle du mod manager de
//! bureau (`check.rs`). Les fichiers du jeu de base et des DLC ne sont pas vérifiables ici : le
//! headless est livré sans eux.

use anyhow::Result;
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::PathBuf;

use fmm_core::version::is_builtin;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MissingFile {
    /// « __mod__/chemin ».
    pub file: String,
    pub count: usize,
    /// Premiers prototypes qui l'utilisent (« type/nom »).
    pub protos: Vec<String>,
}

type Refs = BTreeMap<String, (usize, Vec<String>)>;

fn is_media(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    s.starts_with("__") && [".png", ".jpg", ".jpeg", ".ogg", ".wav", ".voc"].iter().any(|e| lower.ends_with(e))
}

/// Comme le moteur : un `filename` à côté de `stripes` est ignoré, et seule la première image
/// d'une liste `filenames` est sûre d'être utilisée.
fn collect(v: &Value, key: &str, out: &mut Vec<String>) {
    match v {
        Value::String(s) if is_media(s) => out.push(s.clone()),
        Value::Object(m) => {
            let stripes = m.contains_key("stripes");
            m.iter().filter(|(k, _)| !(stripes && *k == "filename")).for_each(|(k, x)| collect(x, k, out));
        }
        Value::Array(a) => {
            let n = if key == "filenames" { a.len().min(1) } else { a.len() };
            a[..n].iter().for_each(|x| collect(x, key, out));
        }
        _ => {}
    }
}

/// Lecture en flux de data-raw-dump.json (des centaines de Mo) : un prototype à la fois.
struct Types<'a>(&'a mut Refs);
struct Protos<'a>(&'a mut Refs, String);

impl<'de> Visitor<'de> for Types<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("data.raw")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(kind) = map.next_key::<String>()? {
            map.next_value_seed(Protos(&mut *self.0, kind))?;
        }
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Protos<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Protos<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("des prototypes")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut found = Vec::new();
        while let Some(name) = map.next_key::<String>()? {
            collect(&map.next_value::<Value>()?, "", &mut found);
            for r in found.drain(..) {
                let (count, protos) = self.0.entry(r).or_default();
                *count += 1;
                let id = format!("{}/{name}", self.1);
                if protos.len() < 3 && !protos.contains(&id) {
                    protos.push(id);
                }
            }
        }
        Ok(())
    }
    // Un type sans prototype est écrit comme une liste vide.
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }
}

/// `zips` : mods chargés (nom, archive).
pub fn missing(dump: impl Read, zips: &[(String, PathBuf)]) -> Result<Vec<MissingFile>> {
    let mut refs = Refs::new();
    serde::Deserializer::deserialize_map(&mut serde_json::Deserializer::from_reader(dump), Types(&mut refs))?;
    let mut entries: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (name, path) in zips {
        let zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
        entries.insert(name, zip.file_names().filter_map(|n| n.split_once('/').map(|(_, r)| r.to_lowercase())).collect());
    }
    let mut out = Vec::new();
    for (file, (count, protos)) in refs {
        let Some((owner, rel)) = file.strip_prefix("__").and_then(|x| x.split_once("__/")) else { continue };
        if owner == "core" || is_builtin(owner, &[]) {
            continue;
        }
        let rel = rel.split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/").to_lowercase();
        if !entries.get(owner).is_some_and(|e| e.contains(&rel)) {
            out.push(MissingFile { file, count, protos });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn finds_missing_files() {
        let path = std::env::temp_dir().join(format!("fmm-media-{}.zip", std::process::id()));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        z.start_file("a_1.0.0/graphics/Here.png", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        let dump = br#"{ "item": {
            "one": { "icon": "__a__/graphics//here.png", "icons": [{ "icon": "__a__/graphics/gone.png" }] },
            "two": { "icon": "__base__/graphics/x.png", "sprite": { "filename": "__a__/unused.png", "stripes": [] } },
            "three": { "icon": "__other__/y.png", "filenames": ["__a__/graphics/here.png", "__a__/2.png"] }
        }, "empty": [] }"#;
        let out = missing(&dump[..], &[("a".into(), path.clone())]).unwrap();
        let _ = std::fs::remove_file(path);
        assert_eq!(out.iter().map(|m| m.file.as_str()).collect::<Vec<_>>(), ["__a__/graphics/gone.png", "__other__/y.png"]);
        assert_eq!(out[0].protos, ["item/one"]);
    }
}
