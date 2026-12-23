//! Bibliothèque persistante : schéma SQLite versionné, migrations, hot cues,
//! import, collections, aide à la sélection, automix et YouTube Music.

pub mod auto_dj;
pub mod automix;
pub mod background;
pub mod backup;
pub mod http;
pub mod id3;
pub mod import;
pub mod rules;
pub mod youtube;

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::analysis::BeatGrid;
use crate::deck::{HotCueBank, HOT_CUE_SLOTS};

/// Version courante du schéma SQLite.
pub const SCHEMA_VERSION: u32 = 2;

const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE IF NOT EXISTS tracks (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    title TEXT,
    artist TEXT,
    album TEXT,
    duration_seconds REAL,
    bpm REAL,
    musical_key TEXT,
    energy INTEGER,
    file_hash TEXT,
    added_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS tags (
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    PRIMARY KEY (track_id, name)
);
CREATE TABLE IF NOT EXISTS crates (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS crate_tracks (
    crate_id INTEGER NOT NULL REFERENCES crates(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    PRIMARY KEY (crate_id, track_id)
);
CREATE TABLE IF NOT EXISTS playlists (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('manual', 'smart')),
    rules TEXT,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);
CREATE TABLE IF NOT EXISTS hot_cues (
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    slot INTEGER NOT NULL CHECK (slot >= 0 AND slot < 8),
    seconds REAL NOT NULL CHECK (seconds >= 0),
    name TEXT NOT NULL,
    PRIMARY KEY (track_id, slot)
);
CREATE TABLE IF NOT EXISTS beatgrids (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    bpm REAL NOT NULL CHECK (bpm > 0),
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS beatgrid_anchors (
    track_id INTEGER NOT NULL REFERENCES beatgrids(track_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    seconds REAL NOT NULL,
    bpm REAL NOT NULL CHECK (bpm > 0),
    PRIMARY KEY (track_id, position)
);
CREATE TABLE IF NOT EXISTS history (
    id INTEGER PRIMARY KEY,
    track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
    played_at INTEGER NOT NULL,
    deck INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#,
    r#"
CREATE TABLE IF NOT EXISTS covers (
    track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    mime TEXT NOT NULL,
    data BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS cache_entries (
    cache_key TEXT PRIMARY KEY,
    nonce BLOB NOT NULL,
    ciphertext BLOB NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS oauth_tokens (
    provider TEXT PRIMARY KEY,
    nonce BLOB NOT NULL,
    ciphertext BLOB NOT NULL,
    updated_at INTEGER NOT NULL
);
"#,
];

/// Erreur d'accès à la bibliothèque SQLite.
#[derive(Debug)]
pub enum LibraryError {
    /// Erreur SQLite.
    Sqlite(rusqlite::Error),
    /// Erreur du système de fichiers.
    Io(std::io::Error),
    /// Base créée par une version plus récente de l'application.
    SchemaTooRecent(u32),
    /// Donnée ou format invalide.
    Format(String),
    /// Erreur réseau lors d'un échange HTTP.
    Network(String),
    /// Échec d'authentification ou de déchiffrement.
    Crypto(String),
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(error) => write!(formatter, "base SQLite : {error}"),
            Self::Io(error) => write!(formatter, "stockage : {error}"),
            Self::SchemaTooRecent(version) => write!(
                formatter,
                "schéma SQLite {version} plus récent que la version supportée {SCHEMA_VERSION}"
            ),
            Self::Format(message) => write!(formatter, "format invalide : {message}"),
            Self::Network(message) => write!(formatter, "réseau : {message}"),
            Self::Crypto(message) => write!(formatter, "chiffrement : {message}"),
        }
    }
}

impl std::error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::SchemaTooRecent(_) | Self::Format(_) | Self::Network(_) | Self::Crypto(_) => None,
        }
    }
}

impl From<rusqlite::Error> for LibraryError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<std::io::Error> for LibraryError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Emplacement standard de la base dans la configuration utilisateur.
pub fn default_database_path() -> Option<PathBuf> {
    crate::config::config_dir().map(|dir| dir.join("seamless.db"))
}

/// Base SQLite de la bibliothèque, ouverte avec son schéma à jour.
pub struct Library {
    connection: Connection,
}

impl Library {
    /// Ouvre (ou crée) la base sur disque et applique les migrations.
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        Self::from_connection(connection)
    }

    /// Ouvre une base en mémoire pour les tests ou un usage éphémère.
    pub fn open_in_memory() -> Result<Self, LibraryError> {
        let connection = Connection::open_in_memory()?;
        Self::from_connection(connection)
    }

    fn from_connection(connection: Connection) -> Result<Self, LibraryError> {
        connection.busy_timeout(Duration::from_secs(5))?;
        // WAL laisse l'UI lire pendant l'import en arrière-plan ; best-effort si indisponible.
        let _: Result<String, rusqlite::Error> =
            connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0));
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        let mut library = Self { connection };
        library.migrate()?;
        Ok(library)
    }

    /// Lit la version de schéma (`PRAGMA user_version`).
    pub fn schema_version(&self) -> Result<u32, LibraryError> {
        let version: i64 = self
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        Ok(u32::try_from(version.max(0)).unwrap_or(u32::MAX))
    }

    /// Applique les migrations manquantes dans une transaction ; idempotent.
    pub fn migrate(&mut self) -> Result<(), LibraryError> {
        let current = self.schema_version()?;
        if current > SCHEMA_VERSION {
            return Err(LibraryError::SchemaTooRecent(current));
        }
        if current == SCHEMA_VERSION {
            return Ok(());
        }
        let transaction = self.connection.transaction()?;
        for (index, migration) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            transaction.execute_batch(migration)?;
            let version = u32::try_from(index + 1).unwrap_or(SCHEMA_VERSION);
            transaction.pragma_update(None, "user_version", i64::from(version))?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Enregistre les hot cues d'une piste (remplace les cues existants).
    pub fn save_hot_cues(
        &mut self,
        track_path: &Path,
        bank: &HotCueBank,
    ) -> Result<(), LibraryError> {
        let key = track_key(track_path);
        let now = now_unix_seconds();
        let transaction = self.connection.transaction()?;
        let track_id = ensure_track(&transaction, &key, now)?;
        transaction.execute("DELETE FROM hot_cues WHERE track_id = ?1", [track_id])?;
        for slot in 0..HOT_CUE_SLOTS {
            if let Some(cue) = bank.get(slot) {
                transaction.execute(
                    "INSERT INTO hot_cues (track_id, slot, seconds, name) VALUES (?1, ?2, ?3, ?4)",
                    params![track_id, slot as i64, cue.seconds, cue.name],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Importe une fois les hot cues du fichier TSV de la Phase 2.
    ///
    /// Les cues déjà présents en base ne sont pas écrasés. Un marqueur dans
    /// `settings` rend l'import idempotent après le premier passage.
    pub fn import_legacy_hot_cues(&mut self, store_path: &Path) -> Result<usize, LibraryError> {
        let content = match fs::read_to_string(store_path) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut lines = content.lines();
        if lines.next() != Some("seamless-hot-cues-v1") {
            return Ok(0);
        }
        let transaction = self.connection.transaction()?;
        let already: Option<String> = transaction
            .query_row(
                "SELECT value FROM settings WHERE key = 'legacy_hot_cues_imported'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if already.is_some() {
            return Ok(0);
        }
        let now = now_unix_seconds();
        let mut imported = 0usize;
        for line in lines {
            let mut fields = line.split('\t');
            let (Some(key), Some(slot), Some(seconds), Some(name)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let (Ok(slot), Ok(seconds)) = (slot.parse::<usize>(), seconds.parse::<f64>()) else {
                continue;
            };
            if key.is_empty() || !seconds.is_finite() || seconds < 0.0 || slot >= HOT_CUE_SLOTS {
                continue;
            }
            let track_key = unescape_legacy_field(key);
            let track_id = ensure_track(&transaction, &track_key, now)?;
            imported += transaction.execute(
                "INSERT OR IGNORE INTO hot_cues (track_id, slot, seconds, name) VALUES (?1, ?2, ?3, ?4)",
                params![track_id, slot as i64, seconds, unescape_legacy_field(name)],
            )?;
        }
        transaction.execute(
            "INSERT INTO settings (key, value) VALUES ('legacy_hot_cues_imported', '1')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )?;
        transaction.commit()?;
        Ok(imported)
    }

    /// Charge les hot cues d'une piste ; une piste absente renvoie une banque vide.
    pub fn load_hot_cues(&self, track_path: &Path) -> Result<HotCueBank, LibraryError> {
        let key = track_key(track_path);
        let mut bank = HotCueBank::new();
        let Some(track_id) = track_id(&self.connection, &key)? else {
            return Ok(bank);
        };
        let mut statement = self.connection.prepare(
            "SELECT slot, seconds, name FROM hot_cues WHERE track_id = ?1 ORDER BY slot",
        )?;
        let rows = statement.query_map([track_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (slot, seconds, name) = row?;
            let Ok(slot) = usize::try_from(slot) else {
                continue;
            };
            if bank.set(slot, seconds) {
                bank.rename(slot, name);
            }
        }
        Ok(bank)
    }
}

fn track_key(track_path: &Path) -> String {
    fs::canonicalize(track_path)
        .unwrap_or_else(|_| track_path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

fn track_id(connection: &Connection, key: &str) -> Result<Option<i64>, rusqlite::Error> {
    connection
        .query_row("SELECT id FROM tracks WHERE path = ?1", [key], |row| {
            row.get(0)
        })
        .optional()
}

fn ensure_track(connection: &Connection, key: &str, now: i64) -> Result<i64, rusqlite::Error> {
    connection.execute(
        "INSERT INTO tracks (path, added_at, updated_at) VALUES (?1, ?2, ?2)
         ON CONFLICT(path) DO UPDATE SET updated_at = excluded.updated_at",
        params![key, now],
    )?;
    connection.query_row("SELECT id FROM tracks WHERE path = ?1", [key], |row| {
        row.get(0)
    })
}

/// Piste persistée dans la bibliothèque.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// Identifiant SQLite.
    pub id: i64,
    /// Chemin de la piste.
    pub path: String,
    /// Titre.
    pub title: String,
    /// Artiste.
    pub artist: String,
    /// Album.
    pub album: String,
    /// Durée en secondes.
    pub duration_seconds: Option<f64>,
    /// Tempo analysé ou manuel.
    pub bpm: Option<f32>,
    /// Tonalité musicale.
    pub musical_key: Option<String>,
    /// Énergie (0–100).
    pub energy: Option<u8>,
    /// Empreinte SHA-256 du fichier.
    pub file_hash: Option<String>,
    /// Date d'ajout (timestamp Unix).
    pub added_at: i64,
    /// Date de dernière mise à jour (timestamp Unix).
    pub updated_at: i64,
}

const TRACK_COLUMNS: &str = "id, path, COALESCE(title, ''), COALESCE(artist, ''), COALESCE(album, ''), duration_seconds, bpm, musical_key, energy, file_hash, added_at, updated_at";

fn track_from_row(row: &Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        duration_seconds: row.get(5)?,
        bpm: row.get::<_, Option<f64>>(6)?.map(|value| value as f32),
        musical_key: row.get(7)?,
        energy: row
            .get::<_, Option<i64>>(8)?
            .and_then(|value| u8::try_from(value).ok()),
        file_hash: row.get(9)?,
        added_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

/// Champ de tri multi-colonnes de la bibliothèque.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackField {
    /// Titre.
    Title,
    /// Artiste.
    Artist,
    /// Album.
    Album,
    /// Tempo.
    Bpm,
    /// Tonalité.
    Key,
    /// Énergie.
    Energy,
    /// Durée.
    Duration,
    /// Date d'ajout.
    Added,
}

/// Clé de tri et sens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackSort {
    /// Champ trié.
    pub field: TrackField,
    /// Ordre décroissant si vrai.
    pub descending: bool,
}

/// Type de playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistKind {
    /// Playlist manuelle ordonnée.
    Manual,
    /// Playlist intelligente évaluée par règles.
    Smart,
}

impl PlaylistKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Smart => "smart",
        }
    }

    fn from_sql(value: &str) -> Self {
        if value == "smart" {
            Self::Smart
        } else {
            Self::Manual
        }
    }
}

/// Crate manuel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crate {
    /// Identifiant SQLite.
    pub id: i64,
    /// Nom.
    pub name: String,
    /// Date de création (timestamp Unix).
    pub created_at: i64,
}

/// Playlist manuelle ou intelligente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// Identifiant SQLite.
    pub id: i64,
    /// Nom.
    pub name: String,
    /// Type de playlist.
    pub kind: PlaylistKind,
    /// Règles textuelles pour une playlist intelligente.
    pub rules: Option<String>,
    /// Date de création (timestamp Unix).
    pub created_at: i64,
}

/// Entrée de l'historique de lecture.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    /// Identifiant SQLite.
    pub id: i64,
    /// Piste jouée, si toujours présente.
    pub track: Option<Track>,
    /// Date de lecture (timestamp Unix).
    pub played_at: i64,
    /// Index de platine.
    pub deck: i64,
}

