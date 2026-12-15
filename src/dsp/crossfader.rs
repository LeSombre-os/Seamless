//! Courbes de crossfader A/B.

use std::f32::consts::FRAC_PI_2;

/// Courbe de fondu du crossfader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossfaderCurve {
    /// Fondu égal-puissance.
    Smooth,
    /// Réponse linéaire, adaptée au scratch.
    Scratch,
    /// Creux au centre, pour couper franchement.
    Dip,
}

impl CrossfaderCurve {
    /// Convertit un nom de configuration en courbe.
    pub fn from_name(name: &str) -> Self {
        match name {
            "scratch" => Self::Scratch,
            "dip" => Self::Dip,
            _ => Self::Smooth,
        }
    }

    /// Nom stable utilisé dans la configuration.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Scratch => "scratch",
            Self::Dip => "dip",
        }
    }

    /// Indice compact pour les atomics de l'UI.
    pub fn as_index(self) -> u8 {
        match self {
            Self::Smooth => 0,
            Self::Scratch => 1,
            Self::Dip => 2,
        }
    }

    /// Reconstruit une courbe depuis son indice compact.
    pub fn from_index(index: u8) -> Self {
        match index {
            1 => Self::Scratch,
            2 => Self::Dip,
            _ => Self::Smooth,
        }
    }
}

/// Calcule les gains `(A, B)` pour une position de `0.0` (A) à `1.0` (B).
pub fn gains(curve: CrossfaderCurve, position: f32) -> (f32, f32) {
    let p = position.clamp(0.0, 1.0);
    match curve {
        CrossfaderCurve::Smooth => {
            let angle = p * FRAC_PI_2;
            (angle.cos(), angle.sin())
        }
        CrossfaderCurve::Scratch => (1.0 - p, p),
        CrossfaderCurve::Dip => {
            let (a, b) = {
                let angle = p * FRAC_PI_2;
                (angle.cos(), angle.sin())
            };
            let attenuation = 1.0 - 0.5 * 4.0 * p * (1.0 - p);
            (a * attenuation, b * attenuation)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_are_exclusive_for_all_curves() {
        for curve in [
            CrossfaderCurve::Smooth,
            CrossfaderCurve::Scratch,
            CrossfaderCurve::Dip,
        ] {
            let (a, b) = gains(curve, 0.0);
            assert!((a - 1.0).abs() < 1e-6 && b.abs() < 1e-6);
            let (a, b) = gains(curve, 1.0);
            assert!(a.abs() < 1e-6 && (b - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn smooth_is_equal_power() {
        let (a, b) = gains(CrossfaderCurve::Smooth, 0.5);
        let power = a * a + b * b;
        assert!((power - 1.0).abs() < 1e-6);
    }

    #[test]
    fn dip_is_quieter_in_the_center() {
        let (a, b) = gains(CrossfaderCurve::Dip, 0.5);
        assert!(a * a + b * b < 0.5);
    }

    #[test]
    fn scratch_is_linear() {
        let (a, b) = gains(CrossfaderCurve::Scratch, 0.25);
        assert!((a - 0.75).abs() < 1e-6);
        assert!((b - 0.25).abs() < 1e-6);
    }
}
