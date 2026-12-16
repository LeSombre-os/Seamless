//! Historique borné et interpolation Catmull-Rom pour le scratch.

use std::collections::VecDeque;

/// Historique des dernières trames lues, utilisé par le scratch.
#[derive(Debug)]
pub struct ScratchHistory {
    frames: VecDeque<[f32; 2]>,
    capacity: usize,
}

impl ScratchHistory {
    /// Crée un historique borné à `capacity` trames.
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: VecDeque::with_capacity(capacity.max(4)),
            capacity: capacity.max(4),
        }
    }

    /// Ajoute une trame ; les plus anciennes sont oubliées.
    pub fn push(&mut self, frame: [f32; 2]) {
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back(frame);
    }

    /// Nombre de trames disponibles.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Indique si l'historique est vide.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Vide l'historique après un seek.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// Interpole une trame à `offset` trames de la plus récente.
    ///
    /// Un offset négatif remonte dans le passé ; un offset positif est borné
    /// à la trame la plus récente, faute de futur dans l'historique.
    pub fn interpolate(&self, offset: f32) -> [f32; 2] {
        if self.frames.is_empty() {
            return [0.0, 0.0];
        }
        let last = self.frames.len() - 1;
        let position = (last as f32 + offset).clamp(0.0, last as f32);
        let base = position.floor() as usize;
        let fraction = position - base as f32;
        let at = |index: isize| {
            let index = index.clamp(0, last as isize) as usize;
            self.frames[index]
        };
        let p0 = at(base as isize - 1);
        let p1 = at(base as isize);
        let p2 = at(base as isize + 1);
        let p3 = at(base as isize + 2);
        [
            catmull_rom(p0[0], p1[0], p2[0], p3[0], fraction),
            catmull_rom(p0[1], p1[1], p2[1], p3[1], fraction),
        ]
    }
}

fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * (2.0 * p1
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_history_is_silent() {
        let history = ScratchHistory::new(16);
        assert!(history.is_empty());
        assert_eq!(history.interpolate(-4.0), [0.0, 0.0]);
    }

    #[test]
    fn history_is_bounded() {
        let mut history = ScratchHistory::new(4);
        for index in 0..10 {
            history.push([index as f32, index as f32]);
        }
        assert_eq!(history.len(), 4);
        assert_eq!(history.interpolate(0.0), [9.0, 9.0]);
    }

    #[test]
    fn interpolation_is_continuous() {
        let mut history = ScratchHistory::new(1_000);
        for index in 0..1_000 {
            let value = (index as f32 * 0.02).sin();
            history.push([value, value]);
        }
        let mut previous = history.interpolate(-500.0)[0];
        for step in 1..=500 {
            let value = history.interpolate(-500.0 + step as f32 * 0.5)[0];
            assert!(
                (value - previous).abs() < 0.05,
                "saut au step {step}: {previous} -> {value}"
            );
            previous = value;
        }
    }

    #[test]
    fn positive_offset_saturates_at_newest_frame() {
        let mut history = ScratchHistory::new(8);
        history.push([0.25, -0.25]);
        assert_eq!(history.interpolate(100.0), [0.25, -0.25]);
    }
}
