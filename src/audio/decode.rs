//! Décodage des formats audio et alimentation des platines.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};
use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;
use symphonia::default::{get_codecs, get_probe};

use crate::analysis::{AnalysisResult, StreamingAnalyzer};
use crate::deck::PlaybackControl;

/// Erreur de décodage ou d'ouverture d'un fichier audio.
#[derive(Debug)]
pub enum DecodeError {
    /// Erreur d'entrée/sortie.
    Io(io::Error),
    /// Erreur du décodeur Symphonia.
    Symphonia(SymphoniaError),
    /// Format sans piste audio exploitable.
    NoAudioTrack,
    /// Format non supporté par la Phase 1.
    Unsupported(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "erreur d'E/S : {error}"),
            Self::Symphonia(error) => write!(formatter, "erreur audio : {error}"),
            Self::NoAudioTrack => formatter.write_str("aucune piste audio dans le fichier"),
            Self::Unsupported(message) => write!(formatter, "format non supporté : {message}"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<io::Error> for DecodeError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<SymphoniaError> for DecodeError {
    fn from(error: SymphoniaError) -> Self {
        Self::Symphonia(error)
    }
}

/// Audio décodé, en stéréo entrelacée et au taux demandé.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedAudio {
    /// Échantillons stéréo entrelacés.
    pub samples: Vec<f32>,
    /// Taux d'échantillonnage de sortie.
    pub sample_rate: u32,
    /// Durée en secondes.
    pub duration_seconds: f64,
}

/// Décode un fichier entier hors du thread audio.
///
/// `target_rate` permet de rééchantillonner vers le taux du périphérique.
pub fn decode_file(path: &Path, target_rate: Option<u32>) -> Result<DecodedAudio, DecodeError> {
    let file = File::open(path)?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = get_probe().probe(
        &Hint::new(),
        source,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::NoAudioTrack)?;
    let track_id = track.id;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| DecodeError::Unsupported("paramètres audio absents".to_string()))?;
    let mut decoder = get_codecs()
        .make_audio_decoder(codec_params, &AudioDecoderOptions::default())
        .map_err(DecodeError::Symphonia)?;

    let mut native = Vec::new();
    let mut packet_samples = Vec::new();
    let mut stereo = Vec::new();
    let mut source_rate = 0_u32;
    let mut source_channels = 0_usize;

    while let Some(packet) = format.next_packet()? {
        if packet.track_id != track_id {
            continue;
        }
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(error) => return Err(DecodeError::Symphonia(error)),
        };
        let spec = buffer.spec();
        if source_rate == 0 {
            source_rate = spec.rate();
            source_channels = spec.channels().count();
        } else if spec.rate() != source_rate || spec.channels().count() != source_channels {
            return Err(DecodeError::Unsupported(
                "le taux ou le nombre de canaux change en cours de fichier".to_string(),
            ));
        }
        copy_stereo(&buffer, &mut packet_samples, &mut stereo);
        native.extend_from_slice(&stereo);
    }

    if source_rate == 0 || native.is_empty() {
        return Err(DecodeError::Unsupported("fichier audio vide".to_string()));
    }

    let output_rate = target_rate.unwrap_or(source_rate);
    let mut resampler = LinearResampler::new(source_rate, output_rate);
    let mut output = Vec::with_capacity(
        (native.len() as f64 * output_rate as f64 / source_rate as f64).ceil() as usize,
    );
    resampler.process(&native, &mut output);
    resampler.finish(&mut output);

    let frames = output.len() / 2;
    Ok(DecodedAudio {
        samples: output,
        sample_rate: output_rate,
        duration_seconds: frames as f64 / output_rate as f64,
    })
}

