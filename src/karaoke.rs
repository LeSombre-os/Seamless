//! Karaoké MP3+G : lecture des paquets CD+G et rendu 300×216.

use std::fs;
use std::path::{Path, PathBuf};

use crate::video::VideoFrame;

/// Largeur du framebuffer CD+G.
pub const CDG_WIDTH: usize = 300;
/// Hauteur du framebuffer CD+G.
pub const CDG_HEIGHT: usize = 216;
/// Débit nominal des paquets CD+G.
pub const CDG_PACKETS_PER_SECOND: u64 = 300;
const TILE_WIDTH: usize = 6;
const TILE_HEIGHT: usize = 12;
const TILE_COLUMNS: usize = CDG_WIDTH / TILE_WIDTH;
const TILE_ROWS: usize = CDG_HEIGHT / TILE_HEIGHT;
const BORDER_X: usize = TILE_WIDTH;
const BORDER_Y: usize = TILE_HEIGHT;

/// Erreur de chargement karaoké.
#[derive(Debug)]
pub enum KaraokeError {
    /// Erreur d'entrée/sortie.
    Io(std::io::Error),
    /// Fichier CDG de taille non multiple de 24 octets.
    InvalidCdgSize(usize),
    /// Fichier MP3+G introuvable.
    MissingPair(PathBuf),
}

impl std::fmt::Display for KaraokeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "E/S karaoké : {error}"),
            Self::InvalidCdgSize(size) => {
                write!(
                    formatter,
                    "fichier CDG invalide ({size} octets, multiple de 24 attendu)"
                )
            }
            Self::MissingPair(path) => write!(
                formatter,
                "fichier complémentaire introuvable : {}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for KaraokeError {}

impl From<std::io::Error> for KaraokeError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Paire audio + graphismes MP3+G.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KaraokeTrack {
    /// Fichier audio MP3.
    pub audio_path: PathBuf,
    /// Fichier graphique CDG.
    pub cdg_path: PathBuf,
}

impl KaraokeTrack {
    /// Associe un fichier `.mp3` et son `.cdg` de même nom, ou accepte un `.cdg`.
    pub fn from_path(path: &Path) -> Result<Self, KaraokeError> {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .unwrap_or_default();
        let (audio_path, cdg_path) = match extension.as_str() {
            "mp3" => (path.to_path_buf(), path.with_extension("cdg")),
            "cdg" => (path.with_extension("mp3"), path.to_path_buf()),
            _ => return Err(KaraokeError::MissingPair(path.to_path_buf())),
        };
        if !cdg_path.is_file() {
            return Err(KaraokeError::MissingPair(cdg_path));
        }
        if !audio_path.is_file() {
            return Err(KaraokeError::MissingPair(audio_path));
        }
        Ok(Self {
            audio_path,
            cdg_path,
        })
    }
}

/// Image RGBA produite par un lecteur karaoké.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KaraokeFrame {
    /// Largeur en pixels.
    pub width: usize,
    /// Hauteur en pixels.
    pub height: usize,
    /// Pixels RGBA.
    pub rgba: Vec<u8>,
}

impl KaraokeFrame {
    /// Retourne la couleur RGBA d'un pixel.
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let offset = (y.min(self.height - 1) * self.width + x.min(self.width - 1)) * 4;
        [
            self.rgba[offset],
            self.rgba[offset + 1],
            self.rgba[offset + 2],
            self.rgba[offset + 3],
        ]
    }

    /// Convertit l'image en `VideoFrame` pour le pipeline vidéo.
    pub fn to_video_frame(&self) -> VideoFrame {
        VideoFrame {
            width: self.width,
            height: self.height,
            rgba: self.rgba.clone(),
        }
    }
}

/// Palette CD+G 12 bits (4 bits par composante).
pub fn cdg_color(data0: u8, data1: u8) -> [u8; 3] {
    let value = ((u16::from(data0 & 0x3F)) << 6) | u16::from(data1 & 0x3F);
    let expand = |nibble: u16| ((nibble & 0x0F) | ((nibble & 0x0F) << 4)) as u8;
    [
        expand((value >> 8) & 0x0F),
        expand((value >> 4) & 0x0F),
        expand(value & 0x0F),
    ]
}

fn default_palette() -> [[u8; 3]; 16] {
    [
        [0, 0, 0],
        [0, 0, 255],
        [0, 255, 0],
        [0, 255, 255],
        [255, 0, 0],
        [255, 0, 255],
        [255, 255, 0],
        [255, 255, 255],
        [0, 0, 0],
        [0, 0, 170],
        [0, 170, 0],
        [0, 170, 170],
        [170, 0, 0],
        [170, 0, 170],
        [170, 170, 0],
        [170, 170, 170],
    ]
}

/// État de rendu CD+G : palette, mémoire de tuiles et bordure.
#[derive(Debug, Clone)]
pub struct CdgPlayer {
    palette: [[u8; 3]; 16],
    pixels: Vec<u8>,
    border: u8,
    transparent: Option<u8>,
    packets_applied: usize,
}

