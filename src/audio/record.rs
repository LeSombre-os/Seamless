//! Enregistrement master 24-bit (WAV/FLAC) et MP3 320, avec export `.cue`.

use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use flacenc::bitsink::ByteSink;
use flacenc::component::{BitRepr, Stream};
use flacenc::error::{Verified, Verify};
use flacenc::source::{Context, Fill, FrameBuf};
use rtrb::{Consumer, RingBuffer};

use crate::audio::engine::{CommandError, EngineHandle, EngineShared};

const RECORD_RING_SECONDS: usize = 10;
const WRITER_BATCH_SAMPLES: usize = 16_384;
const MP3_FLUSH_SAMPLES: usize = 4_096;

/// Format de sortie d'un enregistrement master.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingFormat {
    /// WAV PCM entier 24 bits.
    Wav24,
    /// MP3 stéréo 320 kbit/s.
    Mp3,
    /// FLAC sans perte 24 bits.
    Flac,
}

impl RecordingFormat {
    /// Extension de fichier associée.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav24 => "wav",
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
        }
    }

    /// Libellé lisible par l'utilisateur.
    pub fn label(self) -> &'static str {
        match self {
            Self::Wav24 => "WAV 24-bit",
            Self::Mp3 => "MP3 320",
            Self::Flac => "FLAC 24-bit",
        }
    }
}

/// Configuration d'un enregistrement master.
#[derive(Debug, Clone)]
pub struct RecordingConfig {
    /// Format et codec de sortie.
    pub format: RecordingFormat,
    /// Chemin du fichier audio ; son extension est alignée sur le format.
    pub path: PathBuf,
    /// Fréquence d'échantillonnage du moteur.
    pub sample_rate: u32,
}

impl RecordingConfig {
    /// Construit une configuration en alignant l'extension sur le format.
    pub fn new(format: RecordingFormat, path: impl Into<PathBuf>, sample_rate: u32) -> Self {
        let path = path.into();
        let path = path.with_extension(format.extension());
        Self {
            format,
            path,
            sample_rate: sample_rate.max(1),
        }
    }
}

/// Erreur d'enregistrement ou d'encodage.
#[derive(Debug)]
pub enum RecordError {
    /// Erreur d'entrée/sortie disque.
    Io(std::io::Error),
    /// File de commandes audio saturée.
    Engine(CommandError),
    /// Encodeur audio en échec.
    Encode(String),
    /// Thread d'écriture interrompu anormalement.
    ThreadPanic,
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "E/S enregistrement : {error}"),
            Self::Engine(error) => write!(formatter, "moteur audio : {error}"),
            Self::Encode(error) => write!(formatter, "encodage : {error}"),
            Self::ThreadPanic => formatter.write_str("thread d'écriture interrompu"),
        }
    }
}

impl std::error::Error for RecordError {}

impl From<std::io::Error> for RecordError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<CommandError> for RecordError {
    fn from(error: CommandError) -> Self {
        Self::Engine(error)
    }
}

impl From<hound::Error> for RecordError {
    fn from(error: hound::Error) -> Self {
        Self::Encode(error.to_string())
    }
}

fn float_to_i24(sample: f32) -> i32 {
    let sample = if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (sample * 8_388_607.0).round() as i32
}

/// Encodeur MP3 320 kbit/s alimenté par blocs PCM entrelacés.
pub(crate) struct Mp3Writer<W: Write> {
    encoder: chelys_mp3::Encoder,
    writer: W,
    pcm: Vec<f32>,
    bytes: Vec<u8>,
}

