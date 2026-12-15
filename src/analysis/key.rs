//! Estimation de tonalité par chromagramme et profils de Krumhansl-Schmuckler.

use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;

const FFT_SIZE: usize = 4096;
const HOP_SIZE: usize = 2048;

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

const MAJOR_PROFILE: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];

const MINOR_PROFILE: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Mode majeur ou mineur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Mode majeur.
    Major,
    /// Mode mineur.
    Minor,
}

/// Tonalité estimée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicalKey {
    /// Tonique, de `0` (C) à `11` (B).
    pub tonic: u8,
    /// Mode de la tonalité.
    pub mode: Mode,
}

impl MusicalKey {
    /// Notation standard, par exemple `C major` ou `A minor`.
    pub fn name(self) -> String {
        let mode = match self.mode {
            Mode::Major => "major",
            Mode::Minor => "minor",
        };
        format!("{} {}", NOTE_NAMES[self.tonic as usize % 12], mode)
    }

    /// Notation Camelot, par exemple `8B` pour C major et `8A` pour A minor.
    pub fn camelot(self) -> String {
        let tonic = self.tonic as usize % 12;
        let number = match self.mode {
            Mode::Major => [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1][tonic],
            Mode::Minor => [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10][tonic],
        };
        let letter = match self.mode {
            Mode::Major => 'B',
            Mode::Minor => 'A',
        };
        format!("{number}{letter}")
    }
}

/// Calcule un chromagramme normalisé de 12 classes de hauteur.
pub fn chromagram(samples: &[f32], sample_rate: u32) -> [f32; 12] {
    let mut chroma = [0.0_f32; 12];
    if samples.len() < FFT_SIZE || sample_rate == 0 {
        return chroma;
    }
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let mut buffer = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
    let bin_hz = sample_rate as f32 / FFT_SIZE as f32;
    let first_bin = (50.0 / bin_hz).ceil() as usize;
    let last_bin = ((5_000.0 / bin_hz).floor() as usize).min(FFT_SIZE / 2 - 1);
    let frames = (samples.len() - FFT_SIZE) / HOP_SIZE + 1;
    for frame in 0..frames {
        let offset = frame * HOP_SIZE;
        for (index, slot) in buffer.iter_mut().enumerate() {
            let hann =
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / FFT_SIZE as f32).cos();
            *slot = Complex32::new(samples[offset + index] * hann, 0.0);
        }
        fft.process(&mut buffer);
        for (value, bin) in buffer[first_bin..=last_bin]
            .iter()
            .zip(first_bin..=last_bin)
        {
            let midi = 69.0 + 12.0 * ((bin as f32 * bin_hz) / 440.0).log2();
            let pitch_class = (midi.round() as i32).rem_euclid(12) as usize;
            chroma[pitch_class] += value.norm_sqr();
        }
    }
    let maximum = chroma.iter().copied().fold(0.0_f32, f32::max);
    if maximum > 0.0 {
        for value in &mut chroma {
            *value /= maximum;
        }
    }
    chroma
}

/// Estime la tonalité à partir d'un chromagramme.
pub fn estimate_key(chroma: &[f32; 12]) -> Option<MusicalKey> {
    let total: f32 = chroma.iter().sum();
    if total <= f32::EPSILON {
        return None;
    }
    let mut best: Option<(f32, MusicalKey)> = None;
    for tonic in 0..12 {
        for mode in [Mode::Major, Mode::Minor] {
            let profile = match mode {
                Mode::Major => &MAJOR_PROFILE,
                Mode::Minor => &MINOR_PROFILE,
            };
            let mut rotated = [0.0_f32; 12];
            for (index, &value) in profile.iter().enumerate() {
                rotated[(tonic + index) % 12] = value;
            }
            let score = correlation(chroma, &rotated);
            if best.is_none_or(|(best_score, _)| score > best_score) {
                best = Some((
                    score,
                    MusicalKey {
                        tonic: tonic as u8,
                        mode,
                    },
                ));
            }
        }
    }
    best.map(|(_, key)| key)
}

fn correlation(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let mean_a = a.iter().sum::<f32>() / 12.0;
    let mean_b = b.iter().sum::<f32>() / 12.0;
    let mut numerator = 0.0;
    let mut denom_a = 0.0;
    let mut denom_b = 0.0;
    for index in 0..12 {
        let da = a[index] - mean_a;
        let db = b[index] - mean_b;
        numerator += da * db;
        denom_a += da * da;
        denom_b += db * db;
    }
    let denominator = (denom_a * denom_b).sqrt();
    if denominator <= f32::EPSILON {
        -1.0
    } else {
        numerator / denominator
    }
}

/// Estime la tonalité d'un signal mono.
pub fn analyze_key(samples: &[f32], sample_rate: u32) -> Option<MusicalKey> {
    estimate_key(&chromagram(samples, sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn chord(frequencies: &[f32], sample_rate: u32, seconds: f32) -> Vec<f32> {
        let len = (sample_rate as f32 * seconds) as usize;
        (0..len)
            .map(|index| {
                frequencies
                    .iter()
                    .map(|&frequency| {
                        (2.0 * PI * frequency * index as f32 / sample_rate as f32).sin()
                    })
                    .sum::<f32>()
                    / frequencies.len() as f32
            })
            .collect()
    }

    #[test]
    fn detects_c_major_chord() {
        let samples = chord(&[261.63, 329.63, 392.00], 48_000, 4.0);
        let key = analyze_key(&samples, 48_000).expect("key");
        assert_eq!(
            key,
            MusicalKey {
                tonic: 0,
                mode: Mode::Major
            },
            "{}",
            key.name()
        );
    }

    #[test]
    fn detects_a_minor_chord() {
        let samples = chord(&[220.00, 261.63, 329.63], 48_000, 4.0);
        let key = analyze_key(&samples, 48_000).expect("key");
        assert_eq!(
            key,
            MusicalKey {
                tonic: 9,
                mode: Mode::Minor
            },
            "{}",
            key.name()
        );
    }

    #[test]
    fn camelot_notation_matches_standard() {
        assert_eq!(
            MusicalKey {
                tonic: 0,
                mode: Mode::Major
            }
            .camelot(),
            "8B"
        );
        assert_eq!(
            MusicalKey {
                tonic: 9,
                mode: Mode::Minor
            }
            .camelot(),
            "8A"
        );
    }
}
