#![cfg(feature = "audio")]

//! Vérifie le décodage WAV, le rééchantillonnage et l'analyse en streaming.

use std::sync::Arc;
use std::time::{Duration, Instant};

use seamless::audio::decode::{analyze_file, decode_file, spawn_decoder_controlled};
use seamless::deck::PlaybackControl;

fn write_wav(
    path: &std::path::Path,
    channels: u16,
    sample_rate: u32,
    frames: usize,
    click_bpm: Option<f32>,
) {
    let specification = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, specification).expect("création WAV");
    let interval = click_bpm.map(|bpm| (60.0 / bpm * sample_rate as f32) as usize);
    for frame in 0..frames {
        let sample = if interval.is_some_and(|interval| frame % interval == 0) {
            i16::MAX
        } else {
            0
        };
        for _ in 0..channels {
            writer.write_sample(sample).expect("écriture");
        }
    }
    writer.finalize().expect("finalisation WAV");
}

#[test]
fn decodes_a_wav_file() {
    let path = std::env::temp_dir().join(format!("seamless-decode-{}.wav", std::process::id()));
    let specification = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, specification).expect("création WAV");
    for frame in 0..24_000 {
        let sample = ((frame as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin()
            * i16::MAX as f32
            * 0.25) as i16;
        writer.write_sample(sample).expect("gauche");
        writer.write_sample(sample).expect("droite");
    }
    writer.finalize().expect("finalisation WAV");

    let decoded = decode_file(&path, Some(48_000)).expect("décodage");
    assert_eq!(decoded.sample_rate, 48_000);
    assert!((decoded.duration_seconds - 0.5).abs() < 0.01);
    assert!((decoded.samples.len() as i64 - 48_000).abs() <= 2);

    let _ = std::fs::remove_file(path);
}

#[test]
fn decodes_mono_and_resamples() {
    let path = std::env::temp_dir().join(format!("seamless-mono-{}.wav", std::process::id()));
    write_wav(&path, 1, 44_100, 11_025, None);

    let decoded = decode_file(&path, Some(22_050)).expect("décodage");
    assert_eq!(decoded.sample_rate, 22_050);
    assert!((decoded.duration_seconds - 0.25).abs() < 0.02);
    assert!((decoded.samples.len() as i64 - 11_025).abs() <= 8);
    for frame in decoded.samples.as_chunks::<2>().0 {
        assert_eq!(frame[0], frame[1]);
    }

    let _ = std::fs::remove_file(path);
}

#[test]
fn rejects_a_non_audio_file() {
    let path = std::env::temp_dir().join(format!("seamless-invalid-{}.wav", std::process::id()));
    std::fs::write(&path, b"pas de l'audio").expect("écriture");
    assert!(decode_file(&path, None).is_err());
    let _ = std::fs::remove_file(path);
}

fn write_two_tone(path: &std::path::Path, sample_rate: u32) {
    let specification = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, specification).expect("création WAV");
    for frame in 0..sample_rate as usize * 2 {
        let frequency = if frame < sample_rate as usize {
            440.0
        } else {
            880.0
        };
        let sample = ((frame as f32 * frequency * std::f32::consts::TAU / sample_rate as f32).sin()
            * i16::MAX as f32
            * 0.5) as i16;
        writer.write_sample(sample).expect("gauche");
        writer.write_sample(sample).expect("droite");
    }
    writer.finalize().expect("finalisation WAV");
}

fn dominant_frequency(samples: &[f32], sample_rate: u32) -> f32 {
    let fft_size = 32_768;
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
    peak as f32 * sample_rate as f32 / fft_size as f32
}

