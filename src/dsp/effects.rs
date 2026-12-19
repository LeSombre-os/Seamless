//! Effets temps réel préalloués (Phase 4).
//!
//! Chaque emplacement possède ses propres buffers et son état ; le callback
//! audio ne fait que les traiter. Les buffers sont dimensionnés à la création
//! et ne sont jamais réalloués pendant le rendu.

use std::f32::consts::{PI, TAU};

use super::BipolarFilter;

/// Nombre d'emplacements d'effets par chaîne (deck ou master).
pub const EFFECT_SLOTS: usize = 3;

const MAX_DELAY_SECONDS: f32 = 1.5;
const MAX_DELAY_SAMPLES: usize = 96_000;

/// Type d'effet disponible dans un emplacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectKind {
    /// Aucun effet.
    #[default]
    Bypass,
    /// Filtre bipolaire (Sound Color Filter).
    Filter,
    /// Bruit blanc filtré.
    Noise,
    /// Flanger à retard court (Jet).
    Jet,
    /// Réverbération à retard long (Space).
    Space,
    /// Écho à feedback.
    Echo,
    /// Retard court.
    Delay,
    /// Réverbération simple.
    Reverb,
    /// Flanger classique.
    Flanger,
    /// Phaser à allpass.
    Phaser,
    /// Réduction de bits et maintien d'échantillon.
    Bitcrusher,
    /// Porte à enveloppe.
    Gate,
    /// Répétition rythmique.
    Roll,
    /// Retard modulé avec feedback.
    Spiral,
    /// Trémolo synchronisable.
    Trans,
}

impl EffectKind {
    /// Tous les effets, dans l'ordre des index stables.
    pub const ALL: [Self; 15] = [
        Self::Bypass,
        Self::Filter,
        Self::Noise,
        Self::Jet,
        Self::Space,
        Self::Echo,
        Self::Delay,
        Self::Reverb,
        Self::Flanger,
        Self::Phaser,
        Self::Bitcrusher,
        Self::Gate,
        Self::Roll,
        Self::Spiral,
        Self::Trans,
    ];

    /// Index stable pour les atomics et l'UI.
    pub const fn as_index(self) -> u8 {
        match self {
            Self::Bypass => 0,
            Self::Filter => 1,
            Self::Noise => 2,
            Self::Jet => 3,
            Self::Space => 4,
            Self::Echo => 5,
            Self::Delay => 6,
            Self::Reverb => 7,
            Self::Flanger => 8,
            Self::Phaser => 9,
            Self::Bitcrusher => 10,
            Self::Gate => 11,
            Self::Roll => 12,
            Self::Spiral => 13,
            Self::Trans => 14,
        }
    }

    /// Reconstruit un effet depuis son index stable.
    pub fn from_index(index: u8) -> Self {
        match index {
            1 => Self::Filter,
            2 => Self::Noise,
            3 => Self::Jet,
            4 => Self::Space,
            5 => Self::Echo,
            6 => Self::Delay,
            7 => Self::Reverb,
            8 => Self::Flanger,
            9 => Self::Phaser,
            10 => Self::Bitcrusher,
            11 => Self::Gate,
            12 => Self::Roll,
            13 => Self::Spiral,
            14 => Self::Trans,
            _ => Self::Bypass,
        }
    }

    /// Libellé français pour l'interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Bypass => "Aucun",
            Self::Filter => "Filtre",
            Self::Noise => "Bruit",
            Self::Jet => "Jet",
            Self::Space => "Space",
            Self::Echo => "Echo",
            Self::Delay => "Delay",
            Self::Reverb => "Reverb",
            Self::Flanger => "Flanger",
            Self::Phaser => "Phaser",
            Self::Bitcrusher => "Bitcrusher",
            Self::Gate => "Gate",
            Self::Roll => "Roll",
            Self::Spiral => "Spiral",
            Self::Trans => "Trans",
        }
    }
}

/// Un emplacement d'effet stéréo préalloué.
pub struct EffectSlot {
    sample_rate: f32,
    kind: EffectKind,
    amount: f32,
    mix: f32,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    write: usize,
    filter: BipolarFilter,
    phase: f32,
    noise_state: u32,
    hold_l: f32,
    hold_r: f32,
    hold_count: u32,
    gate_env: f32,
    gate_gain: f32,
    lowpass_l: f32,
    lowpass_r: f32,
    allpass_x_l: f32,
    allpass_y_l: f32,
    allpass_x_r: f32,
    allpass_y_r: f32,
}

