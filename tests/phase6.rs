#![cfg(feature = "phase6")]

//! Intégration Phase 6 : enregistrement, diffusion, vidéo et karaoké.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use seamless::audio::decode::decode_file;
use seamless::audio::engine::{Engine, EngineHandle};
use seamless::audio::record::{
    write_cue_for_recording, CueMarker, RecordError, RecordingConfig, RecordingFormat,
    RecordingSession,
};
use seamless::broadcast::{BroadcastConfig, BroadcastError, BroadcastProtocol, BroadcastSession};
use seamless::dsp::CrossfaderCurve;
use seamless::karaoke::{KaraokePlayer, KaraokeTrack, CDG_HEIGHT, CDG_WIDTH};
use seamless::video::{probe_file, VideoFrame, VideoPipeline};

static UNIQUE: AtomicU64 = AtomicU64::new(0);

fn temp_path(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let unique = UNIQUE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "seamless-phase6-{}-{stamp}-{unique}-{name}",
        std::process::id()
    ))
}

fn tone_engine(frames: usize) -> (Engine, EngineHandle) {
    const SAMPLE_RATE: f32 = 48_000.0;
    let (mut engine, mut handle) = Engine::new(SAMPLE_RATE);
    let supply = frames + 4_096;
    let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(supply * 2);
    for index in 0..supply {
        let sample =
            0.25_f32 * (2.0 * std::f32::consts::PI * 440.0 * index as f32 / SAMPLE_RATE).sin();
        producer.push(sample).expect("left");
        producer.push(sample).expect("right");
    }
    handle.attach_deck(0, consumer).expect("attach");
    handle.play(0).expect("play");
    handle.set_crossfader(0.0);
    let mut master = vec![0.0_f32; 512];
    let mut cue = vec![0.0_f32; 512];
    engine.render(&mut master, &mut cue);
    (engine, handle)
}

fn render_frames(engine: &mut Engine, frames: usize) {
    let block = 256;
    let mut master = vec![0.0_f32; block * 2];
    let mut cue = vec![0.0_f32; block * 2];
    let mut rendered = 0;
    while rendered < frames {
        let block_frames = (frames - rendered).min(block);
        engine.render(
            &mut master[..block_frames * 2],
            &mut cue[..block_frames * 2],
        );
        rendered += block_frames;
    }
}

#[test]
fn wav_24_recording_has_no_drop_and_writes_cue() {
    let frames = 4_800;
    let audio_path = temp_path("take.wav");
    let config = RecordingConfig::new(RecordingFormat::Wav24, &audio_path, 48_000);
    let (mut engine, mut handle) = tone_engine(frames);
    let session = RecordingSession::start(&mut handle, config.clone(), 0).expect("démarre");
    render_frames(&mut engine, frames);
    let report = session.finish(&mut handle).expect("finalise");
    assert_eq!(report.format, RecordingFormat::Wav24);
    assert_eq!(report.path, audio_path);
    assert_eq!(report.frames as usize, frames);
    assert_eq!(report.overflows, 0);

    let mut reader = hound::WavReader::open(&audio_path).expect("WAV lisible");
    let spec = reader.spec();
    assert_eq!(spec.bits_per_sample, 24);
    assert_eq!(spec.sample_rate, 48_000);
    assert_eq!(spec.channels, 2);
    let samples: Vec<i32> = reader
        .samples::<i32>()
        .map(|s| s.expect("sample"))
        .collect();
    assert_eq!(samples.len(), frames * 2);
    assert!(samples.iter().any(|sample| sample.abs() > 1_000));

    let markers = [
        CueMarker {
            start_frames: 0,
            title: "Intro".to_string(),
            performer: "Seamless".to_string(),
        },
        CueMarker {
            start_frames: 2_400,
            title: "Drop".to_string(),
            performer: "Seamless".to_string(),
        },
    ];
    let cue_path =
        write_cue_for_recording(&audio_path, "Session", "DJ", &markers, 48_000).expect("cue");
    let cue = fs::read_to_string(&cue_path).expect("lecture cue");
    let file_name = audio_path
        .file_name()
        .expect("nom")
        .to_string_lossy()
        .into_owned();
    assert!(cue.contains(&format!("FILE \"{file_name}\" WAVE")), "{cue}");
    assert!(cue.contains("TRACK 01 AUDIO"), "{cue}");
    assert!(cue.contains("TRACK 02 AUDIO"), "{cue}");
    assert!(cue.contains("INDEX 01 00:00:03"), "{cue}");
    let _ = fs::remove_file(&audio_path);
    let _ = fs::remove_file(&cue_path);
}

