//! Sampler 16 pads × 8 banques, modes One-shot/Loop/Gate et sync BPM/phase.
//!
//! Toutes les mémoires de travail sont préallouées ; `process_block` n'alloue
//! jamais et peut être appelé dans le callback audio.

use std::sync::Arc;

/// Nombre de banques du sampler.
pub const SAMPLER_BANKS: usize = 8;
/// Nombre de pads par banque.
pub const SAMPLER_PADS: usize = 16;
/// Nombre total de pads (8 banques × 16 pads).
pub const SAMPLER_TOTAL_PADS: usize = SAMPLER_BANKS * SAMPLER_PADS;
/// Durée de la rampe de relâchement Gate en secondes.
pub const GATE_RELEASE_SECONDS: f32 = 0.010;

/// Mode de déclenchement d'un pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadMode {
    /// Joue une fois puis s'arrête.
    OneShot,
    /// Boucle jusqu'à un nouveau déclenchement ou un arrêt.
    Loop,
    /// Joue tant que le pad est maintenu, puis relâche.
    Gate,
}

impl PadMode {
    /// Tous les modes dans un ordre stable pour l'UI.
    pub const ALL: [Self; 3] = [Self::OneShot, Self::Loop, Self::Gate];

    /// Index stable de sérialisation/atomic.
    pub const fn as_index(self) -> u8 {
        match self {
            Self::OneShot => 0,
            Self::Loop => 1,
            Self::Gate => 2,
        }
    }

    /// Convertit un index inconnu en `OneShot`.
    pub fn from_index(raw: u8) -> Self {
        match raw {
            1 => Self::Loop,
            2 => Self::Gate,
            _ => Self::OneShot,
        }
    }

    /// Libellé court pour l'UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::OneShot => "One-shot",
            Self::Loop => "Loop",
            Self::Gate => "Gate",
        }
    }
}

/// Configuration d'un pad du sampler.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PadConfig {
    /// Comportement au déclenchement.
    pub mode: PadMode,
    /// Gain linéaire du pad (`0.0..=2.0`).
    pub volume: f32,
    /// Routage vers la sortie master.
    pub master: bool,
    /// Routage vers la sortie cue.
    pub cue: bool,
    /// Synchronisation sur le tempo et la phase maîtres.
    pub sync_bpm: bool,
}

impl Default for PadConfig {
    fn default() -> Self {
        Self {
            mode: PadMode::OneShot,
            volume: 1.0,
            master: true,
            cue: false,
            sync_bpm: true,
        }
    }
}

impl PadConfig {
    /// Borne le volume et normalise les valeurs non finies.
    pub fn sanitized(self) -> Self {
        Self {
            volume: if self.volume.is_finite() {
                self.volume.clamp(0.0, 2.0)
            } else {
                0.0
            },
            ..self
        }
    }
}

/// Échantillon stéréo préalloué utilisé par un pad.
#[derive(Debug, Clone, PartialEq)]
pub struct SamplerSample {
    /// Fréquence d'échantillonnage du sample.
    pub sample_rate: u32,
    /// Tempo d'origine en BPM, si connu.
    pub bpm: Option<f32>,
    /// Canal gauche.
    pub left: Vec<f32>,
    /// Canal droit.
    pub right: Vec<f32>,
}

impl SamplerSample {
    /// Construit un sample depuis des trames stéréo entrelacées.
    pub fn from_interleaved(sample_rate: u32, bpm: Option<f32>, samples: &[f32]) -> Self {
        let frames = samples.len() / 2;
        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);
        for frame in samples.as_chunks::<2>().0.iter().take(frames) {
            left.push(frame[0]);
            right.push(frame[1]);
        }
        Self {
            sample_rate,
            bpm,
            left,
            right,
        }
    }

    /// Construit un sample mono dupliqué à gauche et à droite.
    pub fn from_mono(sample_rate: u32, bpm: Option<f32>, mono: &[f32]) -> Self {
        Self {
            sample_rate,
            bpm,
            left: mono.to_vec(),
            right: mono.to_vec(),
        }
    }

    /// Crée un sample silencieux préalloué de `frames` trames.
    pub fn silent(sample_rate: u32, frames: usize) -> Self {
        Self {
            sample_rate,
            bpm: None,
            left: vec![0.0; frames],
            right: vec![0.0; frames],
        }
    }

    /// Nombre de trames.
    pub fn frames(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    /// Durée en secondes (0 si invalide).
    pub fn duration_seconds(&self) -> f32 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f32 / self.sample_rate as f32
        }
    }

    /// Indique si le sample est exploitable par le sampler.
    pub fn is_valid(&self) -> bool {
        self.sample_rate > 0 && self.frames() > 0
    }
}

