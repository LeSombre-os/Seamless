//! Sauvegarde portable des crates et playlists au format JSON versionné.
//!
//! Les membres sont référencés par chemin de piste (sans identifiant SQLite)
//! pour rester portables entre bases. Aucune table de secrets (tokens OAuth,
//! cache chiffré, réglages internes) n'est lue ni exportée.

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use super::{required_name, rules, track_id, Library, LibraryError, PlaylistKind};

/// Version courante du format de sauvegarde des collections.
pub const COLLECTIONS_VERSION: u32 = 1;

const MAX_COLLECTIONS: usize = 10_000;
const MAX_TRACKS_PER_COLLECTION: usize = 100_000;

/// Crate sauvegardé avec ses membres ordonnés.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateBackup {
    /// Nom du crate.
    pub name: String,
    /// Chemins des pistes membres, dans l'ordre.
    pub tracks: Vec<String>,
}

/// Playlist sauvegardée (membres ordonnés si manuelle, règles si intelligente).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistBackup {
    /// Nom de la playlist.
    pub name: String,
    /// Type manuel ou intelligent.
    pub kind: PlaylistKind,
    /// Règles textuelles pour une playlist intelligente.
    pub rules: Option<String>,
    /// Chemins des pistes membres (playlist manuelle uniquement).
    pub tracks: Vec<String>,
}

/// Ensemble des crates et playlists exportés.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CollectionBackup {
    /// Crates exportés.
    pub crates: Vec<CrateBackup>,
    /// Playlists exportées.
    pub playlists: Vec<PlaylistBackup>,
}

/// Bilan d'une restauration de collections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RestoreReport {
    /// Crates recréés.
    pub crates: usize,
    /// Playlists recréées.
    pub playlists: usize,
    /// Appartenances (crate ou playlist) insérées.
    pub members: usize,
    /// Membres ignorés car la piste est absente de la bibliothèque cible.
    pub skipped_tracks: usize,
}

impl CollectionBackup {
    /// Valide noms, doublons, bornes et règles intelligentes.
    pub fn validate(&self) -> Result<(), LibraryError> {
        if self.crates.len() > MAX_COLLECTIONS || self.playlists.len() > MAX_COLLECTIONS {
            return Err(LibraryError::Format(
                "trop de collections dans la sauvegarde".into(),
            ));
        }
        let mut crate_names = HashSet::new();
        for crate_backup in &self.crates {
            let name = required_name(&crate_backup.name, "crate")?;
            if !crate_names.insert(name.to_string()) {
                return Err(LibraryError::Format(format!("crate en double : {name}")));
            }
            validate_tracks(&crate_backup.tracks)?;
        }
        for playlist in &self.playlists {
            let name = required_name(&playlist.name, "playlist")?;
            if playlist.kind == PlaylistKind::Smart {
                let rules_text = playlist
                    .rules
                    .as_deref()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .ok_or_else(|| {
                        LibraryError::Format(format!(
                            "règles manquantes pour la playlist intelligente {name}"
                        ))
                    })?;
                rules::SmartRules::parse(rules_text).map_err(LibraryError::Format)?;
                if !playlist.tracks.is_empty() {
                    return Err(LibraryError::Format(format!(
                        "membres stockés interdits pour la playlist intelligente {name}"
                    )));
                }
            } else {
                if playlist
                    .rules
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty())
                {
                    return Err(LibraryError::Format(format!(
                        "règles interdites pour la playlist manuelle {name}"
                    )));
                }
                validate_tracks(&playlist.tracks)?;
            }
        }
        Ok(())
    }

    /// Sérialise en objet JSON versionné.
    pub fn to_value(&self) -> Result<Value, LibraryError> {
        self.validate()?;
        let crates: Vec<Value> = self
            .crates
            .iter()
            .map(|crate_backup| json!({"name": crate_backup.name, "tracks": crate_backup.tracks}))
            .collect();
        let playlists: Vec<Value> = self
            .playlists
            .iter()
            .map(|playlist| {
                json!({
                    "name": playlist.name,
                    "kind": match playlist.kind {
                        PlaylistKind::Manual => "manual",
                        PlaylistKind::Smart => "smart",
                    },
                    "rules": playlist.rules,
                    "tracks": playlist.tracks,
                })
            })
            .collect();
        Ok(json!({
            "version": COLLECTIONS_VERSION,
            "crates": crates,
            "playlists": playlists,
        }))
    }

    /// Sérialise en JSON lisible.
    pub fn to_json(&self) -> Result<String, LibraryError> {
        serde_json::to_string_pretty(&self.to_value()?)
            .map_err(|error| LibraryError::Format(error.to_string()))
    }

    /// Désérialise et valide un objet JSON versionné.
    pub fn from_value(value: &Value) -> Result<Self, LibraryError> {
        let object = value
            .as_object()
            .ok_or_else(|| LibraryError::Format("objet collections attendu".into()))?;
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
            .ok_or_else(|| LibraryError::Format("version collections absente".into()))?;
        if version != COLLECTIONS_VERSION {
            return Err(LibraryError::Format(format!(
                "version collections {version} non prise en charge"
            )));
        }
        let crates = parse_entries(object, "crates", |entry| {
            Ok(CrateBackup {
                name: required_string(entry, "name")?,
                tracks: parse_tracks(entry)?,
            })
        })?;
        let playlists = parse_entries(object, "playlists", |entry| {
            let name = required_string(entry, "name")?;
            let kind = match entry.get("kind").and_then(Value::as_str) {
                Some("manual") => PlaylistKind::Manual,
                Some("smart") => PlaylistKind::Smart,
                _ => {
                    return Err(LibraryError::Format(format!(
                        "type de playlist invalide pour {name}"
                    )))
                }
            };
            let rules = match entry.get("rules") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.clone()),
                Some(_) => {
                    return Err(LibraryError::Format(format!(
                        "règles invalides pour {name}"
                    )))
                }
            };
            Ok(PlaylistBackup {
                name,
                kind,
                rules,
                tracks: parse_tracks(entry)?,
            })
        })?;
        let backup = Self { crates, playlists };
        backup.validate()?;
        Ok(backup)
    }

    /// Désérialise et valide un JSON de collections.
    pub fn from_json(text: &str) -> Result<Self, LibraryError> {
        let value: Value =
            serde_json::from_str(text).map_err(|error| LibraryError::Format(error.to_string()))?;
        Self::from_value(&value)
    }
}

