//! Pipeline vidéo : conteneurs, transitions synchronisées, shaders CPU, FFT et sortie.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use crate::dsp::{gains, CrossfaderCurve};

/// Conteneurs vidéo reconnus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerFormat {
    /// MPEG-4 Part 14 (`.mp4`).
    Mp4,
    /// QuickTime (`.mov`).
    Mov,
    /// Matroska (`.mkv`).
    Mkv,
    /// Audio Video Interleave (`.avi`).
    Avi,
}

impl ContainerFormat {
    /// Libellé utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::Mkv => "MKV",
            Self::Avi => "AVI",
        }
    }
}

/// Détecte le conteneur à partir de son en-tête binaire.
pub fn probe_container(bytes: &[u8]) -> Option<ContainerFormat> {
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return if &bytes[8..12] == b"qt  " {
            Some(ContainerFormat::Mov)
        } else {
            Some(ContainerFormat::Mp4)
        };
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(ContainerFormat::Mkv);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"AVI " {
        return Some(ContainerFormat::Avi);
    }
    None
}

/// Lit l'en-tête d'un fichier vidéo et détecte son conteneur.
pub fn probe_file(path: &Path) -> Result<Option<ContainerFormat>, VideoError> {
    let mut file = fs::File::open(path)?;
    let mut header = [0_u8; 64];
    let read = std::io::Read::read(&mut file, &mut header)?;
    Ok(probe_container(&header[..read]))
}

/// Backend de rendu GPU cible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuBackend {
    /// OpenGL (backend actuel d'egui/glow).
    OpenGl,
    /// Vulkan.
    Vulkan,
    /// DirectX.
    DirectX,
}

impl GpuBackend {
    /// Libellé utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenGl => "OpenGL",
            Self::Vulkan => "Vulkan",
            Self::DirectX => "DirectX",
        }
    }
}

/// Backend utilisé par l'interface egui actuelle.
pub fn default_gpu_backend() -> GpuBackend {
    GpuBackend::OpenGl
}

/// Erreur du pipeline vidéo.
#[derive(Debug)]
pub enum VideoError {
    /// Dimensions incompatibles entre deux images.
    DimensionMismatch,
    /// LUT `.cube` invalide.
    InvalidLut(String),
    /// Erreur d'entrée/sortie.
    Io(std::io::Error),
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DimensionMismatch => formatter.write_str("dimensions vidéo incompatibles"),
            Self::InvalidLut(message) => write!(formatter, "LUT invalide : {message}"),
            Self::Io(error) => write!(formatter, "E/S vidéo : {error}"),
        }
    }
}

impl std::error::Error for VideoError {}

impl From<std::io::Error> for VideoError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Image RGBA 8 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    /// Largeur en pixels.
    pub width: usize,
    /// Hauteur en pixels.
    pub height: usize,
    /// Pixels RGBA entrelacés.
    pub rgba: Vec<u8>,
}

impl VideoFrame {
    /// Crée une image noire.
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width * height * 4],
        }
    }

    /// Crée une image unie.
    pub fn filled(width: usize, height: usize, color: [u8; 4]) -> Self {
        let mut frame = Self::new(width, height);
        for pixel in frame.rgba.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&color);
        }
        frame
    }

    /// Construit une image depuis un tampon RGBA existant.
    pub fn from_rgba(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, VideoError> {
        if rgba.len() != width * height * 4 {
            return Err(VideoError::DimensionMismatch);
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Lit un pixel RGBA (bords bornés).
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        if self.width == 0 || self.height == 0 || self.rgba.len() < self.width * self.height * 4 {
            return [0; 4];
        }
        let x = x.min(self.width - 1);
        let y = y.min(self.height - 1);
        let offset = (y * self.width + x) * 4;
        [
            self.rgba[offset],
            self.rgba[offset + 1],
            self.rgba[offset + 2],
            self.rgba[offset + 3],
        ]
    }

    /// Écrit un pixel RGBA (bords bornés).
    pub fn set_pixel(&mut self, x: usize, y: usize, color: [u8; 4]) {
        if self.width == 0 || self.height == 0 || x >= self.width || y >= self.height {
            return;
        }
        let offset = (y * self.width + x) * 4;
        if offset + 4 <= self.rgba.len() {
            self.rgba[offset..offset + 4].copy_from_slice(&color);
        }
    }

    /// Remplit l'image d'une couleur unie.
    pub fn fill(&mut self, color: [u8; 4]) {
        for pixel in self.rgba.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&color);
        }
    }
}