/// Analyse un fichier en streaming, sans conserver la piste entière en RAM.
pub fn analyze_file(path: &Path) -> Result<AnalysisResult, DecodeError> {
    let file = File::open(path)?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = get_probe().probe(
        &Hint::new(),
        source,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::NoAudioTrack)?;
    let track_id = track.id;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| DecodeError::Unsupported("paramètres audio absents".to_string()))?;
    let mut decoder = get_codecs()
        .make_audio_decoder(codec_params, &AudioDecoderOptions::default())
        .map_err(DecodeError::Symphonia)?;

    let mut packet_samples = Vec::new();
    let mut stereo = Vec::new();
    let mut mono = Vec::new();
    let mut analyzer: Option<StreamingAnalyzer> = None;
    let mut source_rate = 0_u32;
    let mut source_channels = 0_usize;

    while let Some(packet) = format.next_packet()? {
        if packet.track_id != track_id {
            continue;
        }
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(error) => return Err(DecodeError::Symphonia(error)),
        };
        let spec = buffer.spec();
        if source_rate == 0 {
            source_rate = spec.rate();
            if source_rate == 0 {
                return Err(DecodeError::Unsupported(
                    "fréquence d'échantillonnage nulle".to_string(),
                ));
            }
            source_channels = spec.channels().count();
            analyzer = Some(StreamingAnalyzer::new(source_rate));
        } else if spec.rate() != source_rate || spec.channels().count() != source_channels {
            return Err(DecodeError::Unsupported(
                "le taux ou le nombre de canaux change en cours de fichier".to_string(),
            ));
        }
        copy_stereo(&buffer, &mut packet_samples, &mut stereo);
        mono.clear();
        mono.extend(
            stereo
                .as_chunks::<2>()
                .0
                .iter()
                .map(|frame| (frame[0] + frame[1]) * 0.5),
        );
        if let Some(analyzer) = analyzer.as_mut() {
            analyzer.push(&mono);
        }
    }

    analyzer
        .map(StreamingAnalyzer::finish)
        .filter(|result| result.duration_seconds > 0.0)
        .ok_or_else(|| DecodeError::Unsupported("fichier audio vide".to_string()))
}