#[test]
fn flac_24_recording_is_lossless_and_decodable() {
    // Un bloc complet (4096) puis une queue courte : vérifie l'encodage au fil
    // de l'eau, la réécriture de STREAMINFO et la conservation exacte des trames.
    let frames = 4_096 + 5;
    let path = temp_path("take.flac");
    let wav_path = temp_path("reference.wav");
    let config = RecordingConfig::new(RecordingFormat::Flac, &path, 48_000);
    let wav_config = RecordingConfig::new(RecordingFormat::Wav24, &wav_path, 48_000);
    let (mut engine, mut handle) = tone_engine(frames);
    let wav_session = RecordingSession::start(&mut handle, wav_config, 0).expect("référence WAV");
    let session = RecordingSession::start(&mut handle, config, 1).expect("démarre");
    render_frames(&mut engine, frames);
    let report = session.finish(&mut handle).expect("finalise");
    let wav_report = wav_session.finish(&mut handle).expect("finalise WAV");
    assert_eq!(report.frames as usize, frames);
    assert_eq!(wav_report.frames, report.frames);
    assert_eq!(report.overflows, 0);
    let bytes = fs::read(&path).expect("FLAC");
    assert!(bytes.starts_with(b"fLaC"), "signature FLAC absente");
    let decoded = decode_file(&path, None).expect("décodage FLAC");
    assert_eq!(decoded.sample_rate, 48_000);
    assert_eq!(decoded.samples.len(), frames * 2);
    assert!(decoded.samples.iter().any(|sample| sample.abs() > 0.01));
    let reference = decode_file(&wav_path, None).expect("décodage WAV");
    assert_eq!(
        decoded.samples, reference.samples,
        "FLAC non sans perte face au WAV"
    );
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&wav_path);
}

#[test]
fn mp3_320_recording_is_decodable() {
    let frames = 8_192;
    let path = temp_path("take.mp3");
    let config = RecordingConfig::new(RecordingFormat::Mp3, &path, 48_000);
    let (mut engine, mut handle) = tone_engine(frames);
    let session = RecordingSession::start(&mut handle, config, 0).expect("démarre");
    render_frames(&mut engine, frames);
    let report = session.finish(&mut handle).expect("finalise");
    assert_eq!(report.frames as usize, frames);
    let bytes = fs::read(&path).expect("MP3");
    assert!(bytes.starts_with(b"ID3"), "en-tête ID3 absent");
    assert!(bytes.len() > 1_000, "flux MP3 trop court : {}", bytes.len());
    let decoded = decode_file(&path, None).expect("décodage MP3");
    assert_eq!(decoded.sample_rate, 48_000);
    assert!(!decoded.samples.is_empty());
    assert!(decoded.samples.iter().any(|sample| sample.abs() > 0.005));
    let _ = fs::remove_file(&path);
}

#[test]
fn recording_rejects_invalid_tap_index() {
    let path = temp_path("invalid.wav");
    let config = RecordingConfig::new(RecordingFormat::Wav24, &path, 48_000);
    let (_engine, mut handle) = Engine::new(48_000.0);
    let error = RecordingSession::start(&mut handle, config, 2)
        .err()
        .expect("index invalide");
    assert!(matches!(error, RecordError::Engine(_)));
}

#[test]
fn recording_start_fails_immediately_on_invalid_path() {
    // Le parent existe en tant que fichier : la création du WAV doit échouer
    // dans `start`, pas à `finish`.
    let blocker = temp_path("blocked");
    fs::write(&blocker, b"fichier").expect("fichier bloquant");
    let path = blocker.join("take.wav");
    let config = RecordingConfig::new(RecordingFormat::Wav24, &path, 48_000);
    let (_engine, mut handle) = Engine::new(48_000.0);
    let error = RecordingSession::start(&mut handle, config, 0)
        .err()
        .expect("chemin invalide");
    assert!(matches!(error, RecordError::Io(_)), "{error}");
    assert!(!handle.master_tap_active(0));
    assert!(!handle.master_tap_attached(0));
    let _ = fs::remove_file(&blocker);
}

