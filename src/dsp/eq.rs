//! Égaliseur trois bandes avec coupure totale (full kill).

use super::biquad::{Biquad, BiquadCoefficients};

/// Bande de l'égaliseur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqBand {
    /// Graves, sous 250 Hz.
    Low,
    /// Médiums, entre 250 Hz et 4 kHz.
    Mid,
    /// Aigus, au-dessus de 4 kHz.
    High,
}

/// Égaliseur stéréo trois bandes.
#[derive(Debug, Clone)]
pub struct ThreeBandEq {
    low_l: [Biquad; 2],
    low_r: [Biquad; 2],
    mid_l: [Biquad; 4],
    mid_r: [Biquad; 4],
    high_l: [Biquad; 2],
    high_r: [Biquad; 2],
    gains: [f32; 3],
}

impl ThreeBandEq {
    /// Construit l'égaliseur pour un taux d'échantillonnage donné.
    pub fn new(sample_rate: f32) -> Self {
        let low = BiquadCoefficients::lowpass(sample_rate, 250.0, 0.707);
        let high = BiquadCoefficients::highpass(sample_rate, 4_000.0, 0.707);
        let mid_low = BiquadCoefficients::highpass(sample_rate, 250.0, 0.707);
        let mid_high = BiquadCoefficients::lowpass(sample_rate, 4_000.0, 0.707);
        Self {
            low_l: [Biquad::new(low), Biquad::new(low)],
            low_r: [Biquad::new(low), Biquad::new(low)],
            mid_l: [
                Biquad::new(mid_low),
                Biquad::new(mid_low),
                Biquad::new(mid_high),
                Biquad::new(mid_high),
            ],
            mid_r: [
                Biquad::new(mid_low),
                Biquad::new(mid_low),
                Biquad::new(mid_high),
                Biquad::new(mid_high),
            ],
            high_l: [Biquad::new(high), Biquad::new(high)],
            high_r: [Biquad::new(high), Biquad::new(high)],
            gains: [1.0; 3],
        }
    }

    /// Règle le gain d'une bande en décibels. `-60 dB` coupe totalement la bande.
    pub fn set_gain_db(&mut self, band: EqBand, gain_db: f32) {
        let gain = if gain_db <= -60.0 {
            0.0
        } else {
            10.0_f32.powf(gain_db.clamp(-60.0, 6.0) / 20.0)
        };
        self.gains[band as usize] = gain;
    }

    /// Retourne le gain linéaire courant d'une bande.
    pub fn gain(&self, band: EqBand) -> f32 {
        self.gains[band as usize]
    }

    /// Remet les filtres à zéro.
    pub fn reset(&mut self) {
        for filter in self
            .low_l
            .iter_mut()
            .chain(self.low_r.iter_mut())
            .chain(self.mid_l.iter_mut())
            .chain(self.mid_r.iter_mut())
            .chain(self.high_l.iter_mut())
            .chain(self.high_r.iter_mut())
        {
            filter.reset();
        }
    }

    /// Traite une paire stéréo.
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        let low_left = process_chain(&mut self.low_l, left);
        let low_right = process_chain(&mut self.low_r, right);
        let mid_left = process_chain(&mut self.mid_l, left);
        let mid_right = process_chain(&mut self.mid_r, right);
        let high_left = process_chain(&mut self.high_l, left);
        let high_right = process_chain(&mut self.high_r, right);
        let out_left =
            low_left * self.gains[0] + mid_left * self.gains[1] + high_left * self.gains[2];
        let out_right =
            low_right * self.gains[0] + mid_right * self.gains[1] + high_right * self.gains[2];
        (out_left, out_right)
    }
}

fn process_chain(filters: &mut [Biquad], input: f32) -> f32 {
    let mut output = input;
    for filter in filters {
        output = filter.process(output);
    }
    output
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
    fn low_kill_removes_bass() {
        let sample_rate = 48_000.0;
        let input = sine(50.0, sample_rate, 24_000);
        let mut eq = ThreeBandEq::new(sample_rate);
        eq.set_gain_db(EqBand::Low, -60.0);
        let output: Vec<f32> = input.iter().map(|&s| eq.process_stereo(s, s).0).collect();
        assert!(rms(&output[4_800..]) < 0.01);
    }

    #[test]
    fn high_kill_removes_treble() {
        let sample_rate = 48_000.0;
        let input = sine(10_000.0, sample_rate, 24_000);
        let mut eq = ThreeBandEq::new(sample_rate);
        eq.set_gain_db(EqBand::High, -60.0);
        let output: Vec<f32> = input.iter().map(|&s| eq.process_stereo(s, s).0).collect();
        assert!(rms(&output[4_800..]) < 0.03);
    }

    #[test]
    fn unity_gain_keeps_midrange_signal() {
        let sample_rate = 48_000.0;
        let input = sine(1_000.0, sample_rate, 24_000);
        let mut eq = ThreeBandEq::new(sample_rate);
        let output: Vec<f32> = input.iter().map(|&s| eq.process_stereo(s, s).0).collect();
        let input_rms = rms(&input[4_800..]);
        let output_rms = rms(&output[4_800..]);
        assert!((output_rms - input_rms).abs() < 0.05);
    }
}
