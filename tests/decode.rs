#![cfg(feature = "audio")]

//! Vérifie le décodage WAV, le rééchantillonnage et l'analyse en streaming.

use seamless::audio::decode::{analyze_file, decode_file};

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