#[derive(Debug, Clone)]
struct PadState {
    sample: Option<Arc<SamplerSample>>,
    config: PadConfig,
    active: bool,
    position: f64,
    velocity: f32,
    release_gain: f32,
    releasing: bool,
    rate: f64,
}

impl PadState {
    fn new() -> Self {
        Self {
            sample: None,
            config: PadConfig::default(),
            active: false,
            position: 0.0,
            velocity: 1.0,
            release_gain: 1.0,
            releasing: false,
            rate: 1.0,
        }
    }
}

/// État et rendu préalloués des 128 pads.
pub struct Sampler {
    sample_rate: f32,
    pads: [PadState; SAMPLER_TOTAL_PADS],
}

impl Sampler {
    /// Construit un sampler vide à la fréquence du moteur.
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        Self {
            sample_rate,
            pads: std::array::from_fn(|_| PadState::new()),
        }
    }

    /// Convertit banque/pad en index global borné.
    pub fn pad_index(bank: usize, pad: usize) -> usize {
        bank.min(SAMPLER_BANKS - 1) * SAMPLER_PADS + pad.min(SAMPLER_PADS - 1)
    }

    /// Assigne un sample à un pad et renvoie l'ancien pour retrait hors callback.
    pub fn set_sample(
        &mut self,
        bank: usize,
        pad: usize,
        sample: Option<Arc<SamplerSample>>,
    ) -> Option<Arc<SamplerSample>> {
        let index = Self::pad_index(bank, pad);
        let valid = sample.as_ref().is_none_or(|item| item.is_valid());
        if !valid {
            return None;
        }
        let state = &mut self.pads[index];
        let old = std::mem::replace(&mut state.sample, sample);
        if state.sample.is_none() {
            state.active = false;
        }
        old
    }

    /// Règle la configuration d'un pad.
    pub fn set_config(&mut self, bank: usize, pad: usize, config: PadConfig) {
        self.pads[Self::pad_index(bank, pad)].config = config.sanitized();
    }

    /// Lit la configuration d'un pad.
    pub fn config(&self, bank: usize, pad: usize) -> PadConfig {
        self.pads[Self::pad_index(bank, pad)].config
    }

    /// Déclenche un pad avec vélocité et alignement de phase (`0..1`).
    pub fn trigger(
        &mut self,
        bank: usize,
        pad: usize,
        velocity: f32,
        beat_phase: f32,
        master_bpm: f32,
    ) {
        let index = Self::pad_index(bank, pad);
        let state = &mut self.pads[index];
        let Some(sample) = state.sample.as_ref() else {
            return;
        };
        if !sample.is_valid() {
            state.active = false;
            return;
        }
        let output_rate = self.sample_rate as f64;
        let source_rate = sample.sample_rate as f64;
        let base_rate = output_rate / source_rate;
        let bpm_valid = master_bpm.is_finite() && master_bpm > 0.0;
        let sample_bpm_valid = sample.bpm.is_some_and(|bpm| bpm.is_finite() && bpm > 0.0);
        if state.config.sync_bpm && bpm_valid && sample_bpm_valid {
            let sample_bpm = sample.bpm.unwrap_or(master_bpm) as f64;
            let frames_per_beat = source_rate * 60.0 / sample_bpm;
            let phase = if beat_phase.is_finite() {
                beat_phase.rem_euclid(1.0) as f64
            } else {
                0.0
            };
            state.position = (phase * frames_per_beat) % sample.frames().max(1) as f64;
            state.rate = base_rate * master_bpm as f64 / sample_bpm;
        } else {
            state.position = 0.0;
            state.rate = base_rate;
        }
        state.active = true;
        state.releasing = false;
        state.release_gain = 1.0;
        state.velocity = if velocity.is_finite() {
            velocity.clamp(0.0, 2.0)
        } else {
            0.0
        };
    }

    /// Relâche un pad Gate (ou arrête un pad maintenu).
    pub fn release(&mut self, bank: usize, pad: usize) {
        let state = &mut self.pads[Self::pad_index(bank, pad)];
        if state.active && state.config.mode == PadMode::Gate {
            state.releasing = true;
        }
    }

    /// Arrête immédiatement tous les pads.
    pub fn stop_all(&mut self) {
        for pad in &mut self.pads {
            pad.active = false;
            pad.releasing = false;
            pad.release_gain = 1.0;
        }
    }

    /// Indique si un pad est actif.
    pub fn is_active(&self, bank: usize, pad: usize) -> bool {
        self.pads[Self::pad_index(bank, pad)].active
    }

    /// Nombre de pads actuellement actifs.
    pub fn active_count(&self) -> usize {
        self.pads.iter().filter(|pad| pad.active).count()
    }

    /// Mixe tous les pads actifs dans les bus master et cue, sans allocation.
    pub fn process_block(
        &mut self,
        master_l: &mut [f32],
        master_r: &mut [f32],
        cue_l: &mut [f32],
        cue_r: &mut [f32],
        master_bpm: f32,
    ) {
        let frames = master_l
            .len()
            .min(master_r.len())
            .min(cue_l.len())
            .min(cue_r.len());
        if frames == 0 {
            return;
        }
        let release_step = 1.0 / (GATE_RELEASE_SECONDS * self.sample_rate).max(1.0);
        let master_bpm = if master_bpm.is_finite() && master_bpm > 0.0 {
            master_bpm
        } else {
            120.0
        };
        for pad in &mut self.pads {
            if !pad.active {
                continue;
            }
            let Some(sample) = pad.sample.as_ref().map(Arc::clone) else {
                pad.active = false;
                continue;
            };
            let total_frames = sample.frames();
            if total_frames == 0 {
                pad.active = false;
                continue;
            }
            let sample_bpm_valid = sample.bpm.is_some_and(|bpm| bpm.is_finite() && bpm > 0.0);
            if pad.config.sync_bpm && sample_bpm_valid {
                pad.rate = (self.sample_rate as f64 / sample.sample_rate as f64)
                    * master_bpm as f64
                    / sample.bpm.unwrap_or(master_bpm) as f64;
            } else {
                pad.rate = self.sample_rate as f64 / sample.sample_rate as f64;
            }
            let gain_base = pad.velocity * pad.config.volume;
            for frame in 0..frames {
                if !pad.active {
                    break;
                }
                if pad.releasing {
                    pad.release_gain = (pad.release_gain - release_step).max(0.0);
                    if pad.release_gain <= 0.0 {
                        pad.active = false;
                        break;
                    }
                }
                let position = pad.position;
                if position < 0.0 || position >= total_frames as f64 {
                    if pad.config.mode == PadMode::Loop {
                        pad.position = position.rem_euclid(total_frames as f64);
                    } else {
                        pad.active = false;
                        break;
                    }
                }
                let index = pad.position.floor() as usize;
                let next = (index + 1).min(total_frames - 1);
                let fraction = (pad.position - index as f64) as f32;
                let left = sample.left[index] + (sample.left[next] - sample.left[index]) * fraction;
                let right =
                    sample.right[index] + (sample.right[next] - sample.right[index]) * fraction;
                let gain = gain_base * pad.release_gain;
                let left = (left * gain).clamp(-4.0, 4.0);
                let right = (right * gain).clamp(-4.0, 4.0);
                if pad.config.master {
                    master_l[frame] += left;
                    master_r[frame] += right;
                }
                if pad.config.cue {
                    cue_l[frame] += left;
                    cue_r[frame] += right;
                }
                pad.position += pad.rate;
                if pad.config.mode == PadMode::Loop {
                    if pad.position >= total_frames as f64 {
                        pad.position = pad.position.rem_euclid(total_frames as f64);
                    }
                } else if pad.position >= total_frames.saturating_sub(1) as f64 {
                    pad.active = false;
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_sample(
        sample_rate: u32,
        frames: usize,
        freq: f32,
        bpm: Option<f32>,
    ) -> Arc<SamplerSample> {
        let mut mono = Vec::with_capacity(frames);
        for frame in 0..frames {
            let phase = std::f32::consts::TAU * freq * frame as f32 / sample_rate as f32;
            mono.push(phase.sin() * 0.5);
        }
        Arc::new(SamplerSample::from_mono(sample_rate, bpm, &mono))
    }

    fn render_sampler(
        sampler: &mut Sampler,
        blocks: usize,
        master_bpm: f32,
    ) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let mut master_l = vec![0.0_f32; 64];
        let mut master_r = vec![0.0_f32; 64];
        let mut cue_l = vec![0.0_f32; 64];
        let mut cue_r = vec![0.0_f32; 64];
        let mut peak_master = 0.0_f32;
        let mut peak_cue = 0.0_f32;
        for _ in 0..blocks {
            master_l.fill(0.0);
            master_r.fill(0.0);
            cue_l.fill(0.0);
            cue_r.fill(0.0);
            sampler.process_block(
                &mut master_l,
                &mut master_r,
                &mut cue_l,
                &mut cue_r,
                master_bpm,
            );
            for value in &master_l {
                assert!(value.is_finite() && value.abs() <= 4.0);
                peak_master = peak_master.max(value.abs());
            }
            for value in &cue_l {
                assert!(value.is_finite() && value.abs() <= 4.0);
                peak_cue = peak_cue.max(value.abs());
            }
        }
        (master_l, cue_l, vec![peak_master, peak_cue])
    }

    #[test]
    fn one_shot_plays_once_then_stops() {
        let mut sampler = Sampler::new(48_000.0);
        sampler.set_sample(0, 0, Some(sine_sample(48_000, 64, 440.0, None)));
        sampler.set_config(
            0,
            0,
            PadConfig {
                mode: PadMode::OneShot,
                sync_bpm: false,
                ..PadConfig::default()
            },
        );
        sampler.trigger(0, 0, 1.0, 0.0, 120.0);
        assert!(sampler.is_active(0, 0));
        let (_master, _cue, peaks) = render_sampler(&mut sampler, 2, 120.0);
        assert!(peaks[0] > 0.01);
        assert!(!sampler.is_active(0, 0));
    }

    #[test]
    fn loop_wraps_and_can_be_stopped() {
        let mut sampler = Sampler::new(48_000.0);
        sampler.set_sample(0, 1, Some(sine_sample(48_000, 32, 880.0, None)));
        sampler.set_config(
            0,
            1,
            PadConfig {
                mode: PadMode::Loop,
                sync_bpm: false,
                ..PadConfig::default()
            },
        );
        sampler.trigger(0, 1, 1.0, 0.0, 120.0);
        let (_master, _cue, peaks) = render_sampler(&mut sampler, 4, 120.0);
        assert!(peaks[0] > 0.01);
        assert!(sampler.is_active(0, 1));
        sampler.stop_all();
        assert_eq!(sampler.active_count(), 0);
    }

    #[test]
    fn gate_releases_smoothly_and_stops() {
        let mut sampler = Sampler::new(48_000.0);
        sampler.set_sample(0, 2, Some(sine_sample(48_000, 4_800, 440.0, None)));
        sampler.set_config(
            0,
            2,
            PadConfig {
                mode: PadMode::Gate,
                sync_bpm: false,
                ..PadConfig::default()
            },
        );
        sampler.trigger(0, 2, 1.0, 0.0, 120.0);
        render_sampler(&mut sampler, 1, 120.0);
        assert!(sampler.is_active(0, 2));
        sampler.release(0, 2);
        render_sampler(&mut sampler, 20, 120.0);
        assert!(!sampler.is_active(0, 2));
    }

    #[test]
    fn routes_master_and_cue_independently() {
        let mut sampler = Sampler::new(48_000.0);
        sampler.set_sample(1, 3, Some(sine_sample(48_000, 256, 440.0, None)));
        sampler.set_config(
            1,
            3,
            PadConfig {
                master: false,
                cue: true,
                sync_bpm: false,
                ..PadConfig::default()
            },
        );
        sampler.trigger(1, 3, 1.0, 0.0, 120.0);
        let (_master, _cue, peaks) = render_sampler(&mut sampler, 1, 120.0);
        assert_eq!(peaks[0], 0.0);
        assert!(peaks[1] > 0.01);
    }

    #[test]
    fn bpm_sync_and_phase_are_applied() {
        let mut sampler = Sampler::new(48_000.0);
        sampler.set_sample(0, 4, Some(sine_sample(48_000, 4_800, 220.0, Some(120.0))));
        sampler.set_config(
            0,
            4,
            PadConfig {
                mode: PadMode::Loop,
                sync_bpm: true,
                ..PadConfig::default()
            },
        );
        sampler.trigger(0, 4, 1.0, 0.25, 180.0);
        let state = &sampler.pads[Sampler::pad_index(0, 4)];
        let frames_per_beat = 48_000.0 * 60.0 / 120.0;
        let expected_position = (0.25 * frames_per_beat) % 4_800.0;
        assert!((state.position - expected_position).abs() < 1.0);
        assert!((state.rate - 1.5).abs() < 0.001);
        let (_master, _cue, peaks) = render_sampler(&mut sampler, 1, 180.0);
        assert!(peaks[0] > 0.01);
    }

    #[test]
    fn banks_and_pads_span_128_indices() {
        assert_eq!(Sampler::pad_index(0, 0), 0);
        assert_eq!(Sampler::pad_index(7, 15), SAMPLER_TOTAL_PADS - 1);
        assert_eq!(Sampler::pad_index(99, 99), SAMPLER_TOTAL_PADS - 1);
        for (index, mode) in PadMode::ALL.iter().enumerate() {
            assert_eq!(PadMode::from_index(mode.as_index()), *mode);
            assert!(!mode.label().is_empty());
            assert_eq!(mode.as_index() as usize, index);
        }
    }

    #[test]
    fn output_is_bounded_with_volume_and_velocity() {
        let mut sampler = Sampler::new(48_000.0);
        sampler.set_sample(0, 5, Some(sine_sample(48_000, 512, 100.0, None)));
        sampler.set_config(
            0,
            5,
            PadConfig {
                volume: 2.0,
                sync_bpm: false,
                ..PadConfig::default()
            },
        );
        sampler.trigger(0, 5, 2.0, 0.0, 120.0);
        let (_master, _cue, peaks) = render_sampler(&mut sampler, 1, 120.0);
        assert!(peaks[0].is_finite() && peaks[0] <= 4.0);
    }
}
