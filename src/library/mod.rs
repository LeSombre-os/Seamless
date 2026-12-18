//! Bibliothèque persistante : schéma SQLite versionné, migrations et hot cues.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

use crate::deck::{HotCueBank, HOT_CUE_SLOTS};

/// Version courante du schéma SQLite.
pub const SCHEMA_VERSION: u32 = 1;

const MIGRATIONS: &[&str] = &[r#"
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
"#];

/// Erreur d'accès à la bibliothèque SQLite.
#[derive(Debug)]
pub enum LibraryError {
    /// Erreur SQLite.
    Sqlite(rusqlite::Error),
    /// Erreur du système de fichiers.
    Io(std::io::Error),
    /// Base créée par une version plus récente de l'application.
    SchemaTooRecent(u32),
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
        }
    }
}

impl std::error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::SchemaTooRecent(_) => None,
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
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("AppData").join("Roaming"))
        })
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }?;
    Some(base.join("seamless").join("seamless.db"))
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
            "crate_tracks",
            "crates",
            "history",
            "hot_cues",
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
    fn default_database_path_targets_config_directory() {
        if let Some(path) = default_database_path() {
            assert!(path.ends_with(Path::new("seamless").join("seamless.db")));
        }
    }
}
