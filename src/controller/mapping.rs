//! Mapping JSON versionné, rechargement à chaud et MIDI Learn persistant.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{json, Map, Value};

use super::midi::MidiMessage;
use super::ControllerError;

/// Emplacement standard du mapping dans la configuration utilisateur.
pub fn default_mapping_path() -> Option<PathBuf> {
    crate::config::config_dir().map(|dir| dir.join("mapping.json"))
}

/// Déclencheur MIDI normalisé, indépendant d'un canal logiciel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ControlTrigger {
    /// Note MIDI.
    Note {
        /// Canal `0..16`.
        channel: u8,
        /// Note `0..128`.
        note: u8,
    },
    /// Contrôleur continu.
    Cc {
        /// Canal `0..16`.
        channel: u8,
        /// Contrôleur `0..128`.
        controller: u8,
    },
    /// Pitch bend.
    PitchBend {
        /// Canal `0..16`.
        channel: u8,
    },
}

impl ControlTrigger {
    /// Extrait le déclencheur d'un message MIDI (numéro de note ou contrôleur).
    pub fn from_message(message: &MidiMessage) -> Option<Self> {
        match *message {
            MidiMessage::NoteOn { channel, note, .. }
            | MidiMessage::NoteOff { channel, note, .. } => Some(Self::Note { channel, note }),
            MidiMessage::ControlChange {
                channel,
                controller,
                ..
            } => Some(Self::Cc {
                channel,
                controller,
            }),
            MidiMessage::PitchBend { channel, .. } => Some(Self::PitchBend { channel }),
        }
    }

    fn validate(&self) -> Result<(), ControllerError> {
        let (channel, note, controller) = match *self {
            Self::Note { channel, note } => (channel, Some(note), None),
            Self::Cc {
                channel,
                controller,
            } => (channel, None, Some(controller)),
            Self::PitchBend { channel } => (channel, None, None),
        };
        if channel >= 16
            || note.is_some_and(|value| value >= 128)
            || controller.is_some_and(|value| value >= 128)
        {
            return Err(ControllerError::Mapping("déclencheur hors plage".into()));
        }
        Ok(())
    }

    fn to_json(self) -> Value {
        match self {
            Self::Note { channel, note } => {
                json!({"kind": "note", "channel": channel, "note": note})
            }
            Self::Cc {
                channel,
                controller,
            } => json!({"kind": "cc", "channel": channel, "controller": controller}),
            Self::PitchBend { channel } => json!({"kind": "pitch_bend", "channel": channel}),
        }
    }

    fn from_json(value: &Value) -> Result<Self, ControllerError> {
        let field_u8 = |name: &str| -> Result<u8, ControllerError> {
            value
                .get(name)
                .and_then(Value::as_u64)
                .and_then(|number| u8::try_from(number).ok())
                .ok_or_else(|| ControllerError::Mapping(format!("champ {name} invalide")))
        };
        let trigger = match value.get("kind").and_then(Value::as_str) {
            Some("note") => Self::Note {
                channel: field_u8("channel")?,
                note: field_u8("note")?,
            },
            Some("cc") => Self::Cc {
                channel: field_u8("channel")?,
                controller: field_u8("controller")?,
            },
            Some("pitch_bend") => Self::PitchBend {
                channel: field_u8("channel")?,
            },
            _ => {
                return Err(ControllerError::Mapping(
                    "type de déclencheur inconnu".into(),
                ))
            }
        };
        trigger.validate()?;
        Ok(trigger)
    }
}

/// Action déclenchée par un événement mappé.
#[derive(Debug, Clone, PartialEq)]
pub enum MappingAction {
    /// Lecture d'un deck `0..4`.
    DeckPlay(usize),
    /// Pause d'un deck `0..4`.
    DeckPause(usize),
    /// Arrêt d'un deck `0..4`.
    DeckStop(usize),
    /// Ajustement de pitch d'un deck.
    DeckSetPitch {
        /// Deck `0..4`.
        deck: usize,
        /// Delta en demi-tons.
        delta: f32,
    },
    /// Déplacement relatif dans la piste.
    DeckSeek {
        /// Deck `0..4`.
        deck: usize,
        /// Delta en secondes.
        delta_seconds: f64,
    },
    /// Activation/désactivation de boucle.
    DeckLoopToggle(usize),
    /// Paramètre d'effet `slot` dans `0..3`.
    FxSetParam {
        /// Slot d'effet `0..3`.
        slot: usize,
        /// Quantité `0..1`.
        amount: f32,
    },
    /// Déclenchement d'un pad sampler.
    SamplerTrigger {
        /// Banque `0..8`.
        bank: usize,
        /// Pad `0..16`.
        pad: usize,
    },
    /// Commande de script Lua (chaîne libre non exécutée ici).
    Script(String),
}

