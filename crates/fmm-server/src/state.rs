//! Configuration, état persistant (`state.json`) et état partagé du serveur.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::game::Game;
use crate::jobs::Jobs;

/// Configuration de lancement (variables d'environnement).
#[derive(Clone, Debug)]
pub struct Config {
    /// Dossier des données : état, saves, mods, installations du headless.
    pub data: PathBuf,
    /// Adresse d'écoute de l'interface web et de l'API.
    pub listen: SocketAddr,
    /// Dossier du build de l'interface web (index.html).
    pub web: PathBuf,
    /// Sonde native chargée dans le headless x86_64 (`LD_PRELOAD`) pour relayer les events du
    /// jeu ; `None` si la bibliothèque est absente ou si `FMM_PROBE=off`.
    pub probe: Option<PathBuf>,
    /// Temps laissé à la partie pour sauvegarder quand le manager reçoit SIGTERM (`docker stop`).
    pub stop_grace: std::time::Duration,
}

impl Config {
    pub fn from_env() -> Config {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Config {
            data: var("FMM_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/data")),
            listen: var("FMM_LISTEN").and_then(|v| v.parse().ok()).unwrap_or(([0, 0, 0, 0], 8080).into()),
            web: var("FMM_WEB").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("web")),
            probe: (var("FMM_PROBE").as_deref() != Some("off"))
                .then(|| var("FMM_PROBE_LIB").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/usr/local/lib/fmm/libfmm_probe.so")))
                .filter(|p| p.is_file()),
            stop_grace: std::time::Duration::from_secs(var("FMM_STOP_GRACE").and_then(|v| v.parse().ok()).unwrap_or(5)),
        }
    }

    pub fn saves_dir(&self) -> PathBuf {
        self.data.join("saves")
    }
    pub fn mods_dir(&self) -> PathBuf {
        self.data.join("mods")
    }
    pub fn headless_dir(&self) -> PathBuf {
        self.data.join("headless")
    }
    pub fn cache_dir(&self) -> PathBuf {
        self.data.join("cache")
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Moderator,
    Admin,
    Owner,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub username: String,
    pub password_hash: String,
    pub role: Role,
    #[serde(default)]
    pub created_at: u64,
}

/// Réglages du serveur de jeu, écrits dans `server-settings.json` à chaque lancement.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GameSettings {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub max_players: u32,
    /// Partie listée publiquement (exige le compte factorio.com).
    pub visibility_public: bool,
    pub visibility_lan: bool,
    pub game_password: String,
    pub require_user_verification: bool,
    /// Minutes entre deux autosaves.
    pub autosave_interval: u32,
    pub autosave_slots: u32,
    /// Autosaves écrites uniquement sur le serveur (pas chez les joueurs).
    pub autosave_only_on_server: bool,
    /// Sauvegarde en arrière-plan sans bloquer les joueurs (expérimental, Linux).
    pub non_blocking_saving: bool,
    pub auto_pause: bool,
    pub only_admins_can_pause_the_game: bool,
    /// Port UDP du jeu.
    pub port: u16,
    /// Minutes d'inactivité avant expulsion (0 : jamais).
    pub afk_autokick_interval: u32,
    /// Débit d'envoi maximal, Kio/s (0 : illimité).
    pub max_upload_in_kilobytes_per_second: u32,
    /// `admins-only`, `true` ou `false`.
    pub allow_commands: String,
}

