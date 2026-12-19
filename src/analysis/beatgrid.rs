//! Beatgrid éditable : premier temps, tempo et ancres multiples.

/// Ancre de beatgrid : position en secondes et tempo du segment qui commence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatAnchor {
    /// Position de l'ancre en secondes.
    pub seconds: f64,
    /// Tempo du segment en BPM.
    pub bpm: f32,
}

/// Beatgrid éditable d'un morceau.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BeatGrid {
    anchors: Vec<BeatAnchor>,
}

impl BeatGrid {
    /// Crée une beatgrid avec un premier temps et un tempo donnés.
    pub fn new(first_beat_seconds: f64, bpm: f32) -> Option<Self> {
        if !first_beat_seconds.is_finite() || !bpm.is_finite() || bpm <= 0.0 {
            return None;
        }
        Some(Self {
            anchors: vec![BeatAnchor {
                seconds: first_beat_seconds,
                bpm,
            }],
        })
    }

    /// Construit une beatgrid depuis les résultats d'analyse.
    pub fn from_analysis(first_beat_seconds: Option<f64>, bpm: Option<f32>) -> Option<Self> {
        Self::new(first_beat_seconds.unwrap_or(0.0), bpm?)
    }

    /// Liste triée des ancres.
    pub fn anchors(&self) -> &[BeatAnchor] {
        &self.anchors
    }

    /// Position du premier temps en secondes.
    pub fn first_beat_seconds(&self) -> f64 {
        self.anchors.first().map_or(0.0, |anchor| anchor.seconds)
    }

    /// Tempo du premier segment en BPM.
    pub fn bpm(&self) -> f32 {
        self.anchors.first().map_or(120.0, |anchor| anchor.bpm)
    }

    /// Modifie le premier temps.
    pub fn set_first_beat(&mut self, seconds: f64) -> bool {
        if !seconds.is_finite() {
            return false;
        }
        if let Some(next) = self.anchors.get(1) {
            if seconds >= next.seconds {
                return false;
            }
        }
        if let Some(anchor) = self.anchors.first_mut() {
            anchor.seconds = seconds;
            true
        } else {
            false
        }
    }

    /// Modifie le tempo du premier segment.
    pub fn set_bpm(&mut self, bpm: f32) -> bool {
        if !bpm.is_finite() || bpm <= 0.0 {
            return false;
        }
        if let Some(anchor) = self.anchors.first_mut() {
            anchor.bpm = bpm;
            true
        } else {
            false
        }
    }

    /// Modifie le tempo d'une ancre existante.
    pub fn set_anchor_bpm(&mut self, index: usize, bpm: f32) -> bool {
        if !bpm.is_finite() || bpm <= 0.0 {
            return false;
        }
        let Some(anchor) = self.anchors.get_mut(index) else {
            return false;
        };
        anchor.bpm = bpm;
        true
    }

    /// Ajoute une ancre ; une ancre existante au meme instant est mise a jour.
    pub fn add_anchor(&mut self, seconds: f64, bpm: f32) -> bool {
        if !seconds.is_finite() || !bpm.is_finite() || bpm <= 0.0 {
            return false;
        }
        if let Some(anchor) = self
            .anchors
            .iter_mut()
            .find(|anchor| (anchor.seconds - seconds).abs() < 1e-9)
        {
            anchor.bpm = bpm;
            return true;
        }
        self.anchors.push(BeatAnchor { seconds, bpm });
        self.sort_anchors();
        true
    }

    /// Retire une ancre, en conservant toujours au moins un point d'ancrage.
    pub fn remove_anchor(&mut self, index: usize) -> bool {
        if self.anchors.len() <= 1 || index >= self.anchors.len() {
            return false;
        }
        self.anchors.remove(index);
        true
    }

    /// Decale toute la beatgrid de `delta_seconds`.
    pub fn shift(&mut self, delta_seconds: f64) {
        if !delta_seconds.is_finite() {
            return;
        }
        for anchor in &mut self.anchors {
            anchor.seconds += delta_seconds;
        }
    }

