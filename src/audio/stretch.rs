//! Worker de time-stretch hors callback, basé sur Signalsmith Stretch.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};
use signalsmith_stretch::Stretch;

use crate::deck::PlaybackControl;

use super::scratch::ScratchHistory;

const OUTPUT_FRAMES: usize = 512;
const MAX_INPUT_FRAMES: usize = 1_024;
const OUTPUT_RING_SAMPLES: usize = 8_192;
const FADE_FRAMES: usize = 240;
const SCRATCH_HISTORY_SECONDS: usize = 3;

/// Rampe de vitesse pour le démarrage et le freinage.
#[derive(Debug)]
struct RateRamp {
    speed: f32,
    started: bool,
    braking: bool,
    start_total: usize,
    start_remaining: usize,
    brake_remaining: usize,
    brake_step: f32,
}

impl RateRamp {
    fn new() -> Self {
        Self {
            speed: 0.0,
            started: false,
            braking: false,
            start_total: 1,
            start_remaining: 0,
            brake_remaining: 0,
            brake_step: 0.0,
        }
    }

    fn update(
        &mut self,
        target: f32,
        start_ms: u32,
        brake_ms: u32,
        braking: bool,
        frames: usize,
        sample_rate: u32,
    ) -> f32 {
        let frames_for = |milliseconds: u32| {
            ((milliseconds.max(1) as u64 * sample_rate.max(1) as u64) / 1_000).max(1) as usize
        };
        if !self.started {
            self.started = true;
            self.start_total = frames_for(start_ms);
            self.start_remaining = self.start_total;
        }
        if braking != self.braking {
            self.braking = braking;
            if braking {
                self.brake_remaining = frames_for(brake_ms);
                self.brake_step = self.speed / self.brake_remaining as f32;
            } else {
                self.start_total = frames_for(start_ms);
                self.start_remaining = self.start_total;
            }
        }
        if self.braking {
            if self.brake_remaining > 0 {
                let used = frames.min(self.brake_remaining);
                self.speed = (self.speed - self.brake_step * used as f32).max(0.0);
                self.brake_remaining -= used;
            } else {
                self.speed = 0.0;
            }
        } else if self.start_remaining > 0 {
            let used = frames.min(self.start_remaining);
            let step = target / self.start_total as f32;
            self.speed = (self.speed + step * used as f32).min(target);
            self.start_remaining -= used;
        } else {
            self.speed = target;
        }
        self.speed
    }
}

/// Erreur de démarrage du worker de stretch.
#[derive(Debug)]
pub enum StretchError {
    /// Le thread n'a pas pu être créé.
    Io(io::Error),
}

impl std::fmt::Display for StretchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "thread de stretch : {error}"),
        }
    }
}

impl std::error::Error for StretchError {}

