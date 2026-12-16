//! Estimation du tempo par flux spectral et autocorrélation.

use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;

const FFT_SIZE: usize = 1024;
pub(crate) const HOP_SIZE: usize = 512;

/// Calcule un enveloppe d'attaques normalisée à partir d'un signal mono.
pub fn onset_envelope(samples: &[f32], sample_rate: u32) -> Vec<f32> {
    if samples.len() < FFT_SIZE {
        return Vec::new();
    }
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FFT_SIZE);
    let mut window = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
    let mut previous = vec![0.0_f32; FFT_SIZE / 2];
    let mut envelope = Vec::new();
    let frames = (samples.len() - FFT_SIZE) / HOP_SIZE + 1;
    for frame in 0..frames {
        let offset = frame * HOP_SIZE;
        for (index, slot) in window.iter_mut().enumerate() {
            let hann =
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / FFT_SIZE as f32).cos();
            *slot = Complex32::new(samples[offset + index] * hann, 0.0);
        }
        fft.process(&mut window);
        let mut flux = 0.0;
        for bin in 0..FFT_SIZE / 2 {
            let magnitude = window[bin].norm();
            let difference = magnitude - previous[bin];
            if difference > 0.0 {
                flux += difference;
            }
            previous[bin] = magnitude;
        }
        envelope.push(flux);
    }
    let maximum = envelope.iter().copied().fold(0.0_f32, f32::max);
    if maximum > 0.0 {
        for value in &mut envelope {
            *value /= maximum;
        }
    }
    let _ = sample_rate;
    envelope
}

/// Estime le BPM à partir d'un enveloppe d'attaques.
pub fn bpm_from_onset(onset: &[f32], hop_seconds: f32) -> Option<f32> {
    if onset.len() < 8 || hop_seconds <= 0.0 {
        return None;
    }
    let min_lag = (60.0 / (200.0 * hop_seconds)).floor().max(1.0) as usize;
    let max_lag = (60.0 / (60.0 * hop_seconds)).ceil() as usize;
    if max_lag >= onset.len() {
        return None;
    }
    let mean = onset.iter().sum::<f32>() / onset.len() as f32;
    let mut correlations = vec![0.0_f32; max_lag + 2];
    for lag in min_lag..=max_lag {
        let mut sum = 0.0;
        for index in lag..onset.len() {
            sum += (onset[index] - mean) * (onset[index - lag] - mean);
        }
        correlations[lag] = sum / (onset.len() - lag) as f32;
    }
    let mut best_lag = min_lag;
    let mut best = correlations[min_lag];
    for (lag, &value) in correlations
        .iter()
        .enumerate()
        .take(max_lag + 1)
        .skip(min_lag + 1)
    {
        if value > best {
            best = value;
            best_lag = lag;
        }
    }
    if best <= 0.0 {
        return None;
    }
    let left = correlations[best_lag.saturating_sub(1)];
    let center = correlations[best_lag];
    let right = correlations[(best_lag + 1).min(correlations.len() - 1)];
    let denominator = left - 2.0 * center + right;
    let shift = if denominator.abs() > f32::EPSILON {
        0.5 * (left - right) / denominator
    } else {
        0.0
    };
    let refined_lag = best_lag as f32 + shift.clamp(-0.5, 0.5);
    if refined_lag <= 0.0 {
        return None;
    }
    Some(60.0 / (refined_lag * hop_seconds))
}