impl Default for CdgPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl CdgPlayer {
    /// Crée un écran CD+G noir avec la palette par défaut.
    pub fn new() -> Self {
        Self {
            palette: default_palette(),
            pixels: vec![0; CDG_WIDTH * CDG_HEIGHT],
            border: 0,
            transparent: None,
            packets_applied: 0,
        }
    }

    /// Nombre de paquets appliqués depuis la création.
    pub fn packets_applied(&self) -> usize {
        self.packets_applied
    }

    /// Applique un paquet CD+G de 24 octets ; retourne faux s'il est invalide.
    pub fn apply_packet(&mut self, packet: &[u8]) -> bool {
        if packet.len() < 24 || packet[0] & 0x3F != 9 {
            return false;
        }
        let instruction = packet[1] & 0x3F;
        let data = &packet[4..20];
        let applied = match instruction {
            1 => {
                let color = data[0] & 0x0F;
                self.pixels.fill(color);
                true
            }
            2 => {
                self.border = data[0] & 0x0F;
                true
            }
            6 => {
                self.apply_tile(data, false);
                true
            }
            38 => {
                self.apply_tile(data, true);
                true
            }
            20 => {
                self.apply_scroll(data, false);
                true
            }
            24 => {
                self.apply_scroll(data, true);
                true
            }
            28 => {
                self.transparent = Some(data[0] & 0x0F);
                true
            }
            30 | 31 => {
                let offset = if instruction == 30 { 0 } else { 8 };
                for (index, chunk) in data.as_chunks::<2>().0.iter().take(8).enumerate() {
                    self.palette[offset + index] = cdg_color(chunk[0], chunk[1]);
                }
                true
            }
            _ => false,
        };
        if applied {
            self.packets_applied += 1;
        }
        applied
    }

    fn apply_tile(&mut self, data: &[u8], xor: bool) {
        let background = data[0] & 0x0F;
        let foreground = data[1] & 0x0F;
        let row = usize::from(data[2] & 0x1F);
        let column = usize::from(data[3] & 0x3F);
        if row >= TILE_ROWS || column >= TILE_COLUMNS {
            return;
        }
        let origin_x = column * TILE_WIDTH;
        let origin_y = row * TILE_HEIGHT;
        for line in 0..TILE_HEIGHT {
            let mask = data[4 + line] & 0x3F;
            for pixel in 0..TILE_WIDTH {
                let color = if mask & (0x20 >> pixel) == 0 {
                    background
                } else {
                    foreground
                };
                let index = (origin_y + line) * CDG_WIDTH + origin_x + pixel;
                if xor {
                    self.pixels[index] ^= color;
                } else {
                    self.pixels[index] = color;
                }
            }
        }
    }

    fn apply_scroll(&mut self, data: &[u8], copy: bool) {
        let fill_color = if copy { self.pixels[0] } else { data[0] & 0x0F };
        let horizontal = match data[1] & 0x30 {
            0x20 => -1_isize,
            0x10 => 1,
            _ => 0,
        };
        let vertical = match data[2] & 0x30 {
            0x20 => -1_isize,
            0x10 => 1,
            _ => 0,
        };
        let dx = horizontal * TILE_WIDTH as isize;
        let dy = vertical * TILE_HEIGHT as isize;
        if dx == 0 && dy == 0 {
            return;
        }
        let source = self.pixels.clone();
        for y in 0..CDG_HEIGHT {
            for x in 0..CDG_WIDTH {
                let sx = if copy {
                    (x as isize - dx).rem_euclid(CDG_WIDTH as isize)
                } else {
                    x as isize - dx
                };
                let sy = if copy {
                    (y as isize - dy).rem_euclid(CDG_HEIGHT as isize)
                } else {
                    y as isize - dy
                };
                let value =
                    if sx >= 0 && sx < CDG_WIDTH as isize && sy >= 0 && sy < CDG_HEIGHT as isize {
                        source[sy as usize * CDG_WIDTH + sx as usize]
                    } else {
                        fill_color
                    };
                self.pixels[y * CDG_WIDTH + x] = value;
            }
        }
    }

    /// Rend l'écran courant en RGBA 300×216.
    pub fn render(&self) -> KaraokeFrame {
        let mut rgba = vec![0_u8; CDG_WIDTH * CDG_HEIGHT * 4];
        for y in 0..CDG_HEIGHT {
            for x in 0..CDG_WIDTH {
                let in_border = !(BORDER_X..CDG_WIDTH - BORDER_X).contains(&x)
                    || !(BORDER_Y..CDG_HEIGHT - BORDER_Y).contains(&y);
                let index = if in_border {
                    self.border as usize
                } else {
                    self.pixels[y * CDG_WIDTH + x] as usize
                };
                let color = self.palette[index & 0x0F];
                let offset = (y * CDG_WIDTH + x) * 4;
                rgba[offset] = color[0];
                rgba[offset + 1] = color[1];
                rgba[offset + 2] = color[2];
                rgba[offset + 3] = if !in_border && self.transparent == Some(index as u8) {
                    0
                } else {
                    255
                };
            }
        }
        KaraokeFrame {
            width: CDG_WIDTH,
            height: CDG_HEIGHT,
            rgba,
        }
    }
}

