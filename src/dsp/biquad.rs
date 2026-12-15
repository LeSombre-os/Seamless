//! Filtres biquad du second ordre (RBJ Audio EQ Cookbook).

use std::f32::consts::PI;

/// Coefficients normalisés d'un biquad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoefficients {
    /// Coefficient direct `b0`.
    pub b0: f32,
    /// Coefficient direct `b1`.
    pub b1: f32,
    /// Coefficient direct `b2`.
    pub b2: f32,
    /// Coefficient récursif `a1` (déjà divisé par `a0`).
    pub a1: f32,
    /// Coefficient récursif `a2` (déjà divisé par `a0`).
    pub a2: f32,
}

impl BiquadCoefficients {
    /// Coefficients neutres (`y = x`).
    pub fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    /// Filtre passe-bas RBJ.
    pub fn lowpass(sample_rate: f32, cutoff_hz: f32, q: f32) -> Self {
        let (alpha, cos) = omega_alpha_cos(sample_rate, cutoff_hz, q);
        let b0 = (1.0 - cos) * 0.5;
        let b1 = 1.0 - cos;
        let b2 = b0;
        normalize(b0, b1, b2, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }

    /// Filtre passe-haut RBJ.
    pub fn highpass(sample_rate: f32, cutoff_hz: f32, q: f32) -> Self {
        let (alpha, cos) = omega_alpha_cos(sample_rate, cutoff_hz, q);
        let b0 = (1.0 + cos) * 0.5;
        let b1 = -(1.0 + cos);
        let b2 = b0;
        normalize(b0, b1, b2, 1.0 + alpha, -2.0 * cos, 1.0 - alpha)
    }
}

fn omega_alpha_cos(sample_rate: f32, cutoff_hz: f32, q: f32) -> (f32, f32) {
    let nyquist = sample_rate * 0.5;
    let cutoff = cutoff_hz.clamp(10.0, nyquist * 0.98);
    let omega = 2.0 * PI * cutoff / sample_rate;
    let alpha = omega.sin() / (2.0 * q.max(0.01));
    (alpha, omega.cos())
}

fn normalize(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> BiquadCoefficients {
    BiquadCoefficients {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
    }
}

/// État direct-forme II transposée d'un biquad.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    coefficients: BiquadCoefficients,
    z1: f32,
    z2: f32,
}

impl Biquad {
    /// Crée un biquad avec les coefficients fournis.
    pub fn new(coefficients: BiquadCoefficients) -> Self {
        Self {
            coefficients,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Remplace les coefficients sans réinitialiser l'état.
    pub fn set_coefficients(&mut self, coefficients: BiquadCoefficients) {
        self.coefficients = coefficients;
    }

    /// Remet l'état interne à zéro.
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Traite un échantillon.
    pub fn process(&mut self, input: f32) -> f32 {
        let c = self.coefficients;
        let output = c.b0 * input + self.z1;
        self.z1 = c.b1 * input - c.a1 * output + self.z2;
        self.z2 = c.b2 * input - c.a2 * output;
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn sine(freq: f32, sample_rate: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (2.0 * PI * freq * i as f32 / sample_rate).sin())
            .collect()
    }

    #[test]
    fn identity_leaves_signal_unchanged() {
        let mut filter = Biquad::new(BiquadCoefficients::identity());
        for input in [-1.0, 0.0, 0.5] {
            assert_eq!(filter.process(input), input);
        }
    }

    #[test]
    fn lowpass_attenuates_high_frequency() {
        let sample_rate = 48_000.0;
        let mut filter = Biquad::new(BiquadCoefficients::lowpass(sample_rate, 250.0, 0.707));
        let input = sine(8_000.0, sample_rate, 48_000);
        let output: Vec<f32> = input.iter().map(|&s| filter.process(s)).collect();
        let tail = &output[4_800..];
        assert!(rms(tail) < 0.05, "rms haute fréquence = {}", rms(tail));
    }

    #[test]
    fn highpass_attenuates_low_frequency() {
        let sample_rate = 48_000.0;
        let mut filter = Biquad::new(BiquadCoefficients::highpass(sample_rate, 4_000.0, 0.707));
        let input = sine(100.0, sample_rate, 48_000);
        let output: Vec<f32> = input.iter().map(|&s| filter.process(s)).collect();
        let tail = &output[4_800..];
        assert!(rms(tail) < 0.05, "rms basse fréquence = {}", rms(tail));
    }
}