impl MappingAction {
    fn validate(&self) -> Result<(), ControllerError> {
        let valid = match self {
            Self::DeckPlay(deck)
            | Self::DeckPause(deck)
            | Self::DeckStop(deck)
            | Self::DeckLoopToggle(deck) => *deck < 4,
            Self::DeckSetPitch { deck, delta } => *deck < 4 && delta.is_finite(),
            Self::DeckSeek {
                deck,
                delta_seconds,
            } => *deck < 4 && delta_seconds.is_finite(),
            Self::FxSetParam { slot, amount } => *slot < 3 && amount.is_finite(),
            Self::SamplerTrigger { bank, pad } => *bank < 8 && *pad < 16,
            Self::Script(script) => !script.is_empty() && script.len() <= 4_096,
        };
        if valid {
            Ok(())
        } else {
            Err(ControllerError::Mapping("action hors plage".into()))
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Self::DeckPlay(deck) => json!({"kind": "deck_play", "deck": deck}),
            Self::DeckPause(deck) => json!({"kind": "deck_pause", "deck": deck}),
            Self::DeckStop(deck) => json!({"kind": "deck_stop", "deck": deck}),
            Self::DeckSetPitch { deck, delta } => {
                json!({"kind": "deck_set_pitch", "deck": deck, "delta": delta})
            }
            Self::DeckSeek {
                deck,
                delta_seconds,
            } => json!({"kind": "deck_seek", "deck": deck, "delta_seconds": delta_seconds}),
            Self::DeckLoopToggle(deck) => json!({"kind": "deck_loop_toggle", "deck": deck}),
            Self::FxSetParam { slot, amount } => {
                json!({"kind": "fx_set_param", "slot": slot, "amount": amount})
            }
            Self::SamplerTrigger { bank, pad } => {
                json!({"kind": "sampler_trigger", "bank": bank, "pad": pad})
            }
            Self::Script(script) => json!({"kind": "script", "script": script}),
        }
    }

    fn from_json(value: &Value) -> Result<Self, ControllerError> {
        let deck = || -> Result<usize, ControllerError> {
            value
                .get("deck")
                .and_then(Value::as_u64)
                .map(|number| number as usize)
                .ok_or_else(|| ControllerError::Mapping("champ deck invalide".into()))
        };
        let number = |name: &str| -> Result<f64, ControllerError> {
            value
                .get(name)
                .and_then(Value::as_f64)
                .filter(|number| number.is_finite())
                .ok_or_else(|| ControllerError::Mapping(format!("champ {name} invalide")))
        };
        let action = match value.get("kind").and_then(Value::as_str) {
            Some("deck_play") => Self::DeckPlay(deck()?),
            Some("deck_pause") => Self::DeckPause(deck()?),
            Some("deck_stop") => Self::DeckStop(deck()?),
            Some("deck_set_pitch") => Self::DeckSetPitch {
                deck: deck()?,
                delta: number("delta")? as f32,
            },
            Some("deck_seek") => Self::DeckSeek {
                deck: deck()?,
                delta_seconds: number("delta_seconds")?,
            },
            Some("deck_loop_toggle") => Self::DeckLoopToggle(deck()?),
            Some("fx_set_param") => Self::FxSetParam {
                slot: value
                    .get("slot")
                    .and_then(Value::as_u64)
                    .map(|number| number as usize)
                    .ok_or_else(|| ControllerError::Mapping("champ slot invalide".into()))?,
                amount: number("amount")? as f32,
            },
            Some("sampler_trigger") => Self::SamplerTrigger {
                bank: value
                    .get("bank")
                    .and_then(Value::as_u64)
                    .map(|number| number as usize)
                    .ok_or_else(|| ControllerError::Mapping("champ bank invalide".into()))?,
                pad: value
                    .get("pad")
                    .and_then(Value::as_u64)
                    .map(|number| number as usize)
                    .ok_or_else(|| ControllerError::Mapping("champ pad invalide".into()))?,
            },
            Some("script") => Self::Script(
                value
                    .get("script")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ControllerError::Mapping("script invalide".into()))?
                    .to_string(),
            ),
            _ => return Err(ControllerError::Mapping("type d'action inconnu".into())),
        };
        action.validate()?;
        Ok(action)
    }
}