impl Default for GameSettings {
    fn default() -> Self {
        GameSettings {
            name: "Serveur Factorio".into(),
            description: String::new(),
            tags: vec![],
            max_players: 0,
            visibility_public: false,
            visibility_lan: true,
            game_password: String::new(),
            require_user_verification: true,
            autosave_interval: 5,
            autosave_slots: 5,
            autosave_only_on_server: true,
            non_blocking_saving: false,
            auto_pause: true,
            only_admins_can_pause_the_game: true,
            port: 34197,
            afk_autokick_interval: 0,
            max_upload_in_kilobytes_per_second: 0,
            allow_commands: "admins-only".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Compte factorio.com : téléchargement des mods du portail et partie publique.
    pub factorio_username: String,
    pub factorio_token: String,
    pub game: GameSettings,
    /// URL publique du manager donnée aux joueurs ("" = adresse vue par le navigateur).
    pub public_url: String,
    /// Adresse du serveur de jeu donnée aux joueurs ("" = hôte de l'URL publique).
    pub game_host: String,
    /// Préférences par branche du headless ("2.1" -> version figée, canal).
    pub branches: BTreeMap<String, BranchPref>,
    /// Mods jamais distribués par le modpack public ("nom@version").
    pub private_mods: std::collections::BTreeSet<String>,
    /// Licences acceptées par un admin ("nom@version").
    pub license_acks: std::collections::BTreeSet<String>,
    pub discord: Discord,
    pub shutdown: Shutdown,
    /// Planification appliquée aux nouvelles saves (import, nouvelle partie).
    pub schedule_defaults: ScheduleDefaults,
    /// Passage de la partie en cours sur une nouvelle version du jeu : dès que le serveur est
    /// vide, ou seulement quand un admin la lance (défaut).
    pub switch_when_empty: bool,
    pub alerts: crate::alerts::AlertSettings,
    /// Copies des saves hors du serveur.
    pub remote: crate::remote::RemoteSettings,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchPref {
    pub pinned: Option<String>,
    pub experimental: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Discord {
    /// URL complète du webhook (jamais renvoyée telle quelle à l'interface).
    pub url: String,
    pub locale: String,
    /// Événements activés (start, stop, crash, players, backup_failed, backup_ok, headless…).
    pub events: BTreeMap<String, bool>,
    pub last_test: Option<(u64, bool, String)>,
    pub updated_at: Option<u64>,
    pub updated_by: Option<String>,
}

impl Default for Discord {
    fn default() -> Self {
        let events = ["start", "stop", "crash", "backup_failed", "migration_done", "headless", "ups_low", "disk_low", "upgrade_blocked", "remote_failed"]
            .iter()
            .map(|e| (e.to_string(), true))
            .chain(["players", "backup_ok", "updates", "mod_vanished"].iter().map(|e| (e.to_string(), false)))
            .collect();
        Discord { url: String::new(), locale: "fr".into(), events, last_test: None, updated_at: None, updated_by: None }
    }
}

impl Discord {
    /// Événements activés ou non, avec le choix par défaut de ceux ajoutés depuis l'enregistrement.
    pub fn all_events(&self) -> BTreeMap<String, bool> {
        let mut all = Discord::default().events;
        all.extend(self.events.clone());
        all
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Shutdown {
    /// Attente après SIGINT avant SIGKILL.
    pub stop_timeout_s: u32,
    /// Compte à rebours proposé par défaut pour un arrêt ou un redémarrage.
    pub default_delay_s: u32,
    pub default_message: String,
    /// Relance automatique après un plantage.
    pub auto_restart: bool,
    pub auto_restart_max: u32,
    pub auto_restart_window_min: u32,
}

impl Default for Shutdown {
    fn default() -> Self {
        Shutdown { stop_timeout_s: 180, default_delay_s: 0, default_message: String::new(), auto_restart: true, auto_restart_max: 3, auto_restart_window_min: 30 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleDefaults {
    pub enabled_for_new_saves: bool,
    pub every_h: u32,
    pub keep: u32,
}

impl Default for ScheduleDefaults {
    fn default() -> Self {
        ScheduleDefaults { enabled_for_new_saves: false, every_h: 6, keep: 10 }
    }
}

impl ScheduleDefaults {
    /// Planification d'une nouvelle save (None si désactivée par défaut).
    pub fn for_new_save(&self) -> Option<Schedule> {
        self.enabled_for_new_saves.then(|| Schedule {
            enabled: true,
            mode: "interval".into(),
            every_h: self.every_h.max(1),
            hours: vec![4, 16],
            keep: self.keep.max(1),
            tz_offset_min: 0,
        })
    }
}

/// État d'un mod requis par une save.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModStatus {
    /// Inclus dans le jeu (base, DLC).
    Builtin,
    /// Le zip est dans le dépôt du serveur.
    Present,
    /// À télécharger.
    Missing,
    /// Introuvable sur le portail dans cette version.
    NotFound,
    /// Erreur de téléchargement.
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveMod {
    pub name: String,
    /// Version enregistrée dans la save.
    pub version: String,
    pub crc: u32,
    pub status: ModStatus,
    /// Version choisie à la place (version voisine acceptée par l'admin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
    /// Version voisine proposée quand la version exacte est introuvable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// Désactivé par l'admin : ni lié ni chargé (pour un DLC : désactivé dans la partie).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Ajouté par l'admin (absent de l'en-tête de la save).
    #[serde(default)]
    pub added: bool,
    /// Épinglé à la main : ses mises à jour sont proposées à part, jamais cochées d'office.
    #[serde(default)]
    pub pinned: bool,
}

fn yes() -> bool {
    true
}

impl SaveMod {
    /// Version effectivement chargée.
    pub fn wanted(&self) -> &str {
        self.replacement.as_deref().unwrap_or(&self.version)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveRec {
    pub id: String,
    pub name: String,
    pub game_version: String,
    pub size: u64,
    pub uploaded_at: u64,
    #[serde(default)]
    pub last_played: Option<u64>,
    /// Version du headless à utiliser ; sinon la plus récente installée de la branche.
    #[serde(default)]
    pub headless_version: Option<String>,
    pub mods: Vec<SaveMod>,
    /// Nouvelle partie en cours de création (la carte n'existe pas encore).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub creating: bool,
    /// Sauvegardes planifiées (absent : désactivées).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
    /// Infos des copies `fmm-*.zip` (note, auteur, conservée), par nom de fichier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, FileMeta>,
    /// Réglages runtime-global à appliquer au prochain démarrage (par RCON : la save garde
    /// ses propres valeurs, `mod-settings.dat` ne compte qu'à la création de la carte).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pending_runtime: BTreeMap<String, serde_json::Value>,
    /// Nouvelle version du jeu refusée : les mods de la save ne s'y chargent pas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_blocked: Option<crate::upgrade::Blocked>,
    /// Version acceptée par un admin malgré un test en échec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_accepted: Option<String>,
    /// La carte n'est redessinée que page ouverte, ou à la demande.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub map_manual: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schedule {
    pub enabled: bool,
    /// `interval` (toutes les `every_h` heures) ou `hours` (aux heures listées).
    pub mode: String,
    pub every_h: u32,
    pub hours: Vec<u32>,
    /// Nombre de copies planifiées gardées (hors copies conservées).
    pub keep: u32,
    /// Décalage horaire du navigateur (minutes, UTC+1 = 60) pour le mode `hours`.
    #[serde(default)]
    pub tz_offset_min: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileMeta {
    /// Type des copies nommées librement (manual) ; sinon déduit du préfixe du fichier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub kept: bool,
}

impl SaveRec {
    pub fn branch(&self) -> String {
        branch_of(&self.game_version)
    }
    pub fn ready(&self) -> bool {
        !self.creating && self.mods.iter().filter(|m| m.enabled).all(|m| matches!(m.status, ModStatus::Builtin | ModStatus::Present))
    }

    /// Réactive les mods intégrés dont dépendent les DLC actifs (depuis la 2.1, Space Age et
    /// Quality requièrent `recycler`). Renvoie vrai si la liste a changé.
    pub fn fix_builtin_deps(&mut self) -> bool {
        let dlc_on = self.mods.iter().any(|m| m.enabled && matches!(m.name.as_str(), "space-age" | "quality"));
        let mut changed = false;
        if dlc_on {
            for m in self.mods.iter_mut().filter(|m| m.name == "recycler" && !m.enabled) {
                m.enabled = true;
                changed = true;
            }
        }
        changed
    }
}

/// "2.1.25" -> "2.1".
pub fn branch_of(version: &str) -> String {
    version.split('.').take(2).collect::<Vec<_>>().join(".")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Db {
    /// Figeage involontaire des parties créées par l'interface déjà retiré.
    pub created_saves_unfrozen: bool,
    pub accounts: Vec<Account>,
    pub settings: Settings,
    pub saves: Vec<SaveRec>,
    /// Sessions ouvertes : SHA-256 du jeton -> session (survivent aux redémarrages).
    pub sessions: BTreeMap<String, Session>,
    /// Journal des actions (les plus récentes à la fin).
    pub audit: Vec<AuditEntry>,
    /// Joueurs vus sur le serveur.
    pub players: BTreeMap<String, PlayerRec>,
    pub lists: PlayerLists,
    /// Plugins installés (voir docs/PLUGINS.md).
    pub plugins: BTreeMap<String, crate::plugins::PluginRec>,
    /// Incompatibilités non déclarées, découvertes par les tests de chargement.
    pub found_incompatibilities: Vec<FoundIncompatibility>,
}

/// Deux mods qui ne se chargent pas ensemble, dans les versions testées.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FoundIncompatibility {
    pub a: String,
    pub a_version: String,
    pub b: String,
    pub b_version: String,
    #[serde(default)]
    pub at: u64,
}

impl FoundIncompatibility {
    pub fn same_pair(&self, o: &FoundIncompatibility) -> bool {
        (self.a == o.a && self.b == o.b) || (self.a == o.b && self.b == o.a)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub username: String,
    #[serde(default)]
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: u64,
    pub at: u64,
    /// Compte à l'origine de l'action (None : le serveur lui-même).
    pub user: Option<String>,
    pub action: String,
    pub target: String,
    #[serde(default)]
    pub details: serde_json::Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerRec {
    pub first_seen: u64,
    pub last_seen: u64,
    pub sessions: u32,
    /// Secondes de jeu cumulées.
    pub playtime: u64,
    /// Début de la session en cours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<u64>,
    pub deaths: u32,
    /// Morts par cause (prototype responsable, « ? » si le jeu ne la donne pas).
    pub causes: BTreeMap<String, u32>,
    /// Dernières sessions terminées, de la plus ancienne à la plus récente.
    pub recent: Vec<PlaySession>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlaySession {
    pub start: u64,
    pub end: u64,
    pub save: String,
}

impl PlayerRec {
    /// Termine la session en cours.
    pub fn leave(&mut self, t: u64, save: &str) {
        let Some(start) = self.joined_at.take() else { return };
        self.playtime += t.saturating_sub(start);
        self.last_seen = t;
        self.recent.push(PlaySession { start, end: t.max(start), save: save.into() });
        let extra = self.recent.len().saturating_sub(50);
        self.recent.drain(..extra);
    }

    pub fn died(&mut self, cause: Option<&str>) {
        self.deaths += 1;
        let cause = cause.unwrap_or("?");
        // Nombre de causes borné : les mods peuvent en créer sans limite.
        if self.causes.len() < 100 || self.causes.contains_key(cause) {
            *self.causes.entry(cause.into()).or_default() += 1;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ban {
    pub username: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub by: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listed {
    pub username: String,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub by: Option<String>,
}

/// Listes de joueurs écrites dans server-adminlist.json, server-banlist.json et server-whitelist.json.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerLists {
    pub admins: Vec<Listed>,
    pub bans: Vec<Ban>,
    pub whitelist: Vec<Listed>,
    pub whitelist_enabled: bool,
}

pub struct Inner {
    pub cfg: Config,
    db: Mutex<Db>,
    pub setup_token: Mutex<Option<String>>,
    pub game: Game,
    pub jobs: Jobs,
    pub plugins: crate::plugins::Host,
}

pub type App = Arc<Inner>;

/// Charge l'état depuis le dossier de données (le crée au besoin).
impl Db {
    /// Les parties créées depuis l'interface étaient figées sur leur version de création, sans que
    /// rien ne le montre : elles ne recevaient aucune mise à jour du jeu. Fait une seule fois.
    fn unfreeze_created_saves(&mut self) {
        if std::mem::replace(&mut self.created_saves_unfrozen, true) {
            return;
        }
        for s in &mut self.saves {
            if let Some(v) = s.headless_version.take() {
                tracing::info!("save {} : n'est plus figée sur Factorio {v}, suit les mises à jour de sa branche", s.name);
            }
        }
    }
}

pub fn load(cfg: Config) -> Result<App> {
    {
        for d in [cfg.data.clone(), cfg.saves_dir(), cfg.mods_dir(), cfg.headless_dir(), cfg.cache_dir()] {
            std::fs::create_dir_all(&d).with_context(|| format!("création de {}", d.display()))?;
        }
        let path = cfg.data.join("state.json");
        let mut db: Db = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).with_context(|| format!("lecture de {}", path.display()))?,
            Err(_) => Db::default(),
        };
        // Réparation des saves dont `recycler` a été désactivé par erreur (enregistrée à la
        // prochaine écriture de l'état ; corrigée aussi au lancement en attendant).
        for s in &mut db.saves {
            if s.fix_builtin_deps() {
                tracing::warn!("save {} : recycler réactivé (requis par les DLC actifs)", s.name);
            }
        }
        db.unfreeze_created_saves();
        let setup_token = if db.accounts.is_empty() {
            let t = crate::auth::random_token(12);
            tracing::warn!("Aucun compte : ouvrez l'interface web et créez le compte propriétaire avec le jeton de setup {t}");
            let _ = std::fs::write(cfg.data.join("setup-token.txt"), &t);
            Some(t)
        } else {
            None
        };
        Ok(Arc::new(Inner {
            cfg,
            db: Mutex::new(db),
            setup_token: Mutex::new(setup_token),
            game: Game::new(),
            jobs: Jobs::default(),
            plugins: crate::plugins::Host::new(),
        }))
    }
}

impl Inner {
    pub fn db(&self) -> MutexGuard<'_, Db> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Modifie l'état et l'enregistre (écriture atomique).
    pub fn update<T>(&self, f: impl FnOnce(&mut Db) -> T) -> Result<T> {
        let mut db = self.db();
        let out = f(&mut db);
        write_atomic(&self.cfg.data.join("state.json"), &serde_json::to_vec_pretty(&*db)?)?;
        Ok(out)
    }

    /// Ajoute une entrée au journal (2000 au plus).
    pub fn audit(&self, user: Option<&str>, action: &str, target: impl Into<String>, details: serde_json::Value) {
        let _ = self.update(|db| {
            let id = db.audit.last().map(|e| e.id + 1).unwrap_or(1);
            db.audit.push(AuditEntry { id, at: now(), user: user.map(str::to_string), action: action.into(), target: target.into(), details });
            let len = db.audit.len();
            if len > 2000 {
                db.audit.drain(..len - 2000);
            }
        });
    }

    pub fn save_dir(&self, id: &str) -> PathBuf {
        self.cfg.saves_dir().join(id)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
