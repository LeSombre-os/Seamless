//! Backends de sortie audio via cpal.

use std::fmt;
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use rtrb::{Producer, RingBuffer};

use super::engine::{Engine, EngineHandle, EngineShared};

const MAX_CALLBACK_FRAMES: usize = 8_192;
const CUE_RING_SAMPLES: usize = 16_384;

/// Backend audio demandé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    /// ASIO (Windows, feature `asio`).
    Asio,
    /// CoreAudio (macOS).
    CoreAudio,
    /// ALSA (Linux).
    Alsa,
    /// JACK (Linux, feature `jack`).
    Jack,
    /// WASAPI (Windows).
    Wasapi,
    /// Backend par défaut de la plateforme.
    Default,
}

impl BackendKind {
    /// Convertit un nom de configuration en backend.
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "asio" => Self::Asio,
            "coreaudio" => Self::CoreAudio,
            "alsa" => Self::Alsa,
            "jack" => Self::Jack,
            "wasapi" => Self::Wasapi,
            _ => Self::Default,
        }
    }

    /// Nom stable du backend.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asio => "asio",
            Self::CoreAudio => "coreaudio",
            Self::Alsa => "alsa",
            Self::Jack => "jack",
            Self::Wasapi => "wasapi",
            Self::Default => "default",
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Erreur de configuration ou de démarrage audio.
#[derive(Debug)]
pub enum AudioError {
    /// Backend absent de la plateforme ou feature non compilée.
    BackendUnavailable(String),
    /// Aucun périphérique de sortie par défaut.
    NoDefaultDevice,
    /// Périphérique nommé introuvable.
    DeviceNotFound(String),
    /// Format non supporté par la Phase 1.
    UnsupportedFormat(String),
    /// Échec de construction du stream.
    BuildStream(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BackendUnavailable(name) => write!(formatter, "backend indisponible : {name}"),
            Self::NoDefaultDevice => formatter.write_str("aucun périphérique de sortie par défaut"),
            Self::DeviceNotFound(name) => write!(formatter, "périphérique introuvable : {name}"),
            Self::UnsupportedFormat(detail) => {
                write!(formatter, "format audio non supporté : {detail}")
            }
            Self::BuildStream(detail) => write!(formatter, "échec du stream audio : {detail}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Sorties audio démarrées.
pub struct AudioOutput {
    master_stream: Stream,
    cue_stream: Option<Stream>,
    sample_rate: u32,
    backend: BackendKind,
    master_device: String,
    cue_device: Option<String>,
}

impl AudioOutput {
    /// Taux d'échantillonnage effectif.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Backend utilisé.
    pub fn backend(&self) -> BackendKind {
        self.backend
    }

    /// Nom du périphérique master.
    pub fn master_device(&self) -> &str {
        &self.master_device
    }

    /// Nom du périphérique cue.
    pub fn cue_device(&self) -> Option<&str> {
        self.cue_device.as_deref()
    }

    /// Garde les streams vivants jusqu'au drop.
    pub fn keep_alive(&self) {
        let _ = (&self.master_stream, &self.cue_stream);
    }
}

/// Liste les backends réellement disponibles.
pub fn available_backends() -> Vec<BackendKind> {
    let names = cpal::available_hosts()
        .iter()
        .map(|host| host.name().to_ascii_lowercase())
        .collect::<Vec<_>>();
    [
        BackendKind::Asio,
        BackendKind::CoreAudio,
        BackendKind::Alsa,
        BackendKind::Jack,
        BackendKind::Wasapi,
    ]
    .into_iter()
    .filter(|backend| names.iter().any(|name| name == backend.as_str()))
    .collect()
}

/// Taux d'échantillonnage de la sortie par défaut d'un backend.
pub fn default_sample_rate(backend: BackendKind) -> Result<u32, AudioError> {
    let host = host_for(backend)?;
    let device = host
        .default_output_device()
        .ok_or(AudioError::NoDefaultDevice)?;
    let config = device
        .default_output_config()
        .map_err(|error| AudioError::UnsupportedFormat(error.to_string()))?;
    Ok(config.sample_rate())
}

/// Liste les noms des sorties d'un backend.
pub fn list_output_devices(backend: BackendKind) -> Result<Vec<String>, AudioError> {
    let host = host_for(backend)?;
    let devices = host
        .output_devices()
        .map_err(|error| AudioError::BackendUnavailable(error.to_string()))?;
    Ok(devices.map(|device| device.to_string()).collect())
}

fn host_for(backend: BackendKind) -> Result<cpal::Host, AudioError> {
    if backend == BackendKind::Default {
        return Ok(cpal::default_host());
    }
    let host_id = cpal::available_hosts()
        .into_iter()
        .find(|host| host.name().eq_ignore_ascii_case(backend.as_str()))
        .ok_or_else(|| AudioError::BackendUnavailable(backend.as_str().to_string()))?;
    cpal::host_from_id(host_id).map_err(|error| AudioError::BackendUnavailable(error.to_string()))
}

fn select_device(host: &cpal::Host, name: Option<&str>) -> Result<Device, AudioError> {
    if let Some(name) = name {
        let devices = host
            .output_devices()
            .map_err(|error| AudioError::BackendUnavailable(error.to_string()))?;
        for device in devices {
            if device.to_string() == name {
                return Ok(device);
            }
        }
        return Err(AudioError::DeviceNotFound(name.to_string()));
    }
    host.default_output_device()
        .ok_or(AudioError::NoDefaultDevice)
}

/// Démarre les sorties master et cue et construit le moteur au taux réel du stream.
pub fn start_output<F>(
    backend: BackendKind,
    master_device: Option<&str>,
    cue_device: Option<&str>,
    build_engine: F,
) -> Result<(AudioOutput, EngineHandle), AudioError>
where
    F: FnOnce(u32) -> (Engine, EngineHandle),
{
    let host = host_for(backend)?;
    let master = select_device(&host, master_device)?;
    let master_supported = master
        .default_output_config()
        .map_err(|error| AudioError::UnsupportedFormat(error.to_string()))?;
    if master_supported.sample_format() != SampleFormat::F32 {
        return Err(AudioError::UnsupportedFormat(
            "la Phase 1 exige une sortie f32".to_string(),
        ));
    }
    let master_name = master.to_string();
    let config: StreamConfig = master_supported.config();
    let sample_rate = config.sample_rate;
    let channels = config.channels as usize;
    let master_for_stream = master.clone();

    let cue = cue_device
        .map(|name| select_device(&host, Some(name)))
        .transpose()?;
    let cue_name = cue.as_ref().map(|device| device.to_string());
    if let Some(cue_device) = cue.as_ref() {
        let cue_supported = cue_device
            .default_output_config()
            .map_err(|error| AudioError::UnsupportedFormat(error.to_string()))?;
        if cue_supported.sample_format() != SampleFormat::F32
            || cue_supported.channels() != 2
            || cue_supported.sample_rate() != sample_rate
        {
            return Err(AudioError::UnsupportedFormat(
                "la sortie cue doit être f32, stéréo et au même taux que le master".to_string(),
            ));
        }
    }

    let (cue_producer, mut cue_consumer) = RingBuffer::new(CUE_RING_SAMPLES);
    let mut cue_producer = if cue.is_some() {
        Some(cue_producer)
    } else {
        None
    };
    let (engine, handle) = build_engine(sample_rate);
    let shared = Arc::clone(engine.shared());
    let mut engine = engine;
    let mut scratch = MasterScratch::new();
    let master_error_shared = Arc::clone(&shared);
    let cue_error_shared = Arc::clone(&shared);
    let master_stream = master_for_stream
        .build_output_stream(
            config,
            move |data: &mut [f32], _| {
                process_master_callback(
                    &mut engine,
                    data,
                    channels,
                    &mut scratch,
                    cue_producer.as_mut(),
                );
            },
            move |_error| master_error_shared.report_device_error(),
            None,
        )
        .map_err(|error| AudioError::BuildStream(error.to_string()))?;

    let cue_stream = if let Some(cue_device) = cue {
        let cue_supported = cue_device
            .default_output_config()
            .map_err(|error| AudioError::UnsupportedFormat(error.to_string()))?;
        let cue_config: StreamConfig = cue_supported.config();
        let cue_shared = Arc::clone(&cue_error_shared);
        let cue_stream = cue_device
            .build_output_stream(
                cue_config,
                move |data: &mut [f32], _| {
                    process_cue_callback(&mut cue_consumer, data, &cue_shared);
                },
                move |_error| cue_error_shared.report_device_error(),
                None,
            )
            .map_err(|error| AudioError::BuildStream(error.to_string()))?;
        master_stream.play().map_err(|error| {
            AudioError::BuildStream(format!("démarrage master impossible : {error}"))
        })?;
        cue_stream.play().map_err(|error| {
            AudioError::BuildStream(format!("démarrage cue impossible : {error}"))
        })?;
        Some(cue_stream)
    } else {
        master_stream.play().map_err(|error| {
            AudioError::BuildStream(format!("démarrage master impossible : {error}"))
        })?;
        None
    };

    Ok((
        AudioOutput {
            master_stream,
            cue_stream,
            sample_rate,
            backend,
            master_device: master_name,
            cue_device: cue_name,
        },
        handle,
    ))
}

struct MasterScratch {
    master: Vec<f32>,
    cue: Vec<f32>,
}

impl MasterScratch {
    fn new() -> Self {
        Self {
            master: vec![0.0; MAX_CALLBACK_FRAMES * 2],
            cue: vec![0.0; MAX_CALLBACK_FRAMES * 2],
        }
    }
}

fn process_master_callback(
    engine: &mut Engine,
    data: &mut [f32],
    channels: usize,
    scratch: &mut MasterScratch,
    mut cue_producer: Option<&mut Producer<f32>>,
) {
    if channels == 0 {
        engine.shared().report_xrun();
        engine.shared().report_device_error();
        data.fill(0.0);
        return;
    }
    let frames = data.len() / channels;
    if frames == 0 || frames > MAX_CALLBACK_FRAMES {
        engine.shared().report_xrun();
        engine.shared().report_device_error();
        data.fill(0.0);
        return;
    }
    let cue = &mut scratch.cue[..frames * 2];
    match channels {
        2 => engine.render(data, cue),
        1 => {
            engine.render(&mut scratch.master[..frames * 2], cue);
            for frame in 0..frames {
                data[frame] = (scratch.master[frame * 2] + scratch.master[frame * 2 + 1]) * 0.5;
            }
        }
        _ => {
            engine.render(&mut scratch.master[..frames * 2], cue);
            data.fill(0.0);
            for frame in 0..frames {
                data[frame * channels] = scratch.master[frame * 2];
                data[frame * channels + 1] = scratch.master[frame * 2 + 1];
            }
        }
    }
    if let Some(producer) = cue_producer.as_mut() {
        if push_cue(producer, cue) {
            engine.shared().report_cue_overflow();
        }
    }
}

fn process_cue_callback(
    consumer: &mut rtrb::Consumer<f32>,
    data: &mut [f32],
    shared: &EngineShared,
) {
    let mut index = 0;
    while index + 1 < data.len() {
        if consumer.slots() < 2 {
            shared.report_cue_underrun();
            for sample in &mut data[index..] {
                *sample = 0.0;
            }
            return;
        }
        let left = consumer.pop().unwrap_or(0.0);
        let right = consumer.pop().unwrap_or(0.0);
        data[index] = left;
        data[index + 1] = right;
        index += 2;
    }
    if index < data.len() {
        data[index] = 0.0;
    }
}

/// Pousse des trames stéréo complètes ; retourne `true` si le ring est plein.
fn push_cue(producer: &mut Producer<f32>, samples: &[f32]) -> bool {
    let mut index = 0;
    while index + 1 < samples.len() {
        if producer.slots() < 2 {
            return true;
        }
        let _ = producer.push(samples[index]);
        let _ = producer.push(samples[index + 1]);
        index += 2;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_names_round_trip() {
        for backend in [
            BackendKind::Asio,
            BackendKind::CoreAudio,
            BackendKind::Alsa,
            BackendKind::Jack,
            BackendKind::Wasapi,
            BackendKind::Default,
        ] {
            assert_eq!(BackendKind::from_name(backend.as_str()), backend);
        }
    }

    #[test]
    fn unknown_backend_falls_back_to_default() {
        assert_eq!(BackendKind::from_name("inconnu"), BackendKind::Default);
    }

    #[test]
    fn backend_display_and_errors_are_readable() {
        assert_eq!(BackendKind::Asio.to_string(), "asio");
        assert_eq!(BackendKind::Default.to_string(), "default");
        assert!(AudioError::NoDefaultDevice.to_string().contains("aucun"));
        assert!(AudioError::DeviceNotFound("x".to_string())
            .to_string()
            .contains("introuvable"));
        assert!(AudioError::UnsupportedFormat("x".to_string())
            .to_string()
            .contains("non supporté"));
        assert!(AudioError::BuildStream("x".to_string())
            .to_string()
            .contains("stream"));
        assert!(AudioError::BackendUnavailable("x".to_string())
            .to_string()
            .contains("indisponible"));
    }

    #[test]
    fn available_backends_have_stable_names() {
        for backend in available_backends() {
            assert!(!backend.as_str().is_empty());
        }
    }

    #[test]
    fn unavailable_backend_is_reported() {
        let result = list_output_devices(BackendKind::Asio);
        assert!(result.is_err());
        let result = start_output(BackendKind::Asio, None, None, |rate| {
            Engine::new(rate as f32)
        });
        assert!(result.is_err());
    }

    #[test]
    fn missing_device_name_is_reported() {
        let host = cpal::default_host();
        assert!(select_device(&host, Some("__seamless_absent__")).is_err());
    }

    #[test]
    fn master_callback_handles_stereo_mono_and_multichannel() {
        let (mut engine, _handle) = Engine::new(48_000.0);
        let mut scratch = MasterScratch::new();
        let mut stereo = vec![0.0; 8];
        process_master_callback(&mut engine, &mut stereo, 2, &mut scratch, None);
        assert!(stereo.iter().all(|sample| *sample == 0.0));

        let mut mono = vec![0.0; 4];
        process_master_callback(&mut engine, &mut mono, 1, &mut scratch, None);
        assert_eq!(mono.len(), 4);

        let mut six = vec![0.0; 24];
        process_master_callback(&mut engine, &mut six, 6, &mut scratch, None);
        assert_eq!(six.len(), 24);
        assert_eq!(engine.shared().xruns(), 0);
    }

    #[test]
    fn master_callback_counts_bad_layouts() {
        let (mut engine, _handle) = Engine::new(48_000.0);
        let mut scratch = MasterScratch::new();
        let mut empty: [f32; 0] = [];
        process_master_callback(&mut engine, &mut empty, 2, &mut scratch, None);
        assert_eq!(engine.shared().xruns(), 1);

        let mut oversized = vec![0.0; (MAX_CALLBACK_FRAMES + 1) * 2];
        process_master_callback(&mut engine, &mut oversized, 2, &mut scratch, None);
        assert_eq!(engine.shared().xruns(), 2);

        let mut no_channels = vec![0.0; 4];
        process_master_callback(&mut engine, &mut no_channels, 0, &mut scratch, None);
        assert_eq!(engine.shared().xruns(), 3);
    }

    #[test]
    fn cue_callback_counts_underruns() {
        let (engine, _handle) = Engine::new(48_000.0);
        let shared = Arc::clone(engine.shared());
        let (mut producer, mut consumer) = RingBuffer::new(8);
        for sample in [1.0, 2.0, 3.0, 4.0] {
            producer.push(sample).expect("push");
        }
        let mut data = [0.0; 6];
        process_cue_callback(&mut consumer, &mut data, &shared);
        assert_eq!(data[..4], [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(data[4..], [0.0, 0.0]);
        assert_eq!(shared.cue_underruns(), 1);
        assert_eq!(shared.xruns(), 0);
    }

    #[test]
    fn cue_push_reports_a_full_ring_once() {
        let (mut producer, _consumer) = RingBuffer::new(2);
        assert!(push_cue(&mut producer, &[1.0, 2.0, 3.0, 4.0]));
        assert_eq!(producer.slots(), 0);
    }
}