impl EffectSlot {
    /// Crée un emplacement bypass avec ses buffers préalloués.
    pub fn new(sample_rate: f32) -> Self {
        let capacity =
            ((sample_rate.max(1.0) * MAX_DELAY_SECONDS) as usize).clamp(4_096, MAX_DELAY_SAMPLES);
        Self {
            sample_rate: sample_rate.max(1.0),
            kind: EffectKind::Bypass,
            amount: 0.5,
            mix: 0.0,
            delay_l: vec![0.0; capacity],
            delay_r: vec![0.0; capacity],
            write: 0,
            filter: BipolarFilter::new(sample_rate),
            phase: 0.0,
            noise_state: 0x1234_5678,
            hold_l: 0.0,
            hold_r: 0.0,
            hold_count: 0,
            gate_env: 0.0,
            gate_gain: 1.0,
            lowpass_l: 0.0,
            lowpass_r: 0.0,
            allpass_x_l: 0.0,
            allpass_y_l: 0.0,
            allpass_x_r: 0.0,
            allpass_y_r: 0.0,
        }
    }

    /// Configure le type, la quantité et le mix sec/effet.
    pub fn configure(&mut self, kind: EffectKind, amount: f32, mix: f32) {
        self.kind = kind;
        self.amount = amount.clamp(0.0, 1.0);
        self.mix = mix.clamp(0.0, 1.0);
        if kind == EffectKind::Filter {
            self.filter
                .set_knob((self.amount * 2.0 - 1.0).clamp(-0.95, 0.95));
            self.filter.set_resonance(0.2);
        }
    }

    /// Vide les buffers et les états internes (hors callback de préférence).
    pub fn reset(&mut self) {
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.write = 0;
        self.filter.reset();
        self.phase = 0.0;
        self.hold_l = 0.0;
        self.hold_r = 0.0;
        self.hold_count = 0;
        self.gate_env = 0.0;
        self.gate_gain = 1.0;
        self.lowpass_l = 0.0;
        self.lowpass_r = 0.0;
        self.allpass_x_l = 0.0;
        self.allpass_y_l = 0.0;
        self.allpass_x_r = 0.0;
        self.allpass_y_r = 0.0;
    }

    /// Traite une trame stéréo et renvoie le résultat mélangé au sec.
    pub fn process_stereo(&mut self, left: f32, right: f32, tempo_bpm: f32) -> (f32, f32) {
        if self.kind == EffectKind::Bypass || self.mix <= 0.0 {
            return (left, right);
        }
        let tempo = if tempo_bpm.is_finite() && tempo_bpm > 0.0 {
            tempo_bpm
        } else {
            120.0
        };
        let (wet_l, wet_r) = match self.kind {
            EffectKind::Bypass => (left, right),
            EffectKind::Filter => self.filter.process_stereo(left, right),
            EffectKind::Noise => {
                let noise = self.next_noise() * 0.18 * self.amount;
                (noise, noise)
            }
            EffectKind::Jet => self.flanger(left, right, 0.0015, 0.0045, 0.5),
            EffectKind::Space => self.reverb(left, right, 0.12, 0.55),
            EffectKind::Echo => self.echo(left, right, 0.2, 0.5),
            EffectKind::Delay => self.echo(left, right, 0.15, 0.35),
            EffectKind::Reverb => self.reverb(left, right, 0.08, 0.45),
            EffectKind::Flanger => self.flanger(left, right, 0.0007, 0.003, 0.35),
            EffectKind::Phaser => self.phaser(left, right),
            EffectKind::Bitcrusher => self.bitcrusher(left, right),
            EffectKind::Gate => self.gate(left, right),
            EffectKind::Roll => {
                let beat_seconds = 60.0 / tempo;
                self.echo(left, right, (beat_seconds * 0.125).max(0.02), 0.65)
            }
            EffectKind::Spiral => self.spiral(left, right),
            EffectKind::Trans => self.trans(left, right, tempo),
        };
        let mix = self.mix;
        (
            sanitize(left * (1.0 - mix) + wet_l * mix),
            sanitize(right * (1.0 - mix) + wet_r * mix),
        )
    }

