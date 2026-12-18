//! Contrôleur de sync de phase, pur et testable hors callback.

/// Erreur de phase wrappée dans `[-0.5, 0.5[`, en beats.
pub fn phase_error(master_phase: f32, follower_phase: f32) -> f32 {
    (master_phase - follower_phase + 0.5).rem_euclid(1.0) - 0.5
}

/// Détermine le couple `(master, follower)` selon les cases de sync et le maître manuel.
///
/// `manual_master` vaut `1` pour imposer le Deck A, `2` pour le Deck B, toute autre
/// valeur laisse le choix automatique. Un deck ne peut suivre que si sa case sync est active.
pub fn sync_deck_pair(sync_flags: [bool; 2], manual_master: u8) -> Option<(usize, usize)> {
    let (master, follower) = match manual_master {
        1 => (0, 1),
        2 => (1, 0),
        _ => {
            if sync_flags[1] {
                (0, 1)
            } else {
                (1, 0)
            }
        }
    };
    sync_flags[follower].then_some((master, follower))
}

/// Correcteur PI borné pour l'alignement de phase.
#[derive(Debug, Clone, Copy)]
pub struct SyncController {
    kp: f32,
    ki: f32,
    max_correction: f32,
    integral: f32,
}

impl SyncController {
    /// Crée un correcteur avec les gains et la borne de correction donnés.
    pub fn new(kp: f32, ki: f32, max_correction: f32) -> Self {
        Self {
            kp,
            ki,
            max_correction: max_correction.abs(),
            integral: 0.0,
        }
    }

    /// Met à jour le correcteur et retourne la correction de taux.
    pub fn update(&mut self, error_beats: f32, dt_seconds: f32) -> f32 {
        if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
            return self.output(error_beats);
        }
        self.integral += error_beats * dt_seconds;
        if self.ki > 0.0 {
            let limit = self.max_correction / self.ki;
            self.integral = self.integral.clamp(-limit, limit);
        } else {
            self.integral = 0.0;
        }
        self.output(error_beats)
    }

    /// Remet l'intégrale à zéro.
    pub fn reset(&mut self) {
        self.integral = 0.0;
    }

    fn output(&self, error_beats: f32) -> f32 {
        (self.kp * error_beats + self.ki * self.integral)
            .clamp(-self.max_correction, self.max_correction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_error_wraps() {
        assert!((phase_error(0.1, 0.9) - 0.2).abs() < 1e-6);
        assert!((phase_error(0.9, 0.1) + 0.2).abs() < 1e-6);
        assert_eq!(phase_error(0.25, 0.25), 0.0);
    }

    #[test]
    fn output_is_bounded_and_reset_clears_integral() {
        let mut controller = SyncController::new(1.0, 0.5, 0.02);
        for _ in 0..1_000 {
            assert!(controller.update(0.4, 0.01).abs() <= 0.02);
        }
        controller.reset();
        assert!(controller.update(0.0, 0.01).abs() < 1e-6);
    }

    #[test]
    fn sync_deck_pair_handles_auto_and_manual_master() {
        assert_eq!(sync_deck_pair([false, false], 0), None);
        assert_eq!(sync_deck_pair([true, false], 0), Some((1, 0)));
        assert_eq!(sync_deck_pair([false, true], 0), Some((0, 1)));
        assert_eq!(sync_deck_pair([true, true], 0), Some((0, 1)));
        assert_eq!(sync_deck_pair([true, true], 7), Some((0, 1)));
        assert_eq!(sync_deck_pair([true, false], 1), None);
        assert_eq!(sync_deck_pair([true, true], 1), Some((0, 1)));
        assert_eq!(sync_deck_pair([false, true], 2), None);
        assert_eq!(sync_deck_pair([true, true], 2), Some((1, 0)));
        assert_eq!(sync_deck_pair([false, false], 1), None);
    }

    #[test]
    fn pi_locks_phase_with_residual_bpm_error() {
        let master_bpm = 128.0_f32;
        let follower_bpm = 124.2_f32;
        let base_rate = master_bpm / follower_bpm;
        let mut controller = SyncController::new(0.4, 0.05, 0.02);
        let mut master_phase = 0.0_f32;
        let mut follower_phase = 0.3_f32;
        let dt = 0.01_f32;
        let mut error = phase_error(master_phase, follower_phase);
        for _ in 0..6_000 {
            error = phase_error(master_phase, follower_phase);
            let correction = controller.update(error, dt);
            follower_phase += follower_bpm * base_rate * (1.0 + correction) * dt / 60.0;
            master_phase += master_bpm * dt / 60.0;
        }
        assert!(error.abs() < 0.002, "erreur finale = {error}");
        let drift_ms = error.abs() * 60_000.0 / master_bpm;
        assert!(drift_ms < 1.0, "dérive finale = {drift_ms} ms");
    }
}
