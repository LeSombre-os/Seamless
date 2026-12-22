#![cfg(feature = "video")]

//! Intégration du décodage vidéo externe FFmpeg et de la synchronisation audio/vidéo.
//!
//! Les tests de décodage réel sont ignorés proprement si `ffmpeg`/`ffprobe` sont
//! absents (CI sans binaires externes). Les chemins peuvent être fournis par
//! `SEAMLESS_FFMPEG` et `SEAMLESS_FFPROBE`, sinon le `PATH` est utilisé.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use seamless::video::{probe_file, FfmpegDecoder, VideoDecoder, VideoError, VideoSync};

static UNIQUE: AtomicU64 = AtomicU64::new(0);

fn temp_path(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let unique = UNIQUE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "seamless-video-{}-{stamp}-{unique}-{name}",
        std::process::id()
    ))
}

fn tool_available(tool: &Path) -> bool {
    Command::new(tool)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn resolve_tools() -> (PathBuf, PathBuf) {
    let ffmpeg = std::env::var_os("SEAMLESS_FFMPEG")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ffmpeg"));
    let ffprobe = match std::env::var_os("SEAMLESS_FFPROBE") {
        Some(value) => PathBuf::from(value),
        None if std::env::var_os("SEAMLESS_FFMPEG").is_some() => ffmpeg
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| {
                parent.join(if cfg!(windows) {
                    "ffprobe.exe"
                } else {
                    "ffprobe"
                })
            })
            .unwrap_or_else(|| PathBuf::from("ffprobe")),
        None => PathBuf::from("ffprobe"),
    };
    (ffmpeg, ffprobe)
}

fn require_tools(test: &str) -> Option<(PathBuf, PathBuf)> {
    let (ffmpeg, ffprobe) = resolve_tools();
    if tool_available(&ffmpeg) && tool_available(&ffprobe) {
        Some((ffmpeg, ffprobe))
    } else {
        eprintln!("{test} : ffmpeg/ffprobe absents, test ignoré");
        None
    }
}

fn generate_video(ffmpeg: &Path, path: &Path) {
    let output = Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=10:duration=2",
            "-an",
            "-c:v",
            "mpeg4",
            "-q:v",
            "2",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .expect("lancement de ffmpeg");
    assert!(
        output.status.success(),
        "génération ffmpeg échouée : {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn decodes_two_real_frames_for_supported_containers() {
    let Some((ffmpeg, ffprobe)) = require_tools("decodes_two_real_frames") else {
        return;
    };
    for extension in ["mp4", "mkv", "avi", "mov"] {
        let path = temp_path(&format!("source.{extension}"));
        generate_video(&ffmpeg, &path);
        assert!(matches!(probe_file(&path), Ok(Some(_))), "{extension}");

        {
            let mut decoder = FfmpegDecoder::open_with_tools(&path, &ffmpeg, &ffprobe)
                .unwrap_or_else(|error| panic!("ouverture {extension} : {error}"));
            assert_eq!(decoder.dimensions(), (64, 48), "{extension}");
            let first = decoder
                .next_frame()
                .unwrap_or_else(|error| panic!("image 1 {extension} : {error}"))
                .unwrap_or_else(|| panic!("image 1 absente pour {extension}"));
            let second = decoder
                .next_frame()
                .unwrap_or_else(|error| panic!("image 2 {extension} : {error}"))
                .unwrap_or_else(|| panic!("image 2 absente pour {extension}"));
            assert_eq!((first.width, first.height), (64, 48), "{extension}");
            assert_eq!(first.rgba.len(), 64 * 48 * 4, "{extension}");
            assert_eq!(first.rgba.len(), second.rgba.len(), "{extension}");
            assert_ne!(
                first.rgba, second.rgba,
                "contenu identique pour {extension}"
            );
            decoder.close();
            assert!(decoder.next_frame().expect("après fermeture").is_none());
            assert!(decoder.next_frame().expect("double fermeture").is_none());
        }
        let _ = fs::remove_file(&path);
    }
}

#[test]
fn sync_maps_audio_frames_to_video_frames_within_one_frame() {
    let sync = VideoSync::new(30.0, 0.25).expect("synchronisation");
    assert_eq!(sync.time_for_frame(0), 0.25);
    assert_eq!(sync.frame_index_for_time(0.0), 0);
    assert_eq!(sync.frame_index_for_time(0.25), 0);
    assert_eq!(sync.frame_index_for_time(0.25 + 1.0 / 30.0), 1);
    assert_eq!(sync.frame_index_for_audio_frames(12_000, 48_000), 0);
    assert_eq!(sync.frame_index_for_audio_frames(13_600, 48_000), 1);
    assert_eq!(sync.frame_index_for_audio_frames(48_000, 48_000), 22);

    for audio_frames in [0_u64, 12_000, 12_001, 13_600, 24_000, 47_999, 96_001] {
        let seconds = audio_frames as f64 / 48_000.0;
        let index = sync.frame_index_for_audio_frames(audio_frames, 48_000);
        assert_eq!(index, sync.frame_index_for_time(seconds));
        assert!(sync.is_within_one_frame(seconds, index));
        assert!(sync.is_within_one_frame(seconds, index.saturating_add(1)));
        let frame_start = sync.time_for_frame(index);
        if seconds >= sync.offset_seconds() {
            assert!(
                (frame_start - seconds).abs() <= 1.0 / 30.0 + 1e-9,
                "dérive > 1 frame pour {audio_frames}"
            );
        }
    }

    assert!(VideoSync::new(0.0, 0.0).is_err());
    assert!(VideoSync::new(f64::NAN, 0.0).is_err());
    assert!(VideoSync::new(30.0, f64::INFINITY).is_err());
}

#[test]
fn missing_binary_reports_decoder_not_found() {
    let path = temp_path("absent.mp4");
    let result = FfmpegDecoder::open_with_tools(
        &path,
        Path::new("seamless-ffmpeg-absent-xyz"),
        Path::new("seamless-ffprobe-absent-xyz"),
    );
    assert!(matches!(result, Err(VideoError::DecoderNotFound(_))));
}

#[test]
fn invalid_file_reports_decode_failure() {
    let Some((ffmpeg, ffprobe)) = require_tools("invalid_file") else {
        return;
    };
    let path = temp_path("invalide.mp4");
    fs::write(&path, b"ceci n'est pas une video").expect("écriture");
    let result = FfmpegDecoder::open_with_tools(&path, &ffmpeg, &ffprobe);
    let _ = fs::remove_file(&path);
    assert!(matches!(result, Err(VideoError::DecodeFailed(_))));
}