impl<W: Write> Mp3Writer<W> {
    pub(crate) fn new(
        mut writer: W,
        sample_rate: u32,
        bitrate_kbps: u32,
    ) -> Result<Self, RecordError> {
        let config = chelys_mp3::Config::new(
            sample_rate,
            chelys_mp3::ChannelMode::Stereo,
            chelys_mp3::Rate::Constant { kbps: bitrate_kbps },
        );
        let encoder = chelys_mp3::Encoder::new(config)
            .map_err(|error| RecordError::Encode(error.to_string()))?;
        // En-tête ID3 minimal pour que les lecteurs reconnaissent le fichier.
        writer.write_all(b"ID3\x04\x00\x00\x00\x00\x00\x00")?;
        Ok(Self {
            encoder,
            writer,
            pcm: Vec::with_capacity(MP3_FLUSH_SAMPLES * 2),
            bytes: Vec::new(),
        })
    }

    pub(crate) fn write_pcm(&mut self, pcm: &[f32]) -> Result<(), RecordError> {
        for sample in pcm {
            self.pcm
                .push(if sample.is_finite() { *sample } else { 0.0 });
        }
        if self.pcm.len() >= MP3_FLUSH_SAMPLES * 2 {
            self.flush_pcm()?;
        }
        Ok(())
    }

    fn flush_pcm(&mut self) -> Result<(), RecordError> {
        if self.pcm.is_empty() {
            return Ok(());
        }
        self.bytes.clear();
        self.encoder
            .encode_interleaved(&self.pcm, &mut self.bytes)
            .map_err(|error| RecordError::Encode(error.to_string()))?;
        self.writer.write_all(&self.bytes)?;
        self.pcm.clear();
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Result<(), RecordError> {
        self.flush_pcm()?;
        self.bytes.clear();
        self.encoder.finish(&mut self.bytes);
        self.writer.write_all(&self.bytes)?;
        self.writer.flush()?;
        Ok(())
    }
}

/// Encodeur FLAC 24 bits par blocs, écrit au fil de l'eau.
///
/// Seul l'en-tête `STREAMINFO` est réécrit à la fin (`seek`), sans accumuler
/// la session en mémoire. Le bloc d'en-tête reste déclaré fixe
/// (`min == max == block_size`), comme le demande la spécification pour un flux
/// à blocs fixes : la dernière trame peut être plus courte.
struct FlacWriter<W: Write + Seek> {
    writer: W,
    config: Verified<flacenc::config::Encoder>,
    stream: Stream,
    framebuf: FrameBuf,
    context: Context,
    pcm: Vec<i32>,
    sink: ByteSink,
    block_size: usize,
    frame_number: usize,
    min_frame_bytes: usize,
    max_frame_bytes: usize,
}

impl<W: Write + Seek> FlacWriter<W> {
    fn new(writer: W, sample_rate: u32) -> Result<Self, RecordError> {
        let config = flacenc::config::Encoder::default()
            .into_verified()
            .map_err(|error| RecordError::Encode(format!("config FLAC : {error:?}")))?;
        let block_size = config.block_size;
        let mut stream = Stream::new(sample_rate as usize, 2, 24)
            .map_err(|error| RecordError::Encode(format!("en-tête FLAC : {error:?}")))?;
        stream
            .stream_info_mut()
            .set_block_sizes(block_size, block_size)
            .map_err(|error| RecordError::Encode(format!("bloc FLAC : {error:?}")))?;
        let framebuf = FrameBuf::with_size(2, block_size)
            .map_err(|error| RecordError::Encode(format!("bloc FLAC : {error:?}")))?;
        let mut flac = Self {
            writer,
            config,
            stream,
            framebuf,
            context: Context::new(24, 2),
            pcm: Vec::with_capacity(block_size * 2),
            sink: ByteSink::new(),
            block_size,
            frame_number: 0,
            min_frame_bytes: 0,
            max_frame_bytes: 0,
        };
        flac.write_header()?;
        Ok(flac)
    }

    fn write_header(&mut self) -> Result<(), RecordError> {
        self.sink.clear();
        self.stream
            .write(&mut self.sink)
            .map_err(|error| RecordError::Encode(format!("en-tête FLAC : {error:?}")))?;
        self.writer.write_all(self.sink.as_slice())?;
        Ok(())
    }