/// Association déclencheur → action.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlBinding {
    /// Événement MIDI source.
    pub trigger: ControlTrigger,
    /// Action cible.
    pub action: MappingAction,
}

/// Mapping complet versionné (`version = 1`).
#[derive(Debug, Clone, PartialEq)]
pub struct MappingFile {
    version: u32,
    bindings: Vec<ControlBinding>,
}

impl Default for MappingFile {
    fn default() -> Self {
        Self::new()
    }
}

impl MappingFile {
    /// Version courante du format JSON.
    pub const CURRENT_VERSION: u32 = 1;

    /// Crée un mapping vide à la version courante.
    pub fn new() -> Self {
        Self {
            version: Self::CURRENT_VERSION,
            bindings: Vec::new(),
        }
    }

    /// Version déclarée.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Associations déclarées.
    pub fn bindings(&self) -> &[ControlBinding] {
        &self.bindings
    }

    /// Vérifie version et bornes.
    pub fn validate(&self) -> Result<(), ControllerError> {
        if self.version != Self::CURRENT_VERSION {
            return Err(ControllerError::Mapping(format!(
                "version {} non prise en charge",
                self.version
            )));
        }
        for binding in &self.bindings {
            binding.trigger.validate()?;
            binding.action.validate()?;
        }
        Ok(())
    }

    /// Ajoute ou remplace l'association d'un déclencheur.
    pub fn bind(
        &mut self,
        trigger: ControlTrigger,
        action: MappingAction,
    ) -> Result<(), ControllerError> {
        trigger.validate()?;
        action.validate()?;
        self.bindings.retain(|binding| binding.trigger != trigger);
        self.bindings.push(ControlBinding { trigger, action });
        Ok(())
    }

    /// Supprime l'association d'un déclencheur ; retourne vrai si trouvée.
    pub fn unbind(&mut self, trigger: ControlTrigger) -> bool {
        let before = self.bindings.len();
        self.bindings.retain(|binding| binding.trigger != trigger);
        self.bindings.len() != before
    }

    /// Action associée à un message MIDI.
    pub fn action_for(&self, message: &MidiMessage) -> Option<MappingAction> {
        let trigger = ControlTrigger::from_message(message)?;
        self.action_for_trigger(trigger)
    }

    /// Action associée à un déclencheur normalisé.
    pub fn action_for_trigger(&self, trigger: ControlTrigger) -> Option<MappingAction> {
        self.bindings
            .iter()
            .find(|binding| binding.trigger == trigger)
            .map(|binding| binding.action.clone())
    }

    /// Sérialise au format JSON versionné.
    pub fn to_json(&self) -> Result<String, ControllerError> {
        self.validate()?;
        let bindings: Vec<Value> = self
            .bindings
            .iter()
            .map(|binding| {
                json!({
                    "trigger": binding.trigger.to_json(),
                    "action": binding.action.to_json(),
                })
            })
            .collect();
        let mut root = Map::new();
        root.insert("version".into(), json!(self.version));
        root.insert("bindings".into(), Value::Array(bindings));
        serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|error| ControllerError::Mapping(error.to_string()))
    }

    /// Désérialise et valide un mapping JSON.
    pub fn from_json(text: &str) -> Result<Self, ControllerError> {
        let root: Value = serde_json::from_str(text)
            .map_err(|error| ControllerError::Mapping(error.to_string()))?;
        let version = root
            .get("version")
            .and_then(Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
            .ok_or_else(|| ControllerError::Mapping("version absente".into()))?;
        let entries = root
            .get("bindings")
            .and_then(Value::as_array)
            .ok_or_else(|| ControllerError::Mapping("tableau bindings absent".into()))?;
        let mut bindings = Vec::with_capacity(entries.len());
        for entry in entries {
            let trigger = entry
                .get("trigger")
                .ok_or_else(|| ControllerError::Mapping("trigger absent".into()))?;
            let action = entry
                .get("action")
                .ok_or_else(|| ControllerError::Mapping("action absente".into()))?;
            bindings.push(ControlBinding {
                trigger: ControlTrigger::from_json(trigger)?,
                action: MappingAction::from_json(action)?,
            });
        }
        let mapping = Self { version, bindings };
        mapping.validate()?;
        Ok(mapping)
    }

    /// Charge un mapping depuis un fichier JSON.
    pub fn load(path: &Path) -> Result<Self, ControllerError> {
        let text = fs::read_to_string(path)
            .map_err(|error| ControllerError::Io(format!("{} : {error}", path.display())))?;
        Self::from_json(&text)
    }

    /// Enregistre atomiquement le mapping en JSON (crée les parents si nécessaire).
    pub fn save(&self, path: &Path) -> Result<(), ControllerError> {
        let json = self.to_json()?;
        crate::config::write_atomic(path, json.as_bytes())
            .map_err(|error| ControllerError::Io(format!("{} : {error}", path.display())))
    }
}