    /// Numero de temps continu (non arrondi) a une position en secondes.
    pub fn beat_at(&self, seconds: f64) -> Option<f64> {
        if !seconds.is_finite() || self.anchors.is_empty() {
            return None;
        }
        let first = self.anchors[0];
        if seconds <= first.seconds {
            return Some((seconds - first.seconds) * first.bpm as f64 / 60.0);
        }
        let mut beats = 0.0;
        for (index, anchor) in self.anchors.iter().enumerate() {
            let end = self
                .anchors
                .get(index + 1)
                .map_or(seconds, |next| next.seconds.min(seconds));
            if end > anchor.seconds {
                beats += (end - anchor.seconds) * anchor.bpm as f64 / 60.0;
            }
            if index + 1 < self.anchors.len() && seconds <= self.anchors[index + 1].seconds {
                break;
            }
            if index + 1 == self.anchors.len() {
                break;
            }
        }
        Some(beats)
    }

    /// Phase dans le temps [0, 1[ a une position en secondes.
    pub fn phase_at(&self, seconds: f64) -> Option<f32> {
        let beat = self.beat_at(seconds)?;
        let phase = beat.rem_euclid(1.0);
        let phase = if phase < 1e-6 || 1.0 - phase < 1e-6 {
            0.0
        } else {
            phase
        };
        Some(phase as f32)
    }

    fn sort_anchors(&mut self) {
        self.anchors
            .sort_by(|left, right| left.seconds.total_cmp(&right.seconds));
    }
}

/// Estime un BPM a partir d'horodatages de taps en secondes.
pub fn bpm_from_taps(taps: &[f64]) -> Option<f32> {
    if taps.len() < 2 {
        return None;
    }
    let mut intervals: Vec<f64> = taps
        .windows(2)
        .filter_map(|pair| {
            let interval = pair[1] - pair[0];
            (interval.is_finite() && interval > 0.0 && interval <= 2.0).then_some(interval)
        })
        .collect();
    if intervals.is_empty() {
        return None;
    }
    intervals.sort_by(f64::total_cmp);
    let median = intervals[intervals.len() / 2];
    if median <= 0.0 {
        return None;
    }
    Some((60.0 / median) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_follows_first_beat_and_bpm() {
        let grid = BeatGrid::new(0.2, 120.0).expect("grid");
        assert!((grid.phase_at(0.7).expect("phase") - 0.0).abs() < 1e-5);
        assert!((grid.phase_at(0.45).expect("phase") - 0.5).abs() < 1e-5);
    }

    #[test]
    fn anchors_change_tempo_continuously() {
        let mut grid = BeatGrid::new(0.2, 120.0).expect("grid");
        assert!(grid.add_anchor(2.2, 60.0));
        assert!((grid.beat_at(2.2).expect("beat") - 4.0).abs() < 1e-5);
        assert!((grid.beat_at(3.2).expect("beat") - 5.0).abs() < 1e-5);
        assert_eq!(grid.anchors().len(), 2);
        assert!(grid.remove_anchor(1));
        assert_eq!(grid.anchors().len(), 1);
        assert!(!grid.remove_anchor(0));
    }

    #[test]
    fn edits_and_shift_are_validated() {
        let mut grid = BeatGrid::new(0.2, 120.0).expect("grid");
        assert!(grid.set_first_beat(0.5));
        grid.shift(-0.25);
        assert!((grid.first_beat_seconds() - 0.25).abs() < 1e-9);
        assert!(grid.set_bpm(128.0));
        assert_eq!(grid.bpm(), 128.0);
        assert!(!grid.set_first_beat(f64::NAN));
        assert!(!grid.set_bpm(0.0));
        assert!(!grid.add_anchor(f64::INFINITY, 120.0));
        assert!(grid.add_anchor(1.0, 124.0));
        assert!(grid.add_anchor(1.0, 126.0));
        assert_eq!(grid.anchors().len(), 2);
        assert_eq!(grid.anchors()[1].bpm, 126.0);
    }

    #[test]
    fn first_beat_cannot_cross_next_anchor() {
        let mut grid = BeatGrid::new(0.5, 120.0).expect("grid");
        assert!(grid.add_anchor(2.0, 128.0));
        assert!(!grid.set_first_beat(2.0));
        assert!(!grid.set_first_beat(2.5));
        assert!((grid.first_beat_seconds() - 0.5).abs() < 1e-9);
        assert_eq!(grid.anchors()[0].bpm, 120.0);
        assert!(grid.set_first_beat(1.75));
        assert!((grid.first_beat_seconds() - 1.75).abs() < 1e-9);
    }

    #[test]
    fn taps_give_tempo() {
        assert!((bpm_from_taps(&[0.0, 0.5, 1.0, 1.5]).expect("bpm") - 120.0).abs() < 0.01);
        assert!(bpm_from_taps(&[1.0]).is_none());
        assert!(bpm_from_taps(&[0.0, 0.0]).is_none());
    }
}
