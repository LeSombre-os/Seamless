//! Pipelines Stems : séparation 4 bus, overlap-add et mixage/EQ par stem.
//!
//! Le séparateur neuronal Demucs/ONNX n'est pas embarqué dans ce dépôt : le
//! pipeline fenêtré (2 s / overlap 0,5 s) et le mélangeur sont testés avec un
//! séparateur déterministe de repli. Un séparateur Demucs pourra implémenter
//! [`StemSeparator`] sans modifier le reste de la chaîne.

use crate::dsp::{BipolarFilter, EqBand, ThreeBandEq};

/// Nombre de stems séparés.
pub const STEM_COUNT: usize = 4;
/// Fenêtre par défaut du pipeline Stems en secondes.
pub const STEMS_WINDOW_SECONDS: f32 = 2.0;
/// Chevauchement par défaut du pipeline Stems en secondes.
pub const STEMS_OVERLAP_SECONDS: f32 = 0.5;

/// Bus d'un stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StemKind {
    /// Voix.
    Vocals,
    /// Batterie.
    Drums,
    /// Basse.
    Bass,
    /// Autres instruments.
    Other,
}

impl StemKind {
    /// Tous les stems dans un ordre stable.
    pub const ALL: [Self; STEM_COUNT] = [Self::Vocals, Self::Drums, Self::Bass, Self::Other];

    /// Index stable `0..4`.
    pub const fn as_index(self) -> usize {
        match self {
            Self::Vocals => 0,
            Self::Drums => 1,
            Self::Bass => 2,
            Self::Other => 3,
        }
    }

    /// Libellé UI français.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vocals => "Voix",
            Self::Drums => "Batterie",
            Self::Bass => "Basse",
            Self::Other => "Autres",
        }
    }
}

/// Buffers stéréo des quatre stems.
#[derive(Debug, Clone, PartialEq)]
pub struct StemBuffers {
    /// Fréquence d'échantillonnage.
    pub sample_rate: u32,
    /// Canaux gauches par stem.
    pub left: [Vec<f32>; STEM_COUNT],
    /// Canaux droits par stem.
    pub right: [Vec<f32>; STEM_COUNT],
}

impl StemBuffers {
    /// Alloue des buffers silencieux pour `frames` trames.
    pub fn new(sample_rate: u32, frames: usize) -> Self {
        Self {
            sample_rate,
            left: std::array::from_fn(|_| vec![0.0; frames]),
            right: std::array::from_fn(|_| vec![0.0; frames]),
        }
    }

    /// Nombre de trames minimal commun aux huit canaux.
    pub fn frames(&self) -> usize {
        let mut frames = usize::MAX;
        for channel in self.left.iter().chain(self.right.iter()) {
            frames = frames.min(channel.len());
        }
        if frames == usize::MAX {
            0
        } else {
            frames
        }
    }

    /// Valide la fréquence et l'égalité des longueurs.
    pub fn validate(&self) -> Result<usize, StemError> {
        if self.sample_rate == 0 {
            return Err(StemError::InvalidInput("sample rate nul".into()));
        }
        let expected = self.left[0].len();
        if expected == 0 {
            return Err(StemError::InvalidInput("buffers stems vides".into()));
        }
        if self
            .left
            .iter()
            .chain(self.right.iter())
            .any(|channel| channel.len() != expected)
        {
            return Err(StemError::InvalidInput(
                "longueurs de canaux stems incohérentes".into(),
            ));
        }
        Ok(expected)
    }
}

/// Erreur des traitements Stems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StemError {
    /// Configuration invalide.
    InvalidConfig(String),
    /// Entrée ou buffers invalides.
    InvalidInput(String),
    /// Échec du séparateur.
    Separator(String),
}

impl std::fmt::Display for StemError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(message) => write!(formatter, "configuration stems : {message}"),
            Self::InvalidInput(message) => write!(formatter, "entrée stems : {message}"),
            Self::Separator(message) => write!(formatter, "séparateur stems : {message}"),
        }
    }
}

impl std::error::Error for StemError {}

/// Paramètres du pipeline fenêtré.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StemsConfig {
    /// Durée de fenêtre (2 s par défaut).
    pub window_seconds: f32,
    /// Chevauchement entre fenêtres (0,5 s par défaut).
    pub overlap_seconds: f32,
}

