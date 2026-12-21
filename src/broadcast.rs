//! Diffusion Icecast / Shoutcast d'un flux MP3 320 kbit/s issu du master.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rtrb::RingBuffer;

use crate::audio::engine::{EngineHandle, EngineShared};
use crate::audio::record::{Mp3Writer, RecordError};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const BROADCAST_RING_SECONDS: usize = 4;
const SOURCE_BATCH_SAMPLES: usize = 8_192;

/// Protocole de diffusion HTTP source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastProtocol {
    /// Icecast (source HTTP `PUT`).
    Icecast,
    /// Shoutcast (source HTTP compatible DNAS v2, en-têtes `icy-*`).
    Shoutcast,
}

impl BroadcastProtocol {
    /// Libellé affiché dans l'interface.
    pub fn label(self) -> &'static str {
        match self {
            Self::Icecast => "Icecast",
            Self::Shoutcast => "Shoutcast",
        }
    }
}

/// Configuration d'un serveur de diffusion.
#[derive(Debug, Clone)]
pub struct BroadcastConfig {
    /// Protocole du serveur.
    pub protocol: BroadcastProtocol,
    /// Hôte ou adresse IP.
    pub host: String,
    /// Port TCP.
    pub port: u16,
    /// Point de montage Icecast (ex. `/stream`).
    pub mount: String,
    /// Mot de passe source.
    pub password: String,
    /// Utilisateur source (généralement `source`).
    pub source_user: String,
    /// Nom affiché du flux.
    pub name: String,
    /// Genre musical.
    pub genre: String,
    /// Description du flux.
    pub description: String,
    /// Annuaire public activé.
    pub public: bool,
    /// Fréquence d'échantillonnage du master.
    pub sample_rate: u32,
    /// Débit MP3 en kbit/s (320 par défaut).
    pub bitrate_kbps: u32,
}

impl BroadcastConfig {
    /// Construit une configuration Icecast/Shoutcast avec des valeurs par défaut.
    pub fn new(
        protocol: BroadcastProtocol,
        host: impl Into<String>,
        port: u16,
        password: impl Into<String>,
    ) -> Self {
        Self {
            protocol,
            host: host.into(),
            port,
            mount: "/stream".to_string(),
            password: password.into(),
            source_user: "source".to_string(),
            name: "Seamless Live".to_string(),
            genre: "DJ Mix".to_string(),
            description: "Mix temps réel Seamless V2".to_string(),
            public: false,
            sample_rate: 48_000,
            bitrate_kbps: 320,
        }
    }

    fn validate(&self) -> Result<(), BroadcastError> {
        if self.host.trim().is_empty() || self.host.contains(['\r', '\n', ' ']) {
            return Err(BroadcastError::Config("hôte invalide".to_string()));
        }
        if self.port == 0 {
            return Err(BroadcastError::Config("port invalide".to_string()));
        }
        if !self.mount.starts_with('/')
            || self.mount.contains(['\r', '\n', ' '])
            || self.mount.len() < 2
        {
            return Err(BroadcastError::Config(
                "point de montage invalide (commencer par /)".to_string(),
            ));
        }
        if self.password.is_empty() || self.password.contains(['\r', '\n']) {
            return Err(BroadcastError::Config("mot de passe invalide".to_string()));
        }
        if self.source_user.is_empty() || self.source_user.contains(['\r', '\n', ':']) {
            return Err(BroadcastError::Config(
                "utilisateur source invalide".to_string(),
            ));
        }
        if !matches!(self.bitrate_kbps, 128 | 160 | 192 | 256 | 320) {
            return Err(BroadcastError::Config(
                "débit MP3 non pris en charge (128/160/192/256/320)".to_string(),
            ));
        }
        Ok(())
    }