#[test]
fn broadcast_streams_mp3_to_mock_icecast_server() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("écoute");
    let port = listener.local_addr().expect("adresse").port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("connexion");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut request = Vec::new();
        let mut byte = [0_u8; 1];
        while !request.ends_with(b"\r\n\r\n") {
            match stream.read(&mut byte) {
                Ok(0) => break,
                Ok(_) => request.push(byte[0]),
                Err(error) => panic!("lecture en-têtes : {error}"),
            }
        }
        stream
            .write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\n\r\n")
            .expect("réponse");
        let mut body = Vec::new();
        stream.read_to_end(&mut body).expect("corps");
        (String::from_utf8_lossy(&request).into_owned(), body)
    });

    let frames = 16_384;
    let (mut engine, mut handle) = tone_engine(frames);
    let mut config = BroadcastConfig::new(BroadcastProtocol::Icecast, "127.0.0.1", port, "secret");
    config.mount = "/live".to_string();
    config.name = "Test Live".to_string();
    let session = BroadcastSession::start(&mut handle, config, 1).expect("diffusion");
    render_frames(&mut engine, frames);
    let stats = session.finish(&mut handle).expect("fin diffusion");
    assert_eq!(stats.frames as usize, frames);
    assert_eq!(stats.overflows, 0);

    let (headers, body) = server.join().expect("serveur");
    assert!(headers.starts_with("PUT /live HTTP/1.1\r\n"), "{headers}");
    assert!(
        headers.contains("Authorization: Basic c291cmNlOnNlY3JldA=="),
        "{headers}"
    );
    assert!(headers.contains("Content-Type: audio/mpeg"), "{headers}");
    assert!(headers.contains("Ice-Name: Test Live"), "{headers}");
    assert!(body.starts_with(b"ID3"), "flux MP3 sans ID3");
    assert!(
        body.windows(3)
            .any(|window| window[0] == 0xFF && window[1] == 0xFB),
        "aucune trame MPEG-1 Layer III dans le flux"
    );
}

#[test]
fn broadcast_reports_http_rejection() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("écoute");
    let port = listener.local_addr().expect("adresse").port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("connexion");
        let mut buffer = [0_u8; 512];
        let _ = stream.read(&mut buffer);
        stream
            .write_all(b"HTTP/1.0 401 Unauthorized\r\n\r\n")
            .expect("réponse");
    });
    let (mut engine, mut handle) = tone_engine(512);
    let config = BroadcastConfig::new(BroadcastProtocol::Icecast, "127.0.0.1", port, "bad");
    let error = BroadcastSession::start(&mut handle, config, 1)
        .err()
        .expect("401");
    assert!(matches!(error, BroadcastError::Http(401, _)));
    let _ = &mut engine;
    server.join().expect("serveur");
}

#[test]
fn broadcast_start_fails_immediately_when_server_is_unreachable() {
    // Port réservé puis libéré : plus aucun serveur n'écoute.
    let listener = TcpListener::bind("127.0.0.1:0").expect("écoute");
    let port = listener.local_addr().expect("adresse").port();
    drop(listener);
    let (_engine, mut handle) = Engine::new(48_000.0);
    let config = BroadcastConfig::new(BroadcastProtocol::Icecast, "127.0.0.1", port, "secret");
    let error = BroadcastSession::start(&mut handle, config, 1)
        .err()
        .expect("serveur injoignable");
    assert!(matches!(error, BroadcastError::Io(_)), "{error}");
    assert!(!handle.master_tap_active(1));
    assert!(!handle.master_tap_attached(1));
}

#[test]
fn dropping_unfinished_sessions_disables_master_taps() {
    let path = temp_path("abandon.wav");
    let config = RecordingConfig::new(RecordingFormat::Wav24, &path, 48_000);
    let (_engine, mut handle) = Engine::new(48_000.0);
    let recording = RecordingSession::start(&mut handle, config, 0).expect("démarre");
    assert!(handle.master_tap_active(0));
    drop(recording);
    assert!(!handle.master_tap_active(0));

    let listener = TcpListener::bind("127.0.0.1:0").expect("écoute");
    let port = listener.local_addr().expect("adresse").port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("connexion");
        let mut buffer = [0_u8; 1024];
        let _ = stream.read(&mut buffer);
        let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\n");
        let mut body = Vec::new();
        let _ = stream.read_to_end(&mut body);
    });
    let config = BroadcastConfig::new(BroadcastProtocol::Icecast, "127.0.0.1", port, "secret");
    let broadcast = BroadcastSession::start(&mut handle, config, 1).expect("diffusion");
    assert!(handle.master_tap_active(1));
    drop(broadcast);
    assert!(!handle.master_tap_active(1));
    server.join().expect("serveur");
    let _ = fs::remove_file(&path);
}

