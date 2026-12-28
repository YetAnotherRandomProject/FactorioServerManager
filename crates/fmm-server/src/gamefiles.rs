//! Images du jeu lues dans l'archive complète de factorio.com. Le serveur headless n'en contient
//! aucune ; plutôt que de télécharger tout le jeu, on ne demande que les morceaux du zip utiles.
//! Il faut le compte factorio.com de l'admin, propriétaire du jeu.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::io::{Error, Read, Seek, SeekFrom};
use std::time::Duration;

const SITE: &str = "https://www.factorio.com";
const BLOCK: u64 = 256 << 10;
/// Morceaux demandés d'un coup quand la lecture se suit (index de l'archive).
const AHEAD: u64 = 16;
/// Garde-fou : au-delà, mieux vaut renoncer que de télécharger le jeu.
const MAX_FETCH: u64 = 512 << 20;

/// Fichier distant lu par morceaux.
pub struct Remote {
    client: reqwest::blocking::Client,
    url: reqwest::Url,
    len: u64,
    pos: u64,
    blocks: HashMap<u64, Vec<u8>>,
    fetched: u64,
}

impl Remote {
    /// L'adresse demandée porte le token : elle ne doit jamais paraître dans une erreur.
    fn open(url: reqwest::Url) -> Result<Remote> {
        let client = reqwest::blocking::Client::builder().user_agent("fmm-server").connect_timeout(Duration::from_secs(20)).timeout(Duration::from_secs(120)).build()?;
        let answer = client.get(url).header("Range", "bytes=0-3").send().map_err(|e| e.without_url())?;
        let status = answer.status();
        let len = answer.headers().get("content-range").and_then(|v| v.to_str().ok()?.rsplit_once('/')?.1.parse().ok());
        // Adresse finale, après redirection : valable le temps de la lecture.
        let url = answer.url().clone();
        match len {
            Some(len) if status == reqwest::StatusCode::PARTIAL_CONTENT => Ok(Remote { client, url, len, pos: 0, blocks: HashMap::new(), fetched: 0 }),
            _ if status.is_server_error() => bail!("factorio.com répond {status}"),
            _ => bail!("factorio.com refuse le téléchargement du jeu avec ce compte"),
        }
    }

    fn fetch(&mut self, block: u64) -> Result<()> {
        let count = if block > 0 && self.blocks.contains_key(&(block - 1)) { AHEAD } else { 1 };
        let start = block * BLOCK;
        let end = (start + count * BLOCK).min(self.len);
        self.fetched += end - start;
        if self.fetched > MAX_FETCH {
            bail!("trop de données à lire dans l'archive du jeu");
        }
        let answer = self.client.get(self.url.clone()).header("Range", format!("bytes={start}-{}", end - 1)).send().map_err(|e| e.without_url())?;
        if answer.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            bail!("lecture de l'archive du jeu : réponse {}", answer.status());
        }
        let mut bytes = Vec::new();
        answer.take(end - start).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != end - start {
            bail!("lecture de l'archive du jeu interrompue");
        }
        for (i, part) in bytes.chunks(BLOCK as usize).enumerate() {
            self.blocks.insert(block + i as u64, part.to_vec());
        }
        Ok(())
    }
}

impl Read for Remote {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        let block = self.pos / BLOCK;
        if !self.blocks.contains_key(&block) {
            self.fetch(block).map_err(|e| Error::other(format!("{e:#}")))?;
        }
        let part = &self.blocks[&block][(self.pos % BLOCK) as usize..];
        let n = part.len().min(out.len());
        out[..n].copy_from_slice(&part[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Remote {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = at.ok_or_else(|| Error::other("position hors du fichier"))?;
        Ok(self.pos)
    }
}

/// Archive complète du jeu, ouverte à distance.
pub struct GameFiles {
    zip: zip::ZipArchive<Remote>,
    /// « Factorio_2.1.25/data/ ».
    root: String,
}

impl GameFiles {
    pub fn open(version: &str, user: &str, token: &str) -> Result<GameFiles> {
        // Avec Space Age si le compte le possède, sinon le jeu seul.
        Self::try_open(version, "expansion", user, token).or_else(|_| Self::try_open(version, "alpha", user, token))
    }

    fn try_open(version: &str, build: &str, user: &str, token: &str) -> Result<GameFiles> {
        // Serveur d'essai : seulement dans une compilation de développement.
        let site = std::env::var("FMM_TEST_SITE").ok().filter(|_| cfg!(debug_assertions)).unwrap_or_else(|| SITE.into());
        let url = reqwest::Url::parse_with_params(&format!("{site}/get-download/{version}/{build}/win64-manual"), [("username", user), ("token", token)])?;
        Self::from_remote(Remote::open(url)?)
    }

    fn from_remote(remote: Remote) -> Result<GameFiles> {
        let zip = zip::ZipArchive::new(remote).context("archive du jeu illisible")?;
        let root = zip.file_names().find_map(|n| n.strip_suffix("base/info.json").filter(|r| r.ends_with("data/"))).ok_or_else(|| anyhow!("archive du jeu inattendue"))?.to_string();
        Ok(GameFiles { zip, root })
    }

    /// Contenu d'un fichier (« base/graphics/… ») ; rien s'il n'existe pas.
    pub fn read(&mut self, path: &str, max: u64) -> Result<Option<Vec<u8>>> {
        let mut file = match self.zip.by_name(&format!("{}{path}", self.root)) {
            Ok(f) => f.take(max),
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        file.read_to_end(&mut out)?;
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    /// Petit serveur qui accepte ou non les demandes partielles.
    fn serve(body: Vec<u8>, partial: bool) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x?token=SECRET", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut range = (0, 0);
                for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()) {
                    if let Some((a, b)) = line.to_lowercase().strip_prefix("range: bytes=").and_then(|r| r.split_once('-')) {
                        range = (a.trim().parse().unwrap(), b.trim().parse().unwrap());
                    }
                }
                let part = if partial { &body[range.0..=range.1] } else { &body[..] };
                let head = if partial { format!("206 Partial Content\r\nContent-Range: bytes {}-{}/{}", range.0, range.1, body.len()) } else { "200 OK".into() };
                let _ = write!(stream, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", part.len()).and_then(|_| stream.write_all(part));
            }
        });
        url
    }

    #[test]
    fn reads_only_what_is_needed() {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let store = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("Factorio_9/data/base/info.json", store).unwrap();
        zip.start_file("Factorio_9/data/base/gros.bin", store).unwrap();
        zip.write_all(&vec![7; 12 << 20]).unwrap();
        zip.start_file("Factorio_9/data/base/graphics/a.png", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"image").unwrap();
        let body = zip.finish().unwrap().into_inner();
        let open = |url: &str| Remote::open(reqwest::Url::parse(url).unwrap());
        let mut game = GameFiles::from_remote(open(&serve(body, true)).unwrap()).unwrap();
        assert_eq!(game.read("base/graphics/a.png", 99).unwrap().unwrap(), b"image");
        assert!(game.read("base/absent.png", 99).unwrap().is_none());
        assert!(game.zip.into_inner().fetched < 2 << 20);
        // Page de connexion, ou panne : jamais le token dans l'erreur.
        let refused = open(&serve(b"<html>".to_vec(), false)).err().unwrap();
        let down = open("http://127.0.0.1:1/x?token=SECRET").err().unwrap();
        assert!(!format!("{refused:#}{down:#}{down:?}").contains("SECRET"));
    }
}
