//! Messages MIDI, backend abstrait et backend virtuel.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use super::ControllerError;

/// Message MIDI court (canaux numérotés `0..16`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiMessage {
    /// Note enfoncée.
    NoteOn {
        /// Canal `0..16`.
        channel: u8,
        /// Numéro de note `0..128`.
        note: u8,
        /// Vélocité `0..128`.
        velocity: u8,
    },
    /// Note relâchée.
    NoteOff {
        /// Canal `0..16`.
        channel: u8,
        /// Numéro de note `0..128`.
        note: u8,
        /// Vélocité de relâchement.
        velocity: u8,
    },
    /// Contrôleur continu.
    ControlChange {
        /// Canal `0..16`.
        channel: u8,
        /// Numéro de contrôleur `0..128`.
        controller: u8,
        /// Valeur `0..128`.
        value: u8,
    },
    /// Pitch bend 14 bits (`-8192..=8191`).
    PitchBend {
        /// Canal `0..16`.
        channel: u8,
        /// Valeur centrée.
        value: i16,
    },
}

impl MidiMessage {
    /// Décode un message court à partir du status et de deux données.
    pub fn parse(status: u8, data1: u8, data2: u8) -> Option<Self> {
        if data1 >= 128 || data2 >= 128 {
            return None;
        }
        let channel = status & 0x0F;
        match status & 0xF0 {
            0x80 => Some(Self::NoteOff {
                channel,
                note: data1,
                velocity: data2,
            }),
            0x90 => {
                if data2 == 0 {
                    Some(Self::NoteOff {
                        channel,
                        note: data1,
                        velocity: 0,
                    })
                } else {
                    Some(Self::NoteOn {
                        channel,
                        note: data1,
                        velocity: data2,
                    })
                }
            }
            0xB0 => Some(Self::ControlChange {
                channel,
                controller: data1,
                value: data2,
            }),
            0xE0 => {
                let raw = (data1 as i16) | ((data2 as i16) << 7);
                Some(Self::PitchBend {
                    channel,
                    value: raw - 8192,
                })
            }
            _ => None,
        }
    }

    /// Encode le message en trois octets MIDI.
    pub fn encode(self) -> [u8; 3] {
        match self {
            Self::NoteOn {
                channel,
                note,
                velocity,
            } => [0x90 | (channel & 0x0F), note & 0x7F, velocity & 0x7F],
            Self::NoteOff {
                channel,
                note,
                velocity,
            } => [0x80 | (channel & 0x0F), note & 0x7F, velocity & 0x7F],
            Self::ControlChange {
                channel,
                controller,
                value,
            } => [0xB0 | (channel & 0x0F), controller & 0x7F, value & 0x7F],
            Self::PitchBend { channel, value } => {
                let raw = (value.clamp(-8192, 8191) + 8192) as u16;
                [
                    0xE0 | (channel & 0x0F),
                    (raw & 0x7F) as u8,
                    ((raw >> 7) & 0x7F) as u8,
                ]
            }
        }
    }
}

/// Backend MIDI abstrait (matériel ou virtuel).
pub trait MidiBackend {
    /// Liste les ports MIDI disponibles.
    fn list_ports(&mut self) -> Vec<String>;
    /// Ouvre un port par son nom.
    fn open(&mut self, port: &str) -> Result<(), ControllerError>;
    /// Récupère les messages reçus depuis le dernier appel.
    fn poll(&mut self) -> Vec<MidiMessage>;
    /// Envoie un message (LED feedback, par exemple).
    fn send(&mut self, message: MidiMessage) -> Result<(), ControllerError>;
}

/// Backend MIDI virtuel en mémoire pour les tests et l'UI de démonstration.
pub struct VirtualMidiBackend {
    ports: Vec<String>,
    opened: Option<String>,
    inbox: Arc<Mutex<VecDeque<MidiMessage>>>,
    outbox: Arc<Mutex<Vec<MidiMessage>>>,
}