/// Estime la position du premier temps alignee sur la grille du tempo.
///
/// L'enveloppe d'attaques est repliee sur la periode du beat pour trouver la
/// phase la plus energetique, ramenee dans la premiere periode.
pub fn first_beat_seconds(onset: &[f32], bpm: f32, hop_seconds: f32) -> Option<f64> {
    if onset.is_empty()
        || !bpm.is_finite()
        || bpm <= 0.0
        || !hop_seconds.is_finite()
        || hop_seconds <= 0.0
    {
        return None;
    }
    let maximum = onset.iter().copied().fold(0.0_f32, f32::max);
    if maximum <= 1e-6 {
        return None;
    }
    let period_frames = 60.0 / (bpm as f64 * hop_seconds as f64);
    if !period_frames.is_finite() || period_frames < 1.0 {
        return None;
    }
    let substeps = 4;
    let candidates = (period_frames * substeps as f64).ceil().max(1.0) as usize;
    let sample_at = |frame: f64| -> f32 {
        if frame < 0.0 || frame > (onset.len() - 1) as f64 {
            return 0.0;
        }
        let low = frame.floor() as usize;
        let high = (low + 1).min(onset.len() - 1);
        let fraction = (frame - low as f64) as f32;
        onset[low] * (1.0 - fraction) + onset[high] * fraction
    };
    let mut best_phase = 0.0_f64;
    let mut best_score = -1.0_f64;
    for candidate in 0..candidates {
        let phase = candidate as f64 / substeps as f64;
        let mut score = 0.0_f64;
        let mut count = 0_usize;
        let mut frame = phase;
        while frame <= (onset.len() - 1) as f64 {
            score += sample_at(frame) as f64;
            count += 1;
            frame += period_frames;
        }
        if count == 0 {
            continue;
        }
        let average = score / count as f64;
        if average > best_score {
            best_score = average;
            best_phase = phase;
        }
    }
    if best_score <= 0.0 {
        return None;
    }
    // Un clic exactement a l'echantillon 0 est attenue par la fenetre de Hann :
    // une phase en toute fin de periode correspond en pratique au temps zero.
    if period_frames - best_phase <= 2.0 {
        best_phase = 0.0;
    }
    Some(best_phase * hop_seconds as f64)
}

/// Estime le tempo d'un signal mono.
pub fn estimate_bpm(samples: &[f32], sample_rate: u32) -> Option<f32> {
    let onset = onset_envelope(samples, sample_rate);
    bpm_from_onset(&onset, HOP_SIZE as f32 / sample_rate as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click_track(bpm: f32, sample_rate: u32, seconds: u32) -> Vec<f32> {
        let mut samples = vec![0.0_f32; sample_rate as usize * seconds as usize];
        let interval = (60.0 / bpm * sample_rate as f32) as usize;
        let mut index = 0;
        while index < samples.len() {
            samples[index] = 1.0;
            index += interval;
        }
        samples
    }

    #[test]
    fn detects_128_bpm_click_track() {
        let sample_rate = 48_000;
        let samples = click_track(128.0, sample_rate, 12);
        let bpm = estimate_bpm(&samples, sample_rate).expect("bpm");
        assert!((bpm - 128.0).abs() <= 0.5, "bpm = {bpm}");
    }

    #[test]
    fn detects_90_bpm_click_track() {
        let sample_rate = 44_100;
        let samples = click_track(90.0, sample_rate, 14);
        let bpm = estimate_bpm(&samples, sample_rate).expect("bpm");
        assert!((bpm - 90.0).abs() <= 0.5, "bpm = {bpm}");
    }

    #[test]
    fn silence_has_no_tempo() {
        assert!(estimate_bpm(&vec![0.0; 48_000], 48_000).is_none());
        assert!(first_beat_seconds(&vec![0.0; 64], 120.0, 512.0 / 48_000.0).is_none());
    }

    #[test]
    fn finds_shifted_first_beat() {
        let sample_rate = 48_000;
        let bpm = 120.0_f32;
        let offset = (0.2 * sample_rate as f32) as usize;
        let mut samples = vec![0.0_f32; sample_rate as usize * 8];
        let interval = (60.0 / bpm * sample_rate as f32) as usize;
        let mut index = offset;
        while index < samples.len() {
            samples[index] = 1.0;
            index += interval;
        }
        let onset = onset_envelope(&samples, sample_rate);
        let first = first_beat_seconds(&onset, bpm, HOP_SIZE as f32 / sample_rate as f32)
            .expect("premier temps");
        assert!((first - 0.2).abs() < 0.04, "premier temps = {first}");
    }

    #[test]
    fn click_at_zero_has_first_beat_at_zero() {
        let sample_rate = 48_000;
        let samples = click_track(120.0, sample_rate, 4);
        let onset = onset_envelope(&samples, sample_rate);
        let first = first_beat_seconds(&onset, 120.0, HOP_SIZE as f32 / sample_rate as f32)
            .expect("premier temps");
        assert!(first < 0.04, "premier temps = {first}");
    }
}