fn validate_tracks(tracks: &[String]) -> Result<(), LibraryError> {
    if tracks.len() > MAX_TRACKS_PER_COLLECTION {
        return Err(LibraryError::Format(
            "trop de pistes dans une collection".into(),
        ));
    }
    let mut seen = HashSet::new();
    for track in tracks {
        if track.trim().is_empty() {
            return Err(LibraryError::Format("chemin de piste vide".into()));
        }
        if !seen.insert(track.as_str()) {
            return Err(LibraryError::Format(format!(
                "piste en double dans une collection : {track}"
            )));
        }
    }
    Ok(())
}

fn required_string(object: &Map<String, Value>, name: &str) -> Result<String, LibraryError> {
    object
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| LibraryError::Format(format!("champ {name} absent ou invalide")))
}

fn parse_tracks(entry: &Map<String, Value>) -> Result<Vec<String>, LibraryError> {
    match entry.get("tracks") {
        None => Ok(Vec::new()),
        Some(value) => {
            let array = value
                .as_array()
                .ok_or_else(|| LibraryError::Format("champ tracks invalide".into()))?;
            array
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| LibraryError::Format("chemin de piste invalide".into()))
                })
                .collect()
        }
    }
}

fn parse_entries<T>(
    object: &Map<String, Value>,
    name: &str,
    mut parse: impl FnMut(&Map<String, Value>) -> Result<T, LibraryError>,
) -> Result<Vec<T>, LibraryError> {
    let array = object
        .get(name)
        .and_then(Value::as_array)
        .ok_or_else(|| LibraryError::Format(format!("tableau {name} absent")))?;
    let mut entries = Vec::with_capacity(array.len());
    for item in array {
        let entry = item
            .as_object()
            .ok_or_else(|| LibraryError::Format(format!("entrée {name} invalide")))?;
        entries.push(parse(entry)?);
    }
    Ok(entries)
}

