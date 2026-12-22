//! Sauvegarde portable complète : préférences UI, mapping et collections.
//!
//! Le fichier JSON versionné ne contient que des données reproductibles
//! (thème, vue, sampler, stems, mapping MIDI, crates et playlists). Aucun
//! secret (jeton OAuth/YouTube, mot de passe de diffusion, cache chiffré)
//! n'est lu ni écrit.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::preferences::UiPreferences;
use crate::controller::MappingFile;
use crate::library::backup::CollectionBackup;

/// Identifiant du format de sauvegarde complète.
pub(crate) const BACKUP_FORMAT: &str = "seamless-backup";
/// Version courante du format de sauvegarde complète.
pub(crate) const BACKUP_VERSION: u32 = 1;

/// Contenu d'une sauvegarde complète.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SettingsBackup {
    /// Préférences UI (thème, vue, sampler, stems).
    pub preferences: UiPreferences,
    /// Mapping contrôleurs.
    pub mapping: MappingFile,
    /// Crates, playlists et membres.
    pub collections: CollectionBackup,
}

/// Emplacement standard de la sauvegarde dans la configuration OS.
pub(crate) fn default_backup_path() -> Option<PathBuf> {
    crate::config::config_dir().map(|dir| dir.join("seamless-backup.json"))
}

impl SettingsBackup {
    /// Convertit la sauvegarde en objet JSON versionné.
    pub(crate) fn to_value(&self) -> Result<Value, String> {
        let mapping_json = self.mapping.to_json().map_err(|error| error.to_string())?;
        let mapping: Value =
            serde_json::from_str(&mapping_json).map_err(|error| error.to_string())?;
        let collections = self
            .collections
            .to_value()
            .map_err(|error| error.to_string())?;
        Ok(json!({
            "format": BACKUP_FORMAT,
            "version": BACKUP_VERSION,
            "preferences": self.preferences.to_value(),
            "mapping": mapping,
            "collections": collections,
        }))
    }