    /// Construit les en-têtes HTTP source sans secret de transport supplémentaire.
    pub fn request_headers(&self) -> Result<String, BroadcastError> {
        self.validate()?;
        let authorization =
            base64_encode(format!("{}:{}", self.source_user, self.password).as_bytes());
        let name = clean_header_value(&self.name);
        let genre = clean_header_value(&self.genre);
        let description = clean_header_value(&self.description);
        let host = clean_header_value(&self.host);
        let public = u8::from(self.public);
        let user_agent = format!("Seamless/{}", crate::VERSION);
        let headers = match self.protocol {
            BroadcastProtocol::Icecast => format!(
                "PUT {} HTTP/1.1\r\n\
                 Host: {}:{}\r\n\
                 Authorization: Basic {}\r\n\
                 Content-Type: audio/mpeg\r\n\
                 Ice-Name: {}\r\n\
                 Ice-Genre: {}\r\n\
                 Ice-Description: {}\r\n\
                 Ice-Public: {}\r\n\
                 User-Agent: {}\r\n\
                 Connection: close\r\n\r\n",
                self.mount,
                host,
                self.port,
                authorization,
                name,
                genre,
                description,
                public,
                user_agent
            ),
            BroadcastProtocol::Shoutcast => format!(
                "PUT {} HTTP/1.1\r\n\
                 Host: {}:{}\r\n\
                 Authorization: Basic {}\r\n\
                 Content-Type: audio/mpeg\r\n\
                 icy-name: {}\r\n\
                 icy-genre: {}\r\n\
                 icy-description: {}\r\n\
                 icy-pub: {}\r\n\
                 icy-br: {}\r\n\
                 User-Agent: {}\r\n\
                 Connection: close\r\n\r\n",
                self.mount,
                host,
                self.port,
                authorization,
                name,
                genre,
                description,
                public,
                self.bitrate_kbps,
                user_agent
            ),
        };
        Ok(headers)
    }
}

fn clean_header_value(value: &str) -> String {
    value
        .replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(first >> 2) as usize] as char);
        output.push(TABLE[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[(((second & 0x0F) << 2) | (third >> 6)) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(third & 0x3F) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

/// Erreur de diffusion.
#[derive(Debug)]
pub enum BroadcastError {
    /// Configuration invalide.
    Config(String),
    /// Erreur réseau.
    Io(std::io::Error),
    /// Le serveur a refusé la source.
    Http(u16, String),
    /// Erreur d'encodage MP3.
    Record(RecordError),
    /// Thread d'envoi interrompu.
    ThreadPanic,
}

impl std::fmt::Display for BroadcastError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(message) => write!(formatter, "configuration diffusion : {message}"),
            Self::Io(error) => write!(formatter, "réseau diffusion : {error}"),
            Self::Http(code, line) => write!(formatter, "serveur {code} : {line}"),
            Self::Record(error) => write!(formatter, "encodage diffusion : {error}"),
            Self::ThreadPanic => formatter.write_str("thread de diffusion interrompu"),
        }
    }
}

impl std::error::Error for BroadcastError {}

impl From<std::io::Error> for BroadcastError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<RecordError> for BroadcastError {
    fn from(error: RecordError) -> Self {
        Self::Record(error)
    }
}

fn connect(config: &BroadcastConfig) -> Result<TcpStream, BroadcastError> {
    let mut addresses = (config.host.as_str(), config.port)
        .to_socket_addrs()
        .map_err(BroadcastError::Io)?;
    let address = addresses
        .next()
        .ok_or_else(|| BroadcastError::Config("aucune adresse résolue".to_string()))?;
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(config.request_headers()?.as_bytes())?;
    stream.flush()?;
    let mut response = Vec::new();
    let mut buffer = [0_u8; 512];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                response.extend_from_slice(&buffer[..count]);
                if response.windows(4).any(|window| window == b"\r\n\r\n")
                    || response.windows(2).any(|window| window == b"\n\n")
                    || response.len() > 2048
                {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(error) => return Err(BroadcastError::Io(error)),
        }
    }
    if !response.is_empty() {
        let text = String::from_utf8_lossy(&response);
        let line = text.lines().next().unwrap_or_default().trim().to_string();
        let code = line
            .split_whitespace()
            .find_map(|token| token.parse::<u16>().ok())
            .unwrap_or(0);
        if !(100..=299).contains(&code) {
            return Err(BroadcastError::Http(code, line));
        }
    }
    stream.set_read_timeout(None)?;
    Ok(stream)
}

fn broadcast_loop(
    mut consumer: rtrb::Consumer<f32>,
    mut encoder: Mp3Writer<TcpStream>,
    stop: Arc<AtomicBool>,
) -> Result<u64, BroadcastError> {
    let mut left: Option<f32> = None;
    let mut frames = 0_u64;
    let mut batch = Vec::with_capacity(SOURCE_BATCH_SAMPLES);
    loop {
        let mut popped = 0_usize;
        while let Ok(sample) = consumer.pop() {
            if let Some(left_sample) = left.take() {
                batch.push(left_sample);
                batch.push(sample);
                frames += 1;
            } else {
                left = Some(sample);
            }
            popped += 1;
            if popped >= SOURCE_BATCH_SAMPLES {
                break;
            }
        }
        if !batch.is_empty() {
            encoder.write_pcm(&batch)?;
            batch.clear();
        }
        if stop.load(Ordering::Relaxed) && consumer.is_empty() {
            break;
        }
        if popped == 0 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    encoder.finish()?;
    Ok(frames)
}

/// Bilan d'une diffusion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastStats {
    /// Trames audio envoyées.
    pub frames: u64,
    /// Blocs perdus par saturation de la prise master.
    pub overflows: u64,
}

