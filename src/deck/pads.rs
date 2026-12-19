//! Modèles purs des pads de performance : hot cues et beat jump.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Nombre de pads de hot cue par platine.
pub const HOT_CUE_SLOTS: usize = 8;
/// En-tête du fichier de persistance des hot cues.
const CUE_STORE_HEADER: &str = "seamless-hot-cues-v1";
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Hot cue stocké sur un pad.
#[derive(Debug, Clone, PartialEq)]
pub struct HotCue {
    /// Position dans le morceau, en secondes.
    pub seconds: f64,
    /// Nom affiché sur le pad.
    pub name: String,
}

/// Banque de huit hot cues par platine.
#[derive(Debug, Clone, PartialEq)]
pub struct HotCueBank {
    slots: [Option<HotCue>; HOT_CUE_SLOTS],
}

impl Default for HotCueBank {
    fn default() -> Self {
        Self::new()
    }
}

impl HotCueBank {
    /// Crée une banque vide.
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
        }
    }

    /// Pose ou déplace un cue sur `slot` ; refuse un index ou un temps invalide.
    pub fn set(&mut self, slot: usize, seconds: f64) -> bool {
        if !seconds.is_finite() || seconds < 0.0 {
            return false;
        }
        let Some(entry) = self.slots.get_mut(slot) else {
            return false;
        };
        let name = entry
            .as_ref()
            .map(|cue| cue.name.clone())
            .unwrap_or_else(|| format!("Cue {}", slot + 1));
        *entry = Some(HotCue { seconds, name });
        true
    }

    /// Efface le pad `slot` s'il existe.
    pub fn clear(&mut self, slot: usize) -> bool {
        self.slots
            .get_mut(slot)
            .is_some_and(|entry| entry.take().is_some())
    }

    /// Renomme un cue existant ; refuse un nom vide.
    pub fn rename(&mut self, slot: usize, name: String) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let Some(Some(cue)) = self.slots.get_mut(slot) else {
            return false;
        };
        cue.name = trimmed.to_string();
        true
    }

    /// Lit le cue du pad `slot`.
    pub fn get(&self, slot: usize) -> Option<&HotCue> {
        self.slots.get(slot).and_then(Option::as_ref)
    }
}

/// Emplacement standard du fichier de hot cues dans la configuration utilisateur.
pub fn default_cue_store_path() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|home| PathBuf::from(home).join("AppData").join("Roaming"))
        })
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        })
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
    }?;
    Some(base.join("seamless").join("hot_cues.tsv"))
}