    /// Sérialise en JSON lisible.
    pub(crate) fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.to_value()?).map_err(|error| error.to_string())
    }

    /// Désérialise et valide une sauvegarde complète.
    pub(crate) fn from_value(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "objet de sauvegarde attendu".to_string())?;
        let format = object
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| "format de sauvegarde absent".to_string())?;
        if format != BACKUP_FORMAT {
            return Err(format!("format de sauvegarde inconnu : {format}"));
        }
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
            .ok_or_else(|| "version de sauvegarde absente".to_string())?;
        if version != BACKUP_VERSION {
            return Err(format!(
                "version de sauvegarde {version} non prise en charge"
            ));
        }
        let preferences_value = object
            .get("preferences")
            .ok_or_else(|| "préférences absentes de la sauvegarde".to_string())?;
        let preferences = UiPreferences::from_value(preferences_value)
            .map_err(|error| format!("préférences : {error}"))?;
        let mapping_value = object
            .get("mapping")
            .ok_or_else(|| "mapping absent de la sauvegarde".to_string())?;
        if !mapping_value.is_object() {
            return Err("mapping de sauvegarde invalide".to_string());
        }
        let mapping = MappingFile::from_json(&mapping_value.to_string())
            .map_err(|error| format!("mapping : {error}"))?;
        let collections_value = object
            .get("collections")
            .ok_or_else(|| "collections absentes de la sauvegarde".to_string())?;
        let collections = CollectionBackup::from_value(collections_value)
            .map_err(|error| format!("collections : {error}"))?;
        Ok(Self {
            preferences,
            mapping,
            collections,
        })
    }

    /// Désérialise et valide un JSON de sauvegarde.
    pub(crate) fn from_json(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Self::from_value(&value)
    }

    /// Relit et valide une sauvegarde depuis un fichier.
    pub(crate) fn read_from_path(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|error| format!("lecture sauvegarde {} : {error}", path.display()))?;
        Self::from_json(&text).map_err(|error| format!("sauvegarde invalide : {error}"))
    }

    /// Écrit atomiquement la sauvegarde JSON (crée les parents au besoin).
    pub(crate) fn write_to_path(&self, path: &Path) -> Result<(), String> {
        let json = self.to_json()?;
        crate::config::write_atomic(path, json.as_bytes()).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{ControlTrigger, MappingAction};
    use crate::library::backup::{CrateBackup, PlaylistBackup};
    use crate::library::PlaylistKind;
    use crate::ui::theme::ThemeMode;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "seamless-backup-{label}-{}-{nanos}.json",
            std::process::id()
        ))
    }

    fn custom_backup() -> SettingsBackup {
        let preferences = UiPreferences {
            theme: ThemeMode::Light,
            view_mode: super::super::preferences::ViewMode::Pro,
            sampler_bank: 3,
            sampler_pad_mode: crate::audio::sampler::PadMode::Loop,
            sampler_master: false,
            sampler_cue: true,
            sampler_sync_bpm: false,
            sampler_capture_pad: 4,
            stems_eq: false,
            stems_gain: [0.5, 1.0, 1.5, 2.0],
            stems_filter: [-0.5, 0.0, 0.5, 1.0],
        };
        let mut mapping = MappingFile::new();
        mapping
            .bind(
                ControlTrigger::Note {
                    channel: 0,
                    note: 11,
                },
                MappingAction::DeckPlay(0),
            )
            .expect("binding valide");
        let collections = CollectionBackup {
            crates: vec![CrateBackup {
                name: "Warmup".into(),
                tracks: vec!["a.wav".into(), "b.wav".into()],
            }],
            playlists: vec![
                PlaylistBackup {
                    name: "Soirée".into(),
                    kind: PlaylistKind::Manual,
                    rules: None,
                    tracks: vec!["b.wav".into()],
                },
                PlaylistBackup {
                    name: "Peak".into(),
                    kind: PlaylistKind::Smart,
                    rules: Some("energy >= 8".into()),
                    tracks: Vec::new(),
                },
            ],
        };
        SettingsBackup {
            preferences,
            mapping,
            collections,
        }
    }

    #[test]
    fn json_and_disk_roundtrip_cover_all_sections() {
        let backup = custom_backup();
        let json = backup.to_json().expect("json");
        assert_eq!(SettingsBackup::from_json(&json).expect("décodage"), backup);

        let directory = temp_path("roundtrip").with_extension("dir");
        fs::create_dir_all(&directory).expect("dossier temporaire");
        let path = directory.join("backup.json");
        backup.write_to_path(&path).expect("écriture");
        assert_eq!(
            SettingsBackup::read_from_path(&path).expect("lecture"),
            backup
        );

        let updated = SettingsBackup {
            preferences: UiPreferences::default(),
            mapping: MappingFile::new(),
            collections: CollectionBackup::default(),
        };
        updated.write_to_path(&path).expect("remplacement");
        assert_eq!(
            SettingsBackup::read_from_path(&path).expect("relecture"),
            updated
        );
        let leftovers: Vec<_> = fs::read_dir(&directory)
            .expect("répertoire")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn backup_contains_only_expected_sections_without_secrets() {
        let json = custom_backup().to_json().expect("json");
        let value: Value = serde_json::from_str(&json).expect("objet");
        let object = value.as_object().expect("objet");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["collections", "format", "mapping", "preferences", "version"]
        );
        let lowered = json.to_lowercase();
        for forbidden in ["oauth", "token", "password", "mot_de_passe", "secret"] {
            assert!(
                !lowered.contains(forbidden),
                "la sauvegarde ne doit pas contenir {forbidden}"
            );
        }
    }

    #[test]
    fn rejects_invalid_files_versions_and_sections() {
        assert!(SettingsBackup::from_json("pas du json").is_err());
        let valid = custom_backup().to_value().expect("valeur");

        let mut wrong_format = valid.clone();
        wrong_format["format"] = json!("autre-format");
        assert!(SettingsBackup::from_value(&wrong_format).is_err());

        let mut wrong_version = valid.clone();
        wrong_version["version"] = json!(2);
        assert!(SettingsBackup::from_value(&wrong_version).is_err());

        let mut missing_preferences = valid.clone();
        missing_preferences
            .as_object_mut()
            .expect("objet")
            .remove("preferences");
        assert!(SettingsBackup::from_value(&missing_preferences).is_err());

        let mut bad_preferences = valid.clone();
        bad_preferences["preferences"]["theme"] = json!("neon");
        assert!(SettingsBackup::from_value(&bad_preferences).is_err());

        let mut bad_mapping = valid.clone();
        bad_mapping["mapping"]["version"] = json!(9);
        assert!(SettingsBackup::from_value(&bad_mapping).is_err());

        let mut bad_collections = valid;
        bad_collections["collections"]["playlists"][1]["rules"] = Value::Null;
        assert!(SettingsBackup::from_value(&bad_collections).is_err());

        let corrupt = temp_path("corrupt");
        fs::write(&corrupt, b"{ tronque").expect("fichier corrompu");
        assert!(SettingsBackup::read_from_path(&corrupt).is_err());
        let _ = fs::remove_file(corrupt);
        assert!(SettingsBackup::read_from_path(&temp_path("missing")).is_err());
    }

    #[test]
    fn default_backup_path_targets_config_directory() {
        if let Some(path) = default_backup_path() {
            assert!(path.ends_with(Path::new("seamless").join("seamless-backup.json")));
        }
    }
}