#[test]
fn video_and_karaoke_pipelines_are_synchronized() {
    let header_path = temp_path("clip.mp4");
    let mut header = vec![0_u8; 16];
    header[4..8].copy_from_slice(b"ftyp");
    header[8..12].copy_from_slice(b"isom");
    fs::write(&header_path, &header).expect("écriture conteneur");
    assert_eq!(
        probe_file(&header_path).expect("sonde"),
        Some(seamless::video::ContainerFormat::Mp4)
    );
    let _ = fs::remove_file(&header_path);

    let a = VideoFrame::filled(64, 48, [220, 20, 20, 255]);
    let b = VideoFrame::filled(64, 48, [20, 20, 220, 255]);
    let audio: Vec<f32> = (0..1024)
        .map(|index| (2.0 * std::f32::consts::PI * 1_000.0 * index as f32 / 48_000.0).sin())
        .collect();
    let mut pipeline = VideoPipeline::new(64, 48);
    pipeline.set_transition(seamless::video::TransitionKind::Crossfade);
    pipeline.set_lut(None);
    pipeline.set_blur(0);
    pipeline.set_glitch(0.0);
    pipeline.set_visualizer_enabled(false);
    let output = pipeline.compose(&a, &b, 0.0, &audio);
    assert_eq!(output.pixel(0, 0), [220, 20, 20, 255]);
    let output = pipeline.compose(&a, &b, 1.0, &audio);
    assert_eq!(output.pixel(0, 0), [20, 20, 220, 255]);
    let output = pipeline.compose(&a, &b, 0.5, &audio);
    let middle = output.pixel(0, 0);
    assert!(middle[0] > 0 && middle[0] < 255 && middle[2] > 0 && middle[2] < 255);
    let before = pipeline.compose(&a, &b, 0.5, &audio).rgba.clone();
    pipeline.set_visualizer_enabled(true);
    let output = pipeline.compose(&a, &b, 0.5, &audio);
    assert_eq!((output.width, output.height), (64, 48));
    assert_ne!(before, output.rgba);

    let audio_path = temp_path("lyrics.mp3");
    let cdg_path = audio_path.with_extension("cdg");
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&cdg_packet(1, &[0, 0]));
    bytes.extend_from_slice(&cdg_packet(6, &tile_data()));
    fs::write(&cdg_path, &bytes).expect("CDG");
    fs::write(&audio_path, b"dummy").expect("audio");
    let track = KaraokeTrack::from_path(&audio_path).expect("paire MP3+G");
    assert_eq!(track.cdg_path, cdg_path);
    let mut player = KaraokePlayer::from_track(&track).expect("lecteur");
    player.advance_to(48_000, 48_000);
    assert_eq!(player.packet_count(), 2);
    let frame = player.render();
    assert_eq!((frame.width, frame.height), (CDG_WIDTH, CDG_HEIGHT));
    assert!(frame
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[2] > 20));
    let video = frame.to_video_frame();
    assert_eq!((video.width, video.height), (CDG_WIDTH, CDG_HEIGHT));
    let _ = fs::remove_file(&cdg_path);
    let _ = fs::remove_file(&audio_path);
    let _ = CrossfaderCurve::Smooth;
}

fn cdg_packet(instruction: u8, data: &[u8]) -> [u8; 24] {
    let mut packet = [0_u8; 24];
    packet[0] = 9;
    packet[1] = instruction;
    packet[4..4 + data.len()].copy_from_slice(data);
    packet
}

fn tile_data() -> [u8; 16] {
    let mut data = [0_u8; 16];
    data[0] = 0;
    data[1] = 1;
    data[2] = 2;
    data[3] = 3;
    data[4..16].fill(0x3F);
    data
}
