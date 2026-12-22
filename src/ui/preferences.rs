//! Préférences UI persistantes : thème, vue, sampler et stems.
//!
//! Stockées en JSON versionné dans la configuration OS, avec écriture
//! atomique et repli sur les valeurs par défaut si le fichier est absent ou
//! illisible.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::theme::ThemeMode;
use crate::audio::sampler::{PadMode, SAMPLER_BANKS, SAMPLER_PADS};

/// Version courante du fichier de préférences.
pub(crate) const PREFERENCES_VERSION: u32 = 1;
/// Nombre de stems persistés (gains et filtres).
const STEM_COUNT: usize = 4;

/// Mode de disposition de l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    /// Deux platines (Starter).
    Starter,
    /// Quatre platines (Pro).
    Pro,
}

impl ViewMode {
    /// Libellé court pour l'UI.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Starter => "Starter 2",
            Self::Pro => "Pro 4",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Starter => "starter",
            Self::Pro => "pro",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "starter" => Some(Self::Starter),
            "pro" => Some(Self::Pro),
            _ => None,
        }
    }
}

/// Préférences UI complètes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UiPreferences {
    /// Thème clair ou sombre.
    pub theme: ThemeMode,
    /// Vue Starter 2 ou Pro 4.
    pub view_mode: ViewMode,
    /// Banque sampler sélectionnée.
    pub sampler_bank: usize,
    /// Mode des pads sampler.
    pub sampler_pad_mode: PadMode,
    /// Routage master du sampler.
    pub sampler_master: bool,
    /// Routage cue du sampler.
    pub sampler_cue: bool,
    /// Synchronisation BPM du sampler.
    pub sampler_sync_bpm: bool,
    /// Pad cible du Loop Recorder.
    pub sampler_capture_pad: usize,
    /// Activation du Stems EQ.
    pub stems_eq: bool,
    /// Gains des quatre stems.
    pub stems_gain: [f32; STEM_COUNT],
    /// Filtres des quatre stems.
    pub stems_filter: [f32; STEM_COUNT],
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            view_mode: ViewMode::Starter,
            sampler_bank: 0,
            sampler_pad_mode: PadMode::OneShot,
            sampler_master: true,
            sampler_cue: false,
            sampler_sync_bpm: true,
            sampler_capture_pad: 0,
            stems_eq: true,
            stems_gain: [1.0; STEM_COUNT],
            stems_filter: [0.0; STEM_COUNT],
        }
    }
}

/// Emplacement standard du fichier de préférences dans la configuration OS.
pub(crate) fn default_preferences_path() -> Option<PathBuf> {
    crate::config::config_dir().map(|dir| dir.join("preferences.json"))
}

impl UiPreferences {
    /// Convertit les préférences en objet JSON versionné.
    pub(crate) fn to_value(&self) -> Value {
        let gain: Vec<f32> = self.stems_gain.to_vec();
        let filter: Vec<f32> = self.stems_filter.to_vec();
        json!({
            "version": PREFERENCES_VERSION,
            "theme": self.theme.as_str(),
            "view_mode": self.view_mode.as_str(),
            "sampler": {
                "bank": self.sampler_bank,
                "pad_mode": self.sampler_pad_mode.as_index(),
                "master": self.sampler_master,
                "cue": self.sampler_cue,
                "sync_bpm": self.sampler_sync_bpm,
                "capture_pad": self.sampler_capture_pad,
            },
            "stems": {
                "eq": self.stems_eq,
                "gain": gain,
                "filter": filter,
            },
        })
    }

    /// Sérialise en JSON lisible.
    pub(crate) fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.to_value()).map_err(|error| error.to_string())
    }

    /// Désérialise et valide un objet JSON de préférences.
    pub(crate) fn from_value(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "objet préférences attendu".to_string())?;
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
            .ok_or_else(|| "version préférences absente".to_string())?;
        if version != PREFERENCES_VERSION {
            return Err(format!("version préférences {version} non prise en charge"));
        }
        let mut preferences = Self::default();
        if let Some(theme) = optional_str(object, "theme")? {
            preferences.theme =
                ThemeMode::from_str(theme).ok_or_else(|| format!("thème inconnu : {theme}"))?;
        }
        if let Some(view_mode) = optional_str(object, "view_mode")? {
            preferences.view_mode = ViewMode::from_str(view_mode)
                .ok_or_else(|| format!("vue inconnue : {view_mode}"))?;
        }
        if let Some(sampler) = optional_object(object, "sampler")? {
            if let Some(bank) = optional_usize(sampler, "bank")? {
                if bank >= SAMPLER_BANKS {
                    return Err(format!("banque sampler hors plage : {bank}"));
                }
                preferences.sampler_bank = bank;
            }
            if let Some(mode) = optional_u64(sampler, "pad_mode")? {
                if mode > 2 {
                    return Err(format!("mode de pad inconnu : {mode}"));
                }
                preferences.sampler_pad_mode = PadMode::from_index(mode as u8);
            }
            preferences.sampler_master = optional_bool(sampler, "master")?.unwrap_or(true);
            preferences.sampler_cue = optional_bool(sampler, "cue")?.unwrap_or(false);
            preferences.sampler_sync_bpm = optional_bool(sampler, "sync_bpm")?.unwrap_or(true);
            if let Some(pad) = optional_usize(sampler, "capture_pad")? {
                if pad >= SAMPLER_PADS {
                    return Err(format!("pad de capture hors plage : {pad}"));
                }
                preferences.sampler_capture_pad = pad;
            }
        }
        if let Some(stems) = optional_object(object, "stems")? {
            preferences.stems_eq = optional_bool(stems, "eq")?.unwrap_or(true);
            if let Some(gain) = optional_f32_array(stems, "gain", 0.0, 2.0)? {
                preferences.stems_gain = gain;
            }
            if let Some(filter) = optional_f32_array(stems, "filter", -1.0, 1.0)? {
                preferences.stems_filter = filter;
            }
        }
        Ok(preferences)
    }

    /// Désérialise un JSON de préférences.
    pub(crate) fn from_json(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
        Self::from_value(&value)
    }

    /// Charge le fichier ; fichier absent, corrompu ou invalide => défauts.
    pub(crate) fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::from_json(&text).ok())
            .unwrap_or_default()
    }

    /// Enregistre atomiquement les préférences (crée les parents au besoin).
    pub(crate) fn save(&self, path: &Path) -> Result<(), String> {
        let json = self.to_json()?;
        crate::config::write_atomic(path, json.as_bytes()).map_err(|error| error.to_string())
    }
}

