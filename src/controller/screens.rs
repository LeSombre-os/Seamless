//! Encodage local d'écrans jogwheel pour trois marques.
//!
//! Les trames sont un format de test/émulation documenté, pas une
//! réimplémentation certifiée des protocoles propriétaires Pioneer/Denon/Numark.

use super::ControllerError;

/// Marque d'écran jogwheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JogScreenVendor {
    /// Pioneer (trames SysEx-like `F0 00 20 29`).
    Pioneer,
    /// Denon DJ (trame `DE 01`).
    Denon,
    /// Numark (trame `NMKS`).
    Numark,
}

impl JogScreenVendor {
    /// Liste des marques prises en charge.
    pub const ALL: [Self; 3] = [Self::Pioneer, Self::Denon, Self::Numark];

    /// Libellé français.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pioneer => "Pioneer",
            Self::Denon => "Denon DJ",
            Self::Numark => "Numark",
        }
    }
}

/// Contenu affichable sur un écran jogwheel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JogScreen {
    /// Marque cible.
    pub vendor: JogScreenVendor,
    /// Deck `0..4`.
    pub deck: u8,
    /// Titre du morceau.
    pub title: String,
    /// Artiste.
    pub artist: String,
    /// BPM arrondi (centièmes).
    pub bpm_centi: u16,
    /// Position en millisecondes.
    pub position_ms: u32,
    /// Lecture en cours.
    pub playing: bool,
}

impl JogScreen {
    /// Taille maximale d'une trame.
    pub const MAX_FRAME: usize = 256;
    const MAX_TEXT: usize = 96;

    /// Construit un écran en bornant le deck à `0..4`.
    pub fn new(
        vendor: JogScreenVendor,
        deck: usize,
        title: &str,
        artist: &str,
        bpm: f32,
        position_seconds: f64,
        playing: bool,
    ) -> Self {
        let truncate = |text: &str| -> String {
            let mut value = text.to_string();
            if value.len() > Self::MAX_TEXT {
                let mut boundary = Self::MAX_TEXT;
                while !value.is_char_boundary(boundary) {
                    boundary -= 1;
                }
                value.truncate(boundary);
            }
            value
        };
        Self {
            vendor,
            deck: deck.min(3) as u8,
            title: truncate(title),
            artist: truncate(artist),
            bpm_centi: (bpm.max(0.0) * 100.0).min(f32::from(u16::MAX)) as u16,
            position_ms: (position_seconds.max(0.0) * 1_000.0).min(f64::from(u32::MAX)) as u32,
            playing,
        }
    }

    /// Encode l'écran en trame locale pour la marque.
    pub fn encode(&self) -> Vec<u8> {
        let mut title = self.title.as_bytes().to_vec();
        title.truncate(64);
        let mut artist = self.artist.as_bytes().to_vec();
        artist.truncate(64);
        let mut frame = Vec::with_capacity(32 + title.len() + artist.len());
        match self.vendor {
            JogScreenVendor::Pioneer => {
                frame.extend_from_slice(&[0xF0, 0x00, 0x20, 0x29, 0x01]);
                self.push_fields(&mut frame);
                frame.extend_from_slice(&title);
                frame.push(0);
                frame.extend_from_slice(&artist);
                frame.push(0);
                frame.push(0xF7);
            }
            JogScreenVendor::Denon => {
                frame.extend_from_slice(&[0xDE, 0x01]);
                self.push_fields(&mut frame);
                frame.extend_from_slice(&title);
                frame.push(0);
                frame.extend_from_slice(&artist);
                frame.push(0);
                frame.push(0x00);
            }
            JogScreenVendor::Numark => {
                frame.extend_from_slice(b"NMKS");
                self.push_fields(&mut frame);
                frame.extend_from_slice(&title);
                frame.push(0);
                frame.extend_from_slice(&artist);
                frame.push(0);
            }
        }
        frame.truncate(Self::MAX_FRAME);
        frame
    }