/// Type de transition entre les deux sources vidéo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionKind {
    /// Coupe franche au milieu du crossfader.
    Cut,
    /// Fondu enchaîné.
    Crossfade,
    /// Balayage horizontal.
    Wipe,
    /// Balayage avec décalage de lignes.
    Glitch,
}

impl TransitionKind {
    /// Libellé utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Self::Cut => "Coupe",
            Self::Crossfade => "Fondu",
            Self::Wipe => "Balayage",
            Self::Glitch => "Glitch",
        }
    }
}

fn hash64(mut value: u64) -> u64 {
    value ^= value >> 33;
    value = value.wrapping_mul(0xff51afd7ed558ccd);
    value ^= value >> 33;
    value = value.wrapping_mul(0xc4ceb9fe1a85ec53);
    value ^ (value >> 33)
}

/// Transition vidéo pilotée par la position du crossfader audio.
#[derive(Debug, Clone)]
pub struct SyncedTransition {
    kind: TransitionKind,
    curve: CrossfaderCurve,
}

impl SyncedTransition {
    /// Crée une transition synchronisée avec la courbe audio donnée.
    pub fn new(kind: TransitionKind, curve: CrossfaderCurve) -> Self {
        Self { kind, curve }
    }

    /// Type de transition courant.
    pub fn kind(&self) -> TransitionKind {
        self.kind
    }

    /// Change le type de transition.
    pub fn set_kind(&mut self, kind: TransitionKind) {
        self.kind = kind;
    }

    /// Change la courbe de crossfader utilisée pour les pondérations.
    pub fn set_curve(&mut self, curve: CrossfaderCurve) {
        self.curve = curve;
    }

    /// Compose les sources A et B selon la position du crossfader (`0..1`).
    pub fn render(
        &self,
        source_a: &VideoFrame,
        source_b: &VideoFrame,
        crossfader: f32,
        output: &mut VideoFrame,
    ) -> Result<(), VideoError> {
        if source_a.width != source_b.width
            || source_a.height != source_b.height
            || source_a.width != output.width
            || source_a.height != output.height
            || source_a.rgba.len() != output.rgba.len()
            || source_b.rgba.len() != output.rgba.len()
        {
            return Err(VideoError::DimensionMismatch);
        }
        let position = if crossfader.is_finite() {
            crossfader.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (gain_a, gain_b) = gains(self.curve, position);
        let total = (gain_a + gain_b).max(1e-6);
        let weight_b = (gain_b / total).clamp(0.0, 1.0);
        let width = output.width.max(1);
        let height = output.height.max(1);
        for y in 0..height {
            let row_shift = if self.kind == TransitionKind::Glitch {
                ((hash64((position.to_bits() as u64) ^ y as u64) % 13) as f32 - 6.0) * 0.015
            } else {
                0.0
            };
            for x in 0..width {
                let offset = (y * width + x) * 4;
                let a = &source_a.rgba[offset..offset + 4];
                let b = &source_b.rgba[offset..offset + 4];
                let pixel = match self.kind {
                    TransitionKind::Cut => {
                        if weight_b < 0.5 {
                            [a[0], a[1], a[2], a[3]]
                        } else {
                            [b[0], b[1], b[2], b[3]]
                        }
                    }
                    TransitionKind::Crossfade => {
                        let mix = |left: u8, right: u8| {
                            (f32::from(left) * (1.0 - weight_b) + f32::from(right) * weight_b)
                                .round()
                                .clamp(0.0, 255.0) as u8
                        };
                        [
                            mix(a[0], b[0]),
                            mix(a[1], b[1]),
                            mix(a[2], b[2]),
                            mix(a[3], b[3]),
                        ]
                    }
                    TransitionKind::Wipe => {
                        if x as f32 / width as f32 <= weight_b {
                            [b[0], b[1], b[2], b[3]]
                        } else {
                            [a[0], a[1], a[2], a[3]]
                        }
                    }
                    TransitionKind::Glitch => {
                        let shifted = (x as f32 / width as f32 + row_shift).rem_euclid(1.0);
                        if shifted <= weight_b {
                            [b[0], b[1], b[2], b[3]]
                        } else {
                            [a[0], a[1], a[2], a[3]]
                        }
                    }
                };
                output.rgba[offset..offset + 4].copy_from_slice(&pixel);
            }
        }
        Ok(())
    }
}

/// LUT couleur 3D chargée depuis un fichier `.cube`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorLut {
    size: usize,
    values: Vec<[f32; 3]>,
}