/// Stockage persistant, rechargement à chaud et session MIDI Learn.
pub struct MappingStore {
    path: PathBuf,
    mapping: MappingFile,
    last_len: Option<u64>,
    last_modified: Option<SystemTime>,
    learn_action: Option<MappingAction>,
    reloads: u64,
}

impl MappingStore {
    /// Ouvre un stockage : charge le fichier s'il existe, sinon mapping vide.
    pub fn load_or_default(path: PathBuf) -> Result<Self, ControllerError> {
        let mut store = Self {
            path,
            mapping: MappingFile::new(),
            last_len: None,
            last_modified: None,
            learn_action: None,
            reloads: 0,
        };
        let metadata = fs::metadata(&store.path).ok();
        if metadata.is_some() {
            store.reload()?;
        }
        Ok(store)
    }

    /// Mapping courant.
    pub fn mapping(&self) -> &MappingFile {
        &self.mapping
    }

    /// Chemin du fichier de mapping.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Nombre de rechargements effectués.
    pub fn reload_count(&self) -> u64 {
        self.reloads
    }

    /// Action en attente d'apprentissage.
    pub fn learn_action(&self) -> Option<&MappingAction> {
        self.learn_action.as_ref()
    }

    /// Arme MIDI Learn : le prochain message MIDI sera associé à `action`.
    pub fn arm_learn(&mut self, action: MappingAction) -> Result<(), ControllerError> {
        action.validate()?;
        self.learn_action = Some(action);
        Ok(())
    }

    /// Annule MIDI Learn.
    pub fn cancel_learn(&mut self) {
        self.learn_action = None;
    }

    /// Associe un déclencheur et persiste immédiatement le mapping.
    pub fn bind_and_save(
        &mut self,
        trigger: ControlTrigger,
        action: MappingAction,
    ) -> Result<(), ControllerError> {
        self.mapping.bind(trigger, action)?;
        self.mapping.save(&self.path)?;
        self.refresh_metadata();
        Ok(())
    }

    /// Traite un message entrant : termine MIDI Learn si armé, sinon résout
    /// l'action mappée.
    pub fn handle_message(
        &mut self,
        message: &MidiMessage,
    ) -> Result<Option<MappingAction>, ControllerError> {
        if let Some(action) = self.learn_action.clone() {
            let Some(trigger) = ControlTrigger::from_message(message) else {
                return Ok(None);
            };
            self.bind_and_save(trigger, action.clone())?;
            self.learn_action = None;
            return Ok(Some(action));
        }
        Ok(self.mapping.action_for(message))
    }

    /// Force la relecture du fichier.
    pub fn reload(&mut self) -> Result<(), ControllerError> {
        self.mapping = MappingFile::load(&self.path)?;
        self.reloads = self.reloads.saturating_add(1);
        self.refresh_metadata();
        Ok(())
    }

    /// Recharge le fichier si sa taille ou sa date de modification a changé.
    pub fn reload_if_changed(&mut self) -> Result<bool, ControllerError> {
        let metadata = match fs::metadata(&self.path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => {
                return Err(ControllerError::Io(format!(
                    "{} : {error}",
                    self.path.display()
                )))
            }
        };
        let len = metadata.len();
        let modified = metadata.modified().ok();
        if len == self.last_len.unwrap_or(u64::MAX) && modified == self.last_modified {
            return Ok(false);
        }
        self.reload()?;
        Ok(true)
    }

