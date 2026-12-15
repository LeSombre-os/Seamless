//! Vu-mètres Peak et RMS avec décroissance.

/// Mesureur stéréo peak/RMS.
#[derive(Debug, Clone)]
pub struct Meter {
    peak: f32,
    rms_power: f32,
    peak_decay: f32,
    rms_coefficient: f32,
}

impl Meter {
    /// Construit un vu-mètre pour un taux d'échantillonnage donné.
    pub fn new(sample_rate: f32) -> Self {
        let sample_rate = sample_rate.max(1.0);
        Self {
            peak: 0.0,
            rms_power: 0.0,
            peak_decay: (-1.0 / (0.300 * sample_rate)).exp(),
            rms_coefficient: 1.0 - (-1.0 / (0.100 * sample_rate)).exp(),
        }
    }

    /// Ajoute une paire stéréo.
    pub fn push_stereo(&mut self, left: f32, right: f32) {
        let level = left.abs().max(right.abs());
        self.peak = (self.peak * self.peak_decay).max(level);
        self.rms_power =
            self.rms_power * (1.0 - self.rms_coefficient) + level * level * self.rms_coefficient;
    }

    /// Valeur peak courante.
    pub fn peak(&self) -> f32 {
        self.peak
    }

    /// Valeur RMS courante.
    pub fn rms(&self) -> f32 {
        self.rms_power.sqrt()
    }

    /// Remet les mesures à zéro.
    pub fn reset(&mut self) {
        self.peak = 0.0;
        self.rms_power = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_signal_reaches_its_level() {
        let mut meter = Meter::new(48_000.0);
        for _ in 0..48_000 {
            meter.push_stereo(0.5, -0.5);
        }
        assert!((meter.peak() - 0.5).abs() < 1e-3);
        assert!((meter.rms() - 0.5).abs() < 1e-3);
    }

    #[test]
    fn silence_decays() {
        let mut meter = Meter::new(48_000.0);
        for _ in 0..1_000 {
            meter.push_stereo(1.0, 1.0);
        }
        for _ in 0..96_000 {
            meter.push_stereo(0.0, 0.0);
        }
        assert!(meter.peak() < 0.01);
        assert!(meter.rms() < 0.01);
    }
}
