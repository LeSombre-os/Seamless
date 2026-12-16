//! Analyse offline : tempo, tonalité, énergie, beatgrid et waveform.

pub mod beatgrid;
pub mod bpm;
pub mod key;
pub mod stream;
pub mod waveform;

pub use beatgrid::{bpm_from_taps, BeatAnchor, BeatGrid};
pub use bpm::{bpm_from_onset, estimate_bpm, first_beat_seconds, onset_envelope};
pub use key::{analyze_key, chromagram, estimate_key, Mode, MusicalKey};
pub use stream::StreamingAnalyzer;
pub use waveform::{compute_waveform, WaveformPeak};

/// Résultat complet d'une analyse de morceau.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisResult {
    /// Tempo estimé en BPM.
    pub bpm: Option<f32>,
    /// Position estimée du premier temps en secondes.
    pub first_beat_seconds: Option<f64>,
    /// Tonalité estimée.
    pub key: Option<MusicalKey>,
    /// Énergie normalisée de 0 à 100.
    pub energy: u8,
    /// Beatgrid initiale en secondes.
    pub beatgrid: Vec<f64>,
    /// Pics de waveform.
    pub waveform: Vec<WaveformPeak>,
    /// Durée du signal en secondes.
    pub duration_seconds: f64,
}

/// Analyse un signal mono.
pub fn analyze_mono(samples: &[f32], sample_rate: u32) -> AnalysisResult {
    if samples.is_empty() || sample_rate == 0 {
        return AnalysisResult {
            bpm: None,
            first_beat_seconds: None,
            key: None,
            energy: 0,
            beatgrid: Vec::new(),
            waveform: Vec::new(),
            duration_seconds: 0.0,
        };
    }
    let hop_seconds = bpm::HOP_SIZE as f32 / sample_rate as f32;
    let onset = onset_envelope(samples, sample_rate);
    let bpm = bpm_from_onset(&onset, hop_seconds);
    let first_beat_seconds =
        bpm.and_then(|tempo| bpm::first_beat_seconds(&onset, tempo, hop_seconds));
    let key = analyze_key(samples, sample_rate);
    let energy = energy_level(samples);
    let beatgrid = bpm.map_or_else(Vec::new, |tempo| {
        let interval = 60.0 / tempo as f64;
        let start = first_beat_seconds.unwrap_or(0.0);
        (0..256)
            .map(|index| start + index as f64 * interval)
            .collect()
    });
    AnalysisResult {
        bpm,
        first_beat_seconds,
        key,
        energy,
        beatgrid,
        waveform: compute_waveform(samples, sample_rate, 2048),
        duration_seconds: samples.len() as f64 / sample_rate as f64,
    }
}

/// Convertit un signal stéréo entrelacé en mono.
pub fn downmix_interleaved(samples: &[f32]) -> Vec<f32> {
    samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| (frame[0] + frame[1]) * 0.5)
        .collect()
}

/// Énergie RMS convertie sur une échelle de 0 à 100 (plage -60 à 0 dBFS).
pub fn energy_level(samples: &[f32]) -> u8 {
    if samples.is_empty() {
        return 0;
    }
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
    if rms <= 1e-6 {
        return 0;
    }
    let dbfs = 20.0 * rms.log10();
    (((dbfs + 60.0) / 60.0 * 100.0).clamp(0.0, 100.0)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn silence_is_empty_analysis() {
        let result = analyze_mono(&[], 48_000);
        assert_eq!(result.energy, 0);
        assert!(result.waveform.is_empty());
        assert!(result.first_beat_seconds.is_none());
    }

    #[test]
    fn energy_scales_with_level() {
        let quiet: Vec<f32> = (0..48_000)
            .map(|index| 0.01 * (2.0 * PI * 440.0 * index as f32 / 48_000.0).sin())
            .collect();
        let loud: Vec<f32> = quiet.iter().map(|sample| sample * 10.0).collect();
        assert!(energy_level(&loud) > energy_level(&quiet));
    }

    #[test]
    fn beatgrid_follows_tempo() {
        let mut samples = vec![0.0_f32; 48_000 * 8];
        let interval = (60.0 / 120.0 * 48_000.0) as usize;
        let mut index = 0;
        while index < samples.len() {
            samples[index] = 1.0;
            index += interval;
        }
        let result = analyze_mono(&samples, 48_000);
        let bpm = result.bpm.expect("bpm");
        assert!((bpm - 120.0).abs() < 0.5);
        assert!((result.beatgrid[1] - 0.5).abs() < 0.01);
        assert!(result.first_beat_seconds.is_some());
    }

    #[test]
    fn beatgrid_starts_on_shifted_first_beat() {
        let offset = (0.2 * 48_000.0) as usize;
        let mut samples = vec![0.0_f32; 48_000 * 8];
        let interval = (60.0 / 120.0 * 48_000.0) as usize;
        let mut index = offset;
        while index < samples.len() {
            samples[index] = 1.0;
            index += interval;
        }
        let result = analyze_mono(&samples, 48_000);
        let first = result.first_beat_seconds.expect("premier temps");
        assert!((first - 0.2).abs() < 0.04, "premier temps = {first}");
        assert!((result.beatgrid[0] - first).abs() < 1e-9);
        assert!((result.beatgrid[1] - first - 0.5).abs() < 0.02);
    }
}
