//! Modèles purs des pads de performance : hot cues et beat jump.

/// Nombre de pads de hot cue par platine.
pub const HOT_CUE_SLOTS: usize = 8;

/// Hot cue stocké sur un pad.
#[derive(Debug, Clone, PartialEq)]
pub struct HotCue {
    /// Position dans le morceau, en secondes.
    pub seconds: f64,
    /// Nom affiché sur le pad.
    pub name: String,
}

/// Banque de huit hot cues par platine.
#[derive(Debug, Clone, PartialEq)]
pub struct HotCueBank {
    slots: [Option<HotCue>; HOT_CUE_SLOTS],
}

impl Default for HotCueBank {
    fn default() -> Self {
        Self::new()
    }
}

impl HotCueBank {
    /// Crée une banque vide.
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
        }
    }

    /// Pose ou déplace un cue sur `slot` ; refuse un index ou un temps invalide.
    pub fn set(&mut self, slot: usize, seconds: f64) -> bool {
        if !seconds.is_finite() || seconds < 0.0 {
            return false;
        }
        let Some(entry) = self.slots.get_mut(slot) else {
            return false;
        };
        let name = entry
            .as_ref()
            .map(|cue| cue.name.clone())
            .unwrap_or_else(|| format!("Cue {}", slot + 1));
        *entry = Some(HotCue { seconds, name });
        true
    }

    /// Efface le pad `slot` s'il existe.
    pub fn clear(&mut self, slot: usize) -> bool {
        self.slots
            .get_mut(slot)
            .is_some_and(|entry| entry.take().is_some())
    }

    /// Renomme un cue existant ; refuse un nom vide.
    pub fn rename(&mut self, slot: usize, name: String) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let Some(Some(cue)) = self.slots.get_mut(slot) else {
            return false;
        };
        cue.name = trimmed.to_string();
        true
    }

    /// Lit le cue du pad `slot`.
    pub fn get(&self, slot: usize) -> Option<&HotCue> {
        self.slots.get(slot).and_then(Option::as_ref)
    }
}

/// Calcule la position cible d'un Beat Jump de `beats` temps, bornée au morceau.
pub fn beat_jump_target(
    position_seconds: f64,
    bpm: f32,
    beats: i32,
    duration_seconds: f64,
) -> Option<f64> {
    if !position_seconds.is_finite()
        || !bpm.is_finite()
        || bpm <= 0.0
        || !duration_seconds.is_finite()
        || duration_seconds <= 0.0
    {
        return None;
    }
    let beat_seconds = 60.0 / bpm as f64;
    Some((position_seconds + beats as f64 * beat_seconds).clamp(0.0, duration_seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_cues_are_stored_renamed_and_cleared() {
        let mut bank = HotCueBank::new();
        assert!(bank.set(0, 12.5));
        assert_eq!(
            bank.get(0),
            Some(&HotCue {
                seconds: 12.5,
                name: "Cue 1".to_string()
            })
        );
        assert!(!bank.set(8, 1.0));
        assert!(!bank.set(1, -1.0));
        assert!(!bank.set(1, f64::NAN));
        assert!(bank.rename(0, "  Intro ".to_string()));
        assert_eq!(bank.get(0).map(|cue| cue.name.as_str()), Some("Intro"));
        assert!(!bank.rename(0, "   ".to_string()));
        assert!(!bank.rename(2, "Vide".to_string()));
        assert!(bank.set(0, 20.0));
        assert_eq!(bank.get(0).map(|cue| cue.name.as_str()), Some("Intro"));
        assert!(bank.clear(0));
        assert!(!bank.clear(0));
    }

    #[test]
    fn beat_jump_moves_and_clamps() {
        let forward = beat_jump_target(10.0, 120.0, 4, 60.0).unwrap_or_default();
        assert!((forward - 12.0).abs() < 1e-9);
        let backward = beat_jump_target(1.0, 120.0, -4, 60.0).unwrap_or_default();
        assert!(backward.abs() < 1e-9);
        let end = beat_jump_target(59.5, 120.0, 16, 60.0).unwrap_or_default();
        assert!((end - 60.0).abs() < 1e-9);
        assert!(beat_jump_target(1.0, 0.0, 1, 60.0).is_none());
        assert!(beat_jump_target(1.0, 120.0, 1, 0.0).is_none());
    }
}