impl Library {
    /// Exporte crates, playlists et membres (playlists manuelles uniquement).
    pub fn export_collections(&self) -> Result<CollectionBackup, LibraryError> {
        let mut crates = Vec::new();
        for item in self.list_crates()? {
            let tracks = self
                .crate_tracks(item.id)?
                .into_iter()
                .map(|track| track.path)
                .collect();
            crates.push(CrateBackup {
                name: item.name,
                tracks,
            });
        }
        let mut playlists = Vec::new();
        for item in self.list_playlists()? {
            let tracks = if item.kind == PlaylistKind::Manual {
                self.playlist_tracks(item.id)?
                    .into_iter()
                    .map(|track| track.path)
                    .collect()
            } else {
                Vec::new()
            };
            playlists.push(PlaylistBackup {
                name: item.name,
                kind: item.kind,
                rules: item.rules,
                tracks,
            });
        }
        Ok(CollectionBackup { crates, playlists })
    }

    /// Importe des collections dans une transaction.
    ///
    /// Avec `replace`, les crates et playlists existants sont supprimés avant
    /// import ; sinon les collections sont ajoutées (un crate de même nom
    /// provoque une erreur SQLite et annule toute l'importation). Les membres
    /// dont la piste est absente de la bibliothèque sont ignorés et comptés.
    pub fn import_collections(
        &mut self,
        backup: &CollectionBackup,
        replace: bool,
    ) -> Result<RestoreReport, LibraryError> {
        backup.validate()?;
        let transaction = self.connection.transaction()?;
        if replace {
            transaction.execute("DELETE FROM crates", [])?;
            transaction.execute("DELETE FROM playlists", [])?;
        }
        let now = super::now_unix_seconds();
        let mut report = RestoreReport::default();
        for crate_backup in &backup.crates {
            let name = required_name(&crate_backup.name, "crate")?;
            transaction.execute(
                "INSERT INTO crates (name, created_at) VALUES (?1, ?2)",
                rusqlite::params![name, now],
            )?;
            let crate_id = transaction.last_insert_rowid();
            report.crates += 1;
            for (position, path) in crate_backup.tracks.iter().enumerate() {
                if let Some(id) = track_id(&transaction, path)? {
                    transaction.execute(
                        "INSERT OR IGNORE INTO crate_tracks (crate_id, track_id, position)
                         VALUES (?1, ?2, ?3)",
                        rusqlite::params![crate_id, id, position as i64],
                    )?;
                    report.members += 1;
                } else {
                    report.skipped_tracks += 1;
                }
            }
        }
        for playlist_backup in &backup.playlists {
            let name = required_name(&playlist_backup.name, "playlist")?;
            let rules = if playlist_backup.kind == PlaylistKind::Smart {
                playlist_backup.rules.as_deref().map(str::trim)
            } else {
                None
            };
            transaction.execute(
                "INSERT INTO playlists (name, kind, rules, created_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![
                    name,
                    match playlist_backup.kind {
                        PlaylistKind::Manual => "manual",
                        PlaylistKind::Smart => "smart",
                    },
                    rules,
                    now
                ],
            )?;
            let playlist_id = transaction.last_insert_rowid();
            report.playlists += 1;
            if playlist_backup.kind == PlaylistKind::Manual {
                for (position, path) in playlist_backup.tracks.iter().enumerate() {
                    if let Some(id) = track_id(&transaction, path)? {
                        transaction.execute(
                            "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position)
                             VALUES (?1, ?2, ?3)",
                            rusqlite::params![playlist_id, id, position as i64],
                        )?;
                        report.members += 1;
                    } else {
                        report.skipped_tracks += 1;
                    }
                }
            }
        }
        transaction.commit()?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::HotCueBank;
    use std::path::Path;

    fn library_with_tracks() -> (Library, String, String) {
        let mut library = Library::open_in_memory().expect("base mémoire");
        library
            .save_hot_cues(Path::new("backup-a.wav"), &HotCueBank::new())
            .expect("piste a");
        library
            .save_hot_cues(Path::new("backup-b.wav"), &HotCueBank::new())
            .expect("piste b");
        library
            .update_track_analysis(
                library.list_tracks().expect("pistes")[0].id,
                Some(128.0),
                Some("8A"),
                Some(9),
            )
            .expect("analyse");
        let tracks = library.list_tracks().expect("pistes");
        (library, tracks[0].path.clone(), tracks[1].path.clone())
    }