impl VirtualMidiBackend {
    /// Crée un backend avec la liste de ports fournie.
    pub fn new(ports: &[&str]) -> Self {
        Self {
            ports: ports.iter().map(|port| (*port).to_string()).collect(),
            opened: None,
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            outbox: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// File d'entrée partagée pour injecter des messages.
    pub fn inbox(&self) -> Arc<Mutex<VecDeque<MidiMessage>>> {
        Arc::clone(&self.inbox)
    }

    /// File de sortie partagée pour observer les messages émis.
    pub fn outbox(&self) -> Arc<Mutex<Vec<MidiMessage>>> {
        Arc::clone(&self.outbox)
    }

    /// Port actuellement ouvert.
    pub fn opened_port(&self) -> Option<&str> {
        self.opened.as_deref()
    }
}

impl MidiBackend for VirtualMidiBackend {
    fn list_ports(&mut self) -> Vec<String> {
        self.ports.clone()
    }

    fn open(&mut self, port: &str) -> Result<(), ControllerError> {
        if self.ports.iter().any(|candidate| candidate == port) {
            self.opened = Some(port.to_string());
            Ok(())
        } else {
            Err(ControllerError::Device(format!(
                "port MIDI inconnu : {port}"
            )))
        }
    }

    fn poll(&mut self) -> Vec<MidiMessage> {
        if self.opened.is_none() {
            return Vec::new();
        }
        self.inbox
            .lock()
            .map(|mut queue| queue.drain(..).collect())
            .unwrap_or_default()
    }

    fn send(&mut self, message: MidiMessage) -> Result<(), ControllerError> {
        if self.opened.is_none() {
            return Err(ControllerError::Device("aucun port MIDI ouvert".into()));
        }
        self.outbox
            .lock()
            .map_err(|_| ControllerError::Device("file MIDI indisponible".into()))?
            .push(message);
        Ok(())
    }
}

/// Entrée MIDI de haut niveau au-dessus d'un backend abstrait.
pub struct MidiInput {
    backend: Box<dyn MidiBackend>,
}

impl MidiInput {
    /// Enveloppe un backend MIDI.
    pub fn new(backend: Box<dyn MidiBackend>) -> Self {
        Self { backend }
    }

    /// Liste les ports disponibles.
    pub fn list_ports(&mut self) -> Vec<String> {
        self.backend.list_ports()
    }

    /// Ouvre un port.
    pub fn open(&mut self, port: &str) -> Result<(), ControllerError> {
        self.backend.open(port)
    }

    /// Lit les messages MIDI disponibles.
    pub fn poll(&mut self) -> Vec<MidiMessage> {
        self.backend.poll()
    }

    /// Envoie un message MIDI (LED OUT).
    pub fn send(&mut self, message: MidiMessage) -> Result<(), ControllerError> {
        self.backend.send(message)
    }
}

/// Envoie un retour LED MIDI OUT (Note On/Off).
pub fn send_led_feedback(
    midi: &mut MidiInput,
    channel: u8,
    note: u8,
    on: bool,
) -> Result<(), ControllerError> {
    let message = if on {
        MidiMessage::NoteOn {
            channel,
            note,
            velocity: 127,
        }
    } else {
        MidiMessage::NoteOff {
            channel,
            note,
            velocity: 0,
        }
    };
    midi.send(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_parse_encode_roundtrip_and_invalid() {
        let messages = [
            MidiMessage::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            },
            MidiMessage::NoteOff {
                channel: 3,
                note: 36,
                velocity: 0,
            },
            MidiMessage::ControlChange {
                channel: 1,
                controller: 7,
                value: 127,
            },
            MidiMessage::PitchBend {
                channel: 2,
                value: -8192,
            },
            MidiMessage::PitchBend {
                channel: 2,
                value: 8191,
            },
        ];
        for message in messages {
            let [status, d1, d2] = message.encode();
            assert_eq!(MidiMessage::parse(status, d1, d2), Some(message));
        }
        assert_eq!(
            MidiMessage::parse(0x90, 60, 0),
            Some(MidiMessage::NoteOff {
                channel: 0,
                note: 60,
                velocity: 0,
            })
        );
        assert_eq!(MidiMessage::parse(0xF0, 0, 0), None);
        assert_eq!(MidiMessage::parse(0x90, 200, 1), None);
    }

    #[test]
    fn virtual_midi_backend_lists_opens_polls_and_sends() {
        let backend = VirtualMidiBackend::new(&["DDJ-400", "Virtuel"]);
        let inbox = backend.inbox();
        let outbox = backend.outbox();
        let mut input = MidiInput::new(Box::new(backend));
        assert_eq!(input.list_ports(), vec!["DDJ-400", "Virtuel"]);
        assert!(input.open("absent").is_err());
        input.open("DDJ-400").expect("open");
        let note = MidiMessage::NoteOn {
            channel: 0,
            note: 11,
            velocity: 127,
        };
        inbox.lock().expect("inbox").push_back(note);
        assert_eq!(input.poll(), vec![note]);
        send_led_feedback(&mut input, 0, 11, true).expect("led");
        send_led_feedback(&mut input, 0, 11, false).expect("led off");
        let sent = outbox.lock().expect("outbox").clone();
        assert_eq!(sent.len(), 2);
        assert!(matches!(sent[0], MidiMessage::NoteOn { velocity: 127, .. }));
        assert!(matches!(sent[1], MidiMessage::NoteOff { velocity: 0, .. }));
    }
}
