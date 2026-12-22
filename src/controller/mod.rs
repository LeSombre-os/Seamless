//! Contrôleurs MIDI/HID abstraits, mapping JSON, MIDI Learn, LED, écrans jog
//! et scripts Lua 5.4 sandboxés.
//!
//! Les adaptateurs matériels réels (`midir`, `hidapi`) ne sont pas activés par
//! défaut : l'API repose sur des traits et un backend virtuel testable. Les
//! actions issues des scripts sont accumulées hors callback audio.

pub mod hid;
pub mod lua;
pub mod mapping;
pub mod midi;
pub mod screens;

pub use hid::{HidBackend, HidEvent, HidInput, HidParser, VirtualHidBackend};
pub use lua::{LuaSandbox, ScriptAction, ScriptEvent};
pub use mapping::{
    default_mapping_path, ControlBinding, ControlTrigger, MappingAction, MappingFile, MappingStore,
};
pub use midi::{send_led_feedback, MidiBackend, MidiInput, MidiMessage, VirtualMidiBackend};
pub use screens::{JogScreen, JogScreenVendor};

/// Erreur commune des contrôleurs et scripts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControllerError {
    /// Erreur d'entrée/sortie locale.
    Io(String),
    /// JSON ou mapping invalide.
    Mapping(String),
    /// Périphérique ou port indisponible.
    Device(String),
    /// Erreur d'exécution ou de compilation Lua.
    Lua(String),
}

impl std::fmt::Display for ControllerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "E/S contrôleur : {message}"),
            Self::Mapping(message) => write!(formatter, "mapping contrôleur : {message}"),
            Self::Device(message) => write!(formatter, "périphérique contrôleur : {message}"),
            Self::Lua(message) => write!(formatter, "script Lua : {message}"),
        }
    }
}

impl std::error::Error for ControllerError {}
