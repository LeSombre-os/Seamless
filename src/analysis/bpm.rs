//! Estimation du tempo par flux spectral et autocorrélation.

use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;

const FFT_SIZE: usize = 1024;
const HOP_SIZE: usize = 512;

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
    }
}
