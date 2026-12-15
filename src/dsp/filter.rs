//! Filtre bipolaire : passe-bas à gauche, passe-haut à droite.

use super::biquad::{Biquad, BiquadCoefficients};

/// Filtre stéréo contrôlé par un potentiomètre bipolaire.
#[derive(Debug, Clone)]
pub struct BipolarFilter {
    sample_rate: f32,
    knob: f32,
    resonance: f32,
    left: Biquad,
    right: Biquad,
    active: bool,
}

impl BipolarFilter {
    /// Construit un filtre bypassé.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            knob: 0.0,
            resonance: 0.0,
            left: Biquad::new(BiquadCoefficients::identity()),
            right: Biquad::new(BiquadCoefficients::identity()),
            active: false,
        }
    }

    /// Position du potentiomètre, de `-1.0` (passe-bas) à `1.0` (passe-haut).
    pub fn set_knob(&mut self, knob: f32) {
        self.knob = knob.clamp(-1.0, 1.0);
        self.update_coefficients();
    }

    /// Résonance normalisée, de `0.0` à `1.0`.
    pub fn set_resonance(&mut self, resonance: f32) {
        self.resonance = resonance.clamp(0.0, 1.0);
        self.update_coefficients();
    }

    fn update_coefficients(&mut self) {
        if self.knob.abs() < 0.001 {
            self.active = false;
            self.left.set_coefficients(BiquadCoefficients::identity());
            self.right.set_coefficients(BiquadCoefficients::identity());
            return;
        }
        self.active = true;
        let q = 0.707 + self.resonance * 6.0;
        let coefficients = if self.knob < 0.0 {
            let cutoff = 20_000.0 * (200.0_f32 / 20_000.0).powf(-self.knob);
            BiquadCoefficients::lowpass(self.sample_rate, cutoff, q)
        } else {
            let cutoff = 20.0 * (10_000.0_f32 / 20.0).powf(self.knob);
            BiquadCoefficients::highpass(self.sample_rate, cutoff, q)
        };
        self.left.set_coefficients(coefficients);
        self.right.set_coefficients(coefficients);
    }

    /// Traite une paire stéréo.
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        if !self.active {
            return (left, right);
        }
        (self.left.process(left), self.right.process(right))
    }

    /// Remet les filtres à zéro.
    pub fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
    }

    /// Position courante du potentiomètre.
    pub fn knob(&self) -> f32 {
        self.knob
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn sine(freq: f32, sample_rate: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (2.0 * PI * freq * i as f32 / sample_rate).sin())
            .collect()
    }

    #[test]
    fn center_is_bypass() {
        let mut filter = BipolarFilter::new(48_000.0);
        assert_eq!(filter.process_stereo(0.3, -0.2), (0.3, -0.2));
    }

    #[test]
    fn negative_knob_lowpasses() {
        let sample_rate = 48_000.0;
        let mut filter = BipolarFilter::new(sample_rate);
        filter.set_knob(-1.0);
        let input = sine(8_000.0, sample_rate, 24_000);
        let output: Vec<f32> = input
            .iter()
            .map(|&s| filter.process_stereo(s, s).0)
            .collect();
        assert!(rms(&output[4_800..]) < 0.05);
    }

    #[test]
    fn positive_knob_highpasses() {
        let sample_rate = 48_000.0;
        let mut filter = BipolarFilter::new(sample_rate);
        filter.set_knob(1.0);
        let input = sine(100.0, sample_rate, 24_000);
        let output: Vec<f32> = input
            .iter()
            .map(|&s| filter.process_stereo(s, s).0)
            .collect();
        assert!(rms(&output[4_800..]) < 0.05);
    }
}