    #[test]
    fn export_import_roundtrips_crates_playlists_and_members() {
        let (mut source, path_a, path_b) = library_with_tracks();
        let crate_id = source.create_crate("Warmup").expect("crate");
        source.add_track_to_crate(crate_id, 2).expect("membre b");
        source.add_track_to_crate(crate_id, 1).expect("membre a");
        let manual = source
            .create_playlist("Soirée", PlaylistKind::Manual, None)
            .expect("manuelle");
        source.add_track_to_playlist(manual, 1).expect("playlist a");
        source
            .create_playlist("Peak", PlaylistKind::Smart, Some("energy >= 8"))
            .expect("smart");

        let backup = source.export_collections().expect("export");
        assert_eq!(backup.crates.len(), 1);
        assert_eq!(
            backup.crates[0].tracks,
            vec![path_b.clone(), path_a.clone()]
        );
        assert_eq!(backup.playlists.len(), 2);
        let json = backup.to_json().expect("json");
        let decoded = CollectionBackup::from_json(&json).expect("décodage");
        assert_eq!(decoded, backup);

        let report = source
            .import_collections(&decoded, true)
            .expect("restauration");
        assert_eq!(report.crates, 1);
        assert_eq!(report.playlists, 2);
        assert_eq!(report.members, 3);
        assert_eq!(report.skipped_tracks, 0);
        let restored = source.export_collections().expect("ré-export");
        assert_eq!(restored, backup);
        let restored_crate = source
            .list_crates()
            .expect("crates")
            .into_iter()
            .find(|item| item.name == "Warmup")
            .expect("crate restauré");
        assert_eq!(
            source
                .crate_tracks(restored_crate.id)
                .expect("membres")
                .into_iter()
                .map(|track| track.path)
                .collect::<Vec<_>>(),
            vec![path_b, path_a]
        );
    }

    #[test]
    fn import_skips_missing_tracks_and_rejects_non_replace_duplicates() {
        let (mut library, path_a, _) = library_with_tracks();
        library.create_crate("Existant").expect("crate");
        let backup = CollectionBackup {
            crates: vec![CrateBackup {
                name: "Nouveau".into(),
                tracks: vec![path_a, "absent.wav".into()],
            }],
            playlists: Vec::new(),
        };
        assert!(library.import_collections(&backup, false).is_ok());
        let report = library
            .import_collections(&backup, false)
            .expect_err("doublon refusé");
        assert!(report.to_string().contains("UNIQUE") || report.to_string().contains("SQLite"));
        assert_eq!(library.list_crates().expect("crates").len(), 2);
        let restored = library.export_collections().expect("export");
        assert_eq!(restored.crates.len(), 2);
        assert!(restored.crates.iter().any(|item| item.tracks.len() == 1));
    }

    #[test]
    fn rejects_invalid_backups_explicitly() {
        let mut library = Library::open_in_memory().expect("base");
        let invalid_version = r#"{"version":2,"crates":[],"playlists":[]}"#;
        assert!(CollectionBackup::from_json(invalid_version).is_err());
        assert!(CollectionBackup::from_json("pas du json").is_err());
        let empty_name = r#"{"version":1,"crates":[{"name":" ","tracks":[]}],"playlists":[]}"#;
        assert!(CollectionBackup::from_json(empty_name).is_err());
        let bad_rules = r#"{"version":1,"crates":[],"playlists":[{"name":"Smart","kind":"smart","rules":"BPM BETWEEN","tracks":[]}]}"#;
        assert!(CollectionBackup::from_json(bad_rules).is_err());
        let manual_with_rules = r#"{"version":1,"crates":[],"playlists":[{"name":"Manuelle","kind":"manual","rules":"energy >= 8","tracks":[]}]}"#;
        assert!(CollectionBackup::from_json(manual_with_rules).is_err());
        let smart_with_tracks = r#"{"version":1,"crates":[],"playlists":[{"name":"Smart","kind":"smart","rules":"energy >= 8","tracks":["a.wav"]}]}"#;
        assert!(CollectionBackup::from_json(smart_with_tracks).is_err());
        let duplicate_crates = r#"{"version":1,"crates":[{"name":"A","tracks":[]},{"name":"A","tracks":[]}],"playlists":[]}"#;
        assert!(CollectionBackup::from_json(duplicate_crates).is_err());
        let duplicate_tracks = CollectionBackup {
            crates: vec![CrateBackup {
                name: "A".into(),
                tracks: vec!["a.wav".into(), "a.wav".into()],
            }],
            playlists: Vec::new(),
        };
        assert!(duplicate_tracks.validate().is_err());
        assert!(library.import_collections(&duplicate_tracks, true).is_err());
    }
}