/// Session de diffusion active.
pub struct BroadcastSession {
    tap_index: usize,
    stop: Arc<AtomicBool>,
    shared: Arc<EngineShared>,
    join: Option<JoinHandle<Result<u64, BroadcastError>>>,
}

impl BroadcastSession {
    /// Se connecte au serveur puis diffuse la prise master en MP3.
    pub fn start(
        engine: &mut EngineHandle,
        config: BroadcastConfig,
        tap_index: usize,
    ) -> Result<Self, BroadcastError> {
        // Connexion, en-têtes et réponse HTTP sont validés ici : une source
        // refusée (401) ou un serveur injoignable remonte depuis `start`.
        let stream = connect(&config)?;
        let encoder = Mp3Writer::new(stream, config.sample_rate, config.bitrate_kbps)?;
        let ring_samples = (config.sample_rate.max(1) as usize)
            .saturating_mul(2)
            .saturating_mul(BROADCAST_RING_SECONDS)
            .max(4_096);
        let (producer, consumer) = RingBuffer::new(ring_samples);
        engine
            .attach_master_tap(tap_index, producer)
            .map_err(|error| BroadcastError::Config(error.to_string()))?;
        engine.set_master_tap_active(tap_index, true);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let spawned = thread::Builder::new()
            .name("seamless-broadcast".to_string())
            .spawn(move || broadcast_loop(consumer, encoder, worker_stop));
        let join = match spawned {
            Ok(join) => join,
            Err(error) => {
                engine.set_master_tap_active(tap_index, false);
                let _ = engine.detach_master_tap(tap_index);
                return Err(BroadcastError::Io(error));
            }
        };
        Ok(Self {
            tap_index,
            stop,
            shared: Arc::clone(engine.shared()),
            join: Some(join),
        })
    }

    /// Blocs perdus par saturation de la prise master.
    pub fn overflows(&self) -> u64 {
        self.shared.master_tap_overflows(self.tap_index)
    }

    /// Arrête la diffusion, envoie les dernières trames et ferme la connexion.
    pub fn finish(mut self, engine: &mut EngineHandle) -> Result<BroadcastStats, BroadcastError> {
        engine.set_master_tap_active(self.tap_index, false);
        let _ = engine.detach_master_tap(self.tap_index);
        let deadline = std::time::Instant::now() + Duration::from_millis(100);
        while engine.master_tap_attached(self.tap_index) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        self.stop.store(true, Ordering::Relaxed);
        let frames = match self.join.take() {
            Some(join) => join.join().map_err(|_| BroadcastError::ThreadPanic)??,
            None => 0,
        };
        Ok(BroadcastStats {
            frames,
            overflows: self.overflows(),
        })
    }
}

impl Drop for BroadcastSession {
    fn drop(&mut self) {
        // Session abandonnée sans `finish` : la prise doit cesser d'être alimentée.
        self.shared.set_master_tap_active(self.tap_index, false);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"source:secret"), "c291cmNlOnNlY3JldA==");
    }

    #[test]
    fn icecast_and_shoutcast_headers_are_distinct_and_sanitized() {
        let mut config =
            BroadcastConfig::new(BroadcastProtocol::Icecast, "localhost", 8000, "secret");
        config.name = "Live\r\nInjected: oui".to_string();
        let headers = config.request_headers().expect("en-têtes");
        assert!(headers.starts_with("PUT /stream HTTP/1.1\r\n"));
        assert!(headers.contains("Authorization: Basic c291cmNlOnNlY3JldA=="));
        assert!(headers.contains("Ice-Name: Live Injected: oui\r\n"));
        assert!(!headers.contains("Live\r\nInjected"));
        let shoutcast =
            BroadcastConfig::new(BroadcastProtocol::Shoutcast, "localhost", 8001, "secret");
        let headers = shoutcast.request_headers().expect("en-têtes");
        assert!(headers.contains("icy-br: 320\r\n"));
        assert!(headers.contains("icy-pub: 0\r\n"));
    }

    #[test]
    fn invalid_mount_is_rejected() {
        let mut config =
            BroadcastConfig::new(BroadcastProtocol::Icecast, "localhost", 8000, "secret");
        config.mount = "stream".to_string();
        assert!(matches!(
            config.request_headers(),
            Err(BroadcastError::Config(_))
        ));
    }
}