    fn refresh_metadata(&mut self) {
        if let Ok(metadata) = fs::metadata(&self.path) {
            self.last_len = Some(metadata.len());
            self.last_modified = metadata.modified().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::midi::MidiMessage;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_mapping_path(label: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("seamless-{label}-{unique}.json"))
    }

    #[test]
    fn default_mapping_path_targets_config_directory() {
        if let Some(path) = default_mapping_path() {
            assert!(path.ends_with(Path::new("seamless").join("mapping.json")));
        }
    }

    #[test]
    fn json_roundtrip_is_versioned_and_validated() {
        let mut mapping = MappingFile::new();
        mapping
            .bind(
                ControlTrigger::Note {
                    channel: 0,
                    note: 11,
                },
                MappingAction::DeckPlay(0),
            )
            .expect("bind note");
        mapping
            .bind(
                ControlTrigger::Cc {
                    channel: 2,
                    controller: 7,
                },
                MappingAction::DeckSetPitch {
                    deck: 2,
                    delta: 0.5,
                },
            )
            .expect("bind cc");
        let json = mapping.to_json().expect("json");
        assert!(json.contains("\"version\": 1"));
        let decoded = MappingFile::from_json(&json).expect("decode");
        assert_eq!(decoded, mapping);
        let bad_version = json.replace("\"version\": 1", "\"version\": 2");
        assert!(MappingFile::from_json(&bad_version).is_err());
        let bad_json = "{\"version\":1,\"bindings\":[{\"trigger\":{\"kind\":\"cc\",\"channel\":16,\"controller\":1},\"action\":{\"kind\":\"deck_play\",\"deck\":0}}]}";
        assert!(MappingFile::from_json(bad_json).is_err());
        let mut empty = MappingFile::new();
        assert!(empty
            .bind(
                ControlTrigger::PitchBend { channel: 0 },
                MappingAction::DeckPlay(4)
            )
            .is_err());
    }

    #[test]
    fn midi_learn_persists_binding_and_cancel() {
        let path = temp_mapping_path("learn");
        let mut store = MappingStore::load_or_default(path.clone()).expect("store");
        assert!(store.mapping().bindings().is_empty());
        store.arm_learn(MappingAction::DeckPlay(1)).expect("arm");
        let note = MidiMessage::NoteOn {
            channel: 1,
            note: 45,
            velocity: 100,
        };
        assert_eq!(
            store.handle_message(&note).expect("learn"),
            Some(MappingAction::DeckPlay(1))
        );
        assert!(store.learn_action().is_none());
        let persisted = MappingStore::load_or_default(path.clone()).expect("reopen");
        assert_eq!(
            persisted.mapping().action_for(&note),
            Some(MappingAction::DeckPlay(1))
        );
        store
            .arm_learn(MappingAction::FxSetParam {
                slot: 2,
                amount: 0.5,
            })
            .expect("arm fx");
        store.cancel_learn();
        assert_eq!(
            store.handle_message(&note).expect("play"),
            Some(MappingAction::DeckPlay(1))
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn hot_reload_detects_external_change() {
        let path = temp_mapping_path("reload");
        let mut first = MappingFile::new();
        first
            .bind(
                ControlTrigger::Note {
                    channel: 0,
                    note: 60,
                },
                MappingAction::DeckStop(0),
            )
            .expect("bind");
        first.save(&path).expect("save");
        let mut store = MappingStore::load_or_default(path.clone()).expect("store");
        let count = store.reload_count();
        assert!(!store.reload_if_changed().expect("unchanged"));
        let mut updated = MappingFile::new();
        updated
            .bind(
                ControlTrigger::Note {
                    channel: 0,
                    note: 60,
                },
                MappingAction::DeckPlay(3),
            )
            .expect("bind updated");
        updated
            .bind(
                ControlTrigger::Cc {
                    channel: 1,
                    controller: 10,
                },
                MappingAction::SamplerTrigger { bank: 3, pad: 7 },
            )
            .expect("bind extra");
        updated.save(&path).expect("save updated");
        assert!(store.reload_if_changed().expect("changed"));
        assert_eq!(store.reload_count(), count + 1);
        let note = MidiMessage::NoteOn {
            channel: 0,
            note: 60,
            velocity: 127,
        };
        assert_eq!(
            store.handle_message(&note).expect("message"),
            Some(MappingAction::DeckPlay(3))
        );
        let cc = MidiMessage::ControlChange {
            channel: 1,
            controller: 10,
            value: 90,
        };
        assert_eq!(
            store.handle_message(&cc).expect("cc"),
            Some(MappingAction::SamplerTrigger { bank: 3, pad: 7 })
        );
        let _ = fs::remove_file(path);
    }
}