    fn push_frame(&mut self, left: f32, right: f32) -> Result<(), RecordError> {
        self.pcm.push(float_to_i24(left));
        self.pcm.push(float_to_i24(right));
        if self.pcm.len() >= self.block_size * 2 {
            self.encode_block()?;
        }
        Ok(())
    }

    /// Encode et écrit les trames accumulées dans `pcm`, puis le vide.
    fn encode_block(&mut self) -> Result<(), RecordError> {
        let frames = self.pcm.len() / 2;
        if frames == 0 {
            return Ok(());
        }
        self.framebuf.resize(frames);
        self.framebuf
            .fill_interleaved(&self.pcm)
            .map_err(|error| RecordError::Encode(format!("bloc FLAC : {error:?}")))?;
        self.context
            .fill_interleaved(&self.pcm)
            .map_err(|error| RecordError::Encode(format!("bloc FLAC : {error:?}")))?;
        let frame = flacenc::encode_fixed_size_frame(
            &self.config,
            &self.framebuf,
            self.frame_number,
            self.stream.stream_info(),
        )
        .map_err(|error| RecordError::Encode(format!("encodage FLAC : {error:?}")))?;
        self.frame_number += 1;
        let frame_bytes = frame.count_bits() / 8;
        self.min_frame_bytes = if self.min_frame_bytes == 0 {
            frame_bytes
        } else {
            self.min_frame_bytes.min(frame_bytes)
        };
        self.max_frame_bytes = self.max_frame_bytes.max(frame_bytes);
        self.sink.clear();
        frame
            .write(&mut self.sink)
            .map_err(|error| RecordError::Encode(format!("écriture FLAC : {error:?}")))?;
        self.writer.write_all(self.sink.as_slice())?;
        self.pcm.clear();
        Ok(())
    }

    fn finish(mut self) -> Result<(), RecordError> {
        self.encode_block()?;
        let total = self.context.total_samples();
        let digest = self.context.md5_digest();
        let min_frame = self.min_frame_bytes;
        let max_frame = self.max_frame_bytes;
        let info = self.stream.stream_info_mut();
        info.set_total_samples(total);
        info.set_md5_digest(&digest);
        if max_frame > 0 {
            info.set_frame_sizes(min_frame, max_frame)
                .map_err(|error| RecordError::Encode(format!("en-tête FLAC : {error:?}")))?;
        }
        self.writer.seek(SeekFrom::Start(0))?;
        self.write_header()?;
        self.writer.flush()?;
        Ok(())
    }
}

enum Sink {
    Wav(Box<hound::WavWriter<BufWriter<File>>>),
    Mp3(Box<Mp3Writer<BufWriter<File>>>),
    Flac(Box<FlacWriter<BufWriter<File>>>),
}

impl Sink {
    fn create(format: RecordingFormat, path: &Path, sample_rate: u32) -> Result<Self, RecordError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        match format {
            RecordingFormat::Wav24 => {
                let spec = hound::WavSpec {
                    channels: 2,
                    sample_rate,
                    bits_per_sample: 24,
                    sample_format: hound::SampleFormat::Int,
                };
                let writer = hound::WavWriter::create(path, spec)?;
                Ok(Self::Wav(Box::new(writer)))
            }
            RecordingFormat::Mp3 => {
                let file = BufWriter::new(File::create(path)?);
                let writer = Mp3Writer::new(file, sample_rate, 320)?;
                Ok(Self::Mp3(Box::new(writer)))
            }
            RecordingFormat::Flac => {
                let file = BufWriter::new(File::create(path)?);
                Ok(Self::Flac(Box::new(FlacWriter::new(file, sample_rate)?)))
            }
        }
    }

    fn push_frame(&mut self, left: f32, right: f32) -> Result<(), RecordError> {
        match self {
            Self::Wav(writer) => {
                writer.write_sample(float_to_i24(left))?;
                writer.write_sample(float_to_i24(right))?;
            }
            Self::Mp3(writer) => writer.write_pcm(&[left, right])?,
            Self::Flac(writer) => writer.push_frame(left, right)?,
        }
        Ok(())
    }