    fn next_noise(&mut self) -> f32 {
        self.noise_state ^= self.noise_state << 13;
        self.noise_state ^= self.noise_state >> 17;
        self.noise_state ^= self.noise_state << 5;
        self.noise_state as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn delay_read(&self, samples: f32) -> (f32, f32) {
        let capacity = self.delay_l.len();
        if capacity == 0 {
            return (0.0, 0.0);
        }
        let delay = samples.clamp(1.0, capacity as f32 - 2.0);
        let position = self.write as f32 - delay;
        let base = position.floor();
        let fraction = position - base;
        let first = (base as isize).rem_euclid(capacity as isize) as usize;
        let second = (first + 1) % capacity;
        (
            self.delay_l[first] * (1.0 - fraction) + self.delay_l[second] * fraction,
            self.delay_r[first] * (1.0 - fraction) + self.delay_r[second] * fraction,
        )
    }

    fn delay_write(&mut self, left: f32, right: f32) {
        let capacity = self.delay_l.len();
        if capacity == 0 {
            return;
        }
        self.delay_l[self.write] = sanitize(left);
        self.delay_r[self.write] = sanitize(right);
        self.write = (self.write + 1) % capacity;
    }

    fn flanger(
        &mut self,
        left: f32,
        right: f32,
        base_seconds: f32,
        depth_seconds: f32,
        feedback: f32,
    ) -> (f32, f32) {
        self.advance_phase(0.15 + self.amount * 0.35);
        let lfo = 0.5 + 0.5 * self.phase.sin();
        let delay = (base_seconds + depth_seconds * lfo * self.amount) * self.sample_rate;
        let (wet_l, wet_r) = self.delay_read(delay);
        let feedback = feedback * self.amount;
        self.delay_write(left + wet_l * feedback, right + wet_r * feedback);
        (wet_l, wet_r)
    }

    fn echo(&mut self, left: f32, right: f32, seconds: f32, feedback: f32) -> (f32, f32) {
        let delay = (seconds * self.sample_rate).max(1.0);
        let (wet_l, wet_r) = self.delay_read(delay);
        let feedback = feedback * self.amount;
        self.delay_write(left + wet_l * feedback, right + wet_r * feedback);
        (wet_l, wet_r)
    }

    fn reverb(&mut self, left: f32, right: f32, seconds: f32, feedback: f32) -> (f32, f32) {
        let delay = (seconds * self.sample_rate).max(1.0);
        let (first_l, first_r) = self.delay_read(delay);
        let (second_l, second_r) = self.delay_read(delay * 1.37);
        let wet_l = (first_l + second_l) * 0.5;
        let wet_r = (first_r + second_r) * 0.5;
        let feedback = feedback * self.amount;
        self.delay_write(left + wet_l * feedback, right + wet_r * feedback);
        (wet_l, wet_r)
    }

    fn spiral(&mut self, left: f32, right: f32) -> (f32, f32) {
        self.advance_phase(0.08 + self.amount * 0.25);
        let lfo = 0.5 + 0.5 * self.phase.sin();
        let delay = (0.05 + 0.1 * lfo * self.amount) * self.sample_rate;
        let (wet_l, wet_r) = self.delay_read(delay);
        let feedback = 0.5 * self.amount;
        self.delay_write(left + wet_l * feedback, right + wet_r * feedback);
        (wet_l, wet_r)
    }

    fn phaser(&mut self, left: f32, right: f32) -> (f32, f32) {
        self.advance_phase(0.2 + self.amount * 0.6);
        let frequency = 250.0 + 1_500.0 * (0.5 + 0.5 * self.phase.sin());
        let tangent = (PI * frequency / self.sample_rate).tan();
        let coefficient = (1.0 - tangent) / (1.0 + tangent);
        let wet_l = -coefficient * left + self.allpass_x_l + coefficient * self.allpass_y_l;
        let wet_r = -coefficient * right + self.allpass_x_r + coefficient * self.allpass_y_r;
        self.allpass_x_l = left;
        self.allpass_y_l = wet_l;
        self.allpass_x_r = right;
        self.allpass_y_r = wet_r;
        (wet_l, wet_r)
    }

    fn bitcrusher(&mut self, left: f32, right: f32) -> (f32, f32) {
        let bits = (16.0 - self.amount * 12.0).round().clamp(4.0, 16.0) as u32;
        let levels = (1u32 << (bits - 1)) as f32;
        let hold = (1.0 + self.amount * 15.0) as u32;
        if self.hold_count == 0 {
            self.hold_l = (left * levels).round() / levels;
            self.hold_r = (right * levels).round() / levels;
        }
        self.hold_count = (self.hold_count + 1) % hold.max(1);
        (self.hold_l, self.hold_r)
    }

    fn gate(&mut self, left: f32, right: f32) -> (f32, f32) {
        let level = left.abs().max(right.abs());
        self.gate_env = (self.gate_env * 0.995).max(level);
        let threshold = 0.02 + self.amount * 0.2;
        let target = if self.gate_env > threshold { 1.0 } else { 0.05 };
        self.gate_gain += (target - self.gate_gain) * 0.01;
        (left * self.gate_gain, right * self.gate_gain)
    }

    fn trans(&mut self, left: f32, right: f32, tempo_bpm: f32) -> (f32, f32) {
        let rate = 2.0 + (tempo_bpm / 60.0).clamp(0.5, 8.0);
        self.advance_phase(rate);
        let gain = 1.0 - self.amount + self.amount * (0.5 + 0.5 * self.phase.sin());
        (left * gain, right * gain)
    }

    fn advance_phase(&mut self, frequency: f32) {
        self.phase += TAU * frequency / self.sample_rate;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
    }
}

/// Chaîne d'effets préallouée, traitée dans l'ordre des emplacements.
pub struct EffectChain<const N: usize> {
    slots: [EffectSlot; N],
}

impl<const N: usize> EffectChain<N> {
    /// Crée une chaîne bypass avec des buffers préalloués.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            slots: std::array::from_fn(|_| EffectSlot::new(sample_rate)),
        }
    }

    /// Configure un emplacement ; les index hors chaîne sont ignorés.
    pub fn set_slot(&mut self, index: usize, kind: EffectKind, amount: f32, mix: f32) {
        if let Some(slot) = self.slots.get_mut(index) {
            slot.configure(kind, amount, mix);
        }
    }

    /// Traite une trame stéréo à travers tous les emplacements.
    pub fn process_stereo(&mut self, left: f32, right: f32, tempo_bpm: f32) -> (f32, f32) {
        let mut output = (left, right);
        for slot in &mut self.slots {
            output = slot.process_stereo(output.0, output.1, tempo_bpm);
        }
        output
    }

    /// Vide tous les buffers et états.
    pub fn reset(&mut self) {
        for slot in &mut self.slots {
            slot.reset();
        }
    }
}

