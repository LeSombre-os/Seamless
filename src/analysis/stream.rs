//! Analyse incrémentale pour éviter de charger une piste entière en RAM.

use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;

use super::bpm::{bpm_from_onset, first_beat_seconds};
use super::key::estimate_key;
use super::waveform::WaveformPeak;
use super::AnalysisResult;

const ONSET_FFT: usize = 1024;
const ONSET_HOP: usize = 512;
const KEY_FFT: usize = 4096;
const KEY_HOP: usize = 2048;

/// Accumulateur d'analyse alimenté par blocs mono.
pub struct StreamingAnalyzer {
    sample_rate: u32,
    onset_pending: Vec<f32>,
    onset_previous: Vec<f32>,
    onset: Vec<f32>,
    onset_buffer: Vec<Complex32>,
    onset_fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    key_pending: Vec<f32>,
    chroma: [f32; 12],
    key_buffer: Vec<Complex32>,
    key_fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    low_state: f32,
    high_state: f32,
    low_alpha: f32,
    high_alpha: f32,
    sum_squares: f64,
    sample_count: u64,
    peak: f32,
    band_low: f64,
    band_mid: f64,
    band_high: f64,
    second_samples: usize,
    waveform: Vec<WaveformPeak>,
}

impl StreamingAnalyzer {
    /// Crée un analyseur pour un taux d'échantillonnage donné.
    pub fn new(sample_rate: u32) -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let rate = sample_rate.max(1) as f32;
        Self {
            sample_rate: sample_rate.max(1),
            onset_pending: Vec::with_capacity(ONSET_FFT + ONSET_HOP),
            onset_previous: vec![0.0; ONSET_FFT / 2],
            onset: Vec::new(),
            onset_buffer: vec![Complex32::new(0.0, 0.0); ONSET_FFT],
            onset_fft: planner.plan_fft_forward(ONSET_FFT),
            key_pending: Vec::with_capacity(KEY_FFT + KEY_HOP),
            chroma: [0.0; 12],
            key_buffer: vec![Complex32::new(0.0, 0.0); KEY_FFT],
            key_fft: planner.plan_fft_forward(KEY_FFT),
            low_state: 0.0,
            high_state: 0.0,
            low_alpha: 1.0 - (-2.0 * std::f32::consts::PI * 250.0 / rate).exp(),
            high_alpha: 1.0 - (-2.0 * std::f32::consts::PI * 4_000.0 / rate).exp(),
            sum_squares: 0.0,
            sample_count: 0,
            peak: 0.0,
            band_low: 0.0,
            band_mid: 0.0,
            band_high: 0.0,
            second_samples: 0,
            waveform: Vec::new(),
        }
    }

    /// Ajoute un bloc de signal mono.
    pub fn push(&mut self, samples: &[f32]) {
        for &sample in samples {
            self.sum_squares += (sample as f64) * (sample as f64);
            self.peak = self.peak.max(sample.abs());
            self.low_state += self.low_alpha * (sample - self.low_state);
            self.high_state += self.high_alpha * (sample - self.high_state);
            let low = self.low_state;
            let mid = self.high_state - self.low_state;
            let high = sample - self.high_state;
            self.band_low += (low as f64) * (low as f64);
            self.band_mid += (mid as f64) * (mid as f64);
            self.band_high += (high as f64) * (high as f64);
            self.second_samples += 1;
            if self.second_samples >= self.sample_rate as usize {
                self.flush_waveform_second();
            }
        }
        self.sample_count += samples.len() as u64;
        self.onset_pending.extend_from_slice(samples);
        self.key_pending.extend_from_slice(samples);
        while self.onset_pending.len() >= ONSET_FFT {
            self.process_onset_frame();
            self.onset_pending.drain(..ONSET_HOP);
        }
        while self.key_pending.len() >= KEY_FFT {
            self.process_key_frame();
            self.key_pending.drain(..KEY_HOP);
        }
    }

    /// Termine l'analyse et produit le résultat.
    pub fn finish(mut self) -> AnalysisResult {
        if self.second_samples > 0 {
            self.flush_waveform_second();
        }
        let duration = self.sample_count as f64 / self.sample_rate as f64;
        let hop_seconds = ONSET_HOP as f32 / self.sample_rate as f32;
        let bpm = bpm_from_onset(&self.onset, hop_seconds);
        let first_beat_seconds =
            bpm.and_then(|tempo| first_beat_seconds(&self.onset, tempo, hop_seconds));
        let key = estimate_key(&self.chroma);
        let energy = if self.sample_count == 0 {
            0
        } else {
            let rms = (self.sum_squares / self.sample_count as f64).sqrt() as f32;
            if rms <= 1e-6 {
                0
            } else {
                let dbfs = 20.0 * rms.log10();
                (((dbfs + 60.0) / 60.0 * 100.0).clamp(0.0, 100.0)) as u8
            }
        };
        let beatgrid = bpm.map_or_else(Vec::new, |tempo| {
            let interval = 60.0 / tempo as f64;
            let start = first_beat_seconds.unwrap_or(0.0);
            let count = ((duration / interval).floor() as usize + 1).min(4_096);
            (0..count)
                .map(|index| start + index as f64 * interval)
                .collect()
        });
        let max_amplitude = self
            .waveform
            .iter()
            .map(|peak| peak.amplitude)
            .fold(0.0_f32, f32::max);
        let max_low = self
            .waveform
            .iter()
            .map(|peak| peak.low)
            .fold(0.0_f32, f32::max);
        let max_mid = self
            .waveform
            .iter()
            .map(|peak| peak.mid)
            .fold(0.0_f32, f32::max);
        let max_high = self
            .waveform
            .iter()
            .map(|peak| peak.high)
            .fold(0.0_f32, f32::max);
        for peak in &mut self.waveform {
            peak.amplitude = normalize(peak.amplitude, max_amplitude);
            peak.low = normalize(peak.low, max_low);
            peak.mid = normalize(peak.mid, max_mid);
            peak.high = normalize(peak.high, max_high);
        }
        AnalysisResult {
            bpm,
            first_beat_seconds,
            key,
            energy,
            beatgrid,
            waveform: self.waveform,
            duration_seconds: duration,
        }
    }

    fn process_onset_frame(&mut self) {
        for (index, slot) in self.onset_buffer.iter_mut().enumerate() {
            let hann =
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / ONSET_FFT as f32).cos();
            *slot = Complex32::new(self.onset_pending[index] * hann, 0.0);
        }
        self.onset_fft.process(&mut self.onset_buffer);
        let mut flux = 0.0;
        for bin in 0..ONSET_FFT / 2 {
            let magnitude = self.onset_buffer[bin].norm();
            let difference = magnitude - self.onset_previous[bin];
            if difference > 0.0 {
                flux += difference;
            }
            self.onset_previous[bin] = magnitude;
        }
        self.onset.push(flux);
    }

    fn process_key_frame(&mut self) {
        let bin_hz = self.sample_rate as f32 / KEY_FFT as f32;
        let first_bin = (50.0 / bin_hz).ceil() as usize;
        let last_bin = ((5_000.0 / bin_hz).floor() as usize).min(KEY_FFT / 2 - 1);
        for (index, slot) in self.key_buffer.iter_mut().enumerate() {
            let hann =
                0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / KEY_FFT as f32).cos();
            *slot = Complex32::new(self.key_pending[index] * hann, 0.0);
        }
        self.key_fft.process(&mut self.key_buffer);
        for (value, bin) in self.key_buffer[first_bin..=last_bin]
            .iter()
            .zip(first_bin..=last_bin)
        {
            let midi = 69.0 + 12.0 * ((bin as f32 * bin_hz) / 440.0).log2();
            let pitch_class = (midi.round() as i32).rem_euclid(12) as usize;
            self.chroma[pitch_class] += value.norm_sqr();
        }
    }

    fn flush_waveform_second(&mut self) {
        let count = self.second_samples.max(1) as f64;
        self.waveform.push(WaveformPeak {
            amplitude: self.peak,
            low: (self.band_low / count).sqrt() as f32,
            mid: (self.band_mid / count).sqrt() as f32,
            high: (self.band_high / count).sqrt() as f32,
        });
        self.peak = 0.0;
        self.band_low = 0.0;
        self.band_mid = 0.0;
        self.band_high = 0.0;
        self.second_samples = 0;
    }
}

fn normalize(value: f32, maximum: f32) -> f32 {
    if maximum > 0.0 {
        (value / maximum).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicks(bpm: f32, sample_rate: u32, seconds: u32) -> Vec<f32> {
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
    fn streaming_analysis_detects_bpm_without_full_buffer() {
        let samples = clicks(128.0, 48_000, 12);
        let mut analyzer = StreamingAnalyzer::new(48_000);
        for chunk in samples.chunks(1_000) {
            analyzer.push(chunk);
        }
        let result = analyzer.finish();
        let bpm = result.bpm.expect("bpm");
        assert!((bpm - 128.0).abs() <= 0.5, "bpm = {bpm}");
        assert!(result.first_beat_seconds.is_some());
        assert!(result.energy > 0);
        assert!(!result.waveform.is_empty());
        assert!((result.duration_seconds - 12.0).abs() < 0.01);
    }

    #[test]
    fn empty_streaming_analysis_is_empty() {
        let result = StreamingAnalyzer::new(48_000).finish();
        assert!(result.bpm.is_none());
        assert_eq!(result.energy, 0);
        assert!(result.waveform.is_empty());
    }
}