    fn finish(self) -> Result<(), RecordError> {
        match self {
            Self::Wav(writer) => (*writer).finalize().map_err(RecordError::from),
            Self::Mp3(writer) => (*writer).finish(),
            Self::Flac(writer) => (*writer).finish(),
        }
    }
}

fn writer_loop(
    mut consumer: Consumer<f32>,
    mut sink: Sink,
    stop: Arc<AtomicBool>,
    frames_written: Arc<AtomicU64>,
) -> Result<u64, RecordError> {
    let mut left: Option<f32> = None;
    let mut frames = 0_u64;
    loop {
        let mut popped = 0_usize;
        while let Ok(sample) = consumer.pop() {
            if let Some(left_sample) = left.take() {
                sink.push_frame(left_sample, sample)?;
                frames += 1;
            } else {
                left = Some(sample);
            }
            popped += 1;
            if popped >= WRITER_BATCH_SAMPLES {
                break;
            }
        }
        if popped > 0 {
            frames_written.store(frames, Ordering::Relaxed);
        }
        if stop.load(Ordering::Relaxed) && consumer.is_empty() {
            break;
        }
        if popped == 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    sink.finish()?;
    frames_written.store(frames, Ordering::Relaxed);
    Ok(frames)
}

/// Bilan d'un enregistrement terminé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingReport {
    /// Fichier audio écrit.
    pub path: PathBuf,
    /// Format utilisé.
    pub format: RecordingFormat,
    /// Fréquence d'échantillonnage.
    pub sample_rate: u32,
    /// Nombre de trames stéréo écrites.
    pub frames: u64,
    /// Blocs perdus par saturation de la prise master.
    pub overflows: u64,
}

/// Session d'enregistrement du master via une prise lock-free.
pub struct RecordingSession {
    path: PathBuf,
    format: RecordingFormat,
    sample_rate: u32,
    tap_index: usize,
    stop: Arc<AtomicBool>,
    frames_written: Arc<AtomicU64>,
    shared: Arc<EngineShared>,
    join: Option<JoinHandle<Result<u64, RecordError>>>,
}

impl RecordingSession {
    /// Démarre l'enregistrement sur une prise master (`tap_index` 0 ou 1).
    pub fn start(
        engine: &mut EngineHandle,
        config: RecordingConfig,
        tap_index: usize,
    ) -> Result<Self, RecordError> {
        let ring_samples = (config.sample_rate.max(1) as usize)
            .saturating_mul(2)
            .saturating_mul(RECORD_RING_SECONDS)
            .max(4_096);
        // Le sink est créé avant le branchement de la prise : un chemin invalide
        // échoue immédiatement, sans toucher au moteur.
        let sink = Sink::create(config.format, &config.path, config.sample_rate)?;
        let (producer, consumer) = RingBuffer::new(ring_samples);
        engine.attach_master_tap(tap_index, producer)?;
        engine.set_master_tap_active(tap_index, true);
        let stop = Arc::new(AtomicBool::new(false));
        let frames_written = Arc::new(AtomicU64::new(0));
        let path = config.path;
        let format = config.format;
        let sample_rate = config.sample_rate;
        let writer_stop = Arc::clone(&stop);
        let writer_frames = Arc::clone(&frames_written);
        let spawned = thread::Builder::new()
            .name("seamless-record".to_string())
            .spawn(move || writer_loop(consumer, sink, writer_stop, writer_frames));
        let join = match spawned {
            Ok(join) => join,
            Err(error) => {
                engine.set_master_tap_active(tap_index, false);
                let _ = engine.detach_master_tap(tap_index);
                return Err(RecordError::Io(error));
            }
        };
        Ok(Self {
            path,
            format,
            sample_rate,
            tap_index,
            stop,
            frames_written,
            shared: Arc::clone(engine.shared()),
            join: Some(join),
        })
    }