impl From<io::Error> for StretchError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Handle du worker de stretch ; l'arrêter hors callback.
pub struct StretchWorker {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl StretchWorker {
    /// Arrête le worker et attend sa fin.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for StretchWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Démarre un worker qui lit `source` et alimente un ring de lecture stéréo.
pub fn spawn(
    source: Consumer<f32>,
    sample_rate: u32,
    control: Arc<PlaybackControl>,
) -> Result<(Consumer<f32>, StretchWorker), StretchError> {
    control.set_seek_preroll(preset_preroll_frames(sample_rate) as u64);
    let (producer, consumer) = RingBuffer::new(OUTPUT_RING_SAMPLES);
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name("seamless-stretch".to_string())
        .spawn(move || run(source, producer, sample_rate, &control, &thread_stop))?;
    Ok((
        consumer,
        StretchWorker {
            stop,
            join: Some(join),
        },
    ))
}

/// Pré-roll d'un bloc plus un intervalle Signalsmith (0,12 s + 0,03 s).
fn preset_preroll_frames(sample_rate: u32) -> usize {
    let rate = sample_rate.max(1) as f64;
    (((rate * 0.12).round() as usize) + ((rate * 0.03).round() as usize)).max(1)
}

/// Estime la position source réellement audible en déduisant la latence du ring
/// de sortie et celle du STFT Signalsmith.
fn audible_position_frames(
    position: u64,
    queued_frames: usize,
    input_latency: usize,
    output_latency: usize,
    rate: f32,
) -> u64 {
    let output_delay = ((queued_frames as f32 + output_latency as f32) * rate.max(0.0)).round();
    let output_delay = output_delay.max(0.0) as u64;
    position
        .saturating_sub(input_latency as u64)
        .saturating_sub(output_delay)
}

fn run(
    mut source: Consumer<f32>,
    mut output: Producer<f32>,
    sample_rate: u32,
    control: &PlaybackControl,
    stop: &AtomicBool,
) {
    let mut stretch = Stretch::preset_default(2, sample_rate.max(1));
    control.set_stretch_latency(stretch.input_latency(), stretch.output_latency());
    let mut input = vec![0.0_f32; MAX_INPUT_FRAMES * 2];
    let mut block = vec![0.0_f32; OUTPUT_FRAMES * 2];
    let mut preroll_buffer = vec![0.0_f32; preset_preroll_frames(sample_rate) * 2];
    let mut history = ScratchHistory::new(sample_rate.max(1) as usize * SCRATCH_HISTORY_SECONDS);
    let mut position = 0_u64;
    let mut last_output = [0.0_f32; 2];
    let mut scratching = false;
    let mut scratch_fade = 0_usize;
    let mut resume_fade = FADE_FRAMES;
    let mut ramp = RateRamp::new();
    let mut processed_seek_generation = 0_u64;
    while !stop.load(Ordering::Relaxed) && !output.is_abandoned() {
        if !control.scratch() && control.seek_generation() != processed_seek_generation {
            let seek = if control.seek_handshake() {
                service_seek(&mut source, control, processed_seek_generation, stop)
            } else {
                Some((control.seek_generation(), control.seek_target()))
            };
            let Some((generation, target)) = seek else {
                break;
            };
            processed_seek_generation = generation;
            position = target;
            control.publish_position(position);
            control.publish_audible_position(position);
            if !control.seek_handshake() {
                control.acknowledge_seek_drain(generation);
            }
            history.clear();
            stretch.reset();
            resume_fade = 0;
            let preroll_frames = usize::try_from(target.min(control.seek_preroll()))
                .unwrap_or(0)
                .min(preroll_buffer.len() / 2);
            if preroll_frames > 0 {
                let samples = &mut preroll_buffer[..preroll_frames * 2];
                match read_frames(
                    &mut source,
                    samples,
                    stop,
                    control,
                    processed_seek_generation,
                ) {
                    ReadOutcome::Filled => {
                        for frame in samples.as_chunks::<2>().0 {
                            history.push([frame[0], frame[1]]);
                        }
                        let rate = control.target_rate().clamp(0.5, 2.0) as f64;
                        stretch.seek(&samples[..], rate);
                    }
                    ReadOutcome::SeekPending => continue,
                    ReadOutcome::Stopped => break,
                }
            }
            continue;
        }
        if control.scratch() {
            if !scratching {
                scratching = true;
                scratch_fade = 0;
            }
            let target = history.interpolate(control.scratch_offset() as f32);
            for frame in block.as_chunks_mut::<2>().0 {
                let gain = (scratch_fade as f32 / FADE_FRAMES as f32).min(1.0);
                frame[0] = last_output[0] * (1.0 - gain) + target[0] * gain;
                frame[1] = last_output[1] * (1.0 - gain) + target[1] * gain;
                scratch_fade = scratch_fade.saturating_add(1);
            }
            last_output = [block[block.len() - 2], block[block.len() - 1]];
            if !write_frames(&mut output, &block, stop) {
                break;
            }
            continue;
        }
        if scratching {
            scratching = false;
            let target = if control.slip() {
                control.slip_target()
            } else {
                (position as i64 + control.scratch_offset()).max(0) as u64
            };
            control.request_seek(target);
            resume_fade = 0;
            continue;
        }
        let target_rate = control.target_rate().clamp(0.5, 2.0);
        let speed = ramp.update(
            target_rate,
            control.start_ms(),
            control.brake_ms(),
            control.braking(),
            OUTPUT_FRAMES,
            sample_rate,
        );
        if speed < 0.02 {
            block.fill(0.0);
            last_output = [0.0, 0.0];
            if !write_frames(&mut output, &block, stop) {
                break;
            }
            control.publish_rate(0.0);
            continue;
        }
        let rate = speed;
        let input_frames = ((OUTPUT_FRAMES as f32 * rate) as usize).clamp(64, MAX_INPUT_FRAMES);
        let transpose = if control.key_lock() { 1.0 } else { rate };
        stretch.set_transpose_factor(transpose, None);
        match read_frames(
            &mut source,
            &mut input[..input_frames * 2],
            stop,
            control,
            processed_seek_generation,
        ) {
            ReadOutcome::Filled => {}
            ReadOutcome::SeekPending => continue,
            ReadOutcome::Stopped => break,
        }
        for frame in input[..input_frames * 2].as_chunks::<2>().0 {
            history.push([frame[0], frame[1]]);
        }
        stretch.process(&input[..input_frames * 2], &mut block);
        if resume_fade < FADE_FRAMES {
            for frame in block.as_chunks_mut::<2>().0 {
                let gain = (resume_fade as f32 / FADE_FRAMES as f32).min(1.0);
                frame[0] = last_output[0] * (1.0 - gain) + frame[0] * gain;
                frame[1] = last_output[1] * (1.0 - gain) + frame[1] * gain;
                resume_fade = resume_fade.saturating_add(1);
            }
        }
        last_output = [block[block.len() - 2], block[block.len() - 1]];
        if !write_frames(&mut output, &block, stop) {
            break;
        }
        position = position.saturating_add(input_frames as u64);
        let queued_frames = OUTPUT_RING_SAMPLES.saturating_sub(output.slots()) / 2;
        control.publish_position(position);
        control.publish_audible_position(audible_position_frames(
            position,
            queued_frames,
            stretch.input_latency(),
            stretch.output_latency(),
            rate,
        ));
        control.publish_rate(rate);
        if let Some((loop_start, loop_end)) = control.loop_range() {
            if position >= loop_end {
                control.request_seek(loop_start);
            }
        }
    }
}

fn service_seek(
    source: &mut Consumer<f32>,
    control: &PlaybackControl,
    processed: u64,
    stop: &AtomicBool,
) -> Option<(u64, u64)> {
    loop {
        if stop.load(Ordering::Relaxed) || source.is_abandoned() {
            return None;
        }
        // Le décodeur peut être bloqué sur un ring plein avant de traiter le seek.
        while source.pop().is_ok() {}
        let ack = control.seek_ack();
        if ack > processed {
            while source.pop().is_ok() {}
            let target = control.seek_ack_target();
            control.acknowledge_seek_drain(ack);
            return Some((ack, target));
        }
        thread::park_timeout(Duration::from_millis(1));
    }
}

enum ReadOutcome {
    Filled,
    SeekPending,
    Stopped,
}

fn read_frames(
    consumer: &mut Consumer<f32>,
    buffer: &mut [f32],
    stop: &AtomicBool,
    control: &PlaybackControl,
    processed_seek_generation: u64,
) -> ReadOutcome {
    let mut filled = 0;
    while filled < buffer.len() {
        if stop.load(Ordering::Relaxed) || consumer.is_abandoned() {
            return ReadOutcome::Stopped;
        }
        if !control.scratch() && control.seek_generation() != processed_seek_generation {
            return ReadOutcome::SeekPending;
        }
        let available = consumer.slots().min(buffer.len() - filled);
        for sample in &mut buffer[filled..filled + available] {
            *sample = consumer.pop().unwrap_or(0.0);
        }
        filled += available;
        if filled < buffer.len() {
            thread::park_timeout(Duration::from_millis(1));
        }
    }
    ReadOutcome::Filled
}

fn write_frames(producer: &mut Producer<f32>, samples: &[f32], stop: &AtomicBool) -> bool {
    let mut index = 0;
    while index + 1 < samples.len() {
        loop {
            if stop.load(Ordering::Relaxed) || producer.is_abandoned() {
                return false;
            }
            if producer.slots() >= 2 {
                let _ = producer.push(samples[index]);
                let _ = producer.push(samples[index + 1]);
                break;
            }
            thread::park_timeout(Duration::from_millis(1));
        }
        index += 2;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frequency: f32, sample_rate: u32, seconds: f32) -> Vec<f32> {
        let frames = (sample_rate as f32 * seconds) as usize;
        let mut samples = Vec::with_capacity(frames * 2);
        for frame in 0..frames {
            let value =
                (2.0 * std::f32::consts::PI * frequency * frame as f32 / sample_rate as f32).sin()
                    * 0.5;
            samples.push(value);
            samples.push(value);
        }
        samples
    }

    fn dominant_frequency(samples: &[f32], sample_rate: u32) -> f32 {
        let fft_size = 65_536;
        let mut planner = rustfft::FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(fft_size);
        let mut buffer: Vec<rustfft::num_complex::Complex32> = samples
            .iter()
            .take(fft_size)
            .enumerate()
            .map(|(index, sample)| {
                let window =
                    0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / fft_size as f32).cos();
                rustfft::num_complex::Complex32::new(sample * window, 0.0)
            })
            .collect();
        buffer.resize(fft_size, rustfft::num_complex::Complex32::new(0.0, 0.0));
        fft.process(&mut buffer);
        let peak = (1..fft_size / 2)
            .max_by(|left, right| {
                buffer[*left]
                    .norm()
                    .partial_cmp(&buffer[*right].norm())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(1);
        let left = buffer[peak - 1].norm();
        let center = buffer[peak].norm();
        let right = buffer[(peak + 1).min(fft_size - 1)].norm();
        let denominator = left - 2.0 * center + right;
        let offset = if denominator.abs() > 1e-9 {
            0.5 * (left - right) / denominator
        } else {
            0.0
        };
        (peak as f32 + offset) * sample_rate as f32 / fft_size as f32
    }

    fn run_stretch(pitch_semitones: f32, key_lock: bool) -> Vec<f32> {
        let source = tone(440.0, 48_000, 3.0);
        let (mut producer, consumer) = RingBuffer::new(524_288);
        for sample in &source {
            producer.push(*sample).expect("source");
        }
        let control = Arc::new(PlaybackControl::new());
        control.set_pitch_semitones(pitch_semitones);
        control.set_key_lock(key_lock);
        let (mut output, worker) = spawn(consumer, 48_000, Arc::clone(&control)).expect("spawn");
        let mut collected = Vec::new();
        while collected.len() < 48_000 * 2 {
            if let Ok(sample) = output.pop() {
                collected.push(sample);
            } else {
                thread::yield_now();
            }
        }
        worker.stop();
        collected
    }

    fn collect(output: &mut Consumer<f32>, frames: usize) -> Vec<f32> {
        let mut collected = Vec::with_capacity(frames * 2);
        while collected.len() < frames * 2 {
            if let Ok(sample) = output.pop() {
                collected.push(sample);
            } else {
                thread::yield_now();
            }
        }
        collected
    }

    #[test]
    fn worker_publishes_audible_position_behind_source() {
        let source = tone(440.0, 48_000, 3.0);
        let (mut producer, consumer) = RingBuffer::new(524_288);
        for sample in &source {
            producer.push(*sample).expect("source");
        }
        let control = Arc::new(PlaybackControl::new());
        let (mut output, worker) = spawn(consumer, 48_000, Arc::clone(&control)).expect("spawn");
        let _ = collect(&mut output, 24_000);
        let source_position = control.position_frames();
        let audible_position = control.audible_position_frames();
        worker.stop();
        assert!(source_position > 0, "position source = {source_position}");
        assert!(
            audible_position > 0,
            "position audible = {audible_position}"
        );
        assert!(
            audible_position < source_position,
            "audible {audible_position} doit retarder sur source {source_position}"
        );
    }

    #[test]
    fn rate_ramp_starts_and_brakes_in_configured_time() {
        let mut ramp = RateRamp::new();
        let mut speed = 0.0;
        for _ in 0..5 {
            speed = ramp.update(1.0, 50, 250, false, 480, 48_000);
        }
        assert!((speed - 1.0).abs() < 1e-5, "vitesse après start = {speed}");
        let mut elapsed = 0;
        loop {
            speed = ramp.update(1.0, 50, 250, true, 480, 48_000);
            elapsed += 480;
            if speed <= 0.0 || elapsed > 12_000 {
                break;
            }
        }
        assert!(speed <= 0.0, "vitesse après brake = {speed}");
        assert!(
            (elapsed as i64 - 12_000).abs() <= 480,
            "durée de brake = {elapsed}"
        );
    }

    #[test]
    fn audible_position_deducts_ring_and_stretch_latency() {
        assert_eq!(
            audible_position_frames(48_000, 1_000, 2_000, 500, 1.0),
            44_500
        );
        assert_eq!(
            audible_position_frames(48_000, 1_000, 2_000, 500, 0.5),
            45_250
        );
        assert_eq!(
            audible_position_frames(48_000, 1_000, 2_000, 500, 2.0),
            43_000
        );
        assert_eq!(audible_position_frames(100, 1_000, 2_000, 500, 1.0), 0);
    }

    fn high_frequency_ratio(window: &[f32], sample_rate: u32) -> f32 {
        let length = window.len();
        let mut planner = rustfft::FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(length);
        let mut buffer: Vec<rustfft::num_complex::Complex32> = window
            .iter()
            .enumerate()
            .map(|(index, sample)| {
                let hann =
                    0.5 - 0.5 * (2.0 * std::f32::consts::PI * index as f32 / length as f32).cos();
                rustfft::num_complex::Complex32::new(sample * hann, 0.0)
            })
            .collect();
        fft.process(&mut buffer);
        let first_high = (2_000 * length).div_ceil(sample_rate as usize);
        let mut total = 0.0_f32;
        let mut high = 0.0_f32;
        for (bin, value) in buffer.iter().enumerate().take(length / 2).skip(1) {
            let energy = value.norm_sqr();
            total += energy;
            if bin >= first_high {
                high += energy;
            }
        }
        if total > 1e-12 {
            high / total
        } else {
            0.0
        }
    }

    #[test]
    fn scratch_transition_has_no_large_jump() {
        let source = tone(440.0, 48_000, 4.0);
        let (mut producer, consumer) = RingBuffer::new(524_288);
        for sample in &source {
            producer.push(*sample).expect("source");
        }
        let control = Arc::new(PlaybackControl::new());
        let (mut output, worker) = spawn(consumer, 48_000, Arc::clone(&control)).expect("spawn");
        let mut samples = collect(&mut output, 24_000);
        control.set_scratch(true);
        control.set_scratch_offset(-4_800);
        samples.extend(collect(&mut output, 12_000));
        control.set_scratch(false);
        control.set_scratch_offset(-4_800);
        samples.extend(collect(&mut output, 24_000));
        worker.stop();
        let mono: Vec<f32> = samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|frame| frame[0])
            .collect();
        let maximum = mono
            .windows(2)
            .map(|window| (window[1] - window[0]).abs())
            .fold(0.0_f32, f32::max);
        assert!(maximum < 0.6, "saut de {maximum}");
        let (spectral, index) = mono[16_384..]
            .windows(2_048)
            .step_by(256)
            .enumerate()
            .map(|(index, window)| (high_frequency_ratio(window, 48_000), 16_384 + index * 256))
            .max_by(|left, right| left.0.total_cmp(&right.0))
            .unwrap_or((0.0, 0));
        assert!(
            spectral < 0.01,
            "énergie haute fréquence anormale autour du scratch : {spectral} à l'échantillon {index}"
        );
    }

    #[test]
    fn key_lock_preserves_pitch_when_tempo_changes() {
        let output = run_stretch(1.65, true);
        let mono: Vec<f32> = output
            .as_chunks::<2>()
            .0
            .iter()
            .map(|frame| frame[0])
            .collect();
        let frequency = dominant_frequency(&mono[16_384..], 48_000);
        assert!(
            (frequency - 440.0).abs() < 1.3,
            "fréquence = {frequency} Hz"
        );
    }

    #[test]
    fn key_lock_stays_within_five_cents_at_plus_minus_twenty_percent() {
        for rate in [0.8_f32, 1.2_f32] {
            let semitones = 12.0 * rate.log2();
            let output = run_stretch(semitones, true);
            let mono: Vec<f32> = output
                .as_chunks::<2>()
                .0
                .iter()
                .map(|frame| frame[0])
                .collect();
            let frequency = dominant_frequency(&mono[16_384..], 48_000);
            let cents = 1_200.0 * (frequency / 440.0).log2();
            assert!(
                cents.abs() < 5.0,
                "rate {rate} : fréquence = {frequency} Hz, écart = {cents} cents"
            );
        }
    }

    #[test]
    fn key_lock_off_moves_pitch_with_tempo() {
        let output = run_stretch(1.65, false);
        let mono: Vec<f32> = output
            .as_chunks::<2>()
            .0
            .iter()
            .map(|frame| frame[0])
            .collect();
        let frequency = dominant_frequency(&mono[16_384..], 48_000);
        assert!(
            (frequency - 484.0).abs() < 1.5,
            "fréquence = {frequency} Hz"
        );
    }
}