fn sanitize(sample: f32) -> f32 {
    if !sample.is_finite() {
        return 0.0;
    }
    if sample.abs() < 1.0e-20 {
        return 0.0;
    }
    sample.clamp(-8.0, 8.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_chain_is_transparent() {
        let mut chain = EffectChain::<3>::new(48_000.0);
        assert_eq!(chain.process_stereo(0.25, -0.5, 120.0), (0.25, -0.5));
    }

    #[test]
    fn every_effect_is_bounded_and_not_silent() {
        for kind in EffectKind::ALL {
            if kind == EffectKind::Bypass {
                continue;
            }
            let mut chain = EffectChain::<3>::new(48_000.0);
            chain.set_slot(0, kind, 0.8, 1.0);
            let mut energy = 0.0_f32;
            for sample in 0..12_000 {
                let input = (sample as f32 * 0.05).sin() * 0.3;
                let (left, right) = chain.process_stereo(input, input, 128.0);
                assert!(left.is_finite(), "{kind:?} produit NaN/Inf à gauche");
                assert!(right.is_finite(), "{kind:?} produit NaN/Inf à droite");
                assert!(left.abs() <= 8.0, "{kind:?} dépasse la borne gauche");
                assert!(right.abs() <= 8.0, "{kind:?} dépasse la borne droite");
                energy += left.abs();
            }
            assert!(energy > 0.01, "{kind:?} est silencieux");
        }
    }

    #[test]
    fn kind_index_roundtrips() {
        for kind in EffectKind::ALL {
            assert_eq!(EffectKind::from_index(kind.as_index()), kind);
        }
    }
}