impl Default for StemsConfig {
    fn default() -> Self {
        Self {
            window_seconds: STEMS_WINDOW_SECONDS,
            overlap_seconds: STEMS_OVERLAP_SECONDS,
        }
    }
}

impl StemsConfig {
    /// Vérifie que la fenêtre et le chevauchement sont exploitables.
    pub fn validate(&self) -> Result<(), StemError> {
        if !self.window_seconds.is_finite()
            || self.window_seconds <= 0.0
            || self.window_seconds > 30.0
        {
            return Err(StemError::InvalidConfig("fenêtre hors de 0..30 s".into()));
        }
        if !self.overlap_seconds.is_finite()
            || self.overlap_seconds < 0.0
            || self.overlap_seconds >= self.window_seconds
        {
            return Err(StemError::InvalidConfig(
                "chevauchement invalide pour la fenêtre".into(),
            ));
        }
        Ok(())
    }
}

/// Fournisseur de séparation stéréo en quatre stems.
pub trait StemSeparator {
    /// Sépare un bloc stéréo en quatre paires de canaux.
    fn separate(
        &mut self,
        left: &[f32],
        right: &[f32],
        sample_rate: u32,
    ) -> Result<StemBuffers, StemError>;
}

/// Séparateur déterministe de repli (non IA), utile hors ligne et pour les
/// tests du pipeline. Il répartit le signal en basses, médiums et aigus ; il
/// ne remplace pas Demucs/ONNX.
#[derive(Debug, Clone)]
pub struct BandSplitSeparator {
    low_state_left: f32,
    low_state_right: f32,
    high_lowpass_left: f32,
    high_lowpass_right: f32,
}

impl BandSplitSeparator {
    /// Construit un séparateur à états nuls.
    pub fn new() -> Self {
        Self {
            low_state_left: 0.0,
            low_state_right: 0.0,
            high_lowpass_left: 0.0,
            high_lowpass_right: 0.0,
        }
    }
}

impl Default for BandSplitSeparator {
    fn default() -> Self {
        Self::new()
    }
}

impl StemSeparator for BandSplitSeparator {
    fn separate(
        &mut self,
        left: &[f32],
        right: &[f32],
        sample_rate: u32,
    ) -> Result<StemBuffers, StemError> {
        if sample_rate == 0 {
            return Err(StemError::InvalidInput("sample rate nul".into()));
        }
        if left.is_empty() || left.len() != right.len() {
            return Err(StemError::InvalidInput(
                "canaux stéréo vides ou de longueurs différentes".into(),
            ));
        }
        let frames = left.len();
        let mut output = StemBuffers::new(sample_rate, frames);
        let dt = 1.0 / sample_rate as f32;
        let low_cutoff = 180.0_f32;
        let high_cutoff = 3_500.0_f32;
        let low_alpha = 1.0 - (-std::f32::consts::TAU * low_cutoff * dt).exp();
        let high_alpha = 1.0 - (-std::f32::consts::TAU * high_cutoff * dt).exp();
        for frame in 0..frames {
            let l = left[frame];
            let r = right[frame];
            self.low_state_left += low_alpha * (l - self.low_state_left);
            self.low_state_right += low_alpha * (r - self.low_state_right);
            self.high_lowpass_left += high_alpha * (l - self.high_lowpass_left);
            self.high_lowpass_right += high_alpha * (r - self.high_lowpass_right);
            let bass_l = self.low_state_left;
            let bass_r = self.low_state_right;
            let low_mid_l = self.high_lowpass_left - self.low_state_left;
            let low_mid_r = self.high_lowpass_right - self.low_state_right;
            let highs_l = l - self.high_lowpass_left;
            let highs_r = r - self.high_lowpass_right;
            let vocals = 0.5;
            output.left[StemKind::Bass.as_index()][frame] = bass_l;
            output.right[StemKind::Bass.as_index()][frame] = bass_r;
            output.left[StemKind::Drums.as_index()][frame] = highs_l * 0.7;
            output.right[StemKind::Drums.as_index()][frame] = highs_r * 0.7;
            output.left[StemKind::Vocals.as_index()][frame] = low_mid_l * vocals;
            output.right[StemKind::Vocals.as_index()][frame] = low_mid_r * vocals;
            output.left[StemKind::Other.as_index()][frame] =
                low_mid_l * (1.0 - vocals) - highs_l * 0.3;
            output.right[StemKind::Other.as_index()][frame] =
                low_mid_r * (1.0 - vocals) - highs_r * 0.3;
        }
        Ok(output)
    }
}