    /// Fichier audio cible.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Nombre de trames écrites jusqu'ici.
    pub fn frames_written(&self) -> u64 {
        self.frames_written.load(Ordering::Relaxed)
    }

    /// Blocs perdus par saturation de la prise master.
    pub fn overflows(&self) -> u64 {
        self.shared.master_tap_overflows(self.tap_index)
    }

    /// Arrête la prise, draine le tampon et finalise le fichier.
    pub fn finish(mut self, engine: &mut EngineHandle) -> Result<RecordingReport, RecordError> {
        engine.set_master_tap_active(self.tap_index, false);
        let _ = engine.detach_master_tap(self.tap_index);
        let deadline = std::time::Instant::now() + Duration::from_millis(100);
        while engine.master_tap_attached(self.tap_index) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        self.stop.store(true, Ordering::Relaxed);
        let frames = match self.join.take() {
            Some(join) => join.join().map_err(|_| RecordError::ThreadPanic)??,
            None => 0,
        };
        Ok(RecordingReport {
            path: self.path.clone(),
            format: self.format,
            sample_rate: self.sample_rate,
            frames,
            overflows: self.overflows(),
        })
    }
}

impl Drop for RecordingSession {
    fn drop(&mut self) {
        // Session abandonnée sans `finish` : la prise doit cesser d'être alimentée.
        self.shared.set_master_tap_active(self.tap_index, false);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Repère de piste pour la génération automatique d'une feuille `.cue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueMarker {
    /// Position de départ en trames audio.
    pub start_frames: u64,
    /// Titre de la piste.
    pub title: String,
    /// Artiste ou interprète.
    pub performer: String,
}

/// Feuille `.cue` complète.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueSheet {
    /// Titre de la session.
    pub title: String,
    /// Interprète principal.
    pub performer: String,
    /// Nom du fichier audio référencé.
    pub file: String,
    /// Type de fichier CUE (`WAVE`, `MP3`, `FLAC`).
    pub file_type: String,
    /// Pistes ordonnées.
    pub tracks: Vec<CueTrack>,
}

/// Piste d'une feuille `.cue`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTrack {
    /// Numéro de piste à partir de 1.
    pub number: u32,
    /// Titre de la piste.
    pub title: String,
    /// Interprète de la piste.
    pub performer: String,
    /// Position `INDEX 01` en trames audio.
    pub start_frames: u64,
}

fn cue_escape(value: &str) -> String {
    value
        .replace(['\r', '\n'], " ")
        .replace('"', "'")
        .trim()
        .to_string()
}

fn cue_time(frames: u64, sample_rate: u32) -> String {
    let total = frames as u128 * 75 / u128::from(sample_rate.max(1));
    let minutes = total / (60 * 75);
    let seconds = (total / 75) % 60;
    let subframes = total % 75;
    format!("{minutes:02}:{seconds:02}:{subframes:02}")
}

impl CueSheet {
    /// Construit une feuille à partir de repères, triés par position.
    pub fn from_markers(
        file: impl Into<String>,
        title: impl Into<String>,
        performer: impl Into<String>,
        file_type: impl Into<String>,
        markers: &[CueMarker],
    ) -> Self {
        let mut ordered = markers.to_vec();
        ordered.sort_by_key(|marker| marker.start_frames);
        let tracks = ordered
            .into_iter()
            .enumerate()
            .map(|(index, marker)| CueTrack {
                number: index as u32 + 1,
                title: marker.title,
                performer: marker.performer,
                start_frames: marker.start_frames,
            })
            .collect();
        Self {
            title: title.into(),
            performer: performer.into(),
            file: file.into(),
            file_type: file_type.into(),
            tracks,
        }
    }

