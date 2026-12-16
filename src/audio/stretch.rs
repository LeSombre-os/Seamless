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
const OUTPUT_RING_SAMPLES: usize = 32_768;
const FADE_FRAMES: usize = 240;
const SCRATCH_HISTORY_SECONDS: usize = 3;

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

fn run(
    mut source: Consumer<f32>,
    mut output: Producer<f32>,
    sample_rate: u32,
    control: &PlaybackControl,
    stop: &AtomicBool,
) {
    let mut stretch = Stretch::preset_default(2, sample_rate.max(1));
    let mut input = vec![0.0_f32; MAX_INPUT_FRAMES * 2];
    let mut block = vec![0.0_f32; OUTPUT_FRAMES * 2];
    let mut history = ScratchHistory::new(sample_rate.max(1) as usize * SCRATCH_HISTORY_SECONDS);
    let mut position = 0_u64;
    let mut last_output = [0.0_f32; 2];
    let mut scratching = false;
    let mut scratch_fade = 0_usize;
    let mut resume_fade = FADE_FRAMES;
    while !stop.load(Ordering::Relaxed) && !output.is_abandoned() {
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
            let target = (position as i64 + control.scratch_offset()).max(0) as u64;
            position = target;
            control.publish_position(position);
            control.request_seek(position);
            history.clear();
            stretch.reset();
            resume_fade = 0;
        }
        let rate = control.target_rate().clamp(0.5, 2.0);
        let input_frames = ((OUTPUT_FRAMES as f32 * rate) as usize).clamp(64, MAX_INPUT_FRAMES);
        let transpose = if control.key_lock() { 1.0 } else { rate };
        stretch.set_transpose_factor(transpose, None);
        if !read_frames(&mut source, &mut input[..input_frames * 2], stop) {
            break;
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
        control.publish_position(position);
        control.publish_rate(rate);
    }
}

fn read_frames(consumer: &mut Consumer<f32>, buffer: &mut [f32], stop: &AtomicBool) -> bool {
    let needed = buffer.len();
    loop {
        if stop.load(Ordering::Relaxed) || consumer.is_abandoned() {
            return false;
        }
        if consumer.slots() >= needed {
            for sample in buffer.iter_mut() {
                *sample = consumer.pop().unwrap_or(0.0);
            }
            return true;
        }
        thread::park_timeout(Duration::from_millis(1));
    }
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