impl ColorLut {
    /// Taille de la grille (nombre de niveaux par canal).
    pub fn size(&self) -> usize {
        self.size
    }

    /// Nombre d'entrées RGB.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Indique si la LUT est vide (jamais pour une LUT valide).
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Parse un fichier `.cube` 3D (en-tête `LUT_3D_SIZE`, lignes `r g b`).
    pub fn parse_cube(text: &str) -> Result<Self, VideoError> {
        let mut size = None;
        let mut values = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let first = parts.next().unwrap_or_default();
            if first.eq_ignore_ascii_case("LUT_3D_SIZE") {
                let parsed = parts
                    .next()
                    .and_then(|value| value.parse::<usize>().ok())
                    .filter(|value| *value >= 2)
                    .ok_or_else(|| VideoError::InvalidLut("LUT_3D_SIZE invalide".to_string()))?;
                size = Some(parsed);
                continue;
            }
            if first.starts_with("TITLE")
                || first.starts_with("DOMAIN_")
                || first.eq_ignore_ascii_case("LUT_1D_SIZE")
            {
                if first.eq_ignore_ascii_case("LUT_1D_SIZE") {
                    return Err(VideoError::InvalidLut(
                        "LUT 1D non prise en charge".to_string(),
                    ));
                }
                continue;
            }
            let r = first
                .parse::<f32>()
                .map_err(|_| VideoError::InvalidLut(format!("ligne invalide : {line}")))?;
            let g = parts
                .next()
                .and_then(|value| value.parse::<f32>().ok())
                .ok_or_else(|| VideoError::InvalidLut(format!("ligne incomplète : {line}")))?;
            let b = parts
                .next()
                .and_then(|value| value.parse::<f32>().ok())
                .ok_or_else(|| VideoError::InvalidLut(format!("ligne incomplète : {line}")))?;
            if !r.is_finite() || !g.is_finite() || !b.is_finite() {
                return Err(VideoError::InvalidLut("valeur non finie".to_string()));
            }
            values.push([r, g, b]);
        }
        let size =
            size.ok_or_else(|| VideoError::InvalidLut("LUT_3D_SIZE manquant".to_string()))?;
        if values.len() != size * size * size {
            return Err(VideoError::InvalidLut(format!(
                "{} entrées au lieu de {}",
                values.len(),
                size * size * size
            )));
        }
        Ok(Self { size, values })
    }

    /// Charge une LUT `.cube` depuis le disque.
    pub fn from_file(path: &Path) -> Result<Self, VideoError> {
        Self::parse_cube(&fs::read_to_string(path)?)
    }

    fn entry(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.values[(b.min(self.size - 1) * self.size + g.min(self.size - 1)) * self.size
            + r.min(self.size - 1)]
    }

    fn sample(&self, position: [f32; 3]) -> [f32; 3] {
        if self.size <= 1 {
            return self.values[0];
        }
        let scaled = [
            position[0].clamp(0.0, 1.0) * (self.size - 1) as f32,
            position[1].clamp(0.0, 1.0) * (self.size - 1) as f32,
            position[2].clamp(0.0, 1.0) * (self.size - 1) as f32,
        ];
        let base = [
            scaled[0].floor() as usize,
            scaled[1].floor() as usize,
            scaled[2].floor() as usize,
        ];
        let next = [
            (base[0] + 1).min(self.size - 1),
            (base[1] + 1).min(self.size - 1),
            (base[2] + 1).min(self.size - 1),
        ];
        let frac = [
            scaled[0] - base[0] as f32,
            scaled[1] - base[1] as f32,
            scaled[2] - base[2] as f32,
        ];
        let mut output = [0.0_f32; 3];
        for (corner_b, b_weight) in [(base[2], 1.0 - frac[2]), (next[2], frac[2])] {
            for (corner_g, g_weight) in [(base[1], 1.0 - frac[1]), (next[1], frac[1])] {
                for (corner_r, r_weight) in [(base[0], 1.0 - frac[0]), (next[0], frac[0])] {
                    let weight = r_weight * g_weight * b_weight;
                    let value = self.entry(corner_r, corner_g, corner_b);
                    output[0] += value[0] * weight;
                    output[1] += value[1] * weight;
                    output[2] += value[2] * weight;
                }
            }
        }
        output
    }

    /// Applique la LUT à une image RGBA.
    pub fn apply(&self, frame: &mut VideoFrame) {
        if self.values.is_empty() {
            return;
        }
        for pixel in frame.rgba.as_chunks_mut::<4>().0 {
            let output = self.sample([
                f32::from(pixel[0]) / 255.0,
                f32::from(pixel[1]) / 255.0,
                f32::from(pixel[2]) / 255.0,
            ]);
            for channel in 0..3 {
                pixel[channel] = (output[channel].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
}

/// Flou de boîte CPU (rayon `1..=8`) pour le rendu de secours et les tests.
pub fn apply_blur(frame: &mut VideoFrame, radius: u32) {
    let radius = radius.min(8) as isize;
    if radius == 0 || frame.width == 0 || frame.height == 0 {
        return;
    }
    let source = frame.rgba.clone();
    let width = frame.width as isize;
    let height = frame.height as isize;
    let area = ((radius * 2 + 1) * (radius * 2 + 1)) as u32;
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0_u32; 4];
            for dy in -radius..=radius {
                let sy = (y + dy).clamp(0, height - 1) as usize;
                for dx in -radius..=radius {
                    let sx = (x + dx).clamp(0, width - 1) as usize;
                    let offset = (sy * frame.width + sx) * 4;
                    for channel in 0..4 {
                        sums[channel] += u32::from(source[offset + channel]);
                    }
                }
            }
            let offset = (y as usize * frame.width + x as usize) * 4;
            for channel in 0..4 {
                frame.rgba[offset + channel] = ((sums[channel] + area / 2) / area) as u8;
            }
        }
    }
}