fn track_key(track_path: &Path) -> String {
    fs::canonicalize(track_path)
        .unwrap_or_else(|_| track_path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

fn escape_field(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn unescape_field(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        match chars.next() {
            Some('t') => result.push('\t'),
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('\\') => result.push('\\'),
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

/// Charge les hot cues d'une piste depuis le fichier de configuration.
/// Un fichier absent ou illisible renvoie une banque vide.
pub fn load_hot_cues(store_path: &Path, track_path: &Path) -> HotCueBank {
    let mut bank = HotCueBank::new();
    let Ok(content) = fs::read_to_string(store_path) else {
        return bank;
    };
    let mut lines = content.lines();
    if lines.next() != Some(CUE_STORE_HEADER) {
        return bank;
    }
    let key = escape_field(&track_key(track_path));
    for line in lines {
        let mut columns = line.split('\t');
        if columns.next() != Some(key.as_str()) {
            continue;
        }
        let Some(slot) = columns.next().and_then(|slot| slot.parse::<usize>().ok()) else {
            continue;
        };
        let Some(seconds) = columns.next().and_then(|value| value.parse::<f64>().ok()) else {
            continue;
        };
        let Some(name) = columns.next().map(unescape_field) else {
            continue;
        };
        if bank.set(slot, seconds) {
            bank.rename(slot, name);
        }
    }
    bank
}

/// Enregistre les hot cues d'une piste en préservant celles des autres pistes.
pub fn save_hot_cues(store_path: &Path, track_path: &Path, bank: &HotCueBank) -> io::Result<()> {
    let key = escape_field(&track_key(track_path));
    let mut content = String::from(CUE_STORE_HEADER);
    content.push('\n');
    if let Ok(existing) = fs::read_to_string(store_path) {
        let mut lines = existing.lines();
        if lines.next() == Some(CUE_STORE_HEADER) {
            for line in lines {
                if !line.is_empty() && line.split('\t').next() != Some(key.as_str()) {
                    content.push_str(line);
                    content.push('\n');
                }
            }
        }
    }
    for slot in 0..HOT_CUE_SLOTS {
        if let Some(cue) = bank.get(slot) {
            content.push_str(&format!(
                "{key}\t{slot}\t{}\t{}\n",
                cue.seconds,
                escape_field(&cue.name)
            ));
        }
    }
    if let Some(parent) = store_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = store_path.with_extension(format!("{}-{sequence}.tmp", std::process::id()));
    fs::write(&temporary, content.as_bytes())?;
    fs::rename(&temporary, store_path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Nombre de tranches du slicer.
pub const SLICER_SLICES: usize = 8;

/// Horloge virtuelle du mode Slip, en trames source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlipClock {
    origin_frames: u64,
    target_frames: u64,
}

impl SlipClock {
    /// Démarre une horloge virtuelle à `origin_frames`.
    pub fn new(origin_frames: u64) -> Self {
        Self {
            origin_frames,
            target_frames: origin_frames,
        }
    }

    /// Fait avancer la cible virtuelle selon le temps écoulé et le taux courant.
    pub fn advance(&mut self, elapsed_seconds: f64, rate: f32, sample_rate: u32) {
        if elapsed_seconds > 0.0 && rate.is_finite() && rate > 0.0 && sample_rate > 0 {
            let frames = (elapsed_seconds * rate as f64 * sample_rate as f64).round() as u64;
            self.target_frames = self.target_frames.saturating_add(frames);
        }
    }

    /// Position d'origine du slip.
    pub fn origin_frames(&self) -> u64 {
        self.origin_frames
    }

    /// Position virtuelle courante.
    pub fn target_frames(&self) -> u64 {
        self.target_frames
    }
}

/// Boucle éphémère de Loop Roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopRoll {
    origin_frames: u64,
    length_frames: u64,
}

impl LoopRoll {
    /// Crée un Loop Roll de `beats` temps à partir de `origin_frames`.
    pub fn new(origin_frames: u64, bpm: f32, beats: f32, sample_rate: u32) -> Option<Self> {
        if !bpm.is_finite() || bpm <= 0.0 || !beats.is_finite() || beats <= 0.0 || sample_rate == 0
        {
            return None;
        }
        let length_frames = (beats as f64 * 60.0 / bpm as f64 * sample_rate as f64).round() as u64;
        (length_frames > 0).then_some(Self {
            origin_frames,
            length_frames,
        })
    }

    /// Borne la fin de la boucle à `max_frames` (fin du morceau).
    pub fn with_limit(mut self, max_frames: Option<u64>) -> Option<Self> {
        if let Some(max_frames) = max_frames {
            if max_frames <= self.origin_frames {
                return None;
            }
            self.length_frames = self.length_frames.min(max_frames - self.origin_frames);
        }
        (self.length_frames > 0).then_some(self)
    }

    /// Plage source `[début, fin[` de la boucle.
    pub fn range(&self) -> (u64, u64) {
        (
            self.origin_frames,
            self.origin_frames.saturating_add(self.length_frames),
        )
    }

    /// Position virtuelle à rejoindre au relâchement.
    pub fn release_target(&self, elapsed_seconds: f64, rate: f32, sample_rate: u32) -> u64 {
        let mut clock = SlipClock::new(self.origin_frames);
        clock.advance(elapsed_seconds, rate, sample_rate);
        clock.target_frames()
    }
}

/// Découpe `[start_frames, end_frames[` en huit tranches égales et renvoie `slice`.
pub fn slice_range(start_frames: u64, end_frames: u64, slice: usize) -> Option<(u64, u64)> {
    if start_frames >= end_frames || slice >= SLICER_SLICES {
        return None;
    }
    let length = end_frames - start_frames;
    let start = start_frames + length * slice as u64 / SLICER_SLICES as u64;
    let end = start_frames + length * (slice as u64 + 1) / SLICER_SLICES as u64;
    (start < end).then_some((start, end))
}

/// Calcule la position cible d'un Beat Jump de `beats` temps, bornée au morceau.
pub fn beat_jump_target(
    position_seconds: f64,
    bpm: f32,
    beats: i32,
    duration_seconds: f64,
) -> Option<f64> {
    if !position_seconds.is_finite()
        || !bpm.is_finite()
        || bpm <= 0.0
        || !duration_seconds.is_finite()
        || duration_seconds <= 0.0
    {
        return None;
    }
    let beat_seconds = 60.0 / bpm as f64;
    Some((position_seconds + beats as f64 * beat_seconds).clamp(0.0, duration_seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        std::env::temp_dir().join(format!(
            "seamless-hot-cues-{}-{nanos}-{label}",
            std::process::id()
        ))
    }

    #[test]
    #[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
    fn hot_cues_roundtrip_and_preserve_other_tracks() {
        let dir = temp_dir("roundtrip");
        let store = dir.join("hot_cues.tsv");
        let track_a = dir.join("a.wav");
        let track_b = dir.join("b.wav");
        let mut bank_a = HotCueBank::new();
        assert!(bank_a.set(0, 12.5));
        assert!(bank_a.rename(0, "Intro\tA\nB\\C".to_string()));
        assert!(bank_a.set(7, 42.25));

        save_hot_cues(&store, &track_a, &bank_a).expect("sauvegarde A");
        assert_eq!(load_hot_cues(&store, &track_a), bank_a);

        let mut bank_b = HotCueBank::new();
        assert!(bank_b.set(2, 5.0));
        assert!(bank_b.rename(2, "Drop".to_string()));
        save_hot_cues(&store, &track_b, &bank_b).expect("sauvegarde B");
        assert_eq!(load_hot_cues(&store, &track_b), bank_b);
        assert_eq!(load_hot_cues(&store, &track_a), bank_a);

        assert!(bank_a.clear(0));
        save_hot_cues(&store, &track_a, &bank_a).expect("sauvegarde A modifiée");
        let reloaded_a = load_hot_cues(&store, &track_a);
        assert!(reloaded_a.get(0).is_none());
        assert_eq!(reloaded_a.get(7), bank_a.get(7));
        assert_eq!(load_hot_cues(&store, &track_b), bank_b);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg_attr(miri, ignore = "système de fichiers non supporté par Miri")]
    fn missing_or_invalid_store_yields_empty_bank() {
        let dir = temp_dir("invalid");
        let store = dir.join("hot_cues.tsv");
        let track = dir.join("track.wav");
        assert!(load_hot_cues(&store, &track).get(0).is_none());
        fs::create_dir_all(&dir).expect("dossier test");
        fs::write(&store, "mauvais entete\nligne\tinvalide\n").expect("fichier test");
        assert!(load_hot_cues(&store, &track).get(0).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    #[cfg_attr(miri, ignore = "variables d'environnement non supportées par Miri")]
    fn default_store_path_lives_in_seamless_config_directory() {
        if let Some(path) = default_cue_store_path() {
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some("hot_cues.tsv")
            );
            assert_eq!(
                path.parent().and_then(|parent| parent.file_name()),
                Some(std::ffi::OsStr::new("seamless"))
            );
        }
    }

    #[test]
    fn hot_cues_are_stored_renamed_and_cleared() {
        let mut bank = HotCueBank::new();
        assert!(bank.set(0, 12.5));
        assert_eq!(
            bank.get(0),
            Some(&HotCue {
                seconds: 12.5,
                name: "Cue 1".to_string()
            })
        );
        assert!(!bank.set(8, 1.0));
        assert!(!bank.set(1, -1.0));
        assert!(!bank.set(1, f64::NAN));
        assert!(bank.rename(0, "  Intro ".to_string()));
        assert_eq!(bank.get(0).map(|cue| cue.name.as_str()), Some("Intro"));
        assert!(!bank.rename(0, "   ".to_string()));
        assert!(!bank.rename(2, "Vide".to_string()));
        assert!(bank.set(0, 20.0));
        assert_eq!(bank.get(0).map(|cue| cue.name.as_str()), Some("Intro"));
        assert!(bank.clear(0));
        assert!(!bank.clear(0));
    }

    #[test]
    fn slip_clock_advances_with_rate() {
        let mut clock = SlipClock::new(10_000);
        clock.advance(0.5, 1.0, 48_000);
        assert_eq!(clock.origin_frames(), 10_000);
        assert_eq!(clock.target_frames(), 34_000);
        clock.advance(0.25, 2.0, 48_000);
        assert_eq!(clock.target_frames(), 58_000);
        clock.advance(-1.0, 1.0, 48_000);
        assert_eq!(clock.target_frames(), 58_000);
    }

    #[test]
    fn loop_roll_range_and_release_target() {
        let roll = LoopRoll::new(48_000, 120.0, 0.5, 48_000).expect("loop roll");
        assert_eq!(roll.range(), (48_000, 60_000));
        assert_eq!(roll.release_target(0.25, 1.0, 48_000), 60_000);
        let limited = roll.with_limit(Some(50_000)).expect("borné");
        assert_eq!(limited.range(), (48_000, 50_000));
        assert!(roll.with_limit(Some(48_000)).is_none());
        assert!(LoopRoll::new(0, 0.0, 1.0, 48_000).is_none());
        assert!(LoopRoll::new(0, 120.0, 0.0, 48_000).is_none());
    }

    #[test]
    fn slicer_divides_range_in_eight() {
        let (start, end) = (1_000, 9_000);
        let mut previous = start;
        for slice in 0..SLICER_SLICES {
            let (a, b) = slice_range(start, end, slice).expect("tranche");
            assert_eq!(a, previous);
            assert_eq!(b - a, 1_000);
            previous = b;
        }
        assert_eq!(previous, end);
        assert!(slice_range(start, end, SLICER_SLICES).is_none());
        assert!(slice_range(10, 10, 0).is_none());
        assert!(slice_range(0, 4, 4).is_none());
    }

    #[test]
    fn beat_jump_moves_and_clamps() {
        let forward = beat_jump_target(10.0, 120.0, 4, 60.0).unwrap_or_default();
        assert!((forward - 12.0).abs() < 1e-9);
        let backward = beat_jump_target(1.0, 120.0, -4, 60.0).unwrap_or_default();
        assert!(backward.abs() < 1e-9);
        let end = beat_jump_target(59.5, 120.0, 16, 60.0).unwrap_or_default();
        assert!((end - 60.0).abs() < 1e-9);
        assert!(beat_jump_target(1.0, 0.0, 1, 60.0).is_none());
        assert!(beat_jump_target(1.0, 120.0, 1, 0.0).is_none());
    }
}