/// Poids de fenêtre Hann symétrique.
fn hann_weight(index: usize, length: usize) -> f32 {
    if length <= 1 {
        return 1.0;
    }
    let phase = std::f32::consts::PI * index as f32 / (length - 1) as f32;
    (phase.sin() * phase.sin()).max(1e-3)
}

/// Sépare une piste entière par fenêtres glissantes et addition pondérée.
pub fn separate_stems_track(
    separator: &mut dyn StemSeparator,
    left: &[f32],
    right: &[f32],
    sample_rate: u32,
    config: StemsConfig,
) -> Result<StemBuffers, StemError> {
    config.validate()?;
    if sample_rate == 0 {
        return Err(StemError::InvalidInput("sample rate nul".into()));
    }
    if left.is_empty() || left.len() != right.len() {
        return Err(StemError::InvalidInput(
            "canaux stéréo vides ou de longueurs différentes".into(),
        ));
    }
    let frames = left.len();
    let window_frames =
        ((config.window_seconds * sample_rate as f32).round() as usize).clamp(2, frames.max(2));
    let overlap_frames =
        ((config.overlap_seconds * sample_rate as f32).round() as usize).min(window_frames - 1);
    let hop_frames = (window_frames - overlap_frames).max(1);
    let mut output = StemBuffers::new(sample_rate, frames);
    let mut weights = vec![0.0_f32; frames];
    let mut start = 0usize;
    loop {
        let length = (frames - start).min(window_frames);
        let segment = separator.separate(
            &left[start..start + length],
            &right[start..start + length],
            sample_rate,
        )?;
        if segment.sample_rate != sample_rate || segment.frames() < length {
            return Err(StemError::Separator(
                "sortie du séparateur incompatible (sample rate ou longueur)".into(),
            ));
        }
        for frame in 0..length {
            let weight = hann_weight(frame, length);
            let out_frame = start + frame;
            weights[out_frame] += weight;
            for stem in 0..STEM_COUNT {
                let l = segment.left[stem][frame];
                let r = segment.right[stem][frame];
                if l.is_finite() && r.is_finite() {
                    output.left[stem][out_frame] += l * weight;
                    output.right[stem][out_frame] += r * weight;
                }
            }
        }
        if start + length >= frames {
            break;
        }
        start = start.saturating_add(hop_frames);
    }
    for frame in 0..frames {
        let weight = weights[frame];
        if weight > 1e-6 {
            for stem in 0..STEM_COUNT {
                let l = output.left[stem][frame] / weight;
                let r = output.right[stem][frame] / weight;
                output.left[stem][frame] = if l.is_finite() { l } else { 0.0 };
                output.right[stem][frame] = if r.is_finite() { r } else { 0.0 };
            }
        }
    }
    Ok(output)
}

#[derive(Debug, Clone)]
struct StemStrip {
    equalizer: ThreeBandEq,
    filter: BipolarFilter,
    gain: f32,
    eq_db: [f32; 3],
    filter_knob: f32,
    filter_resonance: f32,
}

impl StemStrip {
    fn new(sample_rate: f32) -> Self {
        Self {
            equalizer: ThreeBandEq::new(sample_rate),
            filter: BipolarFilter::new(sample_rate),
            gain: 1.0,
            eq_db: [0.0; 3],
            filter_knob: 0.0,
            filter_resonance: 0.0,
        }
    }

    fn sync(&mut self) {
        for (band, gain_db) in [
            (EqBand::Low, self.eq_db[0]),
            (EqBand::Mid, self.eq_db[1]),
            (EqBand::High, self.eq_db[2]),
        ] {
            self.equalizer.set_gain_db(band, gain_db);
        }
        self.filter.set_knob(self.filter_knob);
        self.filter.set_resonance(self.filter_resonance);
    }
}

/// Mélangeur des quatre stems avec gain, EQ 3 bandes et filtre par stem.
pub struct StemsMixer {
    strips: [StemStrip; STEM_COUNT],
    stems_eq: bool,
}

