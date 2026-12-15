//! Limiteur brickwall master avec look-ahead.

/// Plafond du limiteur en dBFS.
pub const CEILING_DBFS: f32 = -0.3;

/// Limiteur stéréo à gain partagé, sans allocation dans `process`.
#[derive(Debug, Clone)]
pub struct Limiter {
    ceiling: f32,
    lookahead: usize,
    delay_left: Vec<f32>,
    delay_right: Vec<f32>,
    targets: Vec<f32>,
    target_write: usize,
    delay_read: usize,
    gain: f32,
    release_step: f32,
}

impl Limiter {
    /// Construit un limiteur pour un taux d'échantillonnage donné.
    pub fn new(sample_rate: f32) -> Self {
        let lookahead = (sample_rate * 0.0015).ceil() as usize;
        let lookahead = lookahead.max(1);
        Self {
            ceiling: 10.0_f32.powf(CEILING_DBFS / 20.0),
            lookahead,
            delay_left: vec![0.0; lookahead],
            delay_right: vec![0.0; lookahead],
            // La fenêtre contient aussi la cible de l'échantillon retardé.
            targets: vec![1.0; lookahead + 1],
            target_write: 0,
            delay_read: 0,
            gain: 1.0,
            release_step: 1.0 / (0.050 * sample_rate.max(1.0)),
        }
    }

    /// Nombre d'échantillons de retard introduit par le look-ahead.
    pub fn latency_frames(&self) -> usize {
        self.lookahead
    }

    /// Plafond linéaire appliqué à la sortie.
    pub fn ceiling(&self) -> f32 {
        self.ceiling
    }

    /// Gain de réduction courant, utile pour l'affichage UI.
    pub fn current_gain(&self) -> f32 {
        self.gain
    }

    /// Remet le limiteur à zéro.
    pub fn reset(&mut self) {
        self.delay_left.fill(0.0);
        self.delay_right.fill(0.0);
        self.targets.fill(1.0);
        self.target_write = 0;
        self.delay_read = 0;
        self.gain = 1.0;
    }

    /// Traite un bloc stéréo. Les deux tranches doivent avoir la même longueur.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        for frame in 0..frames {
            let input_left = left[frame];
            let input_right = right[frame];
            let peak = input_left.abs().max(input_right.abs());
            let target = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            self.targets[self.target_write] = target;
            self.target_write = (self.target_write + 1) % self.targets.len();

            let target_min = self.targets.iter().copied().fold(1.0_f32, f32::min);
            self.gain = if target_min < self.gain {
                target_min
            } else {
                (self.gain + self.release_step).min(target_min)
            };

            let delayed_left = self.delay_left[self.delay_read];
            let delayed_right = self.delay_right[self.delay_read];
            self.delay_left[self.delay_read] = input_left;
            self.delay_right[self.delay_read] = input_right;
            self.delay_read = (self.delay_read + 1) % self.lookahead;

            left[frame] = delayed_left * self.gain;
            right[frame] = delayed_right * self.gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn ceiling_is_minus_0_3_dbfs() {
        let limiter = Limiter::new(48_000.0);
        assert!((limiter.ceiling() - 0.966_050_9).abs() < 1e-6);
        assert_eq!(limiter.latency_frames(), 72);
    }

    #[test]
    fn impulse_never_exceeds_ceiling() {
        let mut limiter = Limiter::new(48_000.0);
        let mut left = vec![0.0; 4_000];
        let mut right = vec![0.0; 4_000];
        left[1_000] = 2.0;
        right[1_000] = -2.0;
        limiter.process(&mut left, &mut right);
        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0_f32, |acc, s| acc.max(s.abs()));
        assert!(peak <= limiter.ceiling() + 1e-6, "peak = {peak}");
    }

    #[test]
    fn sine_at_full_scale_stays_below_ceiling() {
        let sample_rate = 48_000.0;
        let mut limiter = Limiter::new(sample_rate);
        let mut left: Vec<f32> = (0..48_000)
            .map(|i| 4.0 * (2.0 * PI * 440.0 * i as f32 / sample_rate).sin())
            .collect();
        let mut right = left.clone();
        limiter.process(&mut left, &mut right);
        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0_f32, |acc, s| acc.max(s.abs()));
        assert!(peak <= limiter.ceiling() + 1e-6, "peak = {peak}");
    }

    #[test]
    fn introduces_lookahead_delay() {
        let mut limiter = Limiter::new(48_000.0);
        let mut left = vec![0.0; 100];
        let mut right = vec![0.0; 100];
        left[0] = 0.5;
        right[0] = 0.5;
        limiter.process(&mut left, &mut right);
        assert_eq!(left[0], 0.0);
        assert!(left[limiter.latency_frames() - 1] == 0.0);
    }
}