/// Effet glitch déterministe (décalage de lignes et séparation RVB).
pub fn apply_glitch(frame: &mut VideoFrame, amount: f32, seed: u64) {
    let amount = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if amount <= 0.0 || frame.width < 2 || frame.height == 0 {
        return;
    }
    let width = frame.width;
    let source = frame.rgba.clone();
    let shift = (amount * (width as f32 * 0.05).max(1.0)).round() as usize;
    for y in 0..frame.height {
        let row_noise = hash64(seed ^ (y as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let active = (row_noise % 1000) as f32 / 1000.0 <= amount * 0.65;
        if !active {
            continue;
        }
        let offset = (hash64(row_noise) as usize) % width;
        for x in 0..width {
            let source_x = (x + offset) % width;
            let red_x = (source_x + shift) % width;
            let blue_x = (source_x + width - (shift % width)) % width;
            let dst = (y * width + x) * 4;
            let r = (y * width + red_x) * 4;
            let g = (y * width + source_x) * 4;
            let b = (y * width + blue_x) * 4;
            frame.rgba[dst] = source[r];
            frame.rgba[dst + 1] = source[g + 1];
            frame.rgba[dst + 2] = source[b + 2];
            frame.rgba[dst + 3] = source[g + 3];
        }
    }
}

/// Visualiseur FFT : spectre logé en barres normalisées `0..1`.
pub struct FftVisualizer {
    size: usize,
    bars_count: usize,
    window: Vec<f32>,
    buffer: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    fft: Arc<dyn Fft<f32>>,
    bars: Vec<f32>,
}

impl FftVisualizer {
    /// Crée un visualiseur de `size` points (arrondi à une puissance de deux) et `bars_count` barres.
    pub fn new(size: usize, bars_count: usize) -> Self {
        let size = size.max(64).next_power_of_two();
        let bars_count = bars_count.clamp(1, size / 2);
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(size);
        let window = (0..size)
            .map(|index| {
                let phase = 2.0 * std::f32::consts::PI * index as f32 / size as f32;
                0.5 - 0.5 * phase.cos()
            })
            .collect();
        let scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
        Self {
            size,
            bars_count,
            window,
            buffer: vec![Complex::new(0.0, 0.0); size],
            scratch,
            fft,
            bars: vec![0.0; bars_count],
        }
    }

    /// Nombre de barres.
    pub fn bars_count(&self) -> usize {
        self.bars_count
    }

    /// Dernières barres normalisées.
    pub fn bars(&self) -> &[f32] {
        &self.bars
    }

    /// Analyse les dernières `size` trames (mono) sans réallocation.
    pub fn analyze(&mut self, samples: &[f32]) {
        self.buffer.fill(Complex::new(0.0, 0.0));
        let start = samples.len().saturating_sub(self.size);
        let slice = &samples[start..];
        let offset = self.size - slice.len();
        for (index, sample) in slice.iter().enumerate() {
            let value = if sample.is_finite() { *sample } else { 0.0 };
            self.buffer[offset + index] = Complex::new(value * self.window[offset + index], 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);
        let usable = self.size / 2;
        self.bars.fill(0.0);
        for (bar, value) in self.bars.iter_mut().enumerate() {
            let begin = bar * usable / self.bars_count;
            let end = ((bar + 1) * usable / self.bars_count).max(begin + 1);
            let mut peak = 0.0_f32;
            for bin in self.buffer.iter().take(end.min(usable)).skip(begin) {
                peak = peak.max(bin.norm());
            }
            *value = (peak * 2.0 / self.size as f32).clamp(0.0, 1.0);
        }
    }

    /// Dessine les barres dans une image existante (fond sombre et dégradé cyan/magenta).
    pub fn render_into(&self, frame: &mut VideoFrame) {
        if frame.width == 0 || frame.height == 0 {
            return;
        }
        frame.fill([8, 10, 24, 255]);
        let bar_width = frame.width / self.bars_count.max(1);
        let bar_width = bar_width.max(1);
        for (bar, value) in self.bars.iter().enumerate() {
            let x_start = bar * frame.width / self.bars_count;
            let x_end = ((bar + 1) * frame.width / self.bars_count).max(x_start + 1);
            let height = (value.clamp(0.0, 1.0) * frame.height as f32 * 0.9) as usize;
            let blend = if self.bars_count <= 1 {
                0.0
            } else {
                bar as f32 / (self.bars_count - 1) as f32
            };
            let color = [
                (40.0 + 200.0 * blend) as u8,
                (210.0 - 170.0 * blend) as u8,
                240,
                255,
            ];
            for y in frame.height.saturating_sub(height)..frame.height {
                for x in x_start..x_end.min(x_start + bar_width.max(1)).min(frame.width) {
                    frame.set_pixel(x, y, color);
                }
            }
        }
    }

    /// Rend le visualiseur dans une nouvelle image.
    pub fn render(&self, width: usize, height: usize) -> VideoFrame {
        let mut frame = VideoFrame::new(width, height);
        self.render_into(&mut frame);
        frame
    }
}

/// Pipeline vidéo complet : transition synchronisée, LUT, flou, glitch et visualiseur FFT.
pub struct VideoPipeline {
    transition: SyncedTransition,
    lut: Option<ColorLut>,
    blur_radius: u32,
    glitch_amount: f32,
    glitch_seed: u64,
    visualizer_enabled: bool,
    visualizer: FftVisualizer,
    visualizer_frame: VideoFrame,
    output: VideoFrame,
}

impl VideoPipeline {
    /// Crée un pipeline de dimensions données.
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            transition: SyncedTransition::new(TransitionKind::Crossfade, CrossfaderCurve::Smooth),
            lut: None,
            blur_radius: 0,
            glitch_amount: 0.0,
            glitch_seed: 0x5EA3_1E55,
            visualizer_enabled: true,
            visualizer: FftVisualizer::new(1024, 32),
            visualizer_frame: VideoFrame::new(width, height),
            output: VideoFrame::new(width, height),
        }
    }

    /// Change le type de transition.
    pub fn set_transition(&mut self, kind: TransitionKind) {
        self.transition.set_kind(kind);
    }

    /// Type de transition courant.
    pub fn transition(&self) -> TransitionKind {
        self.transition.kind()
    }

    /// Installe ou retire une LUT couleur.
    pub fn set_lut(&mut self, lut: Option<ColorLut>) {
        self.lut = lut;
    }

    /// Règle le rayon de flou (`0` désactive).
    pub fn set_blur(&mut self, radius: u32) {
        self.blur_radius = radius.min(8);
    }

    /// Règle l'intensité du glitch (`0.0..=1.0`, `0` désactive).
    pub fn set_glitch(&mut self, amount: f32) {
        self.glitch_amount = if amount.is_finite() {
            amount.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Active ou désactive l'incrustation du visualiseur FFT.
    pub fn set_visualizer_enabled(&mut self, enabled: bool) {
        self.visualizer_enabled = enabled;
    }

    /// Accède au visualiseur FFT.
    pub fn visualizer(&self) -> &FftVisualizer {
        &self.visualizer
    }

    /// Compose une image à partir de A, B, du crossfader et de l'audio courant.
    pub fn compose(
        &mut self,
        source_a: &VideoFrame,
        source_b: &VideoFrame,
        crossfader: f32,
        audio: &[f32],
    ) -> &VideoFrame {
        if self
            .transition
            .render(source_a, source_b, crossfader, &mut self.output)
            .is_err()
        {
            self.output.fill([0, 0, 0, 255]);
            if source_a.width == self.output.width
                && source_a.height == self.output.height
                && source_a.rgba.len() == self.output.rgba.len()
            {
                self.output.rgba.copy_from_slice(&source_a.rgba);
            }
        }
        if let Some(lut) = &self.lut {
            lut.apply(&mut self.output);
        }
        if self.blur_radius > 0 {
            apply_blur(&mut self.output, self.blur_radius);
        }
        if self.glitch_amount > 0.0 {
            apply_glitch(&mut self.output, self.glitch_amount, self.glitch_seed);
        }
        if self.visualizer_enabled {
            self.visualizer.analyze(audio);
            self.visualizer.render_into(&mut self.visualizer_frame);
            overlay_bottom(&mut self.output, &self.visualizer_frame);
        }
        &self.output
    }
}

fn overlay_bottom(output: &mut VideoFrame, overlay: &VideoFrame) {
    if output.width != overlay.width || output.height != overlay.height {
        return;
    }
    let start_y = output.height / 3 * 2;
    for y in start_y..output.height {
        for x in 0..output.width {
            let offset = (y * output.width + x) * 4;
            let alpha = 0.55_f32;
            for channel in 0..3 {
                let base = f32::from(output.rgba[offset + channel]);
                let top = f32::from(overlay.rgba[offset + channel]);
                output.rgba[offset + channel] = (base * (1.0 - alpha) + top * alpha).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f32, sample_rate: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|index| {
                (2.0 * std::f32::consts::PI * frequency * index as f32 / sample_rate).sin()
            })
            .collect()
    }

    #[test]
    fn probes_mp4_mov_mkv_and_avi_headers() {
        let mut mp4 = vec![0_u8; 12];
        mp4[4..8].copy_from_slice(b"ftyp");
        mp4[8..12].copy_from_slice(b"isom");
        assert_eq!(probe_container(&mp4), Some(ContainerFormat::Mp4));
        mp4[8..12].copy_from_slice(b"qt  ");
        assert_eq!(probe_container(&mp4), Some(ContainerFormat::Mov));
        assert_eq!(
            probe_container(&[0x1A, 0x45, 0xDF, 0xA3, 0, 0]),
            Some(ContainerFormat::Mkv)
        );
        let mut avi = vec![0_u8; 12];
        avi[0..4].copy_from_slice(b"RIFF");
        avi[8..12].copy_from_slice(b"AVI ");
        assert_eq!(probe_container(&avi), Some(ContainerFormat::Avi));
        assert_eq!(probe_container(b"nope"), None);
    }

    #[test]
    fn crossfader_transition_matches_audio_gains() {
        let a = VideoFrame::filled(8, 4, [255, 0, 0, 255]);
        let b = VideoFrame::filled(8, 4, [0, 0, 255, 255]);
        let mut output = VideoFrame::new(8, 4);
        let transition = SyncedTransition::new(TransitionKind::Crossfade, CrossfaderCurve::Smooth);
        transition.render(&a, &b, 0.0, &mut output).expect("rendu");
        assert_eq!(output.pixel(0, 0), [255, 0, 0, 255]);
        transition.render(&a, &b, 1.0, &mut output).expect("rendu");
        assert_eq!(output.pixel(0, 0), [0, 0, 255, 255]);
        transition.render(&a, &b, 0.5, &mut output).expect("rendu");
        let middle = output.pixel(0, 0);
        assert!(middle[0] > 0 && middle[0] < 255);
        assert!(middle[2] > 0 && middle[2] < 255);
        let (gain_a, gain_b) = gains(CrossfaderCurve::Smooth, 0.5);
        let expected = (gain_b / (gain_a + gain_b) * 255.0).round() as u8;
        assert!((middle[2] as i16 - expected as i16).abs() <= 1);
    }

    #[test]
    fn transition_rejects_dimension_mismatch() {
        let a = VideoFrame::new(4, 4);
        let b = VideoFrame::new(4, 3);
        let mut output = VideoFrame::new(4, 4);
        let transition = SyncedTransition::new(TransitionKind::Cut, CrossfaderCurve::Smooth);
        assert!(matches!(
            transition.render(&a, &b, 0.5, &mut output),
            Err(VideoError::DimensionMismatch)
        ));
    }

    #[test]
    fn cube_lut_identity_and_invert() {
        let identity = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let lut = ColorLut::parse_cube(identity).expect("LUT identité");
        assert_eq!(lut.size(), 2);
        assert_eq!(lut.len(), 8);
        let mut frame = VideoFrame::filled(2, 1, [64, 128, 192, 255]);
        frame.set_pixel(1, 0, [10, 200, 30, 255]);
        let original = frame.clone();
        lut.apply(&mut frame);
        assert_eq!(frame, original);

        let invert = identity
            .lines()
            .map(|line| {
                if line.starts_with("LUT_3D_SIZE") {
                    line.to_string()
                } else {
                    let values: Vec<f32> = line
                        .split_whitespace()
                        .map(|value| 1.0 - value.parse::<f32>().expect("float"))
                        .collect();
                    format!("{} {} {}", values[0], values[1], values[2])
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let lut = ColorLut::parse_cube(&invert).expect("LUT inversée");
        let mut frame = VideoFrame::filled(1, 1, [20, 100, 250, 255]);
        lut.apply(&mut frame);
        assert_eq!(frame.pixel(0, 0), [235, 155, 5, 255]);
    }

    #[test]
    fn blur_spreads_impulse_and_glitch_is_deterministic() {
        let mut frame = VideoFrame::filled(16, 16, [0, 0, 0, 255]);
        frame.set_pixel(8, 8, [255, 255, 255, 255]);
        apply_blur(&mut frame, 1);
        assert!(frame.pixel(7, 8)[0] > 0);
        assert!(frame.pixel(8, 8)[0] < 255);
        let mut source = VideoFrame::new(64, 32);
        for y in 0..32 {
            for x in 0..64 {
                source.set_pixel(x, y, [(x * 4) as u8, (y * 8) as u8, 140, 255]);
            }
        }
        let mut first = source.clone();
        let mut second = source.clone();
        apply_glitch(&mut first, 1.0, 42);
        apply_glitch(&mut second, 1.0, 42);
        assert_eq!(first, second);
        assert_ne!(first, source);
        let mut untouched = source.clone();
        apply_glitch(&mut untouched, 0.0, 42);
        assert_eq!(untouched, source);
    }

    #[test]
    fn fft_visualizer_peaks_on_sine_bin() {
        let samples = sine(4_000.0, 48_000.0, 1024);
        let mut visualizer = FftVisualizer::new(1024, 32);
        visualizer.analyze(&samples);
        let peak = visualizer
            .bars()
            .iter()
            .enumerate()
            .max_by(|left, right| left.1.total_cmp(right.1))
            .map(|(index, _)| index)
            .expect("barres");
        assert_eq!(peak, 5);
        let frame = visualizer.render(128, 48);
        assert!(frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[2] > 200));
    }

    #[test]
    fn pipeline_composes_without_panicking_on_mismatch() {
        let a = VideoFrame::filled(32, 24, [200, 20, 20, 255]);
        let b = VideoFrame::filled(32, 24, [20, 20, 200, 255]);
        let mut pipeline = VideoPipeline::new(32, 24);
        pipeline.set_blur(1);
        pipeline.set_glitch(0.2);
        let samples = sine(1_000.0, 48_000.0, 1024);
        let output = pipeline.compose(&a, &b, 0.5, &samples);
        assert_eq!((output.width, output.height), (32, 24));
        let wrong = VideoFrame::new(8, 8);
        let output = pipeline.compose(&wrong, &b, 0.5, &samples);
        assert_eq!(output.pixel(0, 0), [0, 0, 0, 255]);
    }
}