impl StemsMixer {
    /// Construit le mélangeur pour une fréquence donnée.
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        Self {
            strips: std::array::from_fn(|_| StemStrip::new(sample_rate)),
            stems_eq: true,
        }
    }

    /// Active ou contourne le traitement EQ/filtre (le gain reste appliqué).
    pub fn set_stems_eq(&mut self, enabled: bool) {
        self.stems_eq = enabled;
    }

    /// Indique si le mode Stems EQ est actif.
    pub fn stems_eq(&self) -> bool {
        self.stems_eq
    }

    /// Règle le gain linéaire d'un stem (`0.0..=2.0`).
    pub fn set_stem_gain(&mut self, stem: StemKind, gain: f32) {
        let strip = &mut self.strips[stem.as_index()];
        strip.gain = if gain.is_finite() {
            gain.clamp(0.0, 2.0)
        } else {
            0.0
        };
    }

    /// Lit le gain linéaire d'un stem.
    pub fn stem_gain(&self, stem: StemKind) -> f32 {
        self.strips[stem.as_index()].gain
    }

    /// Règle le gain dB d'une bande d'EQ pour un stem.
    pub fn set_stem_eq_db(&mut self, stem: StemKind, band: EqBand, gain_db: f32) {
        let strip = &mut self.strips[stem.as_index()];
        let gain_db = if gain_db.is_finite() {
            gain_db.clamp(-60.0, 6.0)
        } else {
            0.0
        };
        strip.eq_db[band as usize] = gain_db;
        strip.sync();
    }

    /// Lit le gain dB d'une bande d'EQ pour un stem.
    pub fn stem_eq_db(&self, stem: StemKind, band: EqBand) -> f32 {
        self.strips[stem.as_index()].eq_db[band as usize]
    }

    /// Règle le filtre bipolaire d'un stem.
    pub fn set_stem_filter(&mut self, stem: StemKind, knob: f32, resonance: f32) {
        let strip = &mut self.strips[stem.as_index()];
        strip.filter_knob = if knob.is_finite() {
            knob.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        strip.filter_resonance = if resonance.is_finite() {
            resonance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        strip.sync();
    }

    /// Lit le filtre bipolaire d'un stem.
    pub fn stem_filter(&self, stem: StemKind) -> (f32, f32) {
        let strip = &self.strips[stem.as_index()];
        (strip.filter_knob, strip.filter_resonance)
    }

    /// Mixe les quatre stems dans des buffers master préalloués, sans allocation.
    pub fn process_stereo(
        &mut self,
        stems: &StemBuffers,
        master_l: &mut [f32],
        master_r: &mut [f32],
    ) -> Result<(), StemError> {
        let frames = stems.validate()?;
        let output_frames = frames.min(master_l.len()).min(master_r.len());
        if output_frames == 0 {
            return Err(StemError::InvalidInput("sortie master vide".into()));
        }
        for frame in 0..output_frames {
            let mut sum_l = 0.0_f32;
            let mut sum_r = 0.0_f32;
            for stem in 0..STEM_COUNT {
                let strip = &mut self.strips[stem];
                strip.sync();
                let (mut left, mut right) = (stems.left[stem][frame], stems.right[stem][frame]);
                if self.stems_eq {
                    (left, right) = strip.equalizer.process_stereo(left, right);
                    (left, right) = strip.filter.process_stereo(left, right);
                }
                let gain = strip.gain;
                sum_l += left * gain;
                sum_r += right * gain;
            }
            master_l[frame] = if sum_l.is_finite() {
                sum_l.clamp(-8.0, 8.0)
            } else {
                0.0
            };
            master_r[frame] = if sum_r.is_finite() {
                sum_r.clamp(-8.0, 8.0)
            } else {
                0.0
            };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct IdentitySeparator;

    impl StemSeparator for IdentitySeparator {
        fn separate(
            &mut self,
            left: &[f32],
            right: &[f32],
            sample_rate: u32,
        ) -> Result<StemBuffers, StemError> {
            let mut out = StemBuffers::new(sample_rate, left.len());
            out.left[0].copy_from_slice(left);
            out.right[0].copy_from_slice(right);
            Ok(out)
        }
    }

    fn sine(frames: usize, freq: f32, sample_rate: u32) -> Vec<f32> {
        (0..frames)
            .map(|frame| {
                (std::f32::consts::TAU * freq * frame as f32 / sample_rate as f32).sin() * 0.4
            })
            .collect()
    }

    #[test]
    fn config_rejects_invalid_window_and_overlap() {
        assert!(StemsConfig::default().validate().is_ok());
        assert!(StemsConfig {
            window_seconds: 0.0,
            ..StemsConfig::default()
        }
        .validate()
        .is_err());
        assert!(StemsConfig {
            overlap_seconds: 2.0,
            window_seconds: 2.0
        }
        .validate()
        .is_err());
    }

    #[test]
    fn overlap_add_reconstructs_identity_above_40_db_snr() {
        let sample_rate = 16_000;
        let frames = sample_rate as usize * 3;
        let input = sine(frames, 440.0, sample_rate);
        let out = separate_stems_track(
            &mut IdentitySeparator,
            &input,
            &input,
            sample_rate,
            StemsConfig::default(),
        )
        .expect("séparation");
        let mut signal_power = 0.0_f64;
        let mut error_power = 0.0_f64;
        for index in 0..frames {
            let expected = input[index] as f64;
            let actual = out.left[0][index] as f64;
            signal_power += expected * expected;
            let error = actual - expected;
            error_power += error * error;
        }
        let snr_db = 10.0 * (signal_power / error_power.max(1e-12)).log10();
        assert!(snr_db > 40.0, "SNR OLA trop faible : {snr_db}");
        assert_eq!(out.frames(), frames);
    }

    #[test]
    fn fallback_separator_fills_four_buses() {
        let sample_rate = 16_000;
        let frames = 4_000;
        let input = sine(frames, 440.0, sample_rate);
        let out = separate_stems_track(
            &mut BandSplitSeparator::new(),
            &input,
            &input,
            sample_rate,
            StemsConfig {
                window_seconds: 1.0,
                overlap_seconds: 0.25,
            },
        )
        .expect("séparation");
        for stem in 0..STEM_COUNT {
            assert!(
                out.left[stem].iter().any(|sample| sample.abs() > 0.0001),
                "stem {stem} silencieux"
            );
            assert!(out.right[stem].iter().all(|sample| sample.is_finite()));
        }
    }

    #[test]
    fn mixer_applies_gain_eq_filter_and_stems_eq_toggle() {
        let sample_rate = 48_000.0;
        let mut mixer = StemsMixer::new(sample_rate);
        let frames = 512;
        let mut stems = StemBuffers::new(sample_rate as u32, frames);
        for frame in 0..frames {
            let sample = sine(frames, 440.0, sample_rate as u32)[frame];
            stems.left[StemKind::Vocals.as_index()][frame] = sample;
            stems.right[StemKind::Vocals.as_index()][frame] = sample;
        }
        let mut left = vec![0.0; frames];
        let mut right = vec![0.0; frames];
        mixer.set_stem_gain(StemKind::Vocals, 0.5);
        mixer.set_stems_eq(false);
        mixer
            .process_stereo(&stems, &mut left, &mut right)
            .expect("mix bypass");
        assert!(left.iter().any(|sample| sample.abs() > 0.01));
        assert!(left.iter().all(|sample| sample.abs() <= 8.0));
        let bypass_peak = left.iter().fold(0.0_f32, |p, s| p.max(s.abs()));

        mixer.set_stem_eq_db(StemKind::Vocals, EqBand::Low, -24.0);
        mixer.set_stems_eq(true);
        left.fill(0.0);
        mixer
            .process_stereo(&stems, &mut left, &mut right)
            .expect("mix eq");
        let eq_peak = left.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
        assert!(eq_peak < bypass_peak * 0.98);
    }

    #[test]
    fn mixer_rejects_mismatched_buffers_and_clamps_settings() {
        let mut mixer = StemsMixer::new(48_000.0);
        let mut stems = StemBuffers::new(48_000, 32);
        stems.left[2].pop();
        let mut left = vec![0.0; 32];
        let mut right = vec![0.0; 32];
        assert!(mixer.process_stereo(&stems, &mut left, &mut right).is_err());
        mixer.set_stem_gain(StemKind::Bass, 99.0);
        assert_eq!(mixer.stem_gain(StemKind::Bass), 2.0);
        mixer.set_stem_eq_db(StemKind::Bass, EqBand::Mid, f32::NAN);
        assert_eq!(mixer.stem_eq_db(StemKind::Bass, EqBand::Mid), 0.0);
    }
}