/// Lecteur MP3+G synchronisé sur l'horloge audio.
pub struct KaraokePlayer {
    packets: Vec<[u8; 24]>,
    next_packet: usize,
    state: CdgPlayer,
}

impl KaraokePlayer {
    /// Charge un fichier `.cdg` et prépare ses paquets.
    pub fn load_cdg(path: &Path) -> Result<Self, KaraokeError> {
        let bytes = fs::read(path)?;
        if !bytes.len().is_multiple_of(24) {
            return Err(KaraokeError::InvalidCdgSize(bytes.len()));
        }
        Self::from_bytes(&bytes)
    }

    /// Construit un lecteur à partir d'un flux CDG en mémoire.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, KaraokeError> {
        if !bytes.len().is_multiple_of(24) {
            return Err(KaraokeError::InvalidCdgSize(bytes.len()));
        }
        let packets = bytes
            .as_chunks::<24>()
            .0
            .iter()
            .map(|chunk| {
                let mut packet = [0_u8; 24];
                packet.copy_from_slice(chunk);
                packet
            })
            .collect();
        Ok(Self {
            packets,
            next_packet: 0,
            state: CdgPlayer::new(),
        })
    }

    /// Charge la paire MP3+G et lit ses graphismes.
    pub fn from_track(track: &KaraokeTrack) -> Result<Self, KaraokeError> {
        Self::load_cdg(&track.cdg_path)
    }

    /// Nombre total de paquets.
    pub fn packet_count(&self) -> usize {
        self.packets.len()
    }

    /// Position courante en paquets.
    pub fn position(&self) -> usize {
        self.next_packet
    }

    /// Applique les paquets jusqu'à l'instant audio donné (300 paquets/s).
    pub fn advance_to(&mut self, audio_frames: u64, sample_rate: u32) {
        let target = (audio_frames as u128 * CDG_PACKETS_PER_SECOND as u128
            / u128::from(sample_rate.max(1))) as usize;
        let target = target.min(self.packets.len());
        while self.next_packet < target {
            self.state.apply_packet(&self.packets[self.next_packet]);
            self.next_packet += 1;
        }
    }

    /// Rend l'état graphique courant.
    pub fn render(&self) -> KaraokeFrame {
        self.state.render()
    }

    /// Accès à l'état bas niveau (palette et paquets appliqués).
    pub fn state(&self) -> &CdgPlayer {
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(instruction: u8, data: &[u8]) -> [u8; 24] {
        let mut packet = [0_u8; 24];
        packet[0] = 9;
        packet[1] = instruction;
        packet[4..4 + data.len()].copy_from_slice(data);
        packet
    }

    fn palette_data(colors: &[(u8, u8); 8]) -> [u8; 16] {
        let mut data = [0_u8; 16];
        for (index, (high, low)) in colors.iter().enumerate() {
            data[index * 2] = *high;
            data[index * 2 + 1] = *low;
        }
        data
    }

    #[test]
    fn tile_block_draws_visible_pixels() {
        let mut player = CdgPlayer::new();
        let mut palette = palette_data(&[(0x00, 0x00); 8]);
        // Couleur 1 = composante rouge 0x300 (3/15 par canal).
        palette[2..4].copy_from_slice(&[0x0C, 0x00]);
        assert!(player.apply_packet(&packet(30, &palette)));
        assert!(player.apply_packet(&packet(1, &[0, 0])));
        let mut tile = [0_u8; 16];
        tile[0] = 0; // fond
        tile[1] = 1; // avant-plan
        tile[2] = 2; // ligne de tuile
        tile[3] = 3; // colonne
        tile[4..16].fill(0x3F);
        assert!(player.apply_packet(&packet(6, &tile)));
        let frame = player.render();
        // Tuile (col 3, ligne 2) : x=18..24, y=24..36 ; bordure à x < 6/y < 12 seulement.
        assert_eq!(frame.pixel(18, 24), [0x33, 0, 0, 255]);
        assert_eq!(frame.pixel(6, 12), [0, 0, 0, 255]);
    }

    #[test]
    fn timeline_applies_300_packets_per_second() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&packet(1, &[1, 0]));
        bytes.extend_from_slice(&packet(1, &[2, 0]));
        let mut player = KaraokePlayer::from_bytes(&bytes).expect("CDG");
        player.advance_to(160, 48_000);
        assert_eq!(player.position(), 1);
        assert_eq!(player.state().packets_applied(), 1);
        player.advance_to(320, 48_000);
        assert_eq!(player.position(), 2);
    }

    #[test]
    fn invalid_size_is_reported() {
        assert!(matches!(
            KaraokePlayer::from_bytes(&[0; 25]),
            Err(KaraokeError::InvalidCdgSize(25))
        ));
    }
}
