//! Réduction d'un signal en pics de waveform colorisés.

use crate::dsp::{Biquad, BiquadCoefficients};

/// Un pic de waveform avec son contenu spectral.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WaveformPeak {
    /// Amplitude globale normalisée.
    pub amplitude: f32,
    /// Énergie basse fréquence normalisée.
    pub low: f32,
    /// Énergie médium normalisée.
    pub mid: f32,
    /// Énergie haute fréquence normalisée.
    pub high: f32,
}

/// Calcule `peak_count` pics normalisés à partir d'un signal mono.
pub fn compute_waveform(samples: &[f32], sample_rate: u32, peak_count: usize) -> Vec<WaveformPeak> {
    let count = peak_count.max(1);
    let mut peaks = vec![WaveformPeak::default(); count];
    if samples.is_empty() || sample_rate == 0 {
        return peaks;
    }
    let mut low_filter = Biquad::new(BiquadCoefficients::lowpass(
        sample_rate as f32,
        250.0,
        0.707,
    ));
    let mut high_filter = Biquad::new(BiquadCoefficients::highpass(
        sample_rate as f32,
        4_000.0,
        0.707,
    ));
    let mut sums = vec![[0.0_f32; 4]; count];
    let mut counters = vec![0_u64; count];
    for (index, &sample) in samples.iter().enumerate() {
        let peak_index = (index * count / samples.len()).min(count - 1);
        let low = low_filter.process(sample);
        let high = high_filter.process(sample);
        let mid = sample - low - high;
        sums[peak_index][0] += sample * sample;
        sums[peak_index][1] += low * low;
        sums[peak_index][2] += mid * mid;
        sums[peak_index][3] += high * high;
        counters[peak_index] += 1;
    }
    let mut maximum = [0.0_f32; 4];
    for index in 0..count {
        let divisor = counters[index].max(1) as f32;
        for band in 0..4 {
            sums[index][band] = (sums[index][band] / divisor).sqrt();
            maximum[band] = maximum[band].max(sums[index][band]);
        }
    }
    for index in 0..count {
        let normalize = |band: usize| {
            if maximum[band] > f32::EPSILON {
                (sums[index][band] / maximum[band]).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        peaks[index] = WaveformPeak {
            amplitude: normalize(0),
            low: normalize(1),
            mid: normalize(2),
            high: normalize(3),
        };
    }
    peaks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_signal_produces_zeros() {
        let peaks = compute_waveform(&[], 48_000, 64);
        assert_eq!(peaks.len(), 64);
        assert!(peaks.iter().all(|peak| peak.amplitude == 0.0));
    }

    #[test]
    fn impulse_is_located_in_the_right_peak() {
        let mut samples = vec![0.0_f32; 10_000];
        samples[5_000] = 1.0;
        let peaks = compute_waveform(&samples, 48_000, 10);
        assert_eq!(peaks.len(), 10);
        let loudest = peaks
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.amplitude.total_cmp(&b.1.amplitude))
            .expect("peak")
            .0;
        assert_eq!(loudest, 5);
    }

    #[test]
    fn values_are_normalized() {
        let samples: Vec<f32> = (0..48_000)
            .map(|index| (index as f32 * 0.05).sin())
            .collect();
        let peaks = compute_waveform(&samples, 48_000, 128);
        assert!(peaks
            .iter()
            .all(|peak| (0.0..=1.0).contains(&peak.amplitude)));
    }
}
