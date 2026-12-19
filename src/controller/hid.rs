//! HID abstrait, parseur de rapports et backend virtuel.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::ControllerError;

/// Événement HID normalisé extrait d'un rapport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HidEvent {
    /// Identifiant de rapport.
    pub report_id: u8,
    /// Numéro de contrôle.
    pub control: u8,
    /// Valeur signée 16 bits.
    pub value: i16,
}

/// Backend HID abstrait (matériel ou virtuel).
pub trait HidBackend {
    /// Liste les chemins/identifiants des périphériques HID.
    fn list_devices(&mut self) -> Vec<String>;
    /// Ouvre un périphérique.
    fn open(&mut self, device: &str) -> Result<(), ControllerError>;
    /// Récupère les rapports bruts disponibles.
    fn poll_reports(&mut self) -> Vec<Vec<u8>>;
}

/// Parseur de rapports HID locaux : `[report_id, control, value_hi, value_lo]`.
#[derive(Debug, Default)]
pub struct HidParser;

impl HidParser {
    /// Décode un rapport de 4 octets minimum.
    pub fn parse(report: &[u8]) -> Option<HidEvent> {
        if report.len() < 4 {
            return None;
        }
        let value = i16::from_be_bytes([report[2], report[3]]);
        Some(HidEvent {
            report_id: report[0],
            control: report[1],
            value,
        })
    }
}

/// Backend HID virtuel en mémoire.
pub struct VirtualHidBackend {
    devices: Vec<String>,
    opened: Option<String>,
    inbox: Arc<Mutex<VecDeque<Vec<u8>>>>,
}

impl VirtualHidBackend {
    /// Crée un backend avec les périphériques indiqués.
    pub fn new(devices: &[&str]) -> Self {
        Self {
            devices: devices.iter().map(|device| (*device).to_string()).collect(),
            opened: None,
            inbox: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    /// File d'entrée partagée pour injecter des rapports.
    pub fn inbox(&self) -> Arc<Mutex<VecDeque<Vec<u8>>>> {
        Arc::clone(&self.inbox)
    }

    /// Périphérique actuellement ouvert.
    pub fn opened_device(&self) -> Option<&str> {
        self.opened.as_deref()
    }
}

impl HidBackend for VirtualHidBackend {
    fn list_devices(&mut self) -> Vec<String> {
        self.devices.clone()
    }

    fn open(&mut self, device: &str) -> Result<(), ControllerError> {
        if self.devices.iter().any(|candidate| candidate == device) {
            self.opened = Some(device.to_string());
            Ok(())
        } else {
            Err(ControllerError::Device(format!(
                "périphérique HID inconnu : {device}"
            )))
        }
    }

    fn poll_reports(&mut self) -> Vec<Vec<u8>> {
        if self.opened.is_none() {
            return Vec::new();
        }
        self.inbox
            .lock()
            .map(|mut queue| queue.drain(..).collect())
            .unwrap_or_default()
    }
}

/// Entrée HID de haut niveau.
pub struct HidInput {
    backend: Box<dyn HidBackend>,
}

impl HidInput {
    /// Enveloppe un backend HID.
    pub fn new(backend: Box<dyn HidBackend>) -> Self {
        Self { backend }
    }

    /// Liste les périphériques.
    pub fn list_devices(&mut self) -> Vec<String> {
        self.backend.list_devices()
    }

    /// Ouvre un périphérique.
    pub fn open(&mut self, device: &str) -> Result<(), ControllerError> {
        self.backend.open(device)
    }

    /// Lit et décode les rapports disponibles.
    pub fn poll_events(&mut self) -> Vec<HidEvent> {
        self.backend
            .poll_reports()
            .iter()
            .filter_map(|report| HidParser::parse(report))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_decodes_report_and_rejects_short() {
        let event = HidParser::parse(&[0x01, 0x20, 0x00, 0x7F]).expect("event");
        assert_eq!(
            event,
            HidEvent {
                report_id: 1,
                control: 0x20,
                value: 127
            }
        );
        assert_eq!(HidParser::parse(&[1, 2, 3]), None);
        let negative = HidParser::parse(&[2, 3, 0xFF, 0xFE]).expect("neg");
        assert_eq!(negative.value, -2);
    }

    #[test]
    fn virtual_hid_lists_opens_and_polls() {
        let backend = VirtualHidBackend::new(&["hidraw-DDJ", "hidraw-X"]);
        let inbox = backend.inbox();
        let mut input = HidInput::new(Box::new(backend));
        assert_eq!(input.list_devices().len(), 2);
        assert!(input.open("absent").is_err());
        input.open("hidraw-DDJ").expect("open");
        inbox
            .lock()
            .expect("inbox")
            .push_back(vec![0x01, 0x05, 0x12, 0x34]);
        let events = input.poll_events();
        assert_eq!(
            events,
            vec![HidEvent {
                report_id: 1,
                control: 5,
                value: 0x1234
            }]
        );
    }
}