    /// Décode une trame locale encodée par [`Self::encode`].
    pub fn decode(vendor: JogScreenVendor, frame: &[u8]) -> Option<Self> {
        let (header_len, trailer): (&[u8], &[u8]) = match vendor {
            JogScreenVendor::Pioneer => (&[0xF0, 0x00, 0x20, 0x29, 0x01], &[0xF7]),
            JogScreenVendor::Denon => (&[0xDE, 0x01], &[0x00]),
            JogScreenVendor::Numark => (b"NMKS", &[]),
        };
        if frame.len() < header_len.len() + 9 || !frame.starts_with(header_len) {
            return None;
        }
        if !trailer.is_empty() && !frame.ends_with(trailer) {
            return None;
        }
        let body = &frame[header_len.len()..frame.len() - trailer.len()];
        let deck = *body.first()?;
        let bpm_centi = u16::from_be_bytes([*body.get(1)?, *body.get(2)?]);
        let position_ms =
            u32::from_be_bytes([*body.get(3)?, *body.get(4)?, *body.get(5)?, *body.get(6)?]);
        let playing = *body.get(7)? != 0;
        let text = &body[8..];
        let separator = text.iter().position(|byte| *byte == 0)?;
        let title = std::str::from_utf8(&text[..separator]).ok()?.to_string();
        let rest = &text[separator + 1..];
        let end = rest.iter().position(|byte| *byte == 0)?;
        let artist = std::str::from_utf8(&rest[..end]).ok()?.to_string();
        Some(Self {
            vendor,
            deck,
            title,
            artist,
            bpm_centi,
            position_ms,
            playing,
        })
    }

    fn push_fields(&self, frame: &mut Vec<u8>) {
        frame.push(self.deck);
        frame.extend_from_slice(&self.bpm_centi.to_be_bytes());
        frame.extend_from_slice(&self.position_ms.to_be_bytes());
        frame.push(u8::from(self.playing));
    }

    /// Texte lisible (deux lignes) pour l'écran local ou les tests.
    pub fn display_text(&self) -> String {
        format!(
            "{} · {} · {:.1} BPM · {:.2} s · {}",
            self.title,
            self.artist,
            f32::from(self.bpm_centi) / 100.0,
            f64::from(self.position_ms) / 1_000.0,
            if self.playing { "PLAY" } else { "PAUSE" }
        )
    }
}

/// Encode un écran pour une marque donnée.
pub fn encode_jog_screen(screen: &JogScreen) -> Result<Vec<u8>, ControllerError> {
    let frame = screen.encode();
    if frame.is_empty() || frame.len() > JogScreen::MAX_FRAME {
        return Err(ControllerError::Device("trame écran invalide".into()));
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_vendors_and_text() {
        for vendor in JogScreenVendor::ALL {
            let screen = JogScreen::new(vendor, 2, "Titre été", "Artiste", 128.5, 12.345, true);
            let frame = encode_jog_screen(&screen).expect("encode");
            assert!(frame.len() <= JogScreen::MAX_FRAME);
            let decoded = JogScreen::decode(vendor, &frame).expect("decode");
            assert_eq!(decoded, screen);
            assert_eq!(decoded.bpm_centi, 12_850);
            assert_eq!(decoded.position_ms, 12_345);
            assert!(decoded.display_text().contains("PLAY"));
        }
        let pioneer = JogScreen::new(JogScreenVendor::Pioneer, 0, "A", "B", 120.0, 0.0, false);
        let frame = pioneer.encode();
        assert_eq!(&frame[..5], &[0xF0, 0x00, 0x20, 0x29, 0x01]);
        assert_eq!(frame.last(), Some(&0xF7));
        assert!(JogScreen::decode(JogScreenVendor::Pioneer, &frame[..4]).is_none());
        let numark = JogScreen::new(JogScreenVendor::Numark, 9, "A", "B", 120.0, 0.0, true);
        assert_eq!(numark.deck, 3);
        assert!(numark.encode().starts_with(b"NMKS"));
    }

    #[test]
    fn long_and_invalid_utf8_text_is_bounded() {
        let long = "é".repeat(200);
        let screen = JogScreen::new(JogScreenVendor::Denon, 1, &long, &long, 9999.0, 1e12, false);
        let frame = screen.encode();
        assert!(frame.len() <= JogScreen::MAX_FRAME);
        let decoded = JogScreen::decode(JogScreenVendor::Denon, &frame).expect("decode long");
        assert!(decoded.title.len() <= JogScreen::MAX_TEXT);
        let mut corrupt = frame.clone();
        corrupt[10] = 0xFF;
        assert!(JogScreen::decode(JogScreenVendor::Denon, &corrupt).is_none());
    }
}