/// Handle d'une platine décodée en arrière-plan.
pub struct DecoderHandle {
    consumer: Option<Consumer<f32>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl DecoderHandle {
    /// Récupère le consommateur à brancher sur une platine.
    pub fn take_consumer(&mut self) -> Option<Consumer<f32>> {
        self.consumer.take()
    }

    /// Demande l'arrêt du thread de décodage.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for DecoderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Lance le décodage streaming d'un fichier vers un ring buffer.
///
/// La capacité est exprimée en échantillons stéréo entrelacés.
pub fn spawn_decoder(
    path: &Path,
    target_rate: u32,
    capacity: usize,
) -> Result<DecoderHandle, DecodeError> {
    spawn_decoder_controlled(path, target_rate, capacity, None)
}

/// Lance le décodage et applique les demandes de seek du contrôle de lecture.
///
/// Les échantillons déjà présents dans le ring avant le seek restent audibles :
/// le producteur ne peut pas vider le ring. La position publiée est celle du
/// seek demandé.
pub fn spawn_decoder_controlled(
    path: &Path,
    target_rate: u32,
    capacity: usize,
    control: Option<Arc<PlaybackControl>>,
) -> Result<DecoderHandle, DecodeError> {
    let file = File::open(path)?;
    let source = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = get_probe().probe(
        &Hint::new(),
        source,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::NoAudioTrack)?;
    let track_id = track.id;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or_else(|| DecodeError::Unsupported("paramètres audio absents".to_string()))?;
    let decoder = get_codecs()
        .make_audio_decoder(codec_params, &AudioDecoderOptions::default())
        .map_err(DecodeError::Symphonia)?;

    let (mut producer, consumer) = RingBuffer::new(capacity.max(2));
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let join = thread::Builder::new()
        .name("seamless-decode".to_string())
        .spawn(move || {
            decode_loop(
                &mut format,
                decoder,
                track_id,
                target_rate,
                &mut producer,
                &thread_stop,
                control.as_deref(),
            );
        })
        .map_err(DecodeError::Io)?;

    Ok(DecoderHandle {
        consumer: Some(consumer),
        stop,
        join: Some(join),
    })
}

fn decode_loop(
    format: &mut Box<dyn symphonia::core::formats::FormatReader>,
    mut decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track_id: u32,
    target_rate: u32,
    producer: &mut Producer<f32>,
    stop: &AtomicBool,
    control: Option<&PlaybackControl>,
) {
    let mut resampler: Option<LinearResampler> = None;
    let mut packet_samples = Vec::new();
    let mut stereo = Vec::new();
    let mut resampled = Vec::new();

    while !stop.load(Ordering::Relaxed) {
        if let Some(control) = control {
            if let Some((frames, generation)) = control.take_seek_with_generation() {
                let seek_frames = if control.seek_handshake() {
                    frames.saturating_sub(control.seek_preroll())
                } else {
                    frames
                };
                let seconds = seek_frames as f64 / target_rate.max(1) as f64;
                let mut reached = frames;
                if let Some(time) = Time::try_from_secs_f64(seconds) {
                    let seek = SeekTo::Time {
                        time,
                        track_id: Some(track_id),
                    };
                    if format.seek(SeekMode::Accurate, seek).is_ok() {
                        if let Some(resampler) = resampler.as_mut() {
                            resampler.reset();
                        }
                        control.publish_position(frames);
                    } else {
                        reached = control.position_frames();
                    }
                } else {
                    reached = control.position_frames();
                }
                control.acknowledge_seek(generation, reached);
                if control.seek_handshake() {
                    while !stop.load(Ordering::Relaxed)
                        && !producer.is_abandoned()
                        && control.seek_drain_ack() < generation
                    {
                        thread::park_timeout(Duration::from_millis(1));
                    }
                    if stop.load(Ordering::Relaxed) || producer.is_abandoned() {
                        return;
                    }
                }
            }
        }
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) | Err(_) => break,
        };
        if packet.track_id != track_id {
            continue;
        }
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let rate = buffer.spec().rate();
        let resampler = resampler.get_or_insert_with(|| LinearResampler::new(rate, target_rate));
        copy_stereo(&buffer, &mut packet_samples, &mut stereo);
        resampler.process(&stereo, &mut resampled);
        if !push_samples(producer, &resampled, stop) {
            return;
        }
    }

    if let Some(resampler) = resampler.as_mut() {
        resampled.clear();
        resampler.finish(&mut resampled);
        let _ = push_samples(producer, &resampled, stop);
    }
}

fn copy_stereo(buffer: &GenericAudioBufferRef<'_>, storage: &mut Vec<f32>, stereo: &mut Vec<f32>) {
    storage.resize(buffer.samples_interleaved(), 0.0);
    buffer.copy_to_slice_interleaved(&mut *storage);
    let channels = buffer.spec().channels().count().max(1);
    stereo.clear();
    stereo.reserve(buffer.frames() * 2);
    for frame in storage.chunks_exact(channels) {
        let left = frame[0];
        let right = frame.get(1).copied().unwrap_or(left);
        stereo.push(left);
        stereo.push(right);
    }
}

fn push_samples(producer: &mut Producer<f32>, samples: &[f32], stop: &AtomicBool) -> bool {
    let mut index = 0;
    while index + 1 < samples.len() {
        loop {
            if producer.is_abandoned() || stop.load(Ordering::Relaxed) {
                return false;
            }
            if producer.slots() >= 2 {
                let _ = producer.push(samples[index]);
                let _ = producer.push(samples[index + 1]);
                break;
            }
            // Attente hors callback : le consommateur audio libère les trames.
            thread::park_timeout(Duration::from_millis(1));
        }
        index += 2;
    }
    true
}