    /// Produit le texte CUE standard, horodaté en minutes/secondes/75es.
    pub fn render(&self, sample_rate: u32) -> String {
        let mut output = String::new();
        output.push_str(&format!("TITLE \"{}\"\n", cue_escape(&self.title)));
        output.push_str(&format!("PERFORMER \"{}\"\n", cue_escape(&self.performer)));
        output.push_str(&format!(
            "FILE \"{}\" {}\n",
            cue_escape(&self.file),
            self.file_type
        ));
        for track in &self.tracks {
            output.push_str(&format!("  TRACK {:02} AUDIO\n", track.number));
            output.push_str(&format!("    TITLE \"{}\"\n", cue_escape(&track.title)));
            output.push_str(&format!(
                "    PERFORMER \"{}\"\n",
                cue_escape(&track.performer)
            ));
            output.push_str(&format!(
                "    INDEX 01 {}\n",
                cue_time(track.start_frames, sample_rate)
            ));
        }
        output
    }

    /// Écrit la feuille `.cue` sur disque.
    pub fn write(&self, path: &Path, sample_rate: u32) -> Result<(), RecordError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.render(sample_rate))?;
        Ok(())
    }
}

/// Chemin `.cue` associé à un fichier audio.
pub fn cue_path_for(audio_path: &Path) -> PathBuf {
    audio_path.with_extension("cue")
}

/// Écrit la feuille `.cue` d'un enregistrement ; sans repère, une piste unique est créée.
pub fn write_cue_for_recording(
    audio_path: &Path,
    title: &str,
    performer: &str,
    markers: &[CueMarker],
    sample_rate: u32,
) -> Result<PathBuf, RecordError> {
    let file_name = audio_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| audio_path.to_string_lossy().into_owned());
    let file_type = match audio_path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3") => "MP3",
        Some("flac") => "FLAC",
        _ => "WAVE",
    };
    let fallback = [CueMarker {
        start_frames: 0,
        title: title.to_string(),
        performer: performer.to_string(),
    }];
    let markers = if markers.is_empty() {
        &fallback[..]
    } else {
        markers
    };
    let sheet = CueSheet::from_markers(file_name, title, performer, file_type, markers);
    let path = cue_path_for(audio_path);
    sheet.write(&path, sample_rate)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i24_conversion_clamps_and_rounds() {
        assert_eq!(float_to_i24(0.0), 0);
        assert_eq!(float_to_i24(1.0), 8_388_607);
        assert_eq!(float_to_i24(-1.0), -8_388_607);
        assert_eq!(float_to_i24(9.0), 8_388_607);
        assert_eq!(float_to_i24(f32::NAN), 0);
    }

    #[test]
    fn cue_time_uses_75_frames_per_second() {
        assert_eq!(cue_time(0, 48_000), "00:00:00");
        assert_eq!(cue_time(48_000, 48_000), "00:01:00");
        assert_eq!(cue_time(32_000, 48_000), "00:00:50");
        assert_eq!(cue_time(48_000 * 61 + 640, 48_000), "01:01:01");
    }

    #[test]
    fn cue_sheet_renders_valid_tracks_sorted_by_time() {
        let markers = vec![
            CueMarker {
                start_frames: 96_000,
                title: "Deuxième \"mix\"".to_string(),
                performer: "DJ B".to_string(),
            },
            CueMarker {
                start_frames: 0,
                title: "Intro".to_string(),
                performer: "DJ A".to_string(),
            },
        ];
        let sheet = CueSheet::from_markers("mix.wav", "Session", "DJ", "WAVE", &markers);
        let rendered = sheet.render(48_000);
        assert!(rendered.contains("FILE \"mix.wav\" WAVE"));
        assert!(rendered.contains("TRACK 01 AUDIO"));
        assert!(rendered.contains("TITLE \"Intro\""));
        assert!(rendered.contains("INDEX 01 00:02:00"));
        assert!(rendered.contains("Deuxième 'mix'"));
        let second = rendered.find("TRACK 02 AUDIO").expect("piste 2");
        let first = rendered.find("TRACK 01 AUDIO").expect("piste 1");
        assert!(first < second);
    }
}