fn optional_str<'a>(object: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, String> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(format!("champ {name} invalide")),
    }
}

fn optional_object<'a>(
    object: &'a Map<String, Value>,
    name: &str,
) -> Result<Option<&'a Map<String, Value>>, String> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(inner)) => Ok(Some(inner)),
        Some(_) => Err(format!("champ {name} invalide")),
    }
}

fn optional_bool(object: &Map<String, Value>, name: &str) -> Result<Option<bool>, String> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("champ {name} invalide")),
    }
}

fn optional_u64(object: &Map<String, Value>, name: &str) -> Result<Option<u64>, String> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("champ {name} invalide")),
    }
}

fn optional_usize(object: &Map<String, Value>, name: &str) -> Result<Option<usize>, String> {
    optional_u64(object, name)?
        .map(|value| usize::try_from(value).map_err(|_| format!("champ {name} invalide")))
        .transpose()
}

fn optional_f32_array(
    object: &Map<String, Value>,
    name: &str,
    min: f32,
    max: f32,
) -> Result<Option<[f32; STEM_COUNT]>, String> {
    let Some(value) = object.get(name) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let array = value
        .as_array()
        .ok_or_else(|| format!("champ {name} invalide"))?;
    if array.len() != STEM_COUNT {
        return Err(format!("champ {name} : {STEM_COUNT} valeurs attendues"));
    }
    let mut result = [0.0_f32; STEM_COUNT];
    for (slot, item) in result.iter_mut().zip(array) {
        let number = item
            .as_f64()
            .ok_or_else(|| format!("champ {name} invalide"))? as f32;
        if !number.is_finite() || !(min..=max).contains(&number) {
            return Err(format!("champ {name} hors plage"));
        }
        *slot = number;
    }
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "seamless-preferences-{label}-{}-{nanos}.json",
            std::process::id()
        ))
    }

    fn custom_preferences() -> UiPreferences {
        UiPreferences {
            theme: ThemeMode::Light,
            view_mode: ViewMode::Pro,
            sampler_bank: 5,
            sampler_pad_mode: PadMode::Gate,
            sampler_master: false,
            sampler_cue: true,
            sampler_sync_bpm: false,
            sampler_capture_pad: 9,
            stems_eq: false,
            stems_gain: [0.25, 0.5, 1.25, 2.0],
            stems_filter: [-1.0, -0.25, 0.5, 1.0],
        }
    }

    #[test]
    fn json_roundtrip_covers_all_fields() {
        let preferences = custom_preferences();
        let json = preferences.to_json().expect("json");
        let decoded = UiPreferences::from_json(&json).expect("décodage");
        assert_eq!(decoded, preferences);
        let default = UiPreferences::from_json(r#"{"version":1}"#).expect("défauts");
        assert_eq!(default, UiPreferences::default());
    }

    #[test]
    fn save_and_load_on_disk_roundtrip() {
        let path = temp_path("roundtrip");
        let preferences = custom_preferences();
        preferences.save(&path).expect("sauvegarde");
        assert_eq!(UiPreferences::load(&path), preferences);
        let updated = UiPreferences::default();
        updated.save(&path).expect("remplacement");
        assert_eq!(UiPreferences::load(&path), updated);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn missing_or_corrupt_file_falls_back_to_defaults() {
        let missing = temp_path("missing");
        assert_eq!(UiPreferences::load(&missing), UiPreferences::default());
        let corrupt = temp_path("corrupt");
        fs::write(&corrupt, b"{ pas du json").expect("fichier corrompu");
        assert_eq!(UiPreferences::load(&corrupt), UiPreferences::default());
        fs::write(&corrupt, r#"{"version":99,"theme":"light"}"#).expect("version future");
        assert_eq!(UiPreferences::load(&corrupt), UiPreferences::default());
        let _ = fs::remove_file(corrupt);
    }

    #[test]
    fn rejects_invalid_values_explicitly() {
        assert!(UiPreferences::from_json(r#"{"version":1,"theme":"neon"}"#).is_err());
        assert!(UiPreferences::from_json(r#"{"version":1,"view_mode":"quad"}"#).is_err());
        assert!(UiPreferences::from_json(r#"{"version":1,"sampler":{"bank":99}}"#).is_err());
        assert!(UiPreferences::from_json(r#"{"version":1,"sampler":{"pad_mode":7}}"#).is_err());
        assert!(UiPreferences::from_json(r#"{"version":1,"stems":{"gain":[1,1,1,9]}}"#).is_err());
        assert!(UiPreferences::from_json(r#"{"version":1,"stems":{"filter":[0,0]}}"#).is_err());
        assert!(UiPreferences::from_json(r#"{"version":1,"stems":{"eq":"oui"}}"#).is_err());
    }

    #[test]
    fn default_preferences_path_targets_config_directory() {
        if let Some(path) = default_preferences_path() {
            assert!(path.ends_with(Path::new("seamless").join("preferences.json")));
        }
    }
}