/// Rééchantillonneur linéaire à état, utilisé hors callback.
struct LinearResampler {
    step: f64,
    position: f64,
    previous: [f32; 2],
    initialized: bool,
}

impl LinearResampler {
    fn new(source_rate: u32, target_rate: u32) -> Self {
        Self {
            step: source_rate as f64 / target_rate as f64,
            position: 0.0,
            previous: [0.0; 2],
            initialized: false,
        }
    }

    fn reset(&mut self) {
        self.position = 0.0;
        self.previous = [0.0; 2];
        self.initialized = false;
    }

    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        output.clear();
        for frame in input.as_chunks::<2>().0 {
            let current = [frame[0], frame[1]];
            if !self.initialized {
                output.extend_from_slice(&current);
                self.previous = current;
                self.position = self.step;
                self.initialized = true;
                continue;
            }
            while self.position <= 1.0 {
                let t = self.position as f32;
                output.push(self.previous[0] + (current[0] - self.previous[0]) * t);
                output.push(self.previous[1] + (current[1] - self.previous[1]) * t);
                self.position += self.step;
            }
            self.previous = current;
            self.position -= 1.0;
        }
    }

    fn finish(&mut self, output: &mut Vec<f32>) {
        if !self.initialized {
            return;
        }
        while self.position < 1.0 {
            output.push(self.previous[0]);
            output.push(self.previous[1]);
            self.position += self.step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_an_error() {
        let result = decode_file(Path::new("fichier-inexistant.wav"), None);
        assert!(result.is_err());
    }

    #[test]
    fn same_rate_resampler_keeps_frame_count() {
        let mut resampler = LinearResampler::new(48_000, 48_000);
        let input = [0.0, 0.0, 0.25, -0.25, 0.5, -0.5, 0.75, -0.75];
        let mut output = Vec::new();
        resampler.process(&input, &mut output);
        resampler.finish(&mut output);
        assert_eq!(output.len(), input.len());
    }

    #[test]
    fn decode_errors_are_readable() {
        assert!(DecodeError::NoAudioTrack
            .to_string()
            .contains("piste audio"));
        assert!(DecodeError::Unsupported("x".to_string())
            .to_string()
            .contains("non supporté"));
        let io_error = DecodeError::from(io::Error::new(io::ErrorKind::NotFound, "absent"));
        assert!(io_error.to_string().contains("E/S"));
    }

    #[test]
    fn resampler_handles_downsampling_and_empty_input() {
        let mut resampler = LinearResampler::new(48_000, 24_000);
        let mut output = Vec::new();
        resampler.process(&[], &mut output);
        assert!(output.is_empty());
        resampler.finish(&mut output);
        assert!(output.is_empty());

        let input = vec![0.0_f32; 4_800];
        resampler.process(&input, &mut output);
        resampler.finish(&mut output);
        assert!((output.len() as i64 - 2_400).abs() <= 4);
    }

    #[test]
    fn resampler_reset_restarts_interpolation() {
        let mut resampler = LinearResampler::new(48_000, 48_000);
        let mut output = Vec::new();
        resampler.process(&[0.5, -0.5, 0.25, -0.25], &mut output);
        resampler.reset();
        output.clear();
        resampler.process(&[0.75, -0.75], &mut output);
        assert_eq!(output, [0.75, -0.75]);
    }

    #[test]
    fn missing_stream_file_is_an_error() {
        let path = std::env::temp_dir().join("seamless-absent-stream.wav");
        assert!(spawn_decoder(&path, 48_000, 1_024).is_err());
    }

    #[test]
    fn upsampling_increases_frame_count() {
        let mut resampler = LinearResampler::new(24_000, 48_000);
        let input = [0.0, 0.0, 1.0, -1.0];
        let mut output = Vec::new();
        resampler.process(&input, &mut output);
        resampler.finish(&mut output);
        assert!(output.len() >= input.len() * 2 - 2);
    }
}