#[test]
fn seek_repositions_the_decoder() {
    let path = std::env::temp_dir().join(format!("seamless-seek-{}.wav", std::process::id()));
    write_two_tone(&path, 48_000);
    let control = Arc::new(PlaybackControl::new());
    let mut decoder =
        spawn_decoder_controlled(&path, 48_000, 9_600, Some(Arc::clone(&control))).expect("spawn");
    let mut consumer = decoder.take_consumer().expect("consumer");
    std::thread::sleep(Duration::from_millis(50));
    control.request_seek(48_000);
    let mut samples = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while samples.len() < 48_000 * 2 && Instant::now() < deadline {
        while let Ok(sample) = consumer.pop() {
            samples.push(sample);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    decoder.stop();
    let mono: Vec<f32> = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| frame[0])
        .skip(14_400)
        .collect();
    assert!(mono.len() > 16_384, "pas assez d'échantillons après seek");
    let frequency = dominant_frequency(&mono, 48_000);
    assert!(
        (frequency - 880.0).abs() < 3.0,
        "fréquence = {frequency} Hz"
    );
    assert!(control.position_frames() >= 48_000);
    let _ = std::fs::remove_file(path);
}

#[test]
fn seek_is_handshaked_between_decoder_and_worker() {
    let path =
        std::env::temp_dir().join(format!("seamless-seek-worker-{}.wav", std::process::id()));
    write_two_tone(&path, 48_000);
    let control = Arc::new(PlaybackControl::new());
    control.set_seek_handshake(true);
    let mut decoder =
        spawn_decoder_controlled(&path, 48_000, 9_600, Some(Arc::clone(&control))).expect("spawn");
    let source = decoder.take_consumer().expect("consumer");
    let (mut output, worker) =
        seamless::audio::stretch::spawn(source, 48_000, Arc::clone(&control)).expect("worker");
    std::thread::sleep(Duration::from_millis(20));
    control.request_seek(48_000);
    let deadline = Instant::now() + Duration::from_secs(3);
    while control.seek_drain_ack() < 1 && Instant::now() < deadline {
        while output.pop().is_ok() {}
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(control.seek_drain_ack() >= 1, "seek non acquitté");
    let mut frames = Vec::new();
    while frames.len() < 40_960 * 2 && Instant::now() < deadline {
        while let Ok(sample) = output.pop() {
            frames.push(sample);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.stop();
    decoder.stop();
    let mono: Vec<f32> = frames
        .as_chunks::<2>()
        .0
        .iter()
        .skip(8_192)
        .map(|frame| frame[0])
        .collect();
    assert!(mono.len() >= 32_768, "pas assez d'échantillons après seek");
    let frequency = dominant_frequency(&mono, 48_000);
    assert!(
        (frequency - 880.0).abs() < 3.0,
        "fréquence = {frequency} Hz"
    );
    assert!(control.position_frames() >= 48_000);
    let _ = std::fs::remove_file(path);
}

#[test]
fn loop_wraps_work_to_loop_start() {
    let path =
        std::env::temp_dir().join(format!("seamless-loop-worker-{}.wav", std::process::id()));
    write_two_tone(&path, 48_000);
    let control = Arc::new(PlaybackControl::new());
    control.set_seek_handshake(true);
    let mut decoder =
        spawn_decoder_controlled(&path, 48_000, 9_600, Some(Arc::clone(&control))).expect("spawn");
    let source = decoder.take_consumer().expect("consumer");
    let (mut output, worker) =
        seamless::audio::stretch::spawn(source, 48_000, Arc::clone(&control)).expect("worker");
    assert!(control.set_loop(0, 24_000));
    let mut samples = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(4);
    while samples.len() < 64_000 * 2 && Instant::now() < deadline {
        while let Ok(sample) = output.pop() {
            samples.push(sample);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.stop();
    decoder.stop();
    let mono: Vec<f32> = samples
        .as_chunks::<2>()
        .0
        .iter()
        .skip(24_000)
        .map(|frame| frame[0])
        .collect();
    assert!(mono.len() >= 32_768, "pas assez d'échantillons bouclés");
    let frequency = dominant_frequency(&mono, 48_000);
    assert!(
        (frequency - 440.0).abs() < 3.0,
        "fréquence après boucle = {frequency} Hz"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn loop_roll_release_resumes_at_virtual_target() {
    let path = std::env::temp_dir().join(format!("seamless-loop-roll-{}.wav", std::process::id()));
    write_two_tone(&path, 48_000);
    let control = Arc::new(PlaybackControl::new());
    control.set_seek_handshake(true);
    let mut decoder =
        spawn_decoder_controlled(&path, 48_000, 9_600, Some(Arc::clone(&control))).expect("spawn");
    let source = decoder.take_consumer().expect("consumer");
    let (mut output, worker) =
        seamless::audio::stretch::spawn(source, 48_000, Arc::clone(&control)).expect("worker");
    assert!(control.set_loop(0, 24_000));
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut looped = 0_usize;
    while looped < 48_000 * 2 && Instant::now() < deadline {
        while output.pop().is_ok() {
            looped += 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(looped >= 48_000 * 2, "boucle non drainée");
    control.clear_loop();
    control.request_seek(48_000);
    let release_generation = control.seek_generation();
    while control.seek_drain_ack() < release_generation && Instant::now() < deadline {
        while output.pop().is_ok() {}
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        control.seek_drain_ack() >= release_generation,
        "seek de relâchement non acquitté"
    );
    let mut frames = Vec::new();
    while frames.len() < 40_960 * 2 && Instant::now() < deadline {
        while let Ok(sample) = output.pop() {
            frames.push(sample);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.stop();
    decoder.stop();
    let mono: Vec<f32> = frames
        .as_chunks::<2>()
        .0
        .iter()
        .skip(8_192)
        .map(|frame| frame[0])
        .collect();
    assert!(
        mono.len() >= 32_768,
        "pas assez d'échantillons après relâchement"
    );
    let frequency = dominant_frequency(&mono, 48_000);
    assert!(
        (frequency - 880.0).abs() < 3.0,
        "fréquence après Loop Roll = {frequency} Hz"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn slip_scratch_release_seeks_virtual_target() {
    let path =
        std::env::temp_dir().join(format!("seamless-slip-scratch-{}.wav", std::process::id()));
    write_two_tone(&path, 48_000);
    let control = Arc::new(PlaybackControl::new());
    control.set_seek_handshake(true);
    let mut decoder =
        spawn_decoder_controlled(&path, 48_000, 9_600, Some(Arc::clone(&control))).expect("spawn");
    let source = decoder.take_consumer().expect("consumer");
    let (mut output, worker) =
        seamless::audio::stretch::spawn(source, 48_000, Arc::clone(&control)).expect("worker");
    let deadline = Instant::now() + Duration::from_secs(4);
    control.set_slip(true);
    control.set_slip_target(48_000);
    control.set_scratch(true);
    let mut scratched = 0_usize;
    while scratched < 12_000 * 2 && Instant::now() < deadline {
        while output.pop().is_ok() {
            scratched += 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    control.set_scratch(false);
    while control.seek_drain_ack() < 1 && Instant::now() < deadline {
        while output.pop().is_ok() {}
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        control.seek_drain_ack() >= 1,
        "seek de sortie de scratch non acquitté"
    );
    let mut frames = Vec::new();
    while frames.len() < 40_960 * 2 && Instant::now() < deadline {
        while let Ok(sample) = output.pop() {
            frames.push(sample);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.stop();
    decoder.stop();
    let mono: Vec<f32> = frames
        .as_chunks::<2>()
        .0
        .iter()
        .skip(8_192)
        .map(|frame| frame[0])
        .collect();
    assert!(mono.len() >= 32_768, "pas assez d'échantillons après slip");
    let frequency = dominant_frequency(&mono, 48_000);
    assert!(
        (frequency - 880.0).abs() < 3.0,
        "fréquence après Slip = {frequency} Hz"
    );
    assert!(control.position_frames() >= 48_000);
    let _ = std::fs::remove_file(path);
}

#[test]
fn analyzes_a_file_in_streaming_mode() {
    let path = std::env::temp_dir().join(format!("seamless-analyze-{}.wav", std::process::id()));
    write_wav(&path, 2, 48_000, 48_000 * 12, Some(120.0));
    let result = analyze_file(&path).expect("analyse");
    assert!((result.duration_seconds - 12.0).abs() < 0.05);
    let bpm = result.bpm.expect("bpm");
    assert!((bpm - 120.0).abs() <= 0.5, "bpm = {bpm}");
    assert!(!result.waveform.is_empty());
    let _ = std::fs::remove_file(path);
}