impl Library {
    fn query_tracks(
        &self,
        sql: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Track>, LibraryError> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement.query_map(params, track_from_row)?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row?);
        }
        Ok(tracks)
    }

    /// Liste toutes les pistes triées par chemin.
    pub fn list_tracks(&self) -> Result<Vec<Track>, LibraryError> {
        self.query_tracks(
            &format!("SELECT {TRACK_COLUMNS} FROM tracks ORDER BY path COLLATE NOCASE"),
            &[],
        )
    }

    /// Lit une piste par identifiant.
    pub fn get_track(&self, track_id: i64) -> Result<Option<Track>, LibraryError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {TRACK_COLUMNS} FROM tracks WHERE id = ?1"),
                [track_id],
                track_from_row,
            )
            .optional()?)
    }

    /// Met à jour les données d'analyse d'une piste.
    pub fn update_track_analysis(
        &mut self,
        track_id: i64,
        bpm: Option<f32>,
        musical_key: Option<&str>,
        energy: Option<u8>,
    ) -> Result<(), LibraryError> {
        if let Some(value) = bpm {
            if !value.is_finite() || value <= 0.0 {
                return Err(LibraryError::Format(format!("BPM invalide : {value}")));
            }
        }
        let key = musical_key.and_then(|value| {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
        let changed = self.connection.execute(
            "UPDATE tracks SET bpm = ?1, musical_key = ?2, energy = ?3, updated_at = ?4 WHERE id = ?5",
            params![
                bpm.map(f64::from),
                key,
                energy.map(i64::from),
                now_unix_seconds(),
                track_id
            ],
        )?;
        if changed == 0 {
            return Err(LibraryError::Format(format!("piste {track_id} inconnue")));
        }
        Ok(())
    }

    /// Recherche floue (sous-chaîne ou sous-séquence) et tri multi-colonnes.
    pub fn search_tracks(
        &self,
        query: &str,
        sorts: &[TrackSort],
    ) -> Result<Vec<Track>, LibraryError> {
        let mut tracks = self.list_tracks()?;
        let tokens: Vec<String> = query
            .split_whitespace()
            .map(str::to_lowercase)
            .filter(|token| !token.is_empty())
            .collect();
        if !tokens.is_empty() {
            tracks.retain(|track| {
                let haystack =
                    format!("{} {} {}", track.title, track.artist, track.album).to_lowercase();
                tokens
                    .iter()
                    .all(|token| fuzzy_token_matches(token, &haystack))
            });
        }
        if !sorts.is_empty() {
            tracks.sort_by(|left, right| compare_tracks(left, right, sorts));
        }
        Ok(tracks)
    }

    /// Crée un crate et renvoie son identifiant.
    pub fn create_crate(&mut self, name: &str) -> Result<i64, LibraryError> {
        let name = required_name(name, "crate")?;
        self.connection.execute(
            "INSERT INTO crates (name, created_at) VALUES (?1, ?2)",
            params![name, now_unix_seconds()],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Liste les crates par nom.
    pub fn list_crates(&self) -> Result<Vec<Crate>, LibraryError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, created_at FROM crates ORDER BY name COLLATE NOCASE")?;
        let rows = statement.query_map([], |row| {
            Ok(Crate {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
            })
        })?;
        let mut crates = Vec::new();
        for row in rows {
            crates.push(row?);
        }
        Ok(crates)
    }

    /// Supprime un crate.
    pub fn delete_crate(&mut self, crate_id: i64) -> Result<(), LibraryError> {
        self.connection
            .execute("DELETE FROM crates WHERE id = ?1", [crate_id])?;
        Ok(())
    }

    /// Renomme un crate existant.
    pub fn rename_crate(&mut self, crate_id: i64, new_name: &str) -> Result<(), LibraryError> {
        let name = required_name(new_name, "crate")?;
        let changed = self.connection.execute(
            "UPDATE crates SET name = ?1 WHERE id = ?2",
            params![name, crate_id],
        )?;
        if changed == 0 {
            return Err(LibraryError::Format(format!("crate {crate_id} inconnu")));
        }
        Ok(())
    }

    /// Ajoute une piste à un crate (idempotent).
    pub fn add_track_to_crate(&mut self, crate_id: i64, track_id: i64) -> Result<(), LibraryError> {
        self.connection.execute(
            "INSERT OR IGNORE INTO crate_tracks (crate_id, track_id, position)
             VALUES (?1, ?2, COALESCE((SELECT MAX(position) + 1 FROM crate_tracks WHERE crate_id = ?1), 0))",
            params![crate_id, track_id],
        )?;
        Ok(())
    }

    /// Retire une piste d'un crate.
    pub fn remove_track_from_crate(
        &mut self,
        crate_id: i64,
        track_id: i64,
    ) -> Result<(), LibraryError> {
        self.connection.execute(
            "DELETE FROM crate_tracks WHERE crate_id = ?1 AND track_id = ?2",
            params![crate_id, track_id],
        )?;
        Ok(())
    }

    /// Liste les pistes d'un crate dans leur ordre.
    pub fn crate_tracks(&self, crate_id: i64) -> Result<Vec<Track>, LibraryError> {
        self.query_tracks(
            &format!(
                "SELECT {TRACK_COLUMNS} FROM tracks
                 WHERE id IN (SELECT track_id FROM crate_tracks WHERE crate_id = ?1)
                 ORDER BY (SELECT position FROM crate_tracks WHERE crate_id = ?1 AND track_id = tracks.id)"
            ),
            &[&crate_id],
        )
    }

    /// Crée une playlist manuelle ou intelligente.
    pub fn create_playlist(
        &mut self,
        name: &str,
        kind: PlaylistKind,
        rules: Option<&str>,
    ) -> Result<i64, LibraryError> {
        let name = required_name(name, "playlist")?;
        let rules_text = match kind {
            PlaylistKind::Smart => {
                let text = rules
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| {
                        LibraryError::Format(
                            "règles requises pour une playlist intelligente".into(),
                        )
                    })?;
                rules::SmartRules::parse(text).map_err(LibraryError::Format)?;
                Some(text.to_string())
            }
            PlaylistKind::Manual => None,
        };
        self.connection.execute(
            "INSERT INTO playlists (name, kind, rules, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![name, kind.as_str(), rules_text, now_unix_seconds()],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    /// Liste les playlists par nom.
    pub fn list_playlists(&self) -> Result<Vec<Playlist>, LibraryError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, kind, rules, created_at FROM playlists ORDER BY name COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            let kind: String = row.get(2)?;
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                kind: PlaylistKind::from_sql(&kind),
                rules: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        let mut playlists = Vec::new();
        for row in rows {
            playlists.push(row?);
        }
        Ok(playlists)
    }

    /// Supprime une playlist.
    pub fn delete_playlist(&mut self, playlist_id: i64) -> Result<(), LibraryError> {
        self.connection
            .execute("DELETE FROM playlists WHERE id = ?1", [playlist_id])?;
        Ok(())
    }

    /// Renomme une playlist existante.
    pub fn rename_playlist(
        &mut self,
        playlist_id: i64,
        new_name: &str,
    ) -> Result<(), LibraryError> {
        let name = required_name(new_name, "playlist")?;
        let changed = self.connection.execute(
            "UPDATE playlists SET name = ?1 WHERE id = ?2",
            params![name, playlist_id],
        )?;
        if changed == 0 {
            return Err(LibraryError::Format(format!(
                "playlist {playlist_id} inconnue"
            )));
        }
        Ok(())
    }

    /// Remplace les règles d'une playlist intelligente après validation.
    pub fn update_playlist_rules(
        &mut self,
        playlist_id: i64,
        rules_text: &str,
    ) -> Result<(), LibraryError> {
        let text = rules_text.trim();
        if text.is_empty() {
            return Err(LibraryError::Format("règles vides".into()));
        }
        rules::SmartRules::parse(text).map_err(LibraryError::Format)?;
        let kind: Option<String> = self
            .connection
            .query_row(
                "SELECT kind FROM playlists WHERE id = ?1",
                [playlist_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(kind) = kind else {
            return Err(LibraryError::Format(format!(
                "playlist {playlist_id} inconnue"
            )));
        };
        if PlaylistKind::from_sql(&kind) != PlaylistKind::Smart {
            return Err(LibraryError::Format(
                "règles réservées aux playlists intelligentes".into(),
            ));
        }
        self.connection.execute(
            "UPDATE playlists SET rules = ?1 WHERE id = ?2",
            params![text, playlist_id],
        )?;
        Ok(())
    }

    /// Ajoute une piste à une playlist (idempotent).
    pub fn add_track_to_playlist(
        &mut self,
        playlist_id: i64,
        track_id: i64,
    ) -> Result<(), LibraryError> {
        self.connection.execute(
            "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position)
             VALUES (?1, ?2, COALESCE((SELECT MAX(position) + 1 FROM playlist_tracks WHERE playlist_id = ?1), 0))",
            params![playlist_id, track_id],
        )?;
        Ok(())
    }

    /// Retire une piste d'une playlist.
    pub fn remove_track_from_playlist(
        &mut self,
        playlist_id: i64,
        track_id: i64,
    ) -> Result<(), LibraryError> {
        self.connection.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id],
        )?;
        Ok(())
    }

    /// Évalue les pistes d'une playlist (règles pour une playlist intelligente).
    pub fn playlist_tracks(&self, playlist_id: i64) -> Result<Vec<Track>, LibraryError> {
        let playlist: Option<(String, Option<String>)> = self
            .connection
            .query_row(
                "SELECT kind, rules FROM playlists WHERE id = ?1",
                [playlist_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((kind, rules_text)) = playlist else {
            return Ok(Vec::new());
        };
        if PlaylistKind::from_sql(&kind) == PlaylistKind::Smart {
            let rules_text = rules_text.unwrap_or_default();
            let rules = rules::SmartRules::parse(&rules_text).map_err(LibraryError::Format)?;
            let mut tracks = self.list_tracks()?;
            tracks.retain(|track| rules.matches(track));
            Ok(tracks)
        } else {
            self.query_tracks(
                &format!(
                    "SELECT {TRACK_COLUMNS} FROM tracks
                     WHERE id IN (SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1)
                     ORDER BY (SELECT position FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = tracks.id)"
                ),
                &[&playlist_id],
            )
        }
    }

    /// Enregistre une lecture dans l'historique.
    pub fn record_history(&mut self, track_id: i64, deck: i64) -> Result<(), LibraryError> {
        self.connection.execute(
            "INSERT INTO history (track_id, played_at, deck) VALUES (?1, ?2, ?3)",
            params![track_id, now_unix_seconds(), deck],
        )?;
        Ok(())
    }

    /// Lit les dernières lectures, plus récentes d'abord.
    pub fn recent_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, LibraryError> {
        let mut statement = self.connection.prepare(
            "SELECT id, track_id, played_at, deck FROM history ORDER BY played_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let raw = rows.collect::<Result<Vec<_>, _>>()?;
        let mut entries = Vec::with_capacity(raw.len());
        for (id, track_id, played_at, deck) in raw {
            let track = match track_id {
                Some(id) => self.get_track(id)?,
                None => None,
            };
            entries.push(HistoryEntry {
                id,
                track,
                played_at,
                deck,
            });
        }
        Ok(entries)
    }

    /// Lit un réglage texte par clé dans la table `settings`.
    pub fn get_setting(&self, key: &str) -> Result<Option<String>, LibraryError> {
        Ok(self
            .connection
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }

    /// Écrit ou remplace un réglage texte (upsert) dans la table `settings`.
    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<(), LibraryError> {
        self.connection.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Enregistre la pochette d'une piste.
    pub fn save_cover(
        &mut self,
        track_id: i64,
        mime: &str,
        data: &[u8],
    ) -> Result<(), LibraryError> {
        self.connection.execute(
            "INSERT INTO covers (track_id, mime, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id) DO UPDATE SET mime = excluded.mime, data = excluded.data",
            params![track_id, mime, data],
        )?;
        Ok(())
    }

    /// Lit la pochette d'une piste.
    pub fn load_cover(&self, track_id: i64) -> Result<Option<(String, Vec<u8>)>, LibraryError> {
        Ok(self
            .connection
            .query_row(
                "SELECT mime, data FROM covers WHERE track_id = ?1",
                [track_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Enregistre la beatgrid d'une piste (remplace ancres et tempo existants).
    pub fn save_beatgrid(
        &mut self,
        track_path: &Path,
        grid: &BeatGrid,
    ) -> Result<(), LibraryError> {
        let anchors = grid.anchors();
        let Some(first) = anchors.first() else {
            return Err(LibraryError::Format("beatgrid vide".into()));
        };
        for anchor in anchors {
            if !anchor.seconds.is_finite() || !anchor.bpm.is_finite() || anchor.bpm <= 0.0 {
                return Err(LibraryError::Format("ancre de beatgrid invalide".into()));
            }
        }
        let key = track_key(track_path);
        let now = now_unix_seconds();
        let transaction = self.connection.transaction()?;
        let track_id = ensure_track(&transaction, &key, now)?;
        transaction.execute(
            "INSERT INTO beatgrids (track_id, bpm, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id) DO UPDATE SET bpm = excluded.bpm, updated_at = excluded.updated_at",
            params![track_id, f64::from(first.bpm), now],
        )?;
        transaction.execute(
            "DELETE FROM beatgrid_anchors WHERE track_id = ?1",
            [track_id],
        )?;
        for (position, anchor) in anchors.iter().enumerate() {
            transaction.execute(
                "INSERT INTO beatgrid_anchors (track_id, position, seconds, bpm) VALUES (?1, ?2, ?3, ?4)",
                params![
                    track_id,
                    position as i64,
                    anchor.seconds,
                    f64::from(anchor.bpm)
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Lit la beatgrid d'une piste, si elle a été enregistrée.
    pub fn load_beatgrid(&self, track_path: &Path) -> Result<Option<BeatGrid>, LibraryError> {
        let key = track_key(track_path);
        let Some(track_id) = track_id(&self.connection, &key)? else {
            return Ok(None);
        };
        let exists: Option<i64> = self
            .connection
            .query_row(
                "SELECT track_id FROM beatgrids WHERE track_id = ?1",
                [track_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(None);
        }
        let mut statement = self.connection.prepare(
            "SELECT seconds, bpm FROM beatgrid_anchors WHERE track_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map([track_id], |row| {
            Ok((row.get::<_, f64>(0)?, row.get::<_, f64>(1)?))
        })?;
        let raw = rows.collect::<Result<Vec<_>, _>>()?;
        let Some((first_seconds, first_bpm)) = raw.first().copied() else {
            return Ok(None);
        };
        let mut grid = BeatGrid::new(first_seconds, first_bpm as f32)
            .ok_or_else(|| LibraryError::Format("beatgrid corrompu".into()))?;
        for (seconds, bpm) in raw.into_iter().skip(1) {
            if !grid.add_anchor(seconds, bpm as f32) {
                return Err(LibraryError::Format("ancre de beatgrid invalide".into()));
            }
        }
        Ok(Some(grid))
    }
}

fn unescape_legacy_field(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        match chars.next() {
            Some('t') => result.push('\t'),
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some(other) => result.push(other),
            None => result.push('\\'),
        }
    }
    result
}

fn required_name<'a>(name: &'a str, label: &str) -> Result<&'a str, LibraryError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        Err(LibraryError::Format(format!("nom de {label} vide")))
    } else {
        Ok(trimmed)
    }
}

fn fuzzy_token_matches(token: &str, haystack: &str) -> bool {
    if haystack.contains(token) {
        return true;
    }
    let mut chars = haystack.chars();
    token
        .chars()
        .all(|wanted| chars.any(|candidate| candidate == wanted))
}

fn compare_tracks(left: &Track, right: &Track, sorts: &[TrackSort]) -> Ordering {
    for sort in sorts {
        let ordering = compare_track_field(left, right, sort.field);
        let ordering = if sort.descending {
            ordering.reverse()
        } else {
            ordering
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.id.cmp(&right.id)
}

fn compare_track_field(left: &Track, right: &Track, field: TrackField) -> Ordering {
    match field {
        TrackField::Title => compare_text(&left.title, &right.title),
        TrackField::Artist => compare_text(&left.artist, &right.artist),
        TrackField::Album => compare_text(&left.album, &right.album),
        TrackField::Bpm => compare_optional(left.bpm, right.bpm),
        TrackField::Key => {
            compare_optional_text(left.musical_key.as_deref(), right.musical_key.as_deref())
        }
        TrackField::Energy => compare_optional(left.energy, right.energy),
        TrackField::Duration => compare_optional(left.duration_seconds, right.duration_seconds),
        TrackField::Added => left.added_at.cmp(&right.added_at),
    }
}

fn compare_text(left: &str, right: &str) -> Ordering {
    left.to_lowercase().cmp(&right.to_lowercase())
}

fn compare_optional_text(left: Option<&str>, right: Option<&str>) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => compare_text(left, right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_optional<T: PartialOrd>(left: Option<T>, right: Option<T>) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_creates_tables_and_is_idempotent() {
        assert_eq!(MIGRATIONS.len(), SCHEMA_VERSION as usize);
        let mut library = Library::open_in_memory().expect("base mémoire");
        assert_eq!(library.schema_version().expect("version"), SCHEMA_VERSION);
        let tables: Vec<String> = {
            let mut statement = library
                .connection
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
                .expect("requête tables");
            let rows = statement
                .query_map([], |row| row.get(0))
                .expect("lignes tables");
            rows.filter_map(Result::ok).collect()
        };
        for expected in [
            "beatgrid_anchors",
            "beatgrids",
            "cache_entries",
            "covers",
            "crate_tracks",
            "crates",
            "history",
            "hot_cues",
            "oauth_tokens",
            "playlist_tracks",
            "playlists",
            "settings",
            "tracks",
            "tags",
        ] {
            assert!(
                tables.iter().any(|name| name == expected),
                "table {expected}"
            );
        }
        library.migrate().expect("migration idempotente");
        assert_eq!(library.schema_version().expect("version"), SCHEMA_VERSION);
    }

    #[test]
    fn settings_get_set_upsert() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        assert_eq!(
            library.get_setting("auto_dj.config.v1").expect("absent"),
            None
        );
        library
            .set_setting("auto_dj.config.v1", "{\"v\":1}")
            .expect("écriture");
        assert_eq!(
            library
                .get_setting("auto_dj.config.v1")
                .expect("lecture")
                .as_deref(),
            Some("{\"v\":1}")
        );
        library
            .set_setting("auto_dj.config.v1", "{\"v\":2}")
            .expect("mise à jour");
        assert_eq!(
            library
                .get_setting("auto_dj.config.v1")
                .expect("relecture")
                .as_deref(),
            Some("{\"v\":2}")
        );
    }

    #[test]
    fn recent_schema_is_rejected() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        library
            .connection
            .pragma_update(None, "user_version", 99_i64)
            .expect("version forcée");
        assert!(matches!(
            library.migrate(),
            Err(LibraryError::SchemaTooRecent(99))
        ));
    }

    #[test]
    fn hot_cues_roundtrip_and_isolate_tracks() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let track_a = Path::new("phase3-track-a.wav");
        let track_b = Path::new("phase3-track-b.wav");
        let mut bank = HotCueBank::new();
        assert!(bank.set(0, 12.5));
        assert!(bank.set(7, 90.0));
        assert!(bank.rename(0, "Intro été".to_string()));
        library.save_hot_cues(track_a, &bank).expect("sauvegarde");
        let loaded = library.load_hot_cues(track_a).expect("chargement");
        assert_eq!(loaded, bank);
        assert_eq!(
            library.load_hot_cues(track_b).expect("absente"),
            HotCueBank::new()
        );

        assert!(bank.clear(7));
        assert!(bank.rename(0, "Départ".to_string()));
        library.save_hot_cues(track_a, &bank).expect("mise à jour");
        assert_eq!(library.load_hot_cues(track_a).expect("rechargement"), bank);
    }

    #[test]
    fn imports_legacy_hot_cues_once() {
        let path = std::env::temp_dir().join(format!(
            "seamless-legacy-cues-{}-{}.tsv",
            std::process::id(),
            now_unix_seconds()
        ));
        fs::write(
            &path,
            "seamless-hot-cues-v1\nphase3-legacy.wav\t0\t12.5\tIntro\nphase3-legacy.wav\t2\t42\tDrop\n",
        )
        .expect("fichier TSV");
        let mut library = Library::open_in_memory().expect("base mémoire");
        assert_eq!(library.import_legacy_hot_cues(&path).expect("import"), 2);
        let bank = library
            .load_hot_cues(Path::new("phase3-legacy.wav"))
            .expect("chargement");
        assert_eq!(bank.get(0).expect("cue 0").name, "Intro");
        assert_eq!(bank.get(2).expect("cue 2").seconds, 42.0);
        assert_eq!(
            library.import_legacy_hot_cues(&path).expect("idempotent"),
            0
        );
        let _ = fs::remove_file(&path);
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_track(
        library: &Library,
        path: &str,
        title: &str,
        artist: &str,
        album: &str,
        bpm: f32,
        key: &str,
        energy: u8,
    ) -> i64 {
        ensure_track(&library.connection, path, 100).expect("piste");
        let track_id = track_id(&library.connection, path)
            .expect("recherche piste")
            .expect("identifiant piste");
        library
            .connection
            .execute(
                "UPDATE tracks SET title = ?1, artist = ?2, album = ?3, duration_seconds = ?4,
                 bpm = ?5, musical_key = ?6, energy = ?7 WHERE id = ?8",
                params![
                    title,
                    artist,
                    album,
                    180.0,
                    f64::from(bpm),
                    key,
                    i64::from(energy),
                    track_id
                ],
            )
            .expect("mise à jour piste");
        track_id
    }

    fn ids(tracks: Vec<Track>) -> Vec<i64> {
        tracks.into_iter().map(|track| track.id).collect()
    }

    #[test]
    fn searches_fuzzily_and_sorts_multiple_columns() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let ghost = insert_track(
            &library,
            "phase3-ghost.wav",
            "Ghosts 'n' Stuff",
            "Deadmau5",
            "For Lack of a Better Name",
            128.0,
            "8A",
            8,
        );
        let strobe = insert_track(
            &library,
            "phase3-strobe.wav",
            "Strobe",
            "Deadmau5",
            "For Lack of a Better Name",
            130.0,
            "8A",
            9,
        );
        let levels = insert_track(
            &library,
            "phase3-levels.wav",
            "Levels",
            "Avicii",
            "True",
            126.0,
            "12B",
            9,
        );

        let fuzzy = library
            .search_tracks("ghsts", &[])
            .expect("recherche floue");
        assert_eq!(ids(fuzzy), vec![ghost]);
        let multi_token = library
            .search_tracks("ghost deadmau", &[])
            .expect("recherche multi-tokens");
        assert_eq!(ids(multi_token), vec![ghost]);
        let sorted = library
            .search_tracks(
                "",
                &[
                    TrackSort {
                        field: TrackField::Artist,
                        descending: false,
                    },
                    TrackSort {
                        field: TrackField::Bpm,
                        descending: true,
                    },
                ],
            )
            .expect("tri multi-colonnes");
        assert_eq!(ids(sorted), vec![levels, strobe, ghost]);

        library
            .update_track_analysis(ghost, Some(132.0), Some(" 9A "), Some(7))
            .expect("mise à jour analyse");
        let updated = library.get_track(ghost).expect("lecture").expect("piste");
        assert_eq!(updated.bpm, Some(132.0));
        assert_eq!(updated.musical_key.as_deref(), Some("9A"));
        assert_eq!(updated.energy, Some(7));
        assert!(library
            .update_track_analysis(ghost, Some(0.0), None, None)
            .is_err());
        assert!(library
            .update_track_analysis(999_999, Some(128.0), None, None)
            .is_err());
    }

    #[test]
    fn crates_and_playlists_preserve_order_and_evaluate_smart_rules() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let a = insert_track(
            &library,
            "phase3-a.wav",
            "Alpha",
            "Artist",
            "Album",
            128.0,
            "8A",
            8,
        );
        let b = insert_track(
            &library,
            "phase3-b.wav",
            "Beta",
            "Artist",
            "Album",
            130.0,
            "8A",
            9,
        );
        let c = insert_track(
            &library,
            "phase3-c.wav",
            "Gamma",
            "Other",
            "Album",
            126.0,
            "12B",
            6,
        );

        let crate_id = library.create_crate("Warmup").expect("crate");
        assert_eq!(library.list_crates().expect("crates").len(), 1);
        library.add_track_to_crate(crate_id, b).expect("ajout b");
        library.add_track_to_crate(crate_id, a).expect("ajout a");
        assert_eq!(
            ids(library.crate_tracks(crate_id).expect("pistes crate")),
            vec![b, a]
        );
        library
            .remove_track_from_crate(crate_id, b)
            .expect("retrait b");
        assert_eq!(
            ids(library.crate_tracks(crate_id).expect("pistes crate")),
            vec![a]
        );
        assert!(library.create_crate("  ").is_err());
        library.delete_crate(crate_id).expect("suppression crate");
        assert!(library.list_crates().expect("crates").is_empty());

        let manual = library
            .create_playlist("Soirée", PlaylistKind::Manual, None)
            .expect("playlist manuelle");
        library
            .add_track_to_playlist(manual, b)
            .expect("ajout playlist b");
        library
            .add_track_to_playlist(manual, a)
            .expect("ajout playlist a");
        assert_eq!(
            ids(library.playlist_tracks(manual).expect("pistes playlist")),
            vec![b, a]
        );
        library
            .remove_track_from_playlist(manual, b)
            .expect("retrait playlist b");
        assert_eq!(
            ids(library.playlist_tracks(manual).expect("pistes playlist")),
            vec![a]
        );

        let smart = library
            .create_playlist(
                "Peak",
                PlaylistKind::Smart,
                Some("BPM BETWEEN 125 AND 130 AND energy >= 8"),
            )
            .expect("playlist intelligente");
        let smart_tracks = library.playlist_tracks(smart).expect("pistes smart");
        assert_eq!(ids(smart_tracks), vec![a, b]);
        assert!(!ids(library.playlist_tracks(smart).expect("pistes smart")).contains(&c));
        assert!(library
            .create_playlist("Invalide", PlaylistKind::Smart, Some("BPM BETWEEN"))
            .is_err());
        assert!(library
            .create_playlist("Sans règles", PlaylistKind::Smart, None)
            .is_err());

        let playlists = library.list_playlists().expect("playlists");
        assert_eq!(playlists.len(), 2);
        assert_eq!(playlists[0].name, "Peak");
        assert_eq!(playlists[0].kind, PlaylistKind::Smart);
        assert_eq!(playlists[1].kind, PlaylistKind::Manual);
        library
            .delete_playlist(manual)
            .expect("suppression playlist");
        assert_eq!(library.list_playlists().expect("playlists").len(), 1);
    }

    #[test]
    fn renames_collections_and_validates_smart_rule_updates() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let quiet = insert_track(
            &library,
            "phase4-quiet.wav",
            "Quiet",
            "Artiste",
            "Album",
            120.0,
            "8A",
            4,
        );
        let peak = insert_track(
            &library,
            "phase4-peak.wav",
            "Peak",
            "Artiste",
            "Album",
            128.0,
            "8A",
            9,
        );
        let crate_id = library.create_crate("Ancien").expect("crate");
        library
            .rename_crate(crate_id, "  Nouveau  ")
            .expect("renommage crate");
        assert_eq!(library.list_crates().expect("crates")[0].name, "Nouveau");
        assert!(library.rename_crate(crate_id, "  ").is_err());
        assert!(library.rename_crate(999_999, "Fantôme").is_err());
        library
            .add_track_to_crate(crate_id, quiet)
            .expect("ajout crate");
        assert_eq!(
            ids(library.crate_tracks(crate_id).expect("pistes crate")),
            vec![quiet]
        );

        let smart = library
            .create_playlist("Mix", PlaylistKind::Smart, Some("energy >= 8"))
            .expect("smart");
        assert_eq!(
            ids(library.playlist_tracks(smart).expect("pistes smart")),
            vec![peak]
        );
        library
            .update_playlist_rules(smart, "energy <= 5")
            .expect("mise à jour règles");
        assert_eq!(
            ids(library.playlist_tracks(smart).expect("pistes smart")),
            vec![quiet]
        );
        assert!(library.update_playlist_rules(smart, "BPM BETWEEN").is_err());
        assert!(library.update_playlist_rules(smart, "   ").is_err());
        assert_eq!(
            ids(library.playlist_tracks(smart).expect("règles conservées")),
            vec![quiet]
        );
        library
            .rename_playlist(smart, "Sélection")
            .expect("renommage playlist");
        assert!(library.rename_playlist(smart, "").is_err());
        assert!(library.rename_playlist(999_999, "X").is_err());
        let manual = library
            .create_playlist("Manuelle", PlaylistKind::Manual, None)
            .expect("playlist manuelle");
        assert!(library
            .update_playlist_rules(manual, "energy >= 8")
            .is_err());
        assert!(library
            .update_playlist_rules(999_999, "energy >= 8")
            .is_err());
        let playlists = library.list_playlists().expect("playlists");
        assert_eq!(
            playlists
                .iter()
                .find(|playlist| playlist.id == smart)
                .map(|playlist| playlist.name.as_str()),
            Some("Sélection")
        );
    }

    #[test]
    fn history_and_covers_are_stored() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let first = insert_track(
            &library,
            "phase3-history-a.wav",
            "Une",
            "Artiste",
            "Album",
            125.0,
            "8A",
            5,
        );
        let second = insert_track(
            &library,
            "phase3-history-b.wav",
            "Deux",
            "Artiste",
            "Album",
            127.0,
            "8A",
            6,
        );
        library.record_history(first, 0).expect("historique 1");
        library.record_history(second, 1).expect("historique 2");
        let history = library.recent_history(10).expect("historique");
        assert_eq!(history.len(), 2);
        assert_eq!(
            history[0].track.as_ref().map(|track| track.id),
            Some(second)
        );
        assert_eq!(history[0].deck, 1);
        assert_eq!(history[1].track.as_ref().map(|track| track.id), Some(first));
        assert_eq!(library.recent_history(1).expect("limite").len(), 1);

        assert_eq!(library.load_cover(first).expect("pochette absente"), None);
        library
            .save_cover(first, "image/png", b"png-bytes")
            .expect("pochette");
        assert_eq!(
            library.load_cover(first).expect("pochette"),
            Some(("image/png".to_string(), b"png-bytes".to_vec()))
        );
        library
            .save_cover(first, "image/jpeg", b"jpeg-bytes")
            .expect("remplacement pochette");
        assert_eq!(
            library.load_cover(first).expect("pochette"),
            Some(("image/jpeg".to_string(), b"jpeg-bytes".to_vec()))
        );
    }

    #[test]
    fn beatgrid_roundtrips_and_replaces_anchors() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let track = Path::new("phase3-grid.wav");
        assert_eq!(library.load_beatgrid(track).expect("absente"), None);
        let mut grid = BeatGrid::new(0.42, 128.0).expect("beatgrid");
        assert!(grid.add_anchor(30.0, 130.5));
        assert!(grid.add_anchor(60.0, 127.0));
        library.save_beatgrid(track, &grid).expect("sauvegarde");
        assert_eq!(
            library.load_beatgrid(track).expect("chargement"),
            Some(grid)
        );
        let replacement = BeatGrid::new(1.0, 125.0).expect("beatgrid");
        library
            .save_beatgrid(track, &replacement)
            .expect("remplacement");
        assert_eq!(
            library.load_beatgrid(track).expect("rechargement"),
            Some(replacement)
        );
    }

    #[test]
    fn default_database_path_targets_config_directory() {
        if let Some(path) = default_database_path() {
            assert!(path.ends_with(Path::new("seamless").join("seamless.db")));
        }
    }
}
