//! Cœur pur du mode Auto-DJ : configuration, file, sélection, planification,
//! machine à états et persistance.
//!
//! Ce module ne dépend ni de `audio` ni de `ui` : toutes les commandes moteur
//! sont décrites par [`AutoDjCommand`] et exécutées hors callback par
//! `ui::auto_dj`. Aucune horloge murale, aucun accès disque ni SQLite dans
//! [`AutoDjMachine::step`] : le temps provient uniquement des paramètres.

use std::collections::VecDeque;
use std::path::Path;

use serde_json::{json, Value};

use crate::analysis::BeatGrid;
use crate::deck::{phase_error, HotCueBank};
use crate::dsp::CrossfaderCurve;
use crate::library::automix::{camelot_compatible, TransitionMode};
use crate::library::{Library, LibraryError, Track};

/// Clé de réglage SQLite pour [`AutoDjConfig`].
pub const CONFIG_SETTING_KEY: &str = "auto_dj.config.v1";
/// Clé de réglage SQLite pour [`AutoDjQueue`].
pub const QUEUE_SETTING_KEY: &str = "auto_dj.queue.v1";

/// Capacité du journal de décisions affiché dans l'UI.
pub const JOURNAL_CAPACITY: usize = 8;

/// Source de la file Auto-DJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueSource {
    /// Crate bibliothèque, dans l'ordre de ses positions.
    Crate(i64),
    /// Playlist manuelle ou intelligente, figée à la construction.
    Playlist(i64),
    /// File d'attente manuelle d'identifiants de pistes.
    Queue(Vec<i64>),
    /// Historique récent remis en ordre chronologique.
    History {
        /// Nombre maximal d'entrées demandées.
        limit: usize,
    },
}

impl QueueSource {
    /// Sérialise la source en JSON manuel.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Crate(id) => json!({ "kind": "crate", "id": id }),
            Self::Playlist(id) => json!({ "kind": "playlist", "id": id }),
            Self::Queue(ids) => json!({ "kind": "queue", "track_ids": ids }),
            Self::History { limit } => json!({ "kind": "history", "limit": limit }),
        }
    }

    /// Relit une source depuis un JSON tolérant ; renvoie `None` si invalide.
    pub fn from_json(value: &Value) -> Option<Self> {
        let kind = value.get("kind")?.as_str()?;
        match kind {
            "crate" => Some(Self::Crate(value.get("id")?.as_i64()?)),
            "playlist" => Some(Self::Playlist(value.get("id")?.as_i64()?)),
            "queue" => {
                let ids = value
                    .get("track_ids")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_i64)
                    .collect();
                Some(Self::Queue(ids))
            }
            "history" => Some(Self::History {
                limit: value
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map_or(20, |limit| limit as usize),
            }),
            _ => None,
        }
    }
}

/// Mode de parcours de la file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    /// Respecte l'ordre de la file (saut des illisibles uniquement).
    Sequential,
    /// Scoring BPM/clé/énergie/fraîcheur dans le pool de la file.
    Smart,
}

impl SelectionMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Sequential => "sequential",
            Self::Smart => "smart",
        }
    }

    fn from_name(name: Option<&str>, default: Self) -> Self {
        match name {
            Some("sequential") => Self::Sequential,
            Some("smart") => Self::Smart,
            _ => default,
        }
    }
}

/// Politique de transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionPolicy {
    /// Choix automatique selon les règles du document de conception.
    Auto,
    /// Mode imposé par l'utilisateur.
    Fixed(TransitionMode),
}

impl TransitionPolicy {
    fn to_json(self) -> Value {
        match self {
            Self::Auto => Value::String("auto".into()),
            Self::Fixed(mode) => Value::String(transition_mode_name(mode).into()),
        }
    }

    fn from_json(value: Option<&Value>) -> Self {
        let Some(text) = value.and_then(Value::as_str) else {
            return Self::Auto;
        };
        match text {
            "fade" => Self::Fixed(TransitionMode::Fade),
            "cut" => Self::Fixed(TransitionMode::Cut),
            "tempo_match" => Self::Fixed(TransitionMode::TempoMatch),
            _ => Self::Auto,
        }
    }
}

fn transition_mode_name(mode: TransitionMode) -> &'static str {
    match mode {
        TransitionMode::Fade => "fade",
        TransitionMode::Cut => "cut",
        TransitionMode::TempoMatch => "tempo_match",
    }
}

/// Poids du scoring Smart (somme normalisée à 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreWeights {
    /// Poids de la proximité BPM.
    pub bpm: f32,
    /// Poids de la compatibilité harmonique.
    pub key: f32,
    /// Poids de la proximité d'énergie.
    pub energy: f32,
    /// Poids de la fraîcheur anti-répétition.
    pub freshness: f32,
}

impl Default for ScoreWeights {
    fn default() -> Self {
        Self {
            bpm: 0.40,
            key: 0.25,
            energy: 0.20,
            freshness: 0.15,
        }
    }
}

impl ScoreWeights {
    fn normalize(&mut self) {
        for weight in [
            &mut self.bpm,
            &mut self.key,
            &mut self.energy,
            &mut self.freshness,
        ] {
            if !weight.is_finite() {
                *weight = 0.0;
            }
            *weight = weight.clamp(0.0, 1.0);
        }
        let sum = self.bpm + self.key + self.energy + self.freshness;
        if sum <= f32::EPSILON {
            *self = Self::default();
            return;
        }
        self.bpm /= sum;
        self.key /= sum;
        self.energy /= sum;
        self.freshness /= sum;
    }
}

/// Configuration complète, persistée en JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDjConfig {
    /// Source de la file.
    pub source: QueueSource,
    /// Mode de parcours.
    pub selection: SelectionMode,
    /// Politique de transition.
    pub transition_policy: TransitionPolicy,
    /// Durée de fondu cible en secondes (bornée 1..=12).
    pub fade_seconds: f64,
    /// Quantifie les fondus sur des mesures quand le BPM est connu.
    pub quantize_fade_to_bars: bool,
    /// Active l'échange de basses pendant les fondus.
    pub bass_swap: bool,
    /// Force la courbe Smooth pendant l'Auto-DJ.
    pub force_smooth_curve: bool,
    /// Écart BPM maximal accepté en Smart, en pourcentage.
    pub max_bpm_delta_percent: f32,
    /// Écart de pitch maximal pour un TempoMatch, en demi-tons.
    pub max_semitones: f32,
    /// Exclut les tonalités incompatibles en Smart.
    pub strict_key: bool,
    /// Poids du scoring Smart.
    pub weights: ScoreWeights,
    /// Dérive d'énergie par morceau en Smart (-20..=20).
    pub energy_drift_per_track: i8,
    /// Durée minimale d'un morceau sélectionné en Smart.
    pub min_track_seconds: f64,
    /// Durée maximale par morceau (sortie anticipée) si définie.
    pub max_track_seconds: Option<f64>,
    /// Nombre de morceaux récents exclus par l'anti-répétition.
    pub anti_repeat_count: usize,
    /// Fenêtre temporelle d'anti-répétition en minutes.
    pub min_repeat_minutes: u32,
    /// Autorise le bouclage de la file épuisée.
    pub allow_loop: bool,
    /// Durée cible du set en minutes, si définie.
    pub set_duration_minutes: Option<u32>,
    /// Marge de fin de morceau en secondes.
    pub tail_guard_seconds: f64,
    /// Durée de rampe de pitch avant activation du sync.
    pub tempo_ramp_ms: u32,
    /// Seuil de verrouillage de phase en temps.
    pub sync_lock_threshold_beats: f32,
    /// Délai maximal de calage avant repli en Fade.
    pub sync_timeout_ms: u32,
    /// Délai d'attente d'analyse avant de figer le plan.
    pub analysis_wait_ms: u32,
    /// Nombre maximal d'échecs consécutifs de chargement.
    pub max_load_attempts: u8,
    /// Durée du fondu d'urgence (500..=5000 ms).
    pub emergency_fade_ms: u32,
    /// Déclenche un takeover sur geste manuel surveillé.
    pub implicit_takeover_on_manual: bool,
    /// Graine de départage Smart ; `None` = dérivée déterministe.
    pub random_seed: Option<u64>,
}

impl Default for AutoDjConfig {
    fn default() -> Self {
        Self {
            source: QueueSource::History { limit: 20 },
            selection: SelectionMode::Sequential,
            transition_policy: TransitionPolicy::Auto,
            fade_seconds: 6.0,
            quantize_fade_to_bars: true,
            bass_swap: true,
            force_smooth_curve: true,
            max_bpm_delta_percent: 6.0,
            max_semitones: 6.0,
            strict_key: false,
            weights: ScoreWeights::default(),
            energy_drift_per_track: 0,
            min_track_seconds: 8.0,
            max_track_seconds: Some(360.0),
            anti_repeat_count: 10,
            min_repeat_minutes: 45,
            allow_loop: false,
            set_duration_minutes: None,
            tail_guard_seconds: 0.5,
            tempo_ramp_ms: 400,
            sync_lock_threshold_beats: 0.002,
            sync_timeout_ms: 2000,
            analysis_wait_ms: 1500,
            max_load_attempts: 3,
            emergency_fade_ms: 1500,
            implicit_takeover_on_manual: true,
            random_seed: None,
        }
    }
}

impl AutoDjConfig {
    /// Borne toutes les valeurs dans les plages supportées et normalise les poids.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();
        self.fade_seconds = clamp_f64(self.fade_seconds, 1.0, 12.0, defaults.fade_seconds);
        self.max_bpm_delta_percent = clamp_f32(
            self.max_bpm_delta_percent,
            1.0,
            50.0,
            defaults.max_bpm_delta_percent,
        );
        self.max_semitones = clamp_f32(self.max_semitones, 1.0, 12.0, defaults.max_semitones);
        self.weights.normalize();
        self.energy_drift_per_track = self.energy_drift_per_track.clamp(-20, 20);
        self.min_track_seconds = clamp_f64(
            self.min_track_seconds,
            1.0,
            60.0,
            defaults.min_track_seconds,
        );
        self.max_track_seconds = self
            .max_track_seconds
            .and_then(|value| value.is_finite().then(|| value.clamp(30.0, 7200.0)));
        self.anti_repeat_count = self.anti_repeat_count.min(1000);
        self.min_repeat_minutes = self.min_repeat_minutes.min(1440);
        self.set_duration_minutes = self
            .set_duration_minutes
            .map(|minutes| minutes.clamp(1, 1440));
        self.tail_guard_seconds = clamp_f64(
            self.tail_guard_seconds,
            0.0,
            5.0,
            defaults.tail_guard_seconds,
        );
        self.tempo_ramp_ms = self.tempo_ramp_ms.min(5000);
        self.sync_lock_threshold_beats = clamp_f32(
            self.sync_lock_threshold_beats,
            0.0005,
            0.1,
            defaults.sync_lock_threshold_beats,
        );
        self.sync_timeout_ms = self.sync_timeout_ms.clamp(100, 10_000);
        self.analysis_wait_ms = self.analysis_wait_ms.min(10_000);
        self.max_load_attempts = self.max_load_attempts.clamp(1, 10);
        self.emergency_fade_ms = self.emergency_fade_ms.clamp(500, 5000);
    }

    /// Sérialise la configuration en valeur JSON.
    pub fn to_json_value(&self) -> Value {
        json!({
            "source": self.source.to_json(),
            "selection": self.selection.as_str(),
            "transition_policy": self.transition_policy.to_json(),
            "fade_seconds": self.fade_seconds,
            "quantize_fade_to_bars": self.quantize_fade_to_bars,
            "bass_swap": self.bass_swap,
            "force_smooth_curve": self.force_smooth_curve,
            "max_bpm_delta_percent": self.max_bpm_delta_percent,
            "max_semitones": self.max_semitones,
            "strict_key": self.strict_key,
            "weights": {
                "bpm": self.weights.bpm,
                "key": self.weights.key,
                "energy": self.weights.energy,
                "freshness": self.weights.freshness,
            },
            "energy_drift_per_track": self.energy_drift_per_track,
            "min_track_seconds": self.min_track_seconds,
            "max_track_seconds": self.max_track_seconds,
            "anti_repeat_count": self.anti_repeat_count,
            "min_repeat_minutes": self.min_repeat_minutes,
            "allow_loop": self.allow_loop,
            "set_duration_minutes": self.set_duration_minutes,
            "tail_guard_seconds": self.tail_guard_seconds,
            "tempo_ramp_ms": self.tempo_ramp_ms,
            "sync_lock_threshold_beats": self.sync_lock_threshold_beats,
            "sync_timeout_ms": self.sync_timeout_ms,
            "analysis_wait_ms": self.analysis_wait_ms,
            "max_load_attempts": self.max_load_attempts,
            "emergency_fade_ms": self.emergency_fade_ms,
            "implicit_takeover_on_manual": self.implicit_takeover_on_manual,
            "random_seed": self.random_seed,
        })
    }

    /// Relit une configuration depuis un JSON tolérant puis la borne.
    pub fn from_json_value(value: &Value) -> Self {
        let mut config = Self::default();
        if let Some(source) = value.get("source").and_then(QueueSource::from_json) {
            config.source = source;
        }
        config.selection = SelectionMode::from_name(
            value.get("selection").and_then(Value::as_str),
            config.selection,
        );
        config.transition_policy = TransitionPolicy::from_json(value.get("transition_policy"));
        if let Some(field) = value.get("fade_seconds").and_then(Value::as_f64) {
            config.fade_seconds = field;
        }
        read_bool(
            value,
            "quantize_fade_to_bars",
            &mut config.quantize_fade_to_bars,
        );
        read_bool(value, "bass_swap", &mut config.bass_swap);
        read_bool(value, "force_smooth_curve", &mut config.force_smooth_curve);
        if let Some(field) = value.get("max_bpm_delta_percent").and_then(Value::as_f64) {
            config.max_bpm_delta_percent = field as f32;
        }
        if let Some(field) = value.get("max_semitones").and_then(Value::as_f64) {
            config.max_semitones = field as f32;
        }
        read_bool(value, "strict_key", &mut config.strict_key);
        if let Some(weights) = value.get("weights") {
            if let Some(field) = weights.get("bpm").and_then(Value::as_f64) {
                config.weights.bpm = field as f32;
            }
            if let Some(field) = weights.get("key").and_then(Value::as_f64) {
                config.weights.key = field as f32;
            }
            if let Some(field) = weights.get("energy").and_then(Value::as_f64) {
                config.weights.energy = field as f32;
            }
            if let Some(field) = weights.get("freshness").and_then(Value::as_f64) {
                config.weights.freshness = field as f32;
            }
        }
        if let Some(field) = value.get("energy_drift_per_track").and_then(Value::as_i64) {
            config.energy_drift_per_track = field.clamp(-128, 127) as i8;
        }
        if let Some(field) = value.get("min_track_seconds").and_then(Value::as_f64) {
            config.min_track_seconds = field;
        }
        config.max_track_seconds = match value.get("max_track_seconds") {
            Some(Value::Null) => None,
            Some(field) if field.is_number() => field.as_f64(),
            _ => config.max_track_seconds,
        };
        if let Some(field) = value.get("anti_repeat_count").and_then(Value::as_u64) {
            config.anti_repeat_count = field as usize;
        }
        if let Some(field) = value.get("min_repeat_minutes").and_then(Value::as_u64) {
            config.min_repeat_minutes = field as u32;
        }
        read_bool(value, "allow_loop", &mut config.allow_loop);
        config.set_duration_minutes = match value.get("set_duration_minutes") {
            Some(Value::Null) => None,
            Some(field) if field.is_number() => field.as_u64().map(|minutes| minutes as u32),
            _ => config.set_duration_minutes,
        };
        if let Some(field) = value.get("tail_guard_seconds").and_then(Value::as_f64) {
            config.tail_guard_seconds = field;
        }
        if let Some(field) = value.get("tempo_ramp_ms").and_then(Value::as_u64) {
            config.tempo_ramp_ms = field as u32;
        }
        if let Some(field) = value
            .get("sync_lock_threshold_beats")
            .and_then(Value::as_f64)
        {
            config.sync_lock_threshold_beats = field as f32;
        }
        if let Some(field) = value.get("sync_timeout_ms").and_then(Value::as_u64) {
            config.sync_timeout_ms = field as u32;
        }
        if let Some(field) = value.get("analysis_wait_ms").and_then(Value::as_u64) {
            config.analysis_wait_ms = field as u32;
        }
        if let Some(field) = value.get("max_load_attempts").and_then(Value::as_u64) {
            config.max_load_attempts = field as u8;
        }
        if let Some(field) = value.get("emergency_fade_ms").and_then(Value::as_u64) {
            config.emergency_fade_ms = field as u32;
        }
        read_bool(
            value,
            "implicit_takeover_on_manual",
            &mut config.implicit_takeover_on_manual,
        );
        config.random_seed = value.get("random_seed").and_then(Value::as_u64);
        config.sanitize();
        config
    }

    /// Sérialise la configuration en texte JSON.
    pub fn to_json(&self) -> String {
        self.to_json_value().to_string()
    }

    /// Relit une configuration depuis un texte JSON ; un texte invalide donne les défauts.
    pub fn from_json(text: &str) -> Self {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => Self::from_json_value(&value),
            Err(_) => Self::default(),
        }
    }

    /// Persiste la configuration dans la table `settings`.
    pub fn save(&self, library: &mut Library) -> Result<(), LibraryError> {
        library.set_setting(CONFIG_SETTING_KEY, &self.to_json())
    }

    /// Charge la configuration depuis la table `settings`, si présente et valide.
    pub fn load(library: &Library) -> Result<Option<Self>, LibraryError> {
        Ok(library
            .get_setting(CONFIG_SETTING_KEY)?
            .map(|text| Self::from_json(&text)))
    }
}

fn read_bool(value: &Value, key: &str, target: &mut bool) {
    if let Some(field) = value.get(key).and_then(Value::as_bool) {
        *target = field;
    }
}

fn clamp_f64(value: f64, min: f64, max: f64, default: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

fn clamp_f32(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

/// Entrée figée de la file (instantané de [`Track`]).
#[derive(Debug, Clone, PartialEq)]
pub struct QueueEntry {
    /// Identifiant bibliothèque de la piste.
    pub track_id: i64,
    /// Chemin du fichier audio.
    pub path: String,
    /// Titre affiché.
    pub title: String,
    /// Artiste affiché.
    pub artist: String,
    /// Durée connue en secondes.
    pub duration_seconds: Option<f64>,
    /// Tempo connu en BPM.
    pub bpm: Option<f32>,
    /// Tonalité Camelot connue.
    pub musical_key: Option<String>,
    /// Énergie 0..=100 connue.
    pub energy: Option<u8>,
}

impl QueueEntry {
    /// Fige une piste de bibliothèque dans une entrée de file.
    pub fn from_track(track: &Track) -> Self {
        Self {
            track_id: track.id,
            path: track.path.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            duration_seconds: track.duration_seconds,
            bpm: track.bpm,
            musical_key: track.musical_key.clone(),
            energy: track.energy,
        }
    }

    /// Reconstruit une [`Track`] minimale depuis l'instantané (sans accès SQLite).
    pub fn to_track(&self) -> Track {
        Track {
            id: self.track_id,
            path: self.path.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: String::new(),
            duration_seconds: self.duration_seconds,
            bpm: self.bpm,
            musical_key: self.musical_key.clone(),
            energy: self.energy,
            file_hash: None,
            added_at: 0,
            updated_at: 0,
        }
    }
}

/// File et curseur du morceau courant (0 avant démarrage).
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDjQueue {
    /// Source d'origine de la file.
    pub source: QueueSource,
    /// Pistes figées dans l'ordre de lecture.
    pub entries: Vec<QueueEntry>,
    /// Index du morceau courant, 0 avant le démarrage.
    pub cursor: usize,
}

impl AutoDjQueue {
    /// Construit une file vide pour une source donnée.
    pub fn new(source: QueueSource) -> Self {
        Self {
            source,
            entries: Vec::new(),
            cursor: 0,
        }
    }

    /// Construit une file depuis des entrées déjà filtrées.
    pub fn from_entries(source: QueueSource, entries: Vec<QueueEntry>) -> Self {
        Self {
            source,
            entries,
            cursor: 0,
        }
    }

    /// Nombre de pistes dans la file.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Indique si la file est vide.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Sérialise la file en JSON manuel (`source`, `track_ids`, `cursor`).
    pub fn to_json_value(&self) -> Value {
        let track_ids: Vec<i64> = self.entries.iter().map(|entry| entry.track_id).collect();
        json!({
            "source": self.source.to_json(),
            "track_ids": track_ids,
            "cursor": self.cursor,
        })
    }

    /// Relit une file persistée ; les identifiants inconnus de la bibliothèque sont retirés.
    pub fn from_json_value(value: &Value, library: &Library) -> Result<Option<Self>, LibraryError> {
        let Some(source) = value.get("source").and_then(QueueSource::from_json) else {
            return Ok(None);
        };
        let ids = value
            .get("track_ids")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_i64).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut entries = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(track) = library.get_track(id)? {
                entries.push(QueueEntry::from_track(&track));
            }
        }
        let cursor = value
            .get("cursor")
            .and_then(Value::as_u64)
            .map_or(0, |cursor| cursor as usize)
            .min(entries.len().saturating_sub(1));
        Ok(Some(Self {
            source,
            entries,
            cursor,
        }))
    }

    /// Persiste la file dans la table `settings`.
    pub fn save(&self, library: &mut Library) -> Result<(), LibraryError> {
        library.set_setting(QUEUE_SETTING_KEY, &self.to_json_value().to_string())
    }

    /// Charge la file persistée depuis la table `settings`.
    pub fn load(library: &Library) -> Result<Option<Self>, LibraryError> {
        let Some(text) = library.get_setting(QUEUE_SETTING_KEY)? else {
            return Ok(None);
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return Ok(None);
        };
        Self::from_json_value(&value, library)
    }
}

/// Message typé journalisé par la machine et affiché dans l'UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoDjNotice {
    /// L'Auto-DJ a démarré.
    Started,
    /// Un morceau a été chargé et démarré sur un deck.
    TrackLoaded {
        /// Piste chargée.
        track_id: i64,
        /// Deck utilisé (0 = A, 1 = B).
        deck: usize,
    },
    /// Un morceau a été sauté (illisible, échec de chargement).
    TrackSkipped {
        /// Piste sautée.
        track_id: i64,
        /// Raison lisible.
        reason: String,
    },
    /// Une piste de la source n'a pas de fichier exploitable.
    TrackUnavailable {
        /// Piste concernée.
        track_id: i64,
        /// Chemin attendu.
        path: String,
    },
    /// Une transition a commencé.
    TransitionStarted {
        /// Mode de transition.
        mode: TransitionMode,
        /// Durée en millisecondes.
        duration_ms: u64,
    },
    /// Une transition s'est terminée.
    TransitionCompleted,
    /// Une transition a été abandonnée et le sortant reprend.
    TransitionAborted,
    /// Une transition a été dégradée (tempo match vers fondu).
    TransitionDegraded(String),
    /// Un niveau de repli de sélection ou de plan a été utilisé.
    Fallback {
        /// Niveau de repli (1..=4).
        level: u8,
    },
    /// L'utilisateur a repris la main.
    Takeover,
    /// L'Auto-DJ est en pause.
    Paused,
    /// L'Auto-DJ a repris après pause.
    Resumed,
    /// Fondu d'urgence déclenché.
    EmergencyFade,
    /// Le démarrage a été refusé.
    StartRejected(String),
    /// Erreur bloquante ou non bloquante.
    Error(String),
    /// Arrêt propre demandé ou terminé.
    Stopped,
}

impl std::fmt::Display for AutoDjNotice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Started => write!(formatter, "Auto-DJ démarré"),
            Self::TrackLoaded { track_id, deck } => {
                write!(
                    formatter,
                    "piste {track_id} chargée sur le deck {}",
                    deck_label(*deck)
                )
            }
            Self::TrackSkipped { track_id, reason } => {
                write!(formatter, "piste {track_id} sautée : {reason}")
            }
            Self::TrackUnavailable { track_id, path } => {
                write!(formatter, "piste {track_id} indisponible : {path}")
            }
            Self::TransitionStarted { mode, duration_ms } => write!(
                formatter,
                "transition {} démarrée ({} ms)",
                transition_mode_label(*mode),
                duration_ms
            ),
            Self::TransitionCompleted => write!(formatter, "transition terminée"),
            Self::TransitionAborted => write!(formatter, "transition abandonnée"),
            Self::TransitionDegraded(reason) => {
                write!(formatter, "transition dégradée : {reason}")
            }
            Self::Fallback { level } => write!(formatter, "repli de sélection niveau {level}"),
            Self::Takeover => write!(formatter, "prise de main manuelle"),
            Self::Paused => write!(formatter, "Auto-DJ en pause"),
            Self::Resumed => write!(formatter, "Auto-DJ repris"),
            Self::EmergencyFade => write!(formatter, "fondu d'urgence"),
            Self::StartRejected(reason) => write!(formatter, "démarrage refusé : {reason}"),
            Self::Error(message) => write!(formatter, "erreur : {message}"),
            Self::Stopped => write!(formatter, "Auto-DJ arrêté"),
        }
    }
}

/// Libellé court d'un deck (A, B, C, D).
pub fn deck_label(deck: usize) -> &'static str {
    match deck {
        0 => "A",
        1 => "B",
        2 => "C",
        3 => "D",
        _ => "?",
    }
}

fn transition_mode_label(mode: TransitionMode) -> &'static str {
    match mode {
        TransitionMode::Fade => "Fondu",
        TransitionMode::Cut => "Coupe",
        TransitionMode::TempoMatch => "Tempo match",
    }
}

/// Source d'analyse retenue pour un morceau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisSource {
    /// Beatgrid disponible (manuelle ou issue de l'analyse).
    Beatgrid,
    /// BPM seul, sans beatgrid fiable.
    BpmOnly,
    /// Aucune analyse exploitable.
    None,
}

/// Vue synthétique du morceau courant.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackSummary {
    /// Identifiant de la piste.
    pub track_id: i64,
    /// Titre.
    pub title: String,
    /// Artiste.
    pub artist: String,
    /// Deck courant.
    pub deck: usize,
    /// BPM effectif connu.
    pub bpm: Option<f32>,
    /// Durée en secondes.
    pub duration_seconds: Option<f64>,
    /// Source d'analyse.
    pub analysis_source: AnalysisSource,
}

/// Aperçu de la transition prévue pour le morceau suivant.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionPreview {
    /// Mode prévu.
    pub mode: TransitionMode,
    /// Durée prévue en secondes.
    pub duration_seconds: f64,
    /// Point d'entrée du morceau suivant en secondes.
    pub entry_seconds: f64,
    /// Vrai si un calage tempo/phase est requis.
    pub requires_sync: bool,
}

/// Aperçu du morceau suivant et de la raison du choix.
#[derive(Debug, Clone, PartialEq)]
pub struct NextTrackPreview {
    /// Identifiant de la piste suivante.
    pub track_id: i64,
    /// Titre.
    pub title: String,
    /// Artiste.
    pub artist: String,
    /// BPM connus.
    pub bpm: Option<f32>,
    /// Durée en secondes.
    pub duration_seconds: Option<f64>,
    /// Tonalité Camelot.
    pub musical_key: Option<String>,
    /// Énergie 0..=100.
    pub energy: Option<u8>,
    /// Score Smart (0 pour une sélection séquentielle).
    pub score: f32,
    /// Delta BPM en pourcentage.
    pub bpm_delta_percent: f32,
    /// Compatibilité harmonique.
    pub key_compatible: bool,
    /// Niveau de repli utilisé.
    pub fallback_level: u8,
    /// Raison lisible du choix.
    pub reason: String,
    /// Transition prévue, si planifiée.
    pub transition: Option<TransitionPreview>,
}

/// Progression d'une transition active pour l'UI.
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionProgress {
    /// Mode de transition.
    pub mode: TransitionMode,
    /// Phase active de la transition.
    pub phase: ActiveTransitionPhase,
    /// Progression 0..=1.
    pub progress: f32,
    /// Temps restant en millisecondes.
    pub remaining_ms: u64,
    /// Piste sortante.
    pub from_track_id: i64,
    /// Piste entrante.
    pub to_track_id: i64,
}

/// Statistiques de session (hors callback).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutoDjStats {
    /// Morceaux démarrés.
    pub tracks_started: u64,
    /// Transitions terminées.
    pub transitions_completed: u64,
    /// Transitions dégradées ou replis de sélection.
    pub transitions_fallbacks: u64,
    /// Morceaux sautés.
    pub tracks_skipped: u64,
    /// Échecs de chargement.
    pub load_failures: u64,
    /// Prises de main manuelles.
    pub takeovers: u64,
    /// Fonds d'urgence déclenchés.
    pub emergency_fades: u64,
    /// Dernier niveau de repli utilisé (0 si aucun).
    pub last_fallback_level: u8,
}

/// Snapshot immuable pour l'affichage UI.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoDjStatus {
    /// Phase principale.
    pub phase: AutoDjPhase,
    /// Deck du morceau courant.
    pub active_deck: Option<usize>,
    /// Morceau courant.
    pub current: Option<TrackSummary>,
    /// Morceau suivant et raison du choix.
    pub next: Option<NextTrackPreview>,
    /// Transition en cours.
    pub transition: Option<TransitionProgress>,
    /// Erreur de phase courante en millisecondes.
    pub sync_error_ms: Option<f32>,
    /// Temps restant avant le début du fondu.
    pub ms_until_transition: Option<u64>,
    /// Dernière erreur lisible.
    pub last_error: Option<String>,
    /// Journal des dernières décisions.
    pub journal: VecDeque<AutoDjNotice>,
    /// Statistiques de session.
    pub stats: AutoDjStats,
    /// Nombre de pistes dans la file.
    pub queue_len: usize,
    /// Index du morceau courant dans la file.
    pub queue_cursor: usize,
    /// Durée écoulée du set en millisecondes.
    pub session_elapsed_ms: u64,
}

/// Résout une source en entrées de file et notices d'indisponibilité.
pub fn resolve_queue_source(
    library: &Library,
    source: &QueueSource,
) -> Result<(Vec<QueueEntry>, Vec<AutoDjNotice>), LibraryError> {
    let mut notices = Vec::new();
    let mut entries = Vec::new();
    match source {
        QueueSource::Crate(id) => {
            for track in library.crate_tracks(*id)? {
                push_checked_entry(&mut entries, &mut notices, &track);
            }
        }
        QueueSource::Playlist(id) => {
            for track in library.playlist_tracks(*id)? {
                push_checked_entry(&mut entries, &mut notices, &track);
            }
        }
        QueueSource::Queue(ids) => {
            for id in ids {
                match library.get_track(*id)? {
                    Some(track) => push_checked_entry(&mut entries, &mut notices, &track),
                    None => notices.push(AutoDjNotice::TrackUnavailable {
                        track_id: *id,
                        path: String::new(),
                    }),
                }
            }
        }
        QueueSource::History { limit } => {
            let history = library.recent_history(*limit)?;
            let mut previous: Option<i64> = None;
            for item in history.into_iter().rev() {
                let Some(track) = item.track else {
                    continue;
                };
                if previous == Some(track.id) {
                    continue;
                }
                previous = Some(track.id);
                push_checked_entry(&mut entries, &mut notices, &track);
            }
        }
    }
    Ok((entries, notices))
}

fn push_checked_entry(
    entries: &mut Vec<QueueEntry>,
    notices: &mut Vec<AutoDjNotice>,
    track: &Track,
) {
    if !track.path.is_empty() && Path::new(&track.path).is_file() {
        entries.push(QueueEntry::from_track(track));
    } else {
        notices.push(AutoDjNotice::TrackUnavailable {
            track_id: track.id,
            path: track.path.clone(),
        });
    }
}

/// Marque de lecture passée utilisée par la sélection Smart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayedMark {
    /// Identifiant de la piste jouée.
    pub track_id: i64,
    /// Horodatage sur l'horloge de `now_ms` (None si inconnu).
    pub played_at_ms: Option<u64>,
}

/// Intention d'une demande de sélection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionPurpose {
    /// Choix du premier morceau.
    Start,
    /// Choix du morceau suivant.
    Next,
}

/// Requête complète et figée envoyée au sélecteur (pure, testable).
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionRequest {
    /// Identifiant de corrélation de la requête.
    pub request_id: u64,
    /// Configuration courante.
    pub config: AutoDjConfig,
    /// File figée.
    pub queue: AutoDjQueue,
    /// Piste courante, si elle joue déjà.
    pub current_track_id: Option<i64>,
    /// Identifiants joués pendant la session, du plus ancien au plus récent.
    pub session_played: Vec<i64>,
    /// Historique bibliothèque, du plus récent au plus ancien.
    pub history: Vec<PlayedMark>,
    /// Identifiants illisibles pendant la session.
    pub unavailable: Vec<i64>,
    /// Horloge courante en millisecondes.
    pub now_ms: u64,
    /// Intention de la sélection.
    pub purpose: SelectionPurpose,
}

/// Raison lisible d'une sélection.
#[derive(Debug, Clone, PartialEq)]
pub enum SelectionReason {
    /// Suivant dans l'ordre de la file.
    QueueOrder {
        /// Index choisi.
        index: usize,
    },
    /// Retour au début de la file après bouclage.
    QueueLoop {
        /// Nombre d'entrées ignorées pendant le bouclage.
        skipped: usize,
    },
    /// Choix scoré en mode Smart.
    Scored {
        /// Delta BPM en pourcentage.
        bpm_delta_percent: f32,
        /// Compatibilité harmonique.
        key_compatible: bool,
        /// Énergie du candidat.
        energy: Option<u8>,
    },
    /// Repli après épuisement des filtres stricts.
    Fallback {
        /// Niveau de repli 1..=4.
        level: u8,
        /// Détail lisible.
        detail: String,
    },
    /// Dernière piste disponible.
    OnlyRemaining,
}

impl std::fmt::Display for SelectionReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::QueueOrder { index } => {
                write!(formatter, "ordre de la file (#{})", index + 1)
            }
            Self::QueueLoop { skipped } => {
                write!(formatter, "bouclage de la file ({skipped} sautés)")
            }
            Self::Scored {
                bpm_delta_percent,
                key_compatible,
                energy,
            } => {
                let key = if *key_compatible {
                    "compatible"
                } else {
                    "neutre/incompatible"
                };
                match energy {
                    Some(energy) => write!(
                        formatter,
                        "BPM Δ {bpm_delta_percent:.1} % · clé {key} · énergie {energy}"
                    ),
                    None => write!(
                        formatter,
                        "BPM Δ {bpm_delta_percent:.1} % · clé {key} · énergie inconnue"
                    ),
                }
            }
            Self::Fallback { level, detail } => {
                write!(formatter, "repli niveau {level} : {detail}")
            }
            Self::OnlyRemaining => write!(formatter, "seule piste restante"),
        }
    }
}

/// Décision de sélection produite par le sélecteur (pure, testable).
#[derive(Debug, Clone, PartialEq)]
pub struct NextSelection {
    /// Identifiant de la requête d'origine.
    pub request_id: u64,
    /// Piste choisie (reconstruite depuis l'instantané de file).
    pub track: Track,
    /// Score 0..=1 ; 0 pour une sélection séquentielle.
    pub score: f32,
    /// Écart BPM en pourcentage.
    pub bpm_delta_percent: f32,
    /// Compatibilité harmonique.
    pub key_compatible: bool,
    /// Niveau de repli (0 = filtres stricts, 1..=4 = cascade).
    pub fallback_level: u8,
    /// Raison lisible.
    pub reason: SelectionReason,
}

/// Erreur de sélection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
    /// File épuisée sans piste suivante autorisée.
    Exhausted,
    /// Aucune piste lisible disponible.
    NoCandidate,
}

impl std::fmt::Display for SelectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exhausted => write!(formatter, "file épuisée"),
            Self::NoCandidate => write!(formatter, "aucune piste lisible"),
        }
    }
}

impl std::error::Error for SelectionError {}

/// Sélectionne le morceau suivant de façon pure et déterministe.
pub fn select_next(request: &SelectionRequest) -> Result<NextSelection, SelectionError> {
    let entries = &request.queue.entries;
    if entries.is_empty() {
        return Err(SelectionError::Exhausted);
    }
    if entries
        .iter()
        .all(|entry| request.unavailable.contains(&entry.track_id))
    {
        return Err(SelectionError::NoCandidate);
    }
    let mut config = request.config.clone();
    config.sanitize();
    let result = match config.selection {
        SelectionMode::Sequential => select_sequential(request, &config),
        SelectionMode::Smart => select_smart(request, &config),
    };
    match result {
        Some(selection) => Ok(NextSelection {
            request_id: request.request_id,
            track: selection.entry.to_track(),
            score: selection.score,
            bpm_delta_percent: selection.bpm_delta_percent,
            key_compatible: selection.key_compatible,
            fallback_level: selection.fallback_level,
            reason: selection.reason,
        }),
        None => Err(SelectionError::Exhausted),
    }
}

struct PickedEntry<'a> {
    entry: &'a QueueEntry,
    score: f32,
    bpm_delta_percent: f32,
    key_compatible: bool,
    fallback_level: u8,
    reason: SelectionReason,
}

fn select_sequential<'a>(
    request: &'a SelectionRequest,
    config: &AutoDjConfig,
) -> Option<PickedEntry<'a>> {
    let entries = &request.queue.entries;
    let len = entries.len();
    let current_index = request
        .current_track_id
        .and_then(|id| entries.iter().position(|entry| entry.track_id == id));
    if request.current_track_id.is_none() {
        let start = request.queue.cursor.min(len.saturating_sub(1));
        for step in 0..len {
            let index = (start + step) % len;
            let entry = &entries[index];
            if !request.unavailable.contains(&entry.track_id) {
                return Some(PickedEntry {
                    entry,
                    score: 0.0,
                    bpm_delta_percent: 0.0,
                    key_compatible: false,
                    fallback_level: 0,
                    reason: SelectionReason::QueueOrder { index },
                });
            }
        }
        return None;
    }
    let current_id = request.current_track_id.unwrap_or(entries[0].track_id);
    let current_artist =
        current_index.map(|index| entries[index].artist.trim().to_ascii_lowercase());
    let current_index = current_index.unwrap_or(0);
    for offset in 1..=len {
        let index = current_index + offset;
        if index >= len {
            break;
        }
        let entry = &entries[index];
        if entry.track_id == current_id || request.unavailable.contains(&entry.track_id) {
            continue;
        }
        return Some(PickedEntry {
            entry,
            score: 0.0,
            bpm_delta_percent: 0.0,
            key_compatible: false,
            fallback_level: 0,
            reason: SelectionReason::QueueOrder { index },
        });
    }
    if !config.allow_loop {
        return None;
    }
    let skipped_window: Vec<i64> = request
        .session_played
        .iter()
        .rev()
        .take(config.anti_repeat_count)
        .copied()
        .collect();
    let readable_other: Vec<usize> = (0..len)
        .filter(|index| {
            let entry = &entries[*index];
            entry.track_id != current_id && !request.unavailable.contains(&entry.track_id)
        })
        .collect();
    let mut skipped = 0usize;
    for entry in entries.iter().take(len) {
        if entry.track_id == current_id || request.unavailable.contains(&entry.track_id) {
            skipped += 1;
            continue;
        }
        let entry_artist = entry.artist.trim().to_ascii_lowercase();
        let different_artist = current_artist
            .as_deref()
            .is_none_or(|artist| artist != entry_artist);
        if !skipped_window.contains(&entry.track_id) && different_artist {
            return Some(PickedEntry {
                entry,
                score: 0.0,
                bpm_delta_percent: 0.0,
                key_compatible: false,
                fallback_level: 0,
                reason: SelectionReason::QueueLoop { skipped },
            });
        }
        skipped += 1;
    }
    let mut skipped = 0usize;
    for entry in entries.iter().take(len) {
        if entry.track_id == current_id || request.unavailable.contains(&entry.track_id) {
            skipped += 1;
            continue;
        }
        if !skipped_window.contains(&entry.track_id) {
            return Some(PickedEntry {
                entry,
                score: 0.0,
                bpm_delta_percent: 0.0,
                key_compatible: false,
                fallback_level: 0,
                reason: SelectionReason::QueueLoop { skipped },
            });
        }
        skipped += 1;
    }
    if let Some(&index) = readable_other.first() {
        return Some(PickedEntry {
            entry: &entries[index],
            score: 0.0,
            bpm_delta_percent: 0.0,
            key_compatible: false,
            fallback_level: 0,
            reason: SelectionReason::QueueLoop { skipped },
        });
    }
    if len == 1 && !request.unavailable.contains(&entries[0].track_id) {
        return Some(PickedEntry {
            entry: &entries[0],
            score: 0.0,
            bpm_delta_percent: 0.0,
            key_compatible: false,
            fallback_level: 0,
            reason: SelectionReason::QueueLoop { skipped: 0 },
        });
    }
    None
}

fn select_smart<'a>(
    request: &'a SelectionRequest,
    config: &AutoDjConfig,
) -> Option<PickedEntry<'a>> {
    let entries = &request.queue.entries;
    let current = request
        .current_track_id
        .and_then(|id| entries.iter().find(|entry| entry.track_id == id));
    let current_id = request.current_track_id.unwrap_or(0);
    let current_bpm = current.and_then(|entry| valid_bpm(entry.bpm));
    let current_key = current.and_then(|entry| entry.musical_key.as_deref());
    let current_energy = current.and_then(|entry| entry.energy);
    let current_artist = current
        .map(|entry| entry.artist.trim().to_ascii_lowercase())
        .filter(|artist| !artist.is_empty());

    let mut recent_ids: Vec<i64> =
        Vec::with_capacity(request.session_played.len() + request.history.len());
    for id in request.session_played.iter().rev() {
        recent_ids.push(*id);
    }
    for mark in &request.history {
        if !recent_ids.contains(&mark.track_id) {
            recent_ids.push(mark.track_id);
        }
    }
    let seed = config.random_seed.unwrap_or_else(|| {
        (current_id as u64)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(17)
            ^ (request.queue.cursor as u64)
    });
    let min_repeat_ms = u64::from(config.min_repeat_minutes) * 60_000;
    let history_timestamp = |track_id: i64| -> Option<u64> {
        request
            .history
            .iter()
            .find(|mark| mark.track_id == track_id)
            .and_then(|mark| mark.played_at_ms)
    };

    for level in 0..=4u8 {
        let window_count = if level >= 3 {
            config.anti_repeat_count / 2
        } else {
            config.anti_repeat_count
        };
        let bpm_limit = if level >= 2 {
            config.max_bpm_delta_percent * 2.0
        } else {
            config.max_bpm_delta_percent
        };
        let key_strict = config.strict_key && level == 0;
        let mut candidates: Vec<usize> = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if request.unavailable.contains(&entry.track_id) {
                continue;
            }
            if !config.allow_loop && request.session_played.contains(&entry.track_id) {
                continue;
            }
            if level < 4 {
                if entry.track_id == current_id {
                    continue;
                }
                if let Some(duration) = entry.duration_seconds {
                    if duration < config.min_track_seconds && entries.len() > 1 {
                        continue;
                    }
                }
                if let Some(position) = recent_ids.iter().position(|id| *id == entry.track_id) {
                    if window_count > 0 && position < window_count {
                        continue;
                    }
                    if min_repeat_ms > 0 {
                        if let Some(played_at) = history_timestamp(entry.track_id) {
                            if request.now_ms.saturating_sub(played_at) < min_repeat_ms {
                                continue;
                            }
                        }
                    }
                }
                if let (Some(reference), Some(candidate)) = (current_bpm, valid_bpm(entry.bpm)) {
                    let (_, delta, _) = normalize_bpm(candidate, reference);
                    if delta > bpm_limit + f32::EPSILON {
                        continue;
                    }
                }
                if key_strict {
                    if let (Some(reference), Some(candidate)) =
                        (current_key, entry.musical_key.as_deref())
                    {
                        if !camelot_compatible(reference, candidate) {
                            continue;
                        }
                    }
                }
            }
            candidates.push(index);
        }
        if level == 4 && candidates.len() > 1 {
            candidates.retain(|index| entries[*index].track_id != current_id);
        }
        if level < 4 {
            if let Some(artist) = current_artist.as_deref() {
                let different: Vec<usize> = candidates
                    .iter()
                    .copied()
                    .filter(|index| entries[*index].artist.trim().to_ascii_lowercase() != artist)
                    .collect();
                if !different.is_empty() {
                    candidates = different;
                }
            }
        }
        if candidates.is_empty() {
            continue;
        }
        let mut scored: Vec<(usize, f32, f32, bool)> = candidates
            .into_iter()
            .map(|index| {
                let entry = &entries[index];
                let (score, delta, key_compatible) = score_entry(
                    entry,
                    current_bpm,
                    current_key,
                    current_energy,
                    config,
                    &recent_ids,
                    window_count,
                );
                (index, score, delta, key_compatible)
            })
            .collect();
        scored.sort_by(|left, right| {
            let left_entry = &entries[left.0];
            let right_entry = &entries[right.0];
            right
                .1
                .total_cmp(&left.1)
                .then_with(|| {
                    tie_hash(seed, left_entry.track_id, current_id).cmp(&tie_hash(
                        seed,
                        right_entry.track_id,
                        current_id,
                    ))
                })
                .then_with(|| left_entry.track_id.cmp(&right_entry.track_id))
        });
        let (index, score, delta, key_compatible) = scored[0];
        let entry = &entries[index];
        let fallback_level = level;
        let reason = if level == 0 {
            SelectionReason::Scored {
                bpm_delta_percent: delta,
                key_compatible,
                energy: entry.energy,
            }
        } else if level == 4
            && entries.len() == 1
            && request.current_track_id == Some(entry.track_id)
        {
            SelectionReason::OnlyRemaining
        } else {
            SelectionReason::Fallback {
                level,
                detail: fallback_detail(level).to_string(),
            }
        };
        return Some(PickedEntry {
            entry,
            score,
            bpm_delta_percent: delta,
            key_compatible,
            fallback_level,
            reason,
        });
    }
    None
}

fn fallback_detail(level: u8) -> &'static str {
    match level {
        1 => "clé incompatible acceptée",
        2 => "fenêtre BPM élargie",
        3 => "anti-répétition réduite de moitié",
        4 => "dernière piste lisible disponible",
        _ => "filtres stricts",
    }
}

fn valid_bpm(bpm: Option<f32>) -> Option<f32> {
    bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0)
}

fn normalize_bpm(candidate_bpm: f32, reference_bpm: f32) -> (f32, f32, f32) {
    let mut best_factor = 1.0_f32;
    let mut best_delta = f32::INFINITY;
    for factor in [0.5_f32, 1.0, 2.0] {
        let effective = candidate_bpm * factor;
        let delta = (effective - reference_bpm).abs();
        if delta < best_delta {
            best_delta = delta;
            best_factor = factor;
        }
    }
    let effective = candidate_bpm * best_factor;
    let delta_percent = 100.0 * (effective - reference_bpm).abs() / reference_bpm;
    (effective, delta_percent, best_factor)
}

fn score_entry(
    entry: &QueueEntry,
    current_bpm: Option<f32>,
    current_key: Option<&str>,
    current_energy: Option<u8>,
    config: &AutoDjConfig,
    recent_ids: &[i64],
    window_count: usize,
) -> (f32, f32, bool) {
    let (bpm_score, delta_percent) = match (current_bpm, valid_bpm(entry.bpm)) {
        (Some(reference), Some(candidate)) => {
            let (_, delta, _) = normalize_bpm(candidate, reference);
            let closeness = if delta > config.max_bpm_delta_percent {
                0.0
            } else {
                1.0 - (delta / config.max_bpm_delta_percent).clamp(0.0, 1.0)
            };
            (closeness, delta)
        }
        _ => (0.5, 0.0),
    };
    let (key_score, key_compatible) = match (current_key, entry.musical_key.as_deref()) {
        (Some(reference), Some(candidate)) => {
            let compatible = camelot_compatible(reference, candidate);
            (if compatible { 1.0 } else { 0.0 }, compatible)
        }
        _ => (0.5, false),
    };
    let energy_score = match (current_energy, entry.energy) {
        (Some(current), Some(candidate)) => {
            let target = (i16::from(current) + i16::from(config.energy_drift_per_track))
                .clamp(0, 100) as f32;
            1.0 - ((f32::from(candidate) - target).abs() / 100.0).clamp(0.0, 1.0)
        }
        _ => 0.5,
    };
    let freshness = match recent_ids.iter().position(|id| *id == entry.track_id) {
        None => 1.0,
        Some(position) => {
            if window_count == 0 {
                0.0
            } else {
                (1.0 - position as f32 / window_count as f32).clamp(0.0, 1.0)
            }
        }
    };
    let mut score = config.weights.bpm * bpm_score
        + config.weights.key * key_score
        + config.weights.energy * energy_score
        + config.weights.freshness * freshness;
    if let Some(duration) = entry.duration_seconds {
        if duration < config.fade_seconds + 20.0 {
            score *= 0.5;
        }
    }
    (score.clamp(0.0, 1.0), delta_percent, key_compatible)
}

fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn tie_hash(seed: u64, track_id: i64, current_id: i64) -> u64 {
    splitmix64(seed ^ (track_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (current_id as u64))
}

/// Informations d'analyse et de mix disponibles pour un morceau.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackInfo {
    /// BPM effectif connu.
    pub bpm: Option<f32>,
    /// Beatgrid connue.
    pub beatgrid: Option<BeatGrid>,
    /// Hot cues chargés depuis la bibliothèque.
    pub hot_cues: HotCueBank,
    /// Durée connue en secondes.
    pub duration_seconds: Option<f64>,
}

impl TrackInfo {
    /// Construit une info minimale depuis un instantané de file.
    pub fn from_entry(entry: &QueueEntry) -> Self {
        Self {
            bpm: entry.bpm,
            beatgrid: None,
            hot_cues: HotCueBank::new(),
            duration_seconds: entry.duration_seconds,
        }
    }

    /// BPM effectif : beatgrid prioritaire, sinon BPM seul.
    pub fn effective_bpm(&self) -> Option<f32> {
        valid_bpm(self.beatgrid.as_ref().map(BeatGrid::bpm)).or_else(|| valid_bpm(self.bpm))
    }

    /// Source d'analyse retenue.
    pub fn analysis_source(&self) -> AnalysisSource {
        if self.beatgrid.is_some() {
            AnalysisSource::Beatgrid
        } else if self.effective_bpm().is_some() {
            AnalysisSource::BpmOnly
        } else {
            AnalysisSource::None
        }
    }

    /// Beatgrid utilisable pour la phase : persistée ou grille éphémère BPM seul.
    pub fn phase_grid(&self) -> Option<BeatGrid> {
        self.beatgrid
            .clone()
            .or_else(|| self.effective_bpm().and_then(|bpm| BeatGrid::new(0.0, bpm)))
    }
}

/// Détail d'un fondu automatique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FadeReason {
    /// Morceau court : fondu réduit.
    ShortTrack,
    /// Durée trop juste pour un fondu plein.
    TightDuration,
    /// Analyse BPM/beatgrid insuffisante.
    MissingAnalysis,
    /// Écart de tempo supérieur au seuil de pitch.
    ExcessiveTempoDelta,
    /// Morceau calme : fondu allongé.
    Calm,
    /// Énergie élevée sans tempo match possible.
    HighEnergy,
}

impl std::fmt::Display for FadeReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::ShortTrack => "morceau court",
            Self::TightDuration => "durée serrée",
            Self::MissingAnalysis => "analyse insuffisante",
            Self::ExcessiveTempoDelta => "écart de tempo trop grand",
            Self::Calm => "morceau calme",
            Self::HighEnergy => "énergie élevée",
        };
        formatter.write_str(text)
    }
}

/// Détail d'une coupe automatique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CutReason {
    /// Morceau très court (< 8 s).
    VeryShortTrack,
    /// Position trop proche de la fin pour un fondu.
    NearTrackEnd,
    /// Bascule d'urgence.
    Emergency,
    /// Mode fixé par l'utilisateur.
    Fixed,
}

impl std::fmt::Display for CutReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::VeryShortTrack => "morceau très court",
            Self::NearTrackEnd => "fin de morceau proche",
            Self::Emergency => "urgence",
            Self::Fixed => "mode fixé",
        };
        formatter.write_str(text)
    }
}

/// Raison lisible du choix de transition.
#[derive(Debug, Clone, PartialEq)]
pub enum TransitionReason {
    /// Tempo match automatique.
    AutoTempoMatch {
        /// Pitch appliqué en demi-tons.
        semitones: f32,
    },
    /// Fondu automatique.
    AutoFade {
        /// Détail du choix.
        detail: FadeReason,
    },
    /// Coupe automatique.
    AutoCut {
        /// Détail du choix.
        detail: CutReason,
    },
    /// Mode imposé par l'utilisateur.
    Fixed(TransitionMode),
    /// Tempo match dégradé en fondu.
    DegradedFromTempoMatch {
        /// Cause de la dégradation.
        cause: String,
    },
    /// Transition d'urgence.
    Emergency {
        /// Détail lisible.
        detail: String,
    },
}

impl std::fmt::Display for TransitionReason {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AutoTempoMatch { semitones } => {
                write!(formatter, "tempo match auto ({semitones:+.2} demi-tons)")
            }
            Self::AutoFade { detail } => write!(formatter, "fondu auto ({detail})"),
            Self::AutoCut { detail } => write!(formatter, "coupe auto ({detail})"),
            Self::Fixed(mode) => write!(formatter, "mode fixé ({})", transition_mode_label(*mode)),
            Self::DegradedFromTempoMatch { cause } => {
                write!(formatter, "tempo match dégradé en fondu ({cause})")
            }
            Self::Emergency { detail } => write!(formatter, "urgence ({detail})"),
        }
    }
}

/// Plan détaillé d'une transition entre deux morceaux.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedTransition {
    /// Piste sortante.
    pub from_track_id: i64,
    /// Piste entrante.
    pub to_track_id: i64,
    /// Mode retenu.
    pub mode: TransitionMode,
    /// Durée de la transition en secondes (0 pour une coupe).
    pub duration_seconds: f64,
    /// Rapport de vitesse entrant / sortant (1 hors tempo match).
    pub tempo_ratio: f32,
    /// Pitch entrant en demi-tons (0 hors tempo match).
    pub semitones: f32,
    /// Position de sortie du morceau courant (fin du fondu).
    pub exit_seconds: f64,
    /// Position d'entrée du morceau suivant.
    pub entry_seconds: f64,
    /// Échange de basses activé.
    pub use_bass_swap: bool,
    /// Calage tempo/phase requis.
    pub requires_sync: bool,
    /// Raison du choix.
    pub reason: TransitionReason,
}

/// Phase interne d'une transition active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTransitionPhase {
    /// Calage tempo et phase avant le fondu audible.
    Syncing,
    /// Fondu en cours.
    Fading,
    /// Fondu de sortie vers le silence.
    Outro,
    /// Fondu d'urgence vers le silence.
    Emergency,
    /// Rampe inverse d'abandon de transition vers le sortant.
    Aborting,
}

/// Transition en cours d'exécution.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveTransition {
    /// Plan exécuté.
    pub plan: PlannedTransition,
    /// Deck sortant.
    pub from_deck: usize,
    /// Deck entrant.
    pub to_deck: usize,
    /// Début de la phase courante en millisecondes.
    pub started_ms: u64,
    /// Phase active.
    pub phase: ActiveTransitionPhase,
    /// Crossfader mémorisé avant la transition.
    pub saved_crossfader: f32,
    /// Courbe mémorisée avant la transition.
    pub saved_curve: CrossfaderCurve,
    /// EQ bas des deux decks mémorisés.
    pub saved_eq_low: [f32; 2],
}

/// État manuel mémorisé au démarrage et restauré en Takeover/Stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SavedManualState {
    /// Position du crossfader A/B.
    pub crossfader: f32,
    /// Courbe du crossfader.
    pub curve: CrossfaderCurve,
    /// Volumes des decks A et B.
    pub deck_volumes: [f32; 2],
    /// EQ Low des decks A et B en dB.
    pub eq_low_db: [f32; 2],
    /// Pitch des decks A et B en demi-tons.
    pub pitch_semitones: [f32; 2],
    /// Flags de sync des decks A et B.
    pub sync: [bool; 2],
    /// Maître de sync manuel (0 auto, 1 A, 2 B).
    pub sync_master: u8,
}

impl Default for SavedManualState {
    fn default() -> Self {
        Self {
            crossfader: 0.0,
            curve: CrossfaderCurve::Smooth,
            deck_volumes: [1.0, 1.0],
            eq_low_db: [0.0, 0.0],
            pitch_semitones: [0.0, 0.0],
            sync: [false, false],
            sync_master: 0,
        }
    }
}

/// Planifie une transition selon les règles du mode Auto ou fixé.
pub fn plan_transition(
    config: &AutoDjConfig,
    from_entry: &QueueEntry,
    from_info: &TrackInfo,
    to_entry: &QueueEntry,
    to_info: &TrackInfo,
    current_position_seconds: f64,
) -> PlannedTransition {
    let mut config = config.clone();
    config.sanitize();
    let fade = config.fade_seconds;
    let from_bpm = from_info
        .effective_bpm()
        .or_else(|| valid_bpm(from_entry.bpm));
    let to_bpm = to_info.effective_bpm().or_else(|| valid_bpm(to_entry.bpm));
    let from_duration = from_info
        .duration_seconds
        .or(from_entry.duration_seconds)
        .filter(|duration| duration.is_finite() && *duration > 0.0);
    let to_duration = to_info
        .duration_seconds
        .or(to_entry.duration_seconds)
        .filter(|duration| duration.is_finite() && *duration > 0.0);
    let position = if current_position_seconds.is_finite() {
        current_position_seconds.max(0.0)
    } else {
        0.0
    };
    let (mut semitones, tempo_ratio) = match (from_bpm, to_bpm) {
        (Some(from), Some(to)) => {
            let ratio = from / to;
            ((12.0 * ratio.log2()), ratio)
        }
        _ => (0.0, 1.0),
    };
    let both_beatgrid = from_info.beatgrid.is_some() && to_info.beatgrid.is_some();
    let tempo_possible = from_bpm.is_some()
        && to_bpm.is_some()
        && semitones.abs() <= config.max_semitones + f32::EPSILON;
    let calm = matches!(
        (from_entry.energy, to_entry.energy),
        (Some(from), Some(to)) if from < 35 && to < 35
    );
    let high_energy = matches!(
        (from_entry.energy, to_entry.energy),
        (Some(from), Some(to)) if from > 75 && to > 75
    );
    let min_duration = match (from_duration, to_duration) {
        (Some(from), Some(to)) => Some(from.min(to)),
        (Some(duration), None) | (None, Some(duration)) => Some(duration),
        (None, None) => None,
    };
    let remaining = from_duration.map(|duration| duration - position);

    let (mut mode, mut duration_seconds, mut reason) = match config.transition_policy {
        TransitionPolicy::Fixed(fixed) => match fixed {
            TransitionMode::Cut => (
                TransitionMode::Cut,
                0.0,
                TransitionReason::Fixed(TransitionMode::Cut),
            ),
            TransitionMode::Fade => (
                TransitionMode::Fade,
                fade,
                TransitionReason::Fixed(TransitionMode::Fade),
            ),
            TransitionMode::TempoMatch => {
                if from_bpm.is_some() && to_bpm.is_some() && tempo_possible {
                    (
                        TransitionMode::TempoMatch,
                        fade,
                        TransitionReason::Fixed(TransitionMode::TempoMatch),
                    )
                } else {
                    let cause = if from_bpm.is_none() || to_bpm.is_none() {
                        "BPM manquant"
                    } else {
                        "écart de tempo supérieur à max_semitones"
                    };
                    (
                        TransitionMode::Fade,
                        if calm { (fade * 1.5).min(12.0) } else { fade },
                        TransitionReason::DegradedFromTempoMatch {
                            cause: cause.to_string(),
                        },
                    )
                }
            }
        },
        TransitionPolicy::Auto => {
            let very_short = from_duration.is_some_and(|duration| duration < 8.0);
            let near_end = remaining.is_some_and(|left| left < fade + 2.0);
            if very_short || near_end {
                (
                    TransitionMode::Cut,
                    0.0,
                    TransitionReason::AutoCut {
                        detail: if very_short {
                            CutReason::VeryShortTrack
                        } else {
                            CutReason::NearTrackEnd
                        },
                    },
                )
            } else if let Some(min) = min_duration.filter(|min| *min < 15.0) {
                (
                    TransitionMode::Fade,
                    (0.25 * min).clamp(1.0, 3.0),
                    TransitionReason::AutoFade {
                        detail: FadeReason::ShortTrack,
                    },
                )
            } else if let Some(min) = min_duration.filter(|min| *min < 2.0 * fade + 5.0) {
                (
                    TransitionMode::Fade,
                    (0.25 * min - 1.0).min(fade).max(1.0),
                    TransitionReason::AutoFade {
                        detail: FadeReason::TightDuration,
                    },
                )
            } else if calm {
                (
                    TransitionMode::Fade,
                    (fade * 1.5).min(12.0),
                    TransitionReason::AutoFade {
                        detail: FadeReason::Calm,
                    },
                )
            } else if from_bpm.is_none() || to_bpm.is_none() || !both_beatgrid {
                (
                    TransitionMode::Fade,
                    fade,
                    TransitionReason::AutoFade {
                        detail: FadeReason::MissingAnalysis,
                    },
                )
            } else if !tempo_possible {
                (
                    TransitionMode::Fade,
                    fade,
                    TransitionReason::AutoFade {
                        detail: FadeReason::ExcessiveTempoDelta,
                    },
                )
            } else if high_energy {
                (
                    TransitionMode::TempoMatch,
                    (fade * 0.75).max(4.0),
                    TransitionReason::AutoTempoMatch { semitones },
                )
            } else if both_beatgrid && tempo_possible {
                (
                    TransitionMode::TempoMatch,
                    fade,
                    TransitionReason::AutoTempoMatch { semitones },
                )
            } else {
                (
                    TransitionMode::Fade,
                    fade,
                    TransitionReason::AutoFade {
                        detail: FadeReason::HighEnergy,
                    },
                )
            }
        }
    };

    if config.quantize_fade_to_bars && mode != TransitionMode::Cut {
        if let Some(bpm_ref) = from_bpm.or(to_bpm) {
            let bars = (duration_seconds * f64::from(bpm_ref) / 240.0)
                .round()
                .clamp(1.0, 16.0);
            duration_seconds = bars * 240.0 / f64::from(bpm_ref);
        }
    }

    let mut exit_seconds = compute_exit_seconds(
        &config,
        from_info,
        from_duration,
        mode,
        duration_seconds,
        position,
    );
    if exit_seconds.is_finite() && exit_seconds < position + 2.0 && mode != TransitionMode::Cut {
        mode = TransitionMode::Cut;
        duration_seconds = 0.0;
        semitones = 0.0;
        reason = TransitionReason::AutoCut {
            detail: CutReason::NearTrackEnd,
        };
        exit_seconds = position;
    }
    let entry_seconds = compute_entry_seconds(to_entry, to_info, to_duration, duration_seconds);
    let to_has_analysis = to_info.effective_bpm().is_some();
    let use_bass_swap = config.bass_swap
        && matches!(mode, TransitionMode::Fade | TransitionMode::TempoMatch)
        && duration_seconds >= 2.0
        && min_duration.is_none_or(|min| min >= 4.0)
        && to_has_analysis;
    let requires_sync = mode == TransitionMode::TempoMatch;
    let (final_semitones, final_ratio) = if requires_sync {
        (semitones, tempo_ratio)
    } else {
        (0.0, 1.0)
    };
    PlannedTransition {
        from_track_id: from_entry.track_id,
        to_track_id: to_entry.track_id,
        mode,
        duration_seconds,
        tempo_ratio: final_ratio,
        semitones: final_semitones,
        exit_seconds,
        entry_seconds,
        use_bass_swap,
        requires_sync,
        reason,
    }
}

fn compute_exit_seconds(
    config: &AutoDjConfig,
    from_info: &TrackInfo,
    from_duration: Option<f64>,
    mode: TransitionMode,
    duration_seconds: f64,
    position: f64,
) -> f64 {
    let Some(duration) = from_duration else {
        return f64::INFINITY;
    };
    let mut exit = if let Some(cue) =
        find_hot_cue_max(&from_info.hot_cues, &["outro", "out", "mix out", "fin"])
    {
        cue.min(duration)
    } else {
        let fade_for_exit = if mode == TransitionMode::Cut {
            0.0
        } else {
            duration_seconds
        };
        let mut raw = duration - fade_for_exit - config.tail_guard_seconds;
        if let Some(max) = config.max_track_seconds {
            if duration > max {
                let cap = (max - fade_for_exit).max(0.0);
                if cap < raw {
                    raw = cap;
                }
            }
        }
        raw
    };
    if exit.is_finite() {
        exit = exit.clamp(0.0, duration);
        if let Some(grid) = &from_info.beatgrid {
            exit = snap_down_to_beat(grid, exit);
        }
    }
    let _ = position;
    exit.max(0.0)
}

fn compute_entry_seconds(
    to_entry: &QueueEntry,
    to_info: &TrackInfo,
    to_duration: Option<f64>,
    fade_duration: f64,
) -> f64 {
    let _ = to_entry;
    let mut entry = if let Some(cue) =
        find_hot_cue_min(&to_info.hot_cues, &["intro", "in", "mix", "start", "drop"])
    {
        cue
    } else if let Some(grid) = &to_info.beatgrid {
        let first = grid.first_beat_seconds();
        let limit = to_duration.map_or(15.0, |duration| 15.0_f64.min(0.1 * duration));
        if first >= 0.0 && first <= limit {
            first
        } else {
            0.0
        }
    } else {
        0.0
    };
    if entry < 0.0 || !entry.is_finite() {
        entry = 0.0;
    }
    let upper = to_duration.map_or(f64::INFINITY, |duration| {
        (duration - fade_duration - 2.0).max(0.0)
    });
    if entry > upper {
        entry = upper;
    }
    if let Some(grid) = &to_info.beatgrid {
        entry = snap_nearest_to_beat(grid, entry).clamp(0.0, upper);
    }
    entry.max(0.0)
}

fn find_hot_cue_min(bank: &HotCueBank, keywords: &[&str]) -> Option<f64> {
    let mut found: Option<f64> = None;
    for slot in 0..crate::deck::HOT_CUE_SLOTS {
        let Some(cue) = bank.get(slot) else {
            continue;
        };
        if !cue.seconds.is_finite() || cue.seconds < 0.0 {
            continue;
        }
        let name = cue.name.to_ascii_lowercase();
        if keywords.iter().any(|keyword| name.contains(keyword)) {
            found = Some(match found {
                Some(current) => current.min(cue.seconds),
                None => cue.seconds,
            });
        }
    }
    found
}

fn find_hot_cue_max(bank: &HotCueBank, keywords: &[&str]) -> Option<f64> {
    let mut found: Option<f64> = None;
    for slot in 0..crate::deck::HOT_CUE_SLOTS {
        let Some(cue) = bank.get(slot) else {
            continue;
        };
        if !cue.seconds.is_finite() || cue.seconds < 0.0 {
            continue;
        }
        let name = cue.name.to_ascii_lowercase();
        if keywords.iter().any(|keyword| name.contains(keyword)) {
            found = Some(match found {
                Some(current) => current.max(cue.seconds),
                None => cue.seconds,
            });
        }
    }
    found
}

fn local_bpm_at(grid: &BeatGrid, seconds: f64) -> f32 {
    let mut bpm = grid.bpm();
    for anchor in grid.anchors() {
        if anchor.seconds <= seconds {
            bpm = anchor.bpm;
        } else {
            break;
        }
    }
    valid_bpm(Some(bpm)).unwrap_or(120.0)
}

fn snap_down_to_beat(grid: &BeatGrid, seconds: f64) -> f64 {
    let Some(phase) = grid.phase_at(seconds) else {
        return seconds;
    };
    let bpm = local_bpm_at(grid, seconds);
    let beat_seconds = 60.0 / f64::from(bpm);
    (seconds - f64::from(phase) * beat_seconds).max(0.0)
}

fn snap_nearest_to_beat(grid: &BeatGrid, seconds: f64) -> f64 {
    let Some(phase) = grid.phase_at(seconds) else {
        return seconds;
    };
    let bpm = local_bpm_at(grid, seconds);
    let beat_seconds = 60.0 / f64::from(bpm);
    let phase = f64::from(phase);
    if phase <= 0.5 {
        (seconds - phase * beat_seconds).max(0.0)
    } else {
        seconds + (1.0 - phase) * beat_seconds
    }
}

/// Phase principale du cycle Auto-DJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoDjPhase {
    /// Désarmé, aucune écriture.
    Idle,
    /// Chargement/calage du premier morceau (ou reprise après Takeover).
    Preparing,
    /// Un morceau joue seul ; le suivant peut être préchargé.
    Playing,
    /// Calage BPM/phase du deck entrant avant le fondu.
    Syncing,
    /// Fondu en cours (crossfader + volumes + EQ).
    Crossfading,
    /// Choix/chargement du suivant sur le deck inactif ; le courant continue.
    LoadingNext,
    /// Suspendu par l'utilisateur, decks en pause.
    Paused,
    /// L'utilisateur a repris la main ; plus aucune écriture Auto-DJ.
    Takeover,
    /// Erreur bloquante récupérable ou non.
    Error,
}

impl AutoDjPhase {
    /// Libellé court pour l'UI.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Idle => "Inactif",
            Self::Preparing => "Préparation",
            Self::Playing => "Lecture",
            Self::Syncing => "Sync",
            Self::Crossfading => "Fondu",
            Self::LoadingNext => "Chargement",
            Self::Paused => "Pause",
            Self::Takeover => "Reprise manuelle",
            Self::Error => "Erreur",
        }
    }

    /// Vrai si la phase pilote activement la lecture.
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Preparing | Self::Playing | Self::Syncing | Self::Crossfading | Self::LoadingNext
        )
    }
}

/// Instantané pur de l'état moteur lu hors callback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackObservation {
    /// Horloge UI en millisecondes.
    pub now_ms: u64,
    /// Deck actif principal.
    pub active_deck: usize,
    /// Position brute en trames par deck.
    pub position_frames: [u64; 2],
    /// Position audible estimée en trames par deck.
    pub audible_frames: [u64; 2],
    /// Lecture effective par deck.
    pub playing: [bool; 2],
    /// Taux de lecture par deck.
    pub current_rate: [f32; 2],
    /// Compteur global d'xruns.
    pub xruns: u64,
    /// Compteur d'underruns par deck.
    pub deck_underruns: [u64; 2],
    /// Taille du buffer moteur en trames.
    pub buffer_frames: u32,
    /// Fréquence d'échantillonnage.
    pub sample_rate: u32,
    /// Position du crossfader (0 = A, 1 = B).
    pub crossfader: f32,
    /// Courbe active du crossfader.
    pub curve: CrossfaderCurve,
    /// Volumes de deck A/B.
    pub deck_volumes: [f32; 2],
    /// EQ Low A/B en dB.
    pub eq_low_db: [f32; 2],
    /// Pitch A/B en demi-tons.
    pub pitch_semitones: [f32; 2],
    /// Flags de sync A/B.
    pub sync: [bool; 2],
    /// Maître de sync manuel.
    pub sync_master: u8,
    /// Une sortie audio est active.
    pub output_active: bool,
}

impl Default for PlaybackObservation {
    fn default() -> Self {
        Self {
            now_ms: 0,
            active_deck: 0,
            position_frames: [0; 2],
            audible_frames: [0; 2],
            playing: [false; 2],
            current_rate: [1.0; 2],
            xruns: 0,
            deck_underruns: [0; 2],
            buffer_frames: 256,
            sample_rate: 48_000,
            crossfader: 0.0,
            curve: CrossfaderCurve::Smooth,
            deck_volumes: [1.0, 1.0],
            eq_low_db: [0.0; 2],
            pitch_semitones: [0.0; 2],
            sync: [false, false],
            sync_master: 0,
            output_active: true,
        }
    }
}

impl PlaybackObservation {
    /// Position audible d'un deck en secondes.
    pub fn audible_seconds(&self, deck: usize) -> f64 {
        let rate = self.sample_rate.max(1) as f64;
        self.audible_frames.get(deck).copied().unwrap_or(0) as f64 / rate
    }

    /// Construit un état manuel mémorisable depuis l'observation.
    pub fn to_saved_manual(&self) -> SavedManualState {
        SavedManualState {
            crossfader: self.crossfader,
            curve: self.curve,
            deck_volumes: self.deck_volumes,
            eq_low_db: self.eq_low_db,
            pitch_semitones: self.pitch_semitones,
            sync: self.sync,
            sync_master: self.sync_master,
        }
    }
}

/// Erreur bloquante ou non de l'Auto-DJ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoDjError {
    /// Aucune sortie audio active.
    OutputUnavailable,
    /// Aucune piste lisible dans la file.
    NoReadableTrack,
    /// File vide.
    QueueEmpty,
    /// Échec de sélection.
    Selection(String),
    /// Échec d'exécution d'une commande moteur.
    Command(String),
}

impl std::fmt::Display for AutoDjError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutputUnavailable => write!(formatter, "sortie audio indisponible"),
            Self::NoReadableTrack => write!(formatter, "aucune piste lisible"),
            Self::QueueEmpty => write!(formatter, "file vide"),
            Self::Selection(message) => write!(formatter, "sélection impossible : {message}"),
            Self::Command(message) => write!(formatter, "commande moteur : {message}"),
        }
    }
}

impl std::error::Error for AutoDjError {}

/// Événement pur injecté dans la machine à états.
#[derive(Debug, Clone, PartialEq)]
pub enum AutoDjEvent {
    /// Démarrage demandé.
    Start,
    /// Arrêt propre demandé.
    Stop,
    /// Reprise manuelle.
    UserTakeover,
    /// Pause utilisateur.
    UserPause,
    /// Reprise après pause ou takeover.
    UserResume,
    /// Fondu d'urgence.
    EmergencyFade,
    /// Nouvelle tentative après erreur.
    Retry,
    /// File remplacée ou éditée.
    QueueUpdated(Vec<Track>),
    /// Configuration mise à jour.
    ConfigUpdated(AutoDjConfig),
    /// Historique bibliothèque mis à jour.
    HistoryUpdated(Vec<PlayedMark>),
    /// Réponse du sélecteur.
    SelectionReady(NextSelection),
    /// Sélection impossible.
    SelectionFailed(String),
    /// File épuisée (aucune piste suivante autorisée).
    SelectionExhausted,
    /// Deck chargé et en pause.
    TrackReady {
        /// Deck concerné.
        deck: usize,
        /// Piste chargée.
        track_id: i64,
    },
    /// Échec de chargement d'un deck.
    LoadFailed {
        /// Deck concerné.
        deck: usize,
        /// Piste demandée.
        track_id: i64,
        /// Message d'erreur.
        error: String,
    },
    /// Détails d'analyse et hot cues disponibles pour un deck.
    DeckDetailsReady {
        /// Deck concerné.
        deck: usize,
        /// Piste concernée.
        track_id: i64,
        /// BPM effectif.
        bpm: Option<f32>,
        /// Beatgrid chargée ou générée.
        beatgrid: Option<BeatGrid>,
        /// Hot cues chargés.
        hot_cues: HotCueBank,
    },
    /// Analyse asynchrone mise à jour pour un deck.
    AnalysisReady {
        /// Deck concerné.
        deck: usize,
        /// BPM analysé.
        bpm: Option<f32>,
        /// Une beatgrid est disponible.
        has_beatgrid: bool,
    },
    /// Observation périodique (chaque tick UI).
    PlaybackTick(PlaybackObservation),
    /// Erreur de phase estimée.
    PhaseSample {
        /// Erreur en temps.
        error_beats: f32,
    },
    /// Verrouillage de phase confirmé.
    PhaseLocked {
        /// Erreur résiduelle en temps.
        error_beats: f32,
    },
    /// Délai de calage dépassé.
    SyncTimedOut,
    /// Fondu terminé.
    FadeCompleted,
    /// Abandon de transition demandé.
    AbortTransition,
    /// Fin de morceau détectée.
    TrackEnded {
        /// Deck arrivé en fin.
        deck: usize,
    },
    /// Deck arrêté ou en underrun.
    DeckStalled {
        /// Deck concerné.
        deck: usize,
    },
}

#[allow(clippy::large_enum_variant)]
/// Commandes envoyées par la machine à états à l'exécuteur UI.
#[derive(Debug, Clone, PartialEq)]
pub enum AutoDjCommand {
    /// Charge une piste sur un deck, en pause.
    Load {
        /// Deck cible.
        deck: usize,
        /// Piste à charger.
        track_id: i64,
        /// Chemin du fichier.
        path: String,
        /// Position d'entrée souhaitée en secondes.
        entry_seconds: f64,
        /// Démarre le deck en pause après chargement.
        start_paused: bool,
    },
    /// Démarre la lecture d'un deck.
    Play {
        /// Deck cible.
        deck: usize,
    },
    /// Met un deck en pause.
    Pause {
        /// Deck cible.
        deck: usize,
    },
    /// Arrête un deck.
    Stop {
        /// Deck cible.
        deck: usize,
    },
    /// Demande un seek en trames.
    Seek {
        /// Deck cible.
        deck: usize,
        /// Position cible en trames.
        frames: u64,
    },
    /// Écrit le crossfader.
    SetCrossfader(f32),
    /// Change la courbe du crossfader.
    SetCurve(CrossfaderCurve),
    /// Écrit le volume d'un deck (0..=1).
    SetDeckVolume {
        /// Deck cible.
        deck: usize,
        /// Volume borné.
        volume: f32,
    },
    /// Écrit l'EQ Low d'un deck en dB.
    SetEqLowDb {
        /// Deck cible.
        deck: usize,
        /// Gain en dB.
        db: f32,
    },
    /// Écrit le pitch d'un deck en demi-tons.
    SetPitchSemitones {
        /// Deck cible.
        deck: usize,
        /// Pitch en demi-tons.
        semitones: f32,
    },
    /// Pose les flags de sync et le maître.
    SetSyncMode {
        /// Flags A/B.
        sync: [bool; 2],
        /// Maître manuel (0 auto, 1 A, 2 B).
        master: u8,
    },
    /// Restaure l'état manuel mémorisé.
    RestoreManual(SavedManualState),
    /// Enregistre une lecture dans l'historique.
    RecordHistory {
        /// Piste jouée.
        track_id: i64,
        /// Deck utilisé.
        deck: usize,
    },
    /// Demande une sélection au worker.
    RequestSelection(SelectionRequest),
    /// Déclenche un fondu d'urgence.
    EmergencyFade {
        /// Durée en millisecondes.
        duration_ms: u32,
    },
    /// Notifie l'exécuteur/UI.
    Notify(AutoDjNotice),
}

/// Morceau actuellement audible.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    /// Entrée de file figée.
    pub entry: QueueEntry,
    /// Index dans la file.
    pub index: usize,
    /// Deck utilisé.
    pub deck: usize,
    /// Informations d'analyse et hot cues.
    pub info: TrackInfo,
    /// Source d'analyse.
    pub analysis_source: AnalysisSource,
    /// Début de lecture en millisecondes.
    pub started_ms: u64,
}

/// Morceau suivant chargé et prêt sur l'autre deck.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedTrack {
    /// Entrée de file figée.
    pub entry: QueueEntry,
    /// Index dans la file.
    pub index: usize,
    /// Deck de préchargement.
    pub deck: usize,
    /// Informations d'analyse et hot cues.
    pub info: TrackInfo,
    /// Sélection d'origine (score et raison).
    pub selection: NextSelection,
}

/// État de session (horloge hors callback).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AutoDjSession {
    /// Début du set en millisecondes.
    pub started_ms: Option<u64>,
    /// Fin du set en millisecondes.
    pub ended_ms: Option<u64>,
    /// Temps cumulé en pause en millisecondes.
    pub paused_ms: u64,
}

impl AutoDjSession {
    /// Durée écoulée hors pauses.
    pub fn elapsed_ms(&self, now_ms: u64) -> u64 {
        let Some(start) = self.started_ms else {
            return 0;
        };
        let end = self.ended_ms.unwrap_or(now_ms);
        end.saturating_sub(start).saturating_sub(self.paused_ms)
    }
}

#[derive(Debug, Clone)]
struct PendingSelection {
    request_id: u64,
    purpose: SelectionPurpose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadKind {
    Initial,
    Preload,
}

#[derive(Debug, Clone)]
struct PendingLoad {
    deck: usize,
    entry: QueueEntry,
    index: usize,
    kind: LoadKind,
    selection: Option<NextSelection>,
    info: TrackInfo,
}

#[derive(Debug, Clone)]
struct ManualMirror {
    crossfader: f32,
    deck_volumes: [f32; 2],
    pitch: [f32; 2],
}

#[derive(Debug, Clone)]
struct OutroState {
    deck: usize,
    started_ms: u64,
    duration_ms: u64,
    start_volume: f32,
}

#[derive(Debug, Clone)]
struct EmergencyState {
    started_ms: u64,
    duration_ms: u64,
    start_volumes: [f32; 2],
}

#[derive(Debug, Clone)]
struct AbortState {
    from_deck: usize,
    to_deck: usize,
    started_ms: u64,
    duration_ms: u64,
    start_x: f32,
    target_x: f32,
}

#[derive(Debug, Clone)]
struct SyncRamp {
    deck: usize,
    from: f32,
    target: f32,
    started_ms: u64,
    duration_ms: u64,
}

/// État complet et sérialisable du moteur Auto-DJ (hors horloge).
#[derive(Debug, Clone)]
pub struct AutoDjMachine {
    /// Configuration courante.
    pub config: AutoDjConfig,
    /// File courante.
    pub queue: AutoDjQueue,
    /// Phase principale.
    pub phase: AutoDjPhase,
    /// Morceau actuellement audible et son deck.
    pub now_playing: Option<NowPlaying>,
    /// Morceau suivant déjà chargé et calé sur l'autre deck.
    pub prepared: Option<PreparedTrack>,
    /// Transition active.
    pub transition: Option<ActiveTransition>,
    /// Dernière observation de lecture.
    pub last_obs: Option<PlaybackObservation>,
    /// Échecs consécutifs de chargement.
    pub load_failures: u8,
    /// Pistes illisibles constatées pendant la session.
    pub unreadable: Vec<i64>,
    /// État de session.
    pub session: AutoDjSession,
    /// Dernière erreur.
    pub last_error: Option<AutoDjError>,
    /// Réglages manuels mémorisés au démarrage.
    pub saved_manual: Option<SavedManualState>,
    history_marks: Vec<PlayedMark>,
    now_ms: u64,
    next_request_id: u64,
    pending_selection: Option<PendingSelection>,
    pending_load: Option<PendingLoad>,
    pending_next_selection: Option<NextSelection>,
    prepared_plan: Option<PlannedTransition>,
    prepared_entry_sent: f64,
    prepared_analysis_deadline_ms: Option<u64>,
    outro: Option<OutroState>,
    emergency: Option<EmergencyState>,
    abort: Option<AbortState>,
    sync_ramp: Option<SyncRamp>,
    sync_started_ms: Option<u64>,
    sync_flags_sent: bool,
    transition_just_started: bool,
    transition_underruns: [u64; 2],
    finish_after_current: bool,
    error_after_outro: Option<AutoDjError>,
    urgent_next: bool,
    paused_phase: Option<AutoDjPhase>,
    pause_started_ms: Option<u64>,
    manual_mirror: Option<ManualMirror>,
    journal: VecDeque<AutoDjNotice>,
    stats: AutoDjStats,
    last_phase_error: Option<f32>,
    session_played: Vec<i64>,
    current_ended: bool,
}

impl AutoDjMachine {
    /// Crée une machine au repos pour une configuration et une file données.
    pub fn new(mut config: AutoDjConfig, mut queue: AutoDjQueue) -> Self {
        config.sanitize();
        queue.cursor = queue.cursor.min(queue.entries.len().saturating_sub(1));
        Self {
            config,
            queue,
            phase: AutoDjPhase::Idle,
            now_playing: None,
            prepared: None,
            transition: None,
            last_obs: None,
            load_failures: 0,
            unreadable: Vec::new(),
            session: AutoDjSession::default(),
            last_error: None,
            saved_manual: None,
            history_marks: Vec::new(),
            now_ms: 0,
            next_request_id: 1,
            pending_selection: None,
            pending_load: None,
            pending_next_selection: None,
            prepared_plan: None,
            prepared_entry_sent: 0.0,
            prepared_analysis_deadline_ms: None,
            outro: None,
            emergency: None,
            abort: None,
            sync_ramp: None,
            sync_started_ms: None,
            sync_flags_sent: false,
            transition_just_started: false,
            transition_underruns: [0; 2],
            finish_after_current: false,
            error_after_outro: None,
            urgent_next: false,
            paused_phase: None,
            pause_started_ms: None,
            manual_mirror: None,
            journal: VecDeque::with_capacity(JOURNAL_CAPACITY),
            stats: AutoDjStats::default(),
            last_phase_error: None,
            session_played: Vec::new(),
            current_ended: false,
        }
    }

    /// Remplace l'historique bibliothèque utilisé par la sélection Smart.
    pub fn set_history_marks(&mut self, history: Vec<PlayedMark>) {
        self.history_marks = history;
    }

    /// Journal des dernières décisions.
    pub fn journal(&self) -> &VecDeque<AutoDjNotice> {
        &self.journal
    }

    /// Statistiques de session.
    pub fn stats(&self) -> AutoDjStats {
        self.stats
    }

    /// Construit le snapshot d'affichage de l'UI.
    pub fn status(&self) -> AutoDjStatus {
        let current = self.now_playing.as_ref().map(|now| {
            let bpm = now
                .info
                .effective_bpm()
                .or_else(|| valid_bpm(now.entry.bpm));
            TrackSummary {
                track_id: now.entry.track_id,
                title: now.entry.title.clone(),
                artist: now.entry.artist.clone(),
                deck: now.deck,
                bpm,
                duration_seconds: now.info.duration_seconds.or(now.entry.duration_seconds),
                analysis_source: now.analysis_source,
            }
        });
        let next = if let Some(prepared) = &self.prepared {
            Some(preview_from_prepared(prepared, self.prepared_plan.as_ref()))
        } else if let Some(selection) = &self.pending_next_selection {
            let entry = self
                .queue
                .entries
                .iter()
                .find(|entry| entry.track_id == selection.track.id);
            entry.map(|entry| NextTrackPreview {
                track_id: selection.track.id,
                title: selection.track.title.clone(),
                artist: selection.track.artist.clone(),
                bpm: selection.track.bpm,
                duration_seconds: selection.track.duration_seconds,
                musical_key: selection.track.musical_key.clone(),
                energy: entry.energy,
                score: selection.score,
                bpm_delta_percent: selection.bpm_delta_percent,
                key_compatible: selection.key_compatible,
                fallback_level: selection.fallback_level,
                reason: selection.reason.to_string(),
                transition: None,
            })
        } else {
            None
        };
        let transition = self.transition_progress();
        let bpm_for_error = self
            .now_playing
            .as_ref()
            .and_then(|now| now.info.effective_bpm())
            .or_else(|| {
                self.prepared
                    .as_ref()
                    .and_then(|prepared| prepared.info.effective_bpm())
            })
            .unwrap_or(120.0);
        let sync_error_ms = self
            .last_phase_error
            .map(|error| error.abs() * 60_000.0 / bpm_for_error.max(1.0));
        let ms_until_transition = self.ms_until_transition();
        let elapsed_ms = self.session.elapsed_ms(self.now_ms);
        let cursor = self
            .now_playing
            .as_ref()
            .map_or(self.queue.cursor, |now| now.index);
        AutoDjStatus {
            phase: self.phase.clone(),
            active_deck: self.now_playing.as_ref().map(|now| now.deck),
            current,
            next,
            transition,
            sync_error_ms,
            ms_until_transition,
            last_error: self.last_error.as_ref().map(ToString::to_string),
            journal: self.journal.clone(),
            stats: self.stats,
            queue_len: self.queue.entries.len(),
            queue_cursor: cursor,
            session_elapsed_ms: elapsed_ms,
        }
    }

    fn transition_progress(&self) -> Option<TransitionProgress> {
        let current_id = self
            .now_playing
            .as_ref()
            .map_or(0, |now| now.entry.track_id);
        if let Some(emergency) = &self.emergency {
            let progress = ramp_progress(self.now_ms, emergency.started_ms, emergency.duration_ms);
            let remaining = emergency
                .started_ms
                .saturating_add(emergency.duration_ms)
                .saturating_sub(self.now_ms);
            return Some(TransitionProgress {
                mode: TransitionMode::Fade,
                phase: ActiveTransitionPhase::Emergency,
                progress,
                remaining_ms: remaining,
                from_track_id: current_id,
                to_track_id: -1,
            });
        }
        if let Some(outro) = &self.outro {
            let progress = ramp_progress(self.now_ms, outro.started_ms, outro.duration_ms);
            let remaining = outro
                .started_ms
                .saturating_add(outro.duration_ms)
                .saturating_sub(self.now_ms);
            return Some(TransitionProgress {
                mode: TransitionMode::Fade,
                phase: ActiveTransitionPhase::Outro,
                progress,
                remaining_ms: remaining,
                from_track_id: current_id,
                to_track_id: -1,
            });
        }
        let transition = self.transition.as_ref()?;
        let duration_ms = (transition.plan.duration_seconds.max(0.0) * 1000.0) as u64;
        let (progress, remaining_ms) = if let Some(abort) = &self.abort {
            (
                ramp_progress(self.now_ms, abort.started_ms, abort.duration_ms),
                abort
                    .started_ms
                    .saturating_add(abort.duration_ms)
                    .saturating_sub(self.now_ms),
            )
        } else if transition.phase == ActiveTransitionPhase::Syncing {
            let elapsed = self
                .sync_started_ms
                .map_or(0, |started| self.now_ms.saturating_sub(started));
            let total = u64::from(self.config.tempo_ramp_ms).max(1);
            let progress = (elapsed as f32 / total as f32).clamp(0.0, 1.0);
            (progress, total.saturating_sub(elapsed))
        } else {
            let elapsed = self.now_ms.saturating_sub(transition.started_ms);
            let progress = ramp_progress(self.now_ms, transition.started_ms, duration_ms);
            (progress, duration_ms.saturating_sub(elapsed))
        };
        Some(TransitionProgress {
            mode: transition.plan.mode,
            phase: transition.phase,
            progress,
            remaining_ms,
            from_track_id: transition.plan.from_track_id,
            to_track_id: transition.plan.to_track_id,
        })
    }

    fn ms_until_transition(&self) -> Option<u64> {
        if !matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
            return None;
        }
        let plan = self.prepared_plan.as_ref()?;
        let due = transition_due_seconds(plan, self.config.tempo_ramp_ms)?;
        let position = self
            .now_playing
            .as_ref()
            .zip(self.last_obs.as_ref())
            .map_or(0.0, |(now, obs)| obs.audible_seconds(now.deck));
        Some(((due - position).max(0.0) * 1000.0).round() as u64)
    }
}

fn preview_from_prepared(
    prepared: &PreparedTrack,
    plan: Option<&PlannedTransition>,
) -> NextTrackPreview {
    NextTrackPreview {
        track_id: prepared.entry.track_id,
        title: prepared.entry.title.clone(),
        artist: prepared.entry.artist.clone(),
        bpm: prepared
            .info
            .effective_bpm()
            .or_else(|| valid_bpm(prepared.entry.bpm)),
        duration_seconds: prepared
            .info
            .duration_seconds
            .or(prepared.entry.duration_seconds),
        musical_key: prepared.entry.musical_key.clone(),
        energy: prepared.entry.energy,
        score: prepared.selection.score,
        bpm_delta_percent: prepared.selection.bpm_delta_percent,
        key_compatible: prepared.selection.key_compatible,
        fallback_level: prepared.selection.fallback_level,
        reason: prepared.selection.reason.to_string(),
        transition: plan.map(|plan| TransitionPreview {
            mode: plan.mode,
            duration_seconds: plan.duration_seconds,
            entry_seconds: plan.entry_seconds,
            requires_sync: plan.requires_sync,
        }),
    }
}

fn ramp_progress(now_ms: u64, started_ms: u64, duration_ms: u64) -> f32 {
    if duration_ms == 0 {
        return 1.0;
    }
    let elapsed = now_ms.saturating_sub(started_ms) as f32;
    (elapsed / duration_ms as f32).clamp(0.0, 1.0)
}

fn smoothstep(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

// --- Boucle d'événements de la machine ---

impl AutoDjMachine {
    /// Injecte un événement et retourne les commandes à exécuter par l'UI.
    pub fn step(&mut self, event: AutoDjEvent, now_ms: u64) -> Vec<AutoDjCommand> {
        self.now_ms = now_ms;
        self.transition_just_started = false;
        let mut cmds = Vec::new();
        match event {
            AutoDjEvent::Start => self.handle_start(&mut cmds, now_ms),
            AutoDjEvent::Stop => self.handle_stop(&mut cmds, now_ms),
            AutoDjEvent::UserTakeover => self.handle_takeover(&mut cmds, now_ms),
            AutoDjEvent::UserPause => self.handle_pause(&mut cmds, now_ms),
            AutoDjEvent::UserResume => self.handle_resume(&mut cmds, now_ms),
            AutoDjEvent::EmergencyFade => self.handle_emergency(&mut cmds, now_ms),
            AutoDjEvent::Retry => self.handle_retry(&mut cmds, now_ms),
            AutoDjEvent::QueueUpdated(tracks) => {
                self.handle_queue_updated(&tracks, &mut cmds, now_ms)
            }
            AutoDjEvent::ConfigUpdated(config) => {
                self.handle_config_updated(config, &mut cmds, now_ms)
            }
            AutoDjEvent::HistoryUpdated(marks) => self.history_marks = marks,
            AutoDjEvent::SelectionReady(selection) => {
                self.handle_selection_ready(selection, &mut cmds, now_ms)
            }
            AutoDjEvent::SelectionFailed(reason) => {
                self.handle_selection_failed(reason, &mut cmds, now_ms)
            }
            AutoDjEvent::SelectionExhausted => self.handle_selection_exhausted(&mut cmds, now_ms),
            AutoDjEvent::TrackReady { deck, track_id } => {
                self.handle_track_ready(deck, track_id, &mut cmds, now_ms)
            }
            AutoDjEvent::LoadFailed {
                deck,
                track_id,
                error,
            } => self.handle_load_failed(deck, track_id, error, &mut cmds, now_ms),
            AutoDjEvent::DeckDetailsReady {
                deck,
                track_id,
                bpm,
                beatgrid,
                hot_cues,
            } => self.handle_details(deck, track_id, bpm, beatgrid, hot_cues, &mut cmds, now_ms),
            AutoDjEvent::AnalysisReady {
                deck,
                bpm,
                has_beatgrid,
            } => self.handle_analysis_ready(deck, bpm, has_beatgrid, &mut cmds, now_ms),
            AutoDjEvent::PlaybackTick(observation) => {
                let implicit = self.detect_implicit_takeover(&observation);
                if implicit {
                    self.handle_takeover(&mut cmds, now_ms);
                }
                self.last_obs = Some(observation);
                if !matches!(self.phase, AutoDjPhase::Takeover) {
                    self.check_observation(&mut cmds, now_ms);
                }
            }
            AutoDjEvent::PhaseSample { error_beats } => {
                self.last_phase_error = Some(error_beats);
            }
            AutoDjEvent::PhaseLocked { error_beats } => {
                self.last_phase_error = Some(error_beats);
                self.handle_phase_locked(&mut cmds, now_ms);
            }
            AutoDjEvent::SyncTimedOut => self.handle_sync_timed_out(&mut cmds, now_ms),
            AutoDjEvent::FadeCompleted => self.handle_fade_completed(&mut cmds, now_ms),
            AutoDjEvent::AbortTransition => self.handle_abort_transition(&mut cmds, now_ms),
            AutoDjEvent::TrackEnded { deck } => self.handle_track_ended(deck, &mut cmds, now_ms),
            AutoDjEvent::DeckStalled { deck } => self.handle_deck_stalled(deck, &mut cmds, now_ms),
        }
        if self.phase.is_active() {
            self.run_tick(&mut cmds, now_ms);
        }
        self.update_manual_mirror(&cmds);
        cmds
    }

    fn notify(&mut self, notice: AutoDjNotice, cmds: &mut Vec<AutoDjCommand>) {
        if self.journal.len() >= JOURNAL_CAPACITY {
            self.journal.pop_front();
        }
        self.journal.push_back(notice.clone());
        cmds.push(AutoDjCommand::Notify(notice));
    }

    fn capture_manual(&mut self) {
        let saved = self
            .last_obs
            .as_ref()
            .map(PlaybackObservation::to_saved_manual)
            .unwrap_or_default();
        self.saved_manual = Some(saved);
        self.manual_mirror = Some(ManualMirror {
            crossfader: saved.crossfader,
            deck_volumes: saved.deck_volumes,
            pitch: saved.pitch_semitones,
        });
    }

    fn update_manual_mirror(&mut self, commands: &[AutoDjCommand]) {
        for command in commands {
            match command {
                AutoDjCommand::SetCrossfader(value) => {
                    if let Some(mirror) = &mut self.manual_mirror {
                        mirror.crossfader = value.clamp(0.0, 1.0);
                    }
                }
                AutoDjCommand::SetDeckVolume { deck, volume } if *deck < 2 => {
                    if let Some(mirror) = &mut self.manual_mirror {
                        mirror.deck_volumes[*deck] = volume.clamp(0.0, 1.0);
                    }
                }
                AutoDjCommand::SetPitchSemitones { deck, semitones } if *deck < 2 => {
                    if let Some(mirror) = &mut self.manual_mirror {
                        mirror.pitch[*deck] = *semitones;
                    }
                }
                AutoDjCommand::RestoreManual(saved) => {
                    self.manual_mirror = Some(ManualMirror {
                        crossfader: saved.crossfader,
                        deck_volumes: saved.deck_volumes,
                        pitch: saved.pitch_semitones,
                    });
                }
                _ => {}
            }
        }
    }

    fn detect_implicit_takeover(&self, observation: &PlaybackObservation) -> bool {
        if !self.config.implicit_takeover_on_manual || !self.phase.is_active() {
            return false;
        }
        let Some(mirror) = &self.manual_mirror else {
            return false;
        };
        let crossfader_changed = (observation.crossfader - mirror.crossfader).abs() > 0.03;
        let volume_changed = (0..2).any(|index| {
            (observation.deck_volumes[index] - mirror.deck_volumes[index]).abs() > 0.03
        });
        let pitch_changed = (0..2)
            .any(|index| (observation.pitch_semitones[index] - mirror.pitch[index]).abs() > 0.2);
        crossfader_changed || volume_changed || pitch_changed
    }

    fn reset_active_state(&mut self) {
        self.now_playing = None;
        self.prepared = None;
        self.transition = None;
        self.pending_selection = None;
        self.pending_load = None;
        self.pending_next_selection = None;
        self.prepared_plan = None;
        self.prepared_entry_sent = 0.0;
        self.prepared_analysis_deadline_ms = None;
        self.outro = None;
        self.emergency = None;
        self.abort = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.finish_after_current = false;
        self.error_after_outro = None;
        self.urgent_next = false;
        self.paused_phase = None;
        self.pause_started_ms = None;
        self.current_ended = false;
        self.last_phase_error = None;
        self.transition_underruns = [0; 2];
    }

    fn choose_free_deck(&self) -> usize {
        let playing = self
            .last_obs
            .as_ref()
            .map(|obs| obs.playing)
            .unwrap_or([false; 2]);
        if playing[0] && !playing[1] {
            1
        } else {
            0
        }
    }

    fn handle_start(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.phase.is_active() {
            return;
        }
        if self.last_obs.as_ref().is_some_and(|obs| !obs.output_active) {
            self.last_error = Some(AutoDjError::OutputUnavailable);
            self.phase = AutoDjPhase::Error;
            let message = AutoDjError::OutputUnavailable.to_string();
            self.notify(AutoDjNotice::StartRejected(message.clone()), cmds);
            self.notify(AutoDjNotice::Error(message), cmds);
            return;
        }
        if self.queue.entries.is_empty() {
            self.last_error = Some(AutoDjError::QueueEmpty);
            self.phase = AutoDjPhase::Error;
            self.notify(AutoDjNotice::StartRejected("file vide".into()), cmds);
            return;
        }
        let len = self.queue.entries.len();
        let start_cursor = self.queue.cursor.min(len.saturating_sub(1));
        let Some(offset) = (start_cursor..len).chain(0..start_cursor).find(|index| {
            let entry = &self.queue.entries[*index];
            !entry.path.is_empty() && !self.unreadable.contains(&entry.track_id)
        }) else {
            self.last_error = Some(AutoDjError::NoReadableTrack);
            self.phase = AutoDjPhase::Error;
            self.notify(
                AutoDjNotice::StartRejected("aucune piste lisible".into()),
                cmds,
            );
            return;
        };
        if matches!(
            self.phase,
            AutoDjPhase::Takeover | AutoDjPhase::Paused | AutoDjPhase::Error
        ) {
            cmds.push(AutoDjCommand::Stop { deck: 0 });
            cmds.push(AutoDjCommand::Stop { deck: 1 });
        }
        self.capture_manual();
        self.reset_active_state();
        self.unreadable.clear();
        self.session_played.clear();
        self.load_failures = 0;
        self.last_error = None;
        self.journal.clear();
        self.stats = AutoDjStats::default();
        self.session = AutoDjSession {
            started_ms: Some(now_ms),
            ended_ms: None,
            paused_ms: 0,
        };
        let deck = self.choose_free_deck();
        let entry = self.queue.entries[offset].clone();
        let info = TrackInfo::from_entry(&entry);
        self.queue.cursor = offset;
        self.pending_load = Some(PendingLoad {
            deck,
            entry: entry.clone(),
            index: offset,
            kind: LoadKind::Initial,
            selection: None,
            info,
        });
        self.phase = AutoDjPhase::Preparing;
        cmds.push(AutoDjCommand::Load {
            deck,
            track_id: entry.track_id,
            path: entry.path,
            entry_seconds: 0.0,
            start_paused: true,
        });
        self.notify(AutoDjNotice::Started, cmds);
    }

    fn handle_retry(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.phase != AutoDjPhase::Error {
            return;
        }
        if self.last_obs.as_ref().is_some_and(|obs| !obs.output_active) {
            self.last_error = Some(AutoDjError::OutputUnavailable);
            self.notify(
                AutoDjNotice::Error(AutoDjError::OutputUnavailable.to_string()),
                cmds,
            );
            return;
        }
        let len = self.queue.entries.len();
        if len == 0 {
            self.last_error = Some(AutoDjError::QueueEmpty);
            self.notify(
                AutoDjNotice::Error(AutoDjError::QueueEmpty.to_string()),
                cmds,
            );
            return;
        }
        self.unreadable.clear();
        self.load_failures = 0;
        self.error_after_outro = None;
        self.finish_after_current = false;
        self.urgent_next = false;
        self.current_ended = false;
        self.last_error = None;
        self.last_phase_error = None;
        self.pending_selection = None;
        self.pending_next_selection = None;
        self.prepared = None;
        self.prepared_plan = None;
        self.transition = None;
        self.outro = None;
        self.emergency = None;
        self.abort = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.now_playing = None;
        if self.saved_manual.is_none() {
            self.capture_manual();
        }
        let start_cursor = 0;
        let Some(index) = (start_cursor..len)
            .chain(0..start_cursor)
            .find(|index| !self.queue.entries[*index].path.is_empty())
        else {
            self.last_error = Some(AutoDjError::NoReadableTrack);
            self.notify(
                AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                cmds,
            );
            return;
        };
        let deck = self.choose_free_deck();
        let entry = self.queue.entries[index].clone();
        let info = TrackInfo::from_entry(&entry);
        self.queue.cursor = index;
        self.pending_load = Some(PendingLoad {
            deck,
            entry: entry.clone(),
            index,
            kind: LoadKind::Initial,
            selection: None,
            info,
        });
        self.phase = AutoDjPhase::Preparing;
        if self.session.started_ms.is_none() {
            self.session.started_ms = Some(now_ms);
        }
        cmds.push(AutoDjCommand::Load {
            deck,
            track_id: entry.track_id,
            path: entry.path,
            entry_seconds: 0.0,
            start_paused: true,
        });
    }

    fn handle_stop(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        match self.phase {
            AutoDjPhase::Idle => return,
            AutoDjPhase::Takeover => {
                self.phase = AutoDjPhase::Idle;
                self.reset_active_state();
                self.saved_manual = None;
                self.manual_mirror = None;
                self.queue.cursor = 0;
                self.notify(AutoDjNotice::Stopped, cmds);
                return;
            }
            AutoDjPhase::Error => {
                cmds.push(AutoDjCommand::Stop { deck: 0 });
                cmds.push(AutoDjCommand::Stop { deck: 1 });
                self.restore_manual_if_saved(cmds);
                self.finish_to_idle(cmds, now_ms);
                self.notify(AutoDjNotice::Stopped, cmds);
                return;
            }
            AutoDjPhase::Paused => {
                cmds.push(AutoDjCommand::Stop { deck: 0 });
                cmds.push(AutoDjCommand::Stop { deck: 1 });
                self.restore_manual_if_saved(cmds);
                self.finish_to_idle(cmds, now_ms);
                self.notify(AutoDjNotice::Stopped, cmds);
                return;
            }
            _ => {}
        }
        if self.emergency.is_some() {
            return;
        }
        if self.now_playing.is_none() {
            if let Some(pending) = self.pending_load.take() {
                cmds.push(AutoDjCommand::Stop { deck: pending.deck });
            }
            self.cancel_transition_state(cmds);
            self.restore_manual_if_saved(cmds);
            self.finish_to_idle(cmds, now_ms);
            self.notify(AutoDjNotice::Stopped, cmds);
            return;
        }
        // Annule toute transition en cours et démarre un fondu de sortie propre.
        self.cancel_transition_state(cmds);
        if let Some(prepared) = self.prepared.take() {
            cmds.push(AutoDjCommand::Stop {
                deck: prepared.deck,
            });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: prepared.deck,
                db: 0.0,
            });
            cmds.push(AutoDjCommand::SetPitchSemitones {
                deck: prepared.deck,
                semitones: 0.0,
            });
        }
        self.prepared_plan = None;
        self.pending_next_selection = None;
        self.pending_selection = None;
        self.finish_after_current = false;
        self.error_after_outro = None;
        self.urgent_next = false;
        let Some(now) = self.now_playing.clone() else {
            return;
        };
        let side = deck_side(now.deck);
        cmds.push(AutoDjCommand::SetCrossfader(side));
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: now.deck,
            volume: 1.0,
        });
        let start_volume = 1.0_f32;
        let position = self
            .last_obs
            .as_ref()
            .map_or(0.0, |obs| obs.audible_seconds(now.deck));
        let fade = self.config.fade_seconds;
        let duration_ms = match now.info.duration_seconds.or(now.entry.duration_seconds) {
            Some(duration) if duration - position < fade => {
                ((duration - position).clamp(0.0, 3.0) * 1000.0).max(500.0) as u64
            }
            _ => (fade * 1000.0) as u64,
        };
        self.outro = Some(OutroState {
            deck: now.deck,
            started_ms: now_ms,
            duration_ms,
            start_volume,
        });
        self.phase = AutoDjPhase::Crossfading;
    }

    fn handle_takeover(&mut self, cmds: &mut Vec<AutoDjCommand>, _now_ms: u64) {
        if self.phase == AutoDjPhase::Idle || self.phase == AutoDjPhase::Takeover {
            return;
        }
        if self.emergency.is_some() {
            return;
        }
        if let Some(transition) = &self.transition {
            if transition.phase == ActiveTransitionPhase::Aborting {
                return;
            }
        }
        if let Some(saved) = self.saved_manual.take() {
            cmds.push(AutoDjCommand::RestoreManual(saved));
        }
        self.transition = None;
        self.abort = None;
        self.outro = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.pending_selection = None;
        self.pending_load = None;
        self.prepared = None;
        self.prepared_plan = None;
        self.pending_next_selection = None;
        self.paused_phase = None;
        self.pause_started_ms = None;
        self.manual_mirror = None;
        self.stats.takeovers += 1;
        self.phase = AutoDjPhase::Takeover;
        self.notify(AutoDjNotice::Takeover, cmds);
    }

    fn handle_pause(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if !self.phase.is_active() || self.emergency.is_some() {
            return;
        }
        self.paused_phase = Some(self.phase.clone());
        self.pause_started_ms = Some(now_ms);
        cmds.push(AutoDjCommand::Pause { deck: 0 });
        cmds.push(AutoDjCommand::Pause { deck: 1 });
        self.phase = AutoDjPhase::Paused;
        self.notify(AutoDjNotice::Paused, cmds);
    }

    fn handle_resume(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        match self.phase.clone() {
            AutoDjPhase::Paused => {
                let delta = self
                    .pause_started_ms
                    .map_or(0, |started| now_ms.saturating_sub(started));
                self.session.paused_ms = self.session.paused_ms.saturating_add(delta);
                self.pause_started_ms = None;
                if let Some(transition) = &mut self.transition {
                    transition.started_ms = transition.started_ms.saturating_add(delta);
                }
                if let Some(started) = &mut self.sync_started_ms {
                    *started = started.saturating_add(delta);
                }
                if let Some(ramp) = &mut self.sync_ramp {
                    ramp.started_ms = ramp.started_ms.saturating_add(delta);
                }
                if let Some(outro) = &mut self.outro {
                    outro.started_ms = outro.started_ms.saturating_add(delta);
                }
                if let Some(now) = &mut self.now_playing {
                    now.started_ms = now.started_ms.saturating_add(delta);
                }
                if let Some(emergency) = &mut self.emergency {
                    emergency.started_ms = emergency.started_ms.saturating_add(delta);
                }
                if let Some(abort) = &mut self.abort {
                    abort.started_ms = abort.started_ms.saturating_add(delta);
                }
                if let Some(deadline) = &mut self.prepared_analysis_deadline_ms {
                    *deadline = deadline.saturating_add(delta);
                }
                let previous = self
                    .paused_phase
                    .take()
                    .unwrap_or(if self.now_playing.is_some() {
                        AutoDjPhase::Playing
                    } else {
                        AutoDjPhase::Preparing
                    });
                if previous == AutoDjPhase::Preparing
                    && self.now_playing.is_none()
                    && self.pending_load.is_some()
                {
                    self.phase = AutoDjPhase::Preparing;
                    self.notify(AutoDjNotice::Resumed, cmds);
                    return;
                }
                let resumed_initial =
                    previous == AutoDjPhase::Preparing && self.now_playing.is_some();
                self.phase = if resumed_initial {
                    AutoDjPhase::Playing
                } else {
                    previous
                };
                if let Some(now) = &self.now_playing {
                    cmds.push(AutoDjCommand::Play { deck: now.deck });
                    if self.phase == AutoDjPhase::Preparing
                        || (resumed_initial && self.phase == AutoDjPhase::Playing)
                    {
                        self.phase = AutoDjPhase::Playing;
                        self.current_ended = false;
                        cmds.push(AutoDjCommand::RecordHistory {
                            track_id: now.entry.track_id,
                            deck: now.deck,
                        });
                        self.stats.tracks_started += 1;
                        if !self.session_played.contains(&now.entry.track_id) {
                            self.session_played.push(now.entry.track_id);
                        }
                        self.request_next_selection(cmds, now_ms);
                    }
                }
                if matches!(self.phase, AutoDjPhase::Syncing | AutoDjPhase::Crossfading) {
                    if let Some(transition) = &self.transition {
                        cmds.push(AutoDjCommand::Play {
                            deck: transition.to_deck,
                        });
                    }
                }
                self.notify(AutoDjNotice::Resumed, cmds);
            }
            AutoDjPhase::Takeover => {
                self.capture_manual();
                self.transition = None;
                self.outro = None;
                self.abort = None;
                self.sync_ramp = None;
                self.sync_started_ms = None;
                self.sync_flags_sent = false;
                self.pending_selection = None;
                self.pending_next_selection = None;
                self.prepared = None;
                self.prepared_plan = None;
                self.finish_after_current = false;
                self.error_after_outro = None;
                self.urgent_next = false;
                self.load_failures = 0;
                self.last_error = None;
                self.last_phase_error = None;
                self.current_ended = false;
                if self.config.force_smooth_curve {
                    cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
                }
                let deck_playing = self
                    .last_obs
                    .as_ref()
                    .zip(self.now_playing.as_ref())
                    .is_some_and(|(obs, now)| obs.playing[now.deck]);
                if self.now_playing.is_some() && deck_playing {
                    self.phase = AutoDjPhase::Playing;
                    self.notify(AutoDjNotice::Resumed, cmds);
                    self.request_next_selection(cmds, now_ms);
                } else if self.now_playing.is_some() {
                    let now = self.now_playing.clone().unwrap();
                    self.phase = AutoDjPhase::Preparing;
                    let info = now.info.clone();
                    self.pending_load = Some(PendingLoad {
                        deck: now.deck,
                        entry: now.entry.clone(),
                        index: now.index,
                        kind: LoadKind::Initial,
                        selection: None,
                        info,
                    });
                    cmds.push(AutoDjCommand::Load {
                        deck: now.deck,
                        track_id: now.entry.track_id,
                        path: now.entry.path,
                        entry_seconds: 0.0,
                        start_paused: true,
                    });
                    self.notify(AutoDjNotice::Resumed, cmds);
                } else {
                    self.start_initial_after_resume(cmds, now_ms);
                }
            }
            _ => {}
        }
    }

    fn start_initial_after_resume(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let len = self.queue.entries.len();
        if len == 0 {
            self.last_error = Some(AutoDjError::QueueEmpty);
            self.phase = AutoDjPhase::Error;
            self.notify(
                AutoDjNotice::Error(AutoDjError::QueueEmpty.to_string()),
                cmds,
            );
            return;
        }
        let start = self.queue.cursor.min(len - 1);
        let Some(index) = (start..len).chain(0..start).find(|index| {
            let entry = &self.queue.entries[*index];
            !entry.path.is_empty() && !self.unreadable.contains(&entry.track_id)
        }) else {
            self.last_error = Some(AutoDjError::NoReadableTrack);
            self.phase = AutoDjPhase::Error;
            self.notify(
                AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                cmds,
            );
            return;
        };
        let deck = self.choose_free_deck();
        let entry = self.queue.entries[index].clone();
        let info = TrackInfo::from_entry(&entry);
        self.queue.cursor = index;
        self.pending_load = Some(PendingLoad {
            deck,
            entry: entry.clone(),
            index,
            kind: LoadKind::Initial,
            selection: None,
            info,
        });
        self.phase = AutoDjPhase::Preparing;
        if self.session.started_ms.is_none() {
            self.session.started_ms = Some(now_ms);
        }
        if self.config.force_smooth_curve {
            cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
        }
        cmds.push(AutoDjCommand::Load {
            deck,
            track_id: entry.track_id,
            path: entry.path,
            entry_seconds: 0.0,
            start_paused: true,
        });
        self.notify(AutoDjNotice::Resumed, cmds);
    }

    fn handle_emergency(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.phase == AutoDjPhase::Idle && self.emergency.is_none() {
            return;
        }
        if self.emergency.is_some() {
            return;
        }
        if self.saved_manual.is_none() {
            self.saved_manual = Some(
                self.last_obs
                    .as_ref()
                    .map(PlaybackObservation::to_saved_manual)
                    .unwrap_or_default(),
            );
        }
        self.transition = None;
        self.outro = None;
        self.abort = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.pending_selection = None;
        if let Some(pending) = self.pending_load.take() {
            if pending.kind == LoadKind::Preload {
                cmds.push(AutoDjCommand::Stop { deck: pending.deck });
            }
        }
        cmds.push(AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0,
        });
        let start_volumes = self
            .last_obs
            .as_ref()
            .map_or([1.0, 1.0], |obs| obs.deck_volumes);
        let duration_ms = self.config.emergency_fade_ms;
        self.emergency = Some(EmergencyState {
            started_ms: now_ms,
            duration_ms: u64::from(duration_ms),
            start_volumes,
        });
        self.phase = AutoDjPhase::Crossfading;
        self.stats.emergency_fades += 1;
        self.notify(AutoDjNotice::EmergencyFade, cmds);
        cmds.push(AutoDjCommand::EmergencyFade { duration_ms });
    }

    fn handle_queue_updated(
        &mut self,
        tracks: &[Track],
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        let mut entries: Vec<QueueEntry> = tracks.iter().map(QueueEntry::from_track).collect();
        if let Some(pending) = self.pending_load.take() {
            if pending.kind == LoadKind::Preload {
                cmds.push(AutoDjCommand::Stop { deck: pending.deck });
            } else {
                self.pending_load = Some(pending);
            }
        }
        self.pending_selection = None;
        self.pending_next_selection = None;
        if let Some(prepared) = self.prepared.take() {
            cmds.push(AutoDjCommand::Stop {
                deck: prepared.deck,
            });
        }
        self.prepared_plan = None;
        if let Some(now) = &self.now_playing {
            if let Some(index) = entries
                .iter()
                .position(|entry| entry.track_id == now.entry.track_id)
            {
                self.queue.cursor = index;
            } else if !entries
                .iter()
                .any(|entry| entry.track_id == now.entry.track_id)
            {
                entries.insert(0, now.entry.clone());
                self.queue.cursor = 0;
            }
        } else {
            self.queue.cursor = self.queue.cursor.min(entries.len().saturating_sub(1));
        }
        self.queue.entries = entries;
        if matches!(self.phase, AutoDjPhase::LoadingNext) {
            self.phase = AutoDjPhase::Playing;
        }
        if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext)
            && self.now_playing.is_some()
        {
            self.finish_after_current = false;
            self.ensure_preload(cmds, now_ms);
        }
    }

    fn handle_config_updated(
        &mut self,
        mut config: AutoDjConfig,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        config.sanitize();
        self.config = config;
        if self.config.force_smooth_curve
            && self.phase.is_active()
            && self
                .last_obs
                .as_ref()
                .is_some_and(|obs| obs.curve != CrossfaderCurve::Smooth)
        {
            cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
        }
        if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext)
            && self.now_playing.is_some()
        {
            if self.prepared.is_some() {
                self.replan_prepared(cmds, now_ms);
            } else {
                self.ensure_preload(cmds, now_ms);
            }
        }
    }

    fn ensure_preload(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.now_playing.is_none()
            || self.finish_after_current
            || self.prepared.is_some()
            || self.pending_load.is_some()
            || self.pending_selection.is_some()
            || matches!(
                self.phase,
                AutoDjPhase::Syncing
                    | AutoDjPhase::Crossfading
                    | AutoDjPhase::Paused
                    | AutoDjPhase::Takeover
                    | AutoDjPhase::Error
                    | AutoDjPhase::Preparing
            )
        {
            return;
        }
        self.request_next_selection(cmds, now_ms);
    }

    fn request_next_selection(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.pending_selection.is_some()
            || self.pending_load.is_some()
            || self.prepared.is_some()
            || self.now_playing.is_none()
        {
            return;
        }
        if self.queue.entries.is_empty() {
            self.finish_after_current = true;
            self.phase = AutoDjPhase::Playing;
            return;
        }
        let request_id = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1);
        let request = SelectionRequest {
            request_id,
            config: self.config.clone(),
            queue: self.queue.clone(),
            current_track_id: self.now_playing.as_ref().map(|now| now.entry.track_id),
            session_played: self.session_played.clone(),
            history: self.history_marks.clone(),
            unavailable: self.unreadable.clone(),
            now_ms,
            purpose: SelectionPurpose::Next,
        };
        self.pending_selection = Some(PendingSelection {
            request_id,
            purpose: SelectionPurpose::Next,
        });
        self.phase = AutoDjPhase::LoadingNext;
        cmds.push(AutoDjCommand::RequestSelection(request));
    }

    fn handle_selection_ready(
        &mut self,
        selection: NextSelection,
        cmds: &mut Vec<AutoDjCommand>,
        _now_ms: u64,
    ) {
        let Some(pending) = self.pending_selection.take() else {
            return;
        };
        if pending.request_id != selection.request_id {
            return;
        }
        if selection.fallback_level > 0 {
            self.stats.transitions_fallbacks += 1;
            self.stats.last_fallback_level = selection.fallback_level;
            let level = selection.fallback_level;
            self.notify(AutoDjNotice::Fallback { level }, cmds);
        }
        let Some(index) = self
            .queue
            .entries
            .iter()
            .position(|entry| entry.track_id == selection.track.id)
        else {
            self.notify(
                AutoDjNotice::Error("piste sélectionnée absente de la file".into()),
                cmds,
            );
            if self.now_playing.is_some() {
                self.finish_after_current = true;
                self.phase = AutoDjPhase::Playing;
            } else {
                self.last_error = Some(AutoDjError::Selection(
                    "piste sélectionnée absente de la file".into(),
                ));
                self.phase = AutoDjPhase::Error;
            }
            return;
        };
        let entry = self.queue.entries[index].clone();
        let info = TrackInfo::from_entry(&entry);
        let deck = match pending.purpose {
            SelectionPurpose::Start => self.choose_free_deck(),
            SelectionPurpose::Next => self.now_playing.as_ref().map_or(0, |now| 1 - now.deck),
        };
        self.pending_next_selection = Some(selection.clone());
        let kind = if pending.purpose == SelectionPurpose::Start || self.now_playing.is_none() {
            LoadKind::Initial
        } else {
            LoadKind::Preload
        };
        if kind == LoadKind::Preload {
            self.phase = AutoDjPhase::LoadingNext;
        } else {
            self.phase = AutoDjPhase::Preparing;
        }
        self.pending_load = Some(PendingLoad {
            deck,
            entry: entry.clone(),
            index,
            kind,
            selection: Some(selection),
            info,
        });
        cmds.push(AutoDjCommand::Load {
            deck,
            track_id: entry.track_id,
            path: entry.path,
            entry_seconds: 0.0,
            start_paused: true,
        });
    }

    fn handle_selection_failed(
        &mut self,
        reason: String,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        self.pending_selection = None;
        self.pending_next_selection = None;
        if self.now_playing.is_some() {
            if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
                let error = AutoDjError::Selection(reason.clone());
                self.last_error = Some(error.clone());
                self.error_after_outro = Some(error);
                self.notify(AutoDjNotice::Error(reason), cmds);
                self.finish_after_current = true;
                self.phase = AutoDjPhase::Playing;
            }
            if self.current_ended {
                self.handle_emergency(cmds, now_ms);
            }
        } else {
            self.last_error = Some(AutoDjError::Selection(reason.clone()));
            self.phase = AutoDjPhase::Error;
            self.notify(AutoDjNotice::Error(reason), cmds);
        }
    }

    fn handle_selection_exhausted(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        self.pending_selection = None;
        self.pending_next_selection = None;
        if self.now_playing.is_some() {
            self.finish_after_current = true;
            if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
                self.phase = AutoDjPhase::Playing;
            }
            if self.current_ended {
                if let Some(now) = self.now_playing.clone() {
                    cmds.push(AutoDjCommand::Stop { deck: now.deck });
                }
                let error = self.error_after_outro.take();
                self.restore_manual_if_saved(cmds);
                self.finish_to_idle(cmds, now_ms);
                if let Some(error) = error {
                    self.last_error = Some(error.clone());
                    self.phase = AutoDjPhase::Error;
                    self.notify(AutoDjNotice::Error(error.to_string()), cmds);
                }
            }
        } else if self.phase.is_active() {
            self.last_error = Some(AutoDjError::NoReadableTrack);
            self.phase = AutoDjPhase::Error;
            self.notify(
                AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                cmds,
            );
        }
    }

    fn handle_track_ready(
        &mut self,
        deck: usize,
        track_id: i64,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        let Some(pending) = self.pending_load.take() else {
            if let Some(prepared) = &self.prepared {
                if prepared.deck == deck && prepared.entry.track_id == track_id {
                    return;
                }
            }
            return;
        };
        if pending.deck != deck || pending.entry.track_id != track_id {
            self.pending_load = Some(pending);
            return;
        }
        self.load_failures = 0;
        match pending.kind {
            LoadKind::Initial => {
                let info = pending.info;
                let source = info.analysis_source();
                self.now_playing = Some(NowPlaying {
                    entry: pending.entry.clone(),
                    index: pending.index,
                    deck,
                    info,
                    analysis_source: source,
                    started_ms: now_ms,
                });
                self.queue.cursor = pending.index;
                self.prepared = None;
                self.prepared_plan = None;
                self.pending_next_selection = None;
                self.current_ended = false;
                if self.phase == AutoDjPhase::Paused {
                    self.paused_phase = Some(AutoDjPhase::Preparing);
                    cmds.push(AutoDjCommand::Pause { deck });
                    return;
                }
                let side = deck_side(deck);
                if self.config.force_smooth_curve {
                    cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
                }
                cmds.push(AutoDjCommand::SetSyncMode {
                    sync: [false, false],
                    master: 0,
                });
                cmds.push(AutoDjCommand::SetCrossfader(side));
                cmds.push(AutoDjCommand::SetDeckVolume { deck, volume: 1.0 });
                cmds.push(AutoDjCommand::SetEqLowDb { deck, db: 0.0 });
                cmds.push(AutoDjCommand::SetPitchSemitones {
                    deck,
                    semitones: 0.0,
                });
                cmds.push(AutoDjCommand::Play { deck });
                cmds.push(AutoDjCommand::RecordHistory { track_id, deck });
                self.stats.tracks_started += 1;
                self.session_played.push(track_id);
                self.phase = AutoDjPhase::Playing;
                self.notify(AutoDjNotice::TrackLoaded { track_id, deck }, cmds);
                self.check_set_duration(now_ms);
                self.ensure_preload(cmds, now_ms);
            }
            LoadKind::Preload => {
                let info = pending.info;
                let selection = pending.selection.unwrap_or_else(|| NextSelection {
                    request_id: 0,
                    track: pending.entry.to_track(),
                    score: 0.0,
                    bpm_delta_percent: 0.0,
                    key_compatible: false,
                    fallback_level: 0,
                    reason: SelectionReason::QueueOrder {
                        index: pending.index,
                    },
                });
                self.prepared = Some(PreparedTrack {
                    entry: pending.entry.clone(),
                    index: pending.index,
                    deck,
                    info,
                    selection,
                });
                self.pending_next_selection = None;
                self.prepared_entry_sent = 0.0;
                self.prepared_analysis_deadline_ms =
                    Some(now_ms.saturating_add(u64::from(self.config.analysis_wait_ms)));
                self.last_phase_error = None;
                if self.phase != AutoDjPhase::Paused {
                    self.phase = AutoDjPhase::Playing;
                }
                if self.urgent_next || self.current_ended {
                    self.urgent_next = false;
                    self.start_immediate_cut(cmds, now_ms);
                } else {
                    self.replan_prepared(cmds, now_ms);
                }
            }
        }
    }

    fn handle_load_failed(
        &mut self,
        deck: usize,
        track_id: i64,
        error: String,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        let matching = self
            .pending_load
            .as_ref()
            .is_some_and(|pending| pending.deck == deck && pending.entry.track_id == track_id);
        if !matching {
            return;
        }
        let pending = self.pending_load.take().unwrap();
        if !self.unreadable.contains(&track_id) {
            self.unreadable.push(track_id);
        }
        self.load_failures = self.load_failures.saturating_add(1);
        self.stats.load_failures += 1;
        self.stats.tracks_skipped += 1;
        self.notify(
            AutoDjNotice::TrackSkipped {
                track_id,
                reason: error.clone(),
            },
            cmds,
        );
        let max_attempts = self.config.max_load_attempts.max(1);
        if self.load_failures >= max_attempts {
            self.pending_next_selection = None;
            self.prepared = None;
            self.prepared_plan = None;
            if self.now_playing.is_some() && pending.kind == LoadKind::Preload {
                self.error_after_outro = Some(AutoDjError::NoReadableTrack);
                self.finish_after_current = true;
                self.phase = AutoDjPhase::Playing;
                self.last_error = Some(AutoDjError::NoReadableTrack);
                self.notify(
                    AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                    cmds,
                );
            } else {
                self.last_error = Some(AutoDjError::NoReadableTrack);
                self.phase = AutoDjPhase::Error;
                self.notify(
                    AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                    cmds,
                );
            }
            return;
        }
        match pending.kind {
            LoadKind::Initial => {
                let len = self.queue.entries.len();
                let start = (pending.index + 1).min(len);
                let next_index = (start..len).chain(0..start).find(|index| {
                    let entry = &self.queue.entries[*index];
                    !entry.path.is_empty()
                        && !self.unreadable.contains(&entry.track_id)
                        && entry.track_id != track_id
                });
                let Some(index) = next_index else {
                    self.last_error = Some(AutoDjError::NoReadableTrack);
                    self.phase = AutoDjPhase::Error;
                    self.notify(
                        AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                        cmds,
                    );
                    return;
                };
                let entry = self.queue.entries[index].clone();
                let info = TrackInfo::from_entry(&entry);
                self.pending_load = Some(PendingLoad {
                    deck: pending.deck,
                    entry: entry.clone(),
                    index,
                    kind: LoadKind::Initial,
                    selection: None,
                    info,
                });
                self.queue.cursor = index;
                cmds.push(AutoDjCommand::Load {
                    deck: pending.deck,
                    track_id: entry.track_id,
                    path: entry.path,
                    entry_seconds: 0.0,
                    start_paused: true,
                });
            }
            LoadKind::Preload => {
                self.pending_next_selection = None;
                if self.now_playing.is_some() {
                    self.phase = AutoDjPhase::LoadingNext;
                    self.request_next_selection(cmds, now_ms);
                } else {
                    self.last_error = Some(AutoDjError::NoReadableTrack);
                    self.phase = AutoDjPhase::Error;
                    self.notify(
                        AutoDjNotice::Error(AutoDjError::NoReadableTrack.to_string()),
                        cmds,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_details(
        &mut self,
        deck: usize,
        track_id: i64,
        bpm: Option<f32>,
        beatgrid: Option<BeatGrid>,
        hot_cues: HotCueBank,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        if let Some(pending) = &mut self.pending_load {
            if pending.deck == deck && pending.entry.track_id == track_id {
                if let Some(bpm) = valid_bpm(bpm) {
                    pending.info.bpm = Some(bpm);
                }
                if beatgrid.is_some() {
                    pending.info.beatgrid = beatgrid.clone();
                }
                if bpm.is_some() || beatgrid.is_some() || hot_cues.get(0).is_some() {
                    pending.info.hot_cues = hot_cues.clone();
                }
            }
        }
        if let Some(prepared) = &mut self.prepared {
            if prepared.deck == deck && prepared.entry.track_id == track_id {
                if let Some(bpm) = valid_bpm(bpm) {
                    prepared.info.bpm = Some(bpm);
                }
                if beatgrid.is_some() {
                    prepared.info.beatgrid = beatgrid.clone();
                }
                prepared.info.hot_cues = hot_cues.clone();
                if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
                    self.replan_prepared(cmds, now_ms);
                }
            }
        }
        if let Some(now) = &mut self.now_playing {
            if now.deck == deck && now.entry.track_id == track_id {
                if let Some(bpm) = valid_bpm(bpm) {
                    now.info.bpm = Some(bpm);
                }
                if beatgrid.is_some() {
                    now.info.beatgrid = beatgrid;
                }
                now.info.hot_cues = hot_cues;
                now.analysis_source = now.info.analysis_source();
                if self.prepared.is_some()
                    && matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext)
                {
                    self.replan_prepared(cmds, now_ms);
                }
            }
        }
    }

    fn handle_analysis_ready(
        &mut self,
        deck: usize,
        bpm: Option<f32>,
        has_beatgrid: bool,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
    ) {
        if let Some(pending) = &mut self.pending_load {
            if pending.deck == deck {
                if let Some(bpm) = valid_bpm(bpm) {
                    pending.info.bpm = Some(bpm);
                }
                if has_beatgrid && pending.info.beatgrid.is_none() {
                    if let Some(grid) = pending
                        .info
                        .effective_bpm()
                        .and_then(|bpm| BeatGrid::new(0.0, bpm))
                    {
                        pending.info.beatgrid = Some(grid);
                    }
                }
            }
        }
        if let Some(prepared) = &mut self.prepared {
            if prepared.deck == deck {
                if let Some(bpm) = valid_bpm(bpm) {
                    prepared.info.bpm = Some(bpm);
                }
                if has_beatgrid && prepared.info.beatgrid.is_none() {
                    if let Some(bpm) = prepared.info.effective_bpm() {
                        prepared.info.beatgrid = BeatGrid::new(0.0, bpm);
                    }
                }
                if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
                    self.replan_prepared(cmds, now_ms);
                }
            }
        }
        if let Some(now) = &mut self.now_playing {
            if now.deck == deck {
                if let Some(bpm) = valid_bpm(bpm) {
                    now.info.bpm = Some(bpm);
                }
                if has_beatgrid && now.info.beatgrid.is_none() {
                    if let Some(bpm) = now.info.effective_bpm() {
                        now.info.beatgrid = BeatGrid::new(0.0, bpm);
                    }
                }
                now.analysis_source = now.info.analysis_source();
                if self.prepared.is_some()
                    && matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext)
                {
                    self.replan_prepared(cmds, now_ms);
                }
            }
        }
    }

    fn restore_manual_if_saved(&mut self, cmds: &mut Vec<AutoDjCommand>) {
        if let Some(saved) = self.saved_manual.take() {
            cmds.push(AutoDjCommand::RestoreManual(saved));
        }
    }

    fn finish_to_idle(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let _ = cmds;
        self.session.ended_ms = Some(now_ms);
        self.reset_active_state();
        self.last_error = None;
        self.saved_manual = None;
        self.manual_mirror = None;
        self.queue.cursor = 0;
        self.phase = AutoDjPhase::Idle;
    }
}

fn deck_side(deck: usize) -> f32 {
    if deck == 0 {
        0.0
    } else {
        1.0
    }
}

// --- Tick, transitions, sync et rampes ---

impl AutoDjMachine {
    fn check_set_duration(&mut self, now_ms: u64) {
        if let Some(minutes) = self.config.set_duration_minutes {
            let target_ms = u64::from(minutes) * 60_000;
            if self.session.elapsed_ms(now_ms) >= target_ms {
                self.finish_after_current = true;
            }
        }
    }

    fn replan_prepared(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if !matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
            return;
        }
        let (Some(now_playing), Some(prepared)) = (self.now_playing.clone(), self.prepared.clone())
        else {
            return;
        };
        let position = self
            .last_obs
            .as_ref()
            .map_or(0.0, |obs| obs.audible_seconds(now_playing.deck));
        let plan = plan_transition(
            &self.config,
            &now_playing.entry,
            &now_playing.info,
            &prepared.entry,
            &prepared.info,
            position,
        );
        self.prepared_plan = Some(plan.clone());
        if (plan.entry_seconds - self.prepared_entry_sent).abs() > 0.001 {
            let sample_rate = self
                .last_obs
                .as_ref()
                .map_or(48_000, |obs| obs.sample_rate.max(1));
            let frames = (plan.entry_seconds.max(0.0) * f64::from(sample_rate)).round() as u64;
            cmds.push(AutoDjCommand::Seek {
                deck: prepared.deck,
                frames,
            });
            self.prepared_entry_sent = plan.entry_seconds;
        }
        let _ = now_ms;
    }

    fn check_observation(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if !matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
            return;
        }
        let Some(observation) = self.last_obs else {
            return;
        };
        let Some(now_playing) = self.now_playing.clone() else {
            return;
        };
        if self.current_ended {
            return;
        }
        if observation.playing[now_playing.deck] {
            return;
        }
        let elapsed = now_ms.saturating_sub(now_playing.started_ms);
        let position = observation.audible_seconds(now_playing.deck);
        let duration = now_playing
            .info
            .duration_seconds
            .or(now_playing.entry.duration_seconds);
        if duration.is_some_and(|duration| position + 0.15 >= duration) {
            self.handle_track_ended(now_playing.deck, cmds, now_ms);
        } else if elapsed > 300 && position > 0.0 {
            self.handle_deck_stalled(now_playing.deck, cmds, now_ms);
        }
    }

    fn start_syncing(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(plan) = self.prepared_plan.clone() else {
            return;
        };
        let Some(prepared) = self.prepared.clone() else {
            return;
        };
        let Some(now_playing) = self.now_playing.clone() else {
            return;
        };
        let observation = self.last_obs.unwrap_or_default();
        if self.config.force_smooth_curve {
            cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
        }
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: prepared.deck,
            volume: 1.0,
        });
        cmds.push(AutoDjCommand::SetCrossfader(deck_side(now_playing.deck)));
        let ramp_from = observation.pitch_semitones[prepared.deck.min(1)];
        let ramp_duration = u64::from(self.config.tempo_ramp_ms.max(1));
        cmds.push(AutoDjCommand::SetPitchSemitones {
            deck: prepared.deck,
            semitones: ramp_from,
        });
        // Alignement de phase grossier par seek avant lecture.
        let sample_rate = observation.sample_rate.max(1);
        let outgoing_seconds = observation.audible_seconds(now_playing.deck);
        let outgoing_phase = now_playing
            .info
            .phase_grid()
            .and_then(|grid| grid.phase_at(outgoing_seconds))
            .unwrap_or(0.0);
        let incoming_phase = prepared
            .info
            .phase_grid()
            .and_then(|grid| grid.phase_at(plan.entry_seconds))
            .unwrap_or(0.0);
        let error = phase_error(outgoing_phase, incoming_phase);
        let bpm = prepared
            .info
            .effective_bpm()
            .or(now_playing.info.effective_bpm())
            .unwrap_or(120.0)
            .max(1.0);
        let delta_seconds = f64::from(error) * 60.0 / f64::from(bpm);
        let target = (plan.entry_seconds + delta_seconds).max(0.0);
        let frames = (target * f64::from(sample_rate)).round() as u64;
        cmds.push(AutoDjCommand::Seek {
            deck: prepared.deck,
            frames,
        });
        cmds.push(AutoDjCommand::Play {
            deck: prepared.deck,
        });
        self.transition = Some(ActiveTransition {
            plan: plan.clone(),
            from_deck: now_playing.deck,
            to_deck: prepared.deck,
            started_ms: now_ms,
            phase: ActiveTransitionPhase::Syncing,
            saved_crossfader: observation.crossfader,
            saved_curve: observation.curve,
            saved_eq_low: observation.eq_low_db,
        });
        self.sync_ramp = Some(SyncRamp {
            deck: prepared.deck,
            from: ramp_from,
            target: plan.semitones,
            started_ms: now_ms,
            duration_ms: ramp_duration,
        });
        self.sync_started_ms = Some(now_ms);
        self.sync_flags_sent = false;
        self.last_phase_error = None;
        self.transition_underruns = observation.deck_underruns;
        self.phase = AutoDjPhase::Syncing;
        self.transition_just_started = true;
    }

    fn drive_syncing(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(transition) = self.transition.clone() else {
            return;
        };
        if transition.phase != ActiveTransitionPhase::Syncing {
            return;
        }
        let to_deck = transition.to_deck;
        let from_deck = transition.from_deck;
        let observation = self.last_obs.unwrap_or_default();
        let started = self.sync_started_ms.unwrap_or(now_ms);
        if now_ms.saturating_sub(started) > u64::from(self.config.sync_timeout_ms) {
            self.handle_sync_timed_out(cmds, now_ms);
            return;
        }
        let Some(ramp) = self.sync_ramp.clone() else {
            return;
        };
        let progress = ramp_progress(now_ms, ramp.started_ms, ramp.duration_ms);
        let eased = smoothstep(progress);
        let pitch = ramp.from + (ramp.target - ramp.from) * eased;
        cmds.push(AutoDjCommand::SetPitchSemitones {
            deck: ramp.deck,
            semitones: pitch,
        });
        if progress >= 1.0 && !self.sync_flags_sent {
            let mut flags = [false, false];
            if to_deck < 2 {
                flags[to_deck] = true;
            }
            let master = u8::try_from(from_deck + 1).unwrap_or(1);
            cmds.push(AutoDjCommand::SetSyncMode {
                sync: flags,
                master,
            });
            self.sync_flags_sent = true;
        }
        if !observation.playing[to_deck] && now_ms.saturating_sub(started) > 300 {
            self.cancel_transition_state(cmds);
            cmds.push(AutoDjCommand::SetSyncMode {
                sync: [false, false],
                master: 0,
            });
            cmds.push(AutoDjCommand::SetPitchSemitones {
                deck: to_deck,
                semitones: 0.0,
            });
            cmds.push(AutoDjCommand::Stop { deck: to_deck });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: to_deck,
                db: 0.0,
            });
            self.prepared = None;
            self.prepared_plan = None;
            self.pending_next_selection = None;
            self.phase = AutoDjPhase::Playing;
            self.notify(AutoDjNotice::TransitionAborted, cmds);
            return;
        }
        let error = self.compute_phase_error(&observation, &transition);
        if let Some(error) = error {
            self.last_phase_error = Some(error);
        }
        if self.sync_flags_sent
            && progress >= 1.0
            && observation.playing[to_deck]
            && error.is_some_and(|error| error.abs() <= self.config.sync_lock_threshold_beats)
        {
            self.handle_phase_locked(cmds, now_ms);
        }
    }

    fn compute_phase_error(
        &self,
        observation: &PlaybackObservation,
        transition: &ActiveTransition,
    ) -> Option<f32> {
        let now_playing = self.now_playing.as_ref()?;
        let prepared = self.prepared.as_ref()?;
        let master_phase = now_playing
            .info
            .phase_grid()?
            .phase_at(observation.audible_seconds(transition.from_deck))?;
        let follower_phase = prepared
            .info
            .phase_grid()?
            .phase_at(observation.audible_seconds(transition.to_deck))?;
        Some(phase_error(master_phase, follower_phase))
    }

    fn handle_phase_locked(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.phase != AutoDjPhase::Syncing {
            return;
        }
        if let Some(observation) = self.last_obs {
            if let Some(transition) = &self.transition {
                if !observation.playing[transition.to_deck] {
                    return;
                }
            }
        }
        if !self.sync_flags_sent {
            let Some(transition) = &self.transition else {
                return;
            };
            let to_deck = transition.to_deck;
            let from_deck = transition.from_deck;
            let mut flags = [false, false];
            if to_deck < 2 {
                flags[to_deck] = true;
            }
            cmds.push(AutoDjCommand::SetSyncMode {
                sync: flags,
                master: u8::try_from(from_deck + 1).unwrap_or(1),
            });
            self.sync_flags_sent = true;
        }
        self.start_fade_transition(cmds, now_ms, true);
    }

    fn handle_sync_timed_out(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.phase != AutoDjPhase::Syncing {
            return;
        }
        let Some(transition) = self.transition.clone() else {
            return;
        };
        let to_deck = transition.to_deck;
        let from_deck = transition.from_deck;
        cmds.push(AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0,
        });
        cmds.push(AutoDjCommand::SetPitchSemitones {
            deck: to_deck,
            semitones: 0.0,
        });
        if let Some(plan) = &mut self.prepared_plan {
            plan.mode = TransitionMode::Fade;
            plan.requires_sync = false;
            plan.semitones = 0.0;
            plan.tempo_ratio = 1.0;
            plan.use_bass_swap = self.config.bass_swap
                && plan.duration_seconds >= 2.0
                && self.prepared.as_ref().is_some_and(|prepared| {
                    prepared.info.beatgrid.is_some() || prepared.info.effective_bpm().is_some()
                });
            let duration_ms = (plan.duration_seconds.max(0.0) * 1000.0) as u64;
            plan.reason = TransitionReason::DegradedFromTempoMatch {
                cause: format!("délai de calage de {duration_ms} ms dépassé"),
            };
        }
        if let Some(transition) = &mut self.transition {
            transition.plan = self
                .prepared_plan
                .clone()
                .unwrap_or_else(|| transition.plan.clone());
        }
        self.stats.transitions_fallbacks += 1;
        self.notify(
            AutoDjNotice::TransitionDegraded("tempo match dégradé en fondu".into()),
            cmds,
        );
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        let _ = from_deck;
        self.start_fade_transition(cmds, now_ms, true);
    }

    fn start_fade_transition(
        &mut self,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
        entrant_playing: bool,
    ) {
        let (Some(plan), Some(prepared), Some(now_playing)) = (
            self.prepared_plan.clone(),
            self.prepared.clone(),
            self.now_playing.clone(),
        ) else {
            return;
        };
        let observation = self.last_obs.unwrap_or_default();
        if !entrant_playing {
            cmds.push(AutoDjCommand::Play {
                deck: prepared.deck,
            });
        }
        if self.config.force_smooth_curve {
            cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
        }
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: prepared.deck,
            volume: 1.0,
        });
        cmds.push(AutoDjCommand::SetCrossfader(deck_side(now_playing.deck)));
        if plan.use_bass_swap {
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: now_playing.deck,
                db: 0.0,
            });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: prepared.deck,
                db: -60.0,
            });
        }
        cmds.push(AutoDjCommand::RecordHistory {
            track_id: prepared.entry.track_id,
            deck: prepared.deck,
        });
        self.stats.tracks_started += 1;
        self.session_played.push(prepared.entry.track_id);
        let duration_ms = (plan.duration_seconds.max(0.0) * 1000.0) as u64;
        self.notify(
            AutoDjNotice::TransitionStarted {
                mode: plan.mode,
                duration_ms,
            },
            cmds,
        );
        if let Some(transition) = &mut self.transition {
            transition.plan = plan.clone();
            transition.phase = ActiveTransitionPhase::Fading;
            transition.started_ms = now_ms;
            transition.saved_eq_low = observation.eq_low_db;
        } else {
            self.transition = Some(ActiveTransition {
                plan: plan.clone(),
                from_deck: now_playing.deck,
                to_deck: prepared.deck,
                started_ms: now_ms,
                phase: ActiveTransitionPhase::Fading,
                saved_crossfader: observation.crossfader,
                saved_curve: observation.curve,
                saved_eq_low: observation.eq_low_db,
            });
        }
        self.prepared_plan = Some(plan);
        self.prepared_entry_sent = 0.0;
        self.transition_underruns = observation.deck_underruns;
        self.phase = AutoDjPhase::Crossfading;
        self.transition_just_started = true;
    }

    fn start_cut_transition_with_plan(
        &mut self,
        cmds: &mut Vec<AutoDjCommand>,
        now_ms: u64,
        plan: PlannedTransition,
    ) {
        let (Some(prepared), Some(now_playing)) = (self.prepared.clone(), self.now_playing.clone())
        else {
            return;
        };
        let observation = self.last_obs.unwrap_or_default();
        if self.config.force_smooth_curve {
            cmds.push(AutoDjCommand::SetCurve(CrossfaderCurve::Smooth));
        }
        cmds.push(AutoDjCommand::Play {
            deck: prepared.deck,
        });
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: prepared.deck,
            volume: 1.0,
        });
        cmds.push(AutoDjCommand::SetCrossfader(deck_side(prepared.deck)));
        cmds.push(AutoDjCommand::RecordHistory {
            track_id: prepared.entry.track_id,
            deck: prepared.deck,
        });
        self.stats.tracks_started += 1;
        self.session_played.push(prepared.entry.track_id);
        self.notify(
            AutoDjNotice::TransitionStarted {
                mode: TransitionMode::Cut,
                duration_ms: 0,
            },
            cmds,
        );
        self.transition = Some(ActiveTransition {
            plan: plan.clone(),
            from_deck: now_playing.deck,
            to_deck: prepared.deck,
            started_ms: now_ms,
            phase: ActiveTransitionPhase::Fading,
            saved_crossfader: observation.crossfader,
            saved_curve: observation.curve,
            saved_eq_low: observation.eq_low_db,
        });
        self.prepared_plan = Some(plan);
        self.transition_underruns = observation.deck_underruns;
        self.phase = AutoDjPhase::Crossfading;
        self.transition_just_started = true;
    }

    fn start_immediate_cut(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.prepared.is_none() {
            return;
        }
        if self.prepared_plan.is_none() {
            self.phase = AutoDjPhase::Playing;
            self.replan_prepared(cmds, now_ms);
        }
        let Some(mut plan) = self.prepared_plan.clone() else {
            return;
        };
        let position = self
            .last_obs
            .as_ref()
            .zip(self.now_playing.as_ref())
            .map_or(0.0, |(obs, now)| obs.audible_seconds(now.deck));
        plan.mode = TransitionMode::Cut;
        plan.duration_seconds = 0.0;
        plan.semitones = 0.0;
        plan.tempo_ratio = 1.0;
        plan.requires_sync = false;
        plan.use_bass_swap = false;
        plan.reason = TransitionReason::AutoCut {
            detail: CutReason::Emergency,
        };
        if plan.exit_seconds.is_finite() {
            plan.exit_seconds = plan.exit_seconds.min(position);
        }
        self.prepared_plan = Some(plan.clone());
        self.start_cut_transition_with_plan(cmds, now_ms, plan);
    }

    fn drive_fading(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(transition) = self.transition.clone() else {
            return;
        };
        let duration_ms = (transition.plan.duration_seconds.max(0.0) * 1000.0) as u64;
        let progress = ramp_progress(now_ms, transition.started_ms, duration_ms);
        if duration_ms > 0 {
            if let Some(observation) = self.last_obs {
                let grace = now_ms.saturating_sub(transition.started_ms) > 150;
                let underrun = observation.deck_underruns[transition.to_deck]
                    > self.transition_underruns[transition.to_deck];
                let incoming_stopped = !observation.playing[transition.to_deck] && grace;
                if underrun || incoming_stopped {
                    self.abort_transition(cmds, now_ms);
                    return;
                }
                if !observation.playing[transition.from_deck] && grace {
                    self.finalize_transition(cmds, now_ms);
                    return;
                }
            }
        }
        if progress >= 1.0 || duration_ms == 0 {
            self.finalize_transition(cmds, now_ms);
            return;
        }
        let eased = smoothstep(progress);
        let value = if transition.from_deck == 0 && transition.to_deck == 1 {
            eased
        } else {
            1.0 - eased
        };
        cmds.push(AutoDjCommand::SetCrossfader(value.clamp(0.0, 1.0)));
        if transition.plan.use_bass_swap {
            let (from_db, to_db) = bass_swap_levels(progress);
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: transition.from_deck,
                db: from_db,
            });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: transition.to_deck,
                db: to_db,
            });
        }
    }

    fn abort_transition(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(transition) = self.transition.clone() else {
            return;
        };
        if transition.phase == ActiveTransitionPhase::Aborting {
            return;
        }
        if transition.phase == ActiveTransitionPhase::Syncing {
            cmds.push(AutoDjCommand::Stop {
                deck: transition.to_deck,
            });
            cmds.push(AutoDjCommand::SetSyncMode {
                sync: [false, false],
                master: 0,
            });
            cmds.push(AutoDjCommand::SetPitchSemitones {
                deck: transition.to_deck,
                semitones: 0.0,
            });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: transition.to_deck,
                db: 0.0,
            });
            self.transition = None;
            self.abort = None;
            self.sync_ramp = None;
            self.sync_started_ms = None;
            self.sync_flags_sent = false;
            self.prepared = None;
            self.prepared_plan = None;
            self.pending_next_selection = None;
            self.phase = AutoDjPhase::Playing;
            self.notify(AutoDjNotice::TransitionAborted, cmds);
            self.ensure_preload(cmds, now_ms);
            return;
        }
        let from_deck = transition.from_deck;
        let to_deck = transition.to_deck;
        let outgoing_playing = self.last_obs.is_none_or(|obs| obs.playing[from_deck]);
        if !outgoing_playing {
            self.handle_emergency(cmds, now_ms);
            return;
        }
        let observation = self.last_obs.unwrap_or_default();
        let start_x = observation.crossfader.clamp(0.0, 1.0);
        let target_x = deck_side(from_deck);
        cmds.push(AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0,
        });
        cmds.push(AutoDjCommand::SetPitchSemitones {
            deck: to_deck,
            semitones: 0.0,
        });
        cmds.push(AutoDjCommand::SetEqLowDb {
            deck: to_deck,
            db: 0.0,
        });
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: from_deck,
            volume: 1.0,
        });
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.abort = Some(AbortState {
            from_deck,
            to_deck,
            started_ms: now_ms,
            duration_ms: 300,
            start_x,
            target_x,
        });
        if let Some(transition) = &mut self.transition {
            transition.phase = ActiveTransitionPhase::Aborting;
            transition.started_ms = now_ms;
        }
        self.phase = AutoDjPhase::Playing;
        self.notify(AutoDjNotice::TransitionAborted, cmds);
    }

    fn drive_abort(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(abort) = self.abort.clone() else {
            return;
        };
        let progress = ramp_progress(now_ms, abort.started_ms, abort.duration_ms);
        let value = abort.start_x + (abort.target_x - abort.start_x) * smoothstep(progress);
        cmds.push(AutoDjCommand::SetCrossfader(value.clamp(0.0, 1.0)));
        if let Some(observation) = self.last_obs {
            if !observation.playing[abort.from_deck] {
                self.handle_emergency(cmds, now_ms);
                return;
            }
        }
        if progress >= 1.0 {
            cmds.push(AutoDjCommand::SetCrossfader(abort.target_x));
            cmds.push(AutoDjCommand::Stop {
                deck: abort.to_deck,
            });
            cmds.push(AutoDjCommand::SetDeckVolume {
                deck: abort.to_deck,
                volume: 1.0,
            });
            cmds.push(AutoDjCommand::SetPitchSemitones {
                deck: abort.to_deck,
                semitones: 0.0,
            });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: abort.to_deck,
                db: 0.0,
            });
            cmds.push(AutoDjCommand::SetEqLowDb {
                deck: abort.from_deck,
                db: 0.0,
            });
            self.transition = None;
            self.abort = None;
            self.prepared = None;
            self.prepared_plan = None;
            self.pending_next_selection = None;
            self.phase = AutoDjPhase::Playing;
            self.ensure_preload(cmds, now_ms);
        }
    }

    fn finalize_transition(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(transition) = self.transition.take() else {
            return;
        };
        let Some(prepared) = self.prepared.take() else {
            self.transition = Some(transition);
            return;
        };
        let plan = transition.plan.clone();
        let to_deck = transition.to_deck;
        let from_deck = transition.from_deck;
        cmds.push(AutoDjCommand::SetCrossfader(deck_side(to_deck)));
        cmds.push(AutoDjCommand::SetEqLowDb {
            deck: from_deck,
            db: 0.0,
        });
        cmds.push(AutoDjCommand::SetEqLowDb {
            deck: to_deck,
            db: 0.0,
        });
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: from_deck,
            volume: 1.0,
        });
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: to_deck,
            volume: 1.0,
        });
        cmds.push(AutoDjCommand::SetPitchSemitones {
            deck: from_deck,
            semitones: 0.0,
        });
        cmds.push(AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0,
        });
        cmds.push(AutoDjCommand::SetPitchSemitones {
            deck: to_deck,
            semitones: plan.semitones,
        });
        cmds.push(AutoDjCommand::Stop { deck: from_deck });
        if self.config.force_smooth_curve {
            if let Some(saved) = &self.saved_manual {
                cmds.push(AutoDjCommand::SetCurve(saved.curve));
            }
        }
        let info = prepared.info.clone();
        let source = info.analysis_source();
        self.now_playing = Some(NowPlaying {
            entry: prepared.entry.clone(),
            index: prepared.index,
            deck: to_deck,
            info,
            analysis_source: source,
            started_ms: now_ms,
        });
        self.queue.cursor = prepared.index;
        self.prepared_plan = None;
        self.pending_next_selection = None;
        self.abort = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.current_ended = false;
        self.last_phase_error = None;
        self.stats.transitions_completed += 1;
        self.notify(AutoDjNotice::TransitionCompleted, cmds);
        self.phase = AutoDjPhase::Playing;
        self.check_set_duration(now_ms);
        self.ensure_preload(cmds, now_ms);
    }

    fn handle_fade_completed(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.phase != AutoDjPhase::Crossfading {
            return;
        }
        if let Some(transition) = &self.transition {
            if transition.phase == ActiveTransitionPhase::Fading {
                self.finalize_transition(cmds, now_ms);
            }
        }
    }

    fn handle_abort_transition(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if matches!(self.phase, AutoDjPhase::Syncing | AutoDjPhase::Crossfading) {
            self.abort_transition(cmds, now_ms);
        }
    }

    fn start_outro(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64, duration_ms: u64) {
        let Some(now_playing) = self.now_playing.clone() else {
            return;
        };
        if let Some(prepared) = self.prepared.take() {
            cmds.push(AutoDjCommand::Stop {
                deck: prepared.deck,
            });
        }
        self.transition = None;
        self.abort = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.prepared_plan = None;
        self.pending_selection = None;
        self.pending_next_selection = None;
        cmds.push(AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0,
        });
        let start_volume = 1.0_f32;
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: now_playing.deck,
            volume: start_volume,
        });
        self.outro = Some(OutroState {
            deck: now_playing.deck,
            started_ms: now_ms,
            duration_ms: duration_ms.max(1),
            start_volume,
        });
        self.phase = AutoDjPhase::Crossfading;
    }

    fn drive_outro(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(outro) = self.outro.clone() else {
            return;
        };
        let progress = ramp_progress(now_ms, outro.started_ms, outro.duration_ms);
        let volume = (outro.start_volume * (1.0 - smoothstep(progress))).clamp(0.0, 1.0);
        cmds.push(AutoDjCommand::SetDeckVolume {
            deck: outro.deck,
            volume,
        });
        if progress >= 1.0 {
            cmds.push(AutoDjCommand::SetDeckVolume {
                deck: outro.deck,
                volume: 0.0,
            });
            cmds.push(AutoDjCommand::Stop { deck: outro.deck });
            let error = self.error_after_outro.take();
            self.restore_manual_if_saved(cmds);
            self.finish_to_idle(cmds, now_ms);
            if let Some(error) = error {
                self.last_error = Some(error.clone());
                self.phase = AutoDjPhase::Error;
                self.notify(AutoDjNotice::Error(error.to_string()), cmds);
            } else {
                self.notify(AutoDjNotice::Stopped, cmds);
            }
        }
    }

    fn drive_emergency(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        let Some(emergency) = self.emergency.clone() else {
            return;
        };
        let progress = ramp_progress(now_ms, emergency.started_ms, emergency.duration_ms);
        let factor = 1.0 - smoothstep(progress);
        for (deck, start_volume) in emergency.start_volumes.iter().enumerate() {
            let volume = (*start_volume * factor).clamp(0.0, 1.0);
            cmds.push(AutoDjCommand::SetDeckVolume { deck, volume });
        }
        if progress >= 1.0 {
            cmds.push(AutoDjCommand::SetDeckVolume {
                deck: 0,
                volume: 0.0,
            });
            cmds.push(AutoDjCommand::SetDeckVolume {
                deck: 1,
                volume: 0.0,
            });
            cmds.push(AutoDjCommand::Stop { deck: 0 });
            cmds.push(AutoDjCommand::Stop { deck: 1 });
            self.restore_manual_if_saved(cmds);
            self.finish_to_idle(cmds, now_ms);
        }
    }

    fn finish_outro_exit_seconds(&self) -> Option<f64> {
        let now_playing = self.now_playing.as_ref()?;
        let duration = now_playing
            .info
            .duration_seconds
            .or(now_playing.entry.duration_seconds)?;
        if !duration.is_finite() || duration <= 0.0 {
            return None;
        }
        let fade = self.config.fade_seconds.min(8.0);
        let mut exit = duration - fade - self.config.tail_guard_seconds;
        if let Some(max) = self.config.max_track_seconds {
            if duration > max {
                let cap = (max - fade).max(0.0);
                if cap < exit {
                    exit = cap;
                }
            }
        }
        if let Some(grid) = &now_playing.info.beatgrid {
            exit = snap_down_to_beat(grid, exit.clamp(0.0, duration));
        }
        Some(exit.max(0.0))
    }

    fn finish_fade_ms(&self) -> u64 {
        let fade = self.config.fade_seconds.min(8.0);
        (fade * 1000.0).max(1.0) as u64
    }

    fn handle_track_ended(&mut self, deck: usize, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if !self.phase.is_active() {
            return;
        }
        if let Some(transition) = self.transition.clone() {
            if transition.phase != ActiveTransitionPhase::Aborting && transition.from_deck == deck {
                self.finalize_transition(cmds, now_ms);
                return;
            }
            if transition.to_deck == deck && transition.phase != ActiveTransitionPhase::Aborting {
                return;
            }
        }
        if let Some(now_playing) = &self.now_playing {
            if now_playing.deck != deck {
                return;
            }
        } else {
            return;
        }
        self.current_ended = true;
        if self.finish_after_current {
            if self.outro.is_none() {
                cmds.push(AutoDjCommand::Stop { deck });
                let error = self.error_after_outro.take();
                self.restore_manual_if_saved(cmds);
                self.finish_to_idle(cmds, now_ms);
                if let Some(error) = error {
                    self.last_error = Some(error.clone());
                    self.phase = AutoDjPhase::Error;
                    self.notify(AutoDjNotice::Error(error.to_string()), cmds);
                }
            }
            return;
        }
        if self.prepared.is_some() {
            if self.prepared_plan.is_none() {
                self.phase = AutoDjPhase::Playing;
                self.replan_prepared(cmds, now_ms);
            }
            self.start_immediate_cut(cmds, now_ms);
            return;
        }
        if self.pending_load.is_some() || self.pending_selection.is_some() {
            self.urgent_next = true;
            return;
        }
        if matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
            self.urgent_next = true;
            self.request_next_selection(cmds, now_ms);
            if self.pending_selection.is_none() && self.pending_load.is_none() {
                self.handle_selection_exhausted(cmds, now_ms);
            }
        }
    }

    fn handle_deck_stalled(&mut self, deck: usize, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if !self.phase.is_active() {
            return;
        }
        if let Some(transition) = self.transition.clone() {
            if transition.phase != ActiveTransitionPhase::Aborting {
                if transition.to_deck == deck && !self.transition_just_started {
                    self.abort_transition(cmds, now_ms);
                    return;
                }
                if transition.from_deck == deck {
                    let incoming_playing = self
                        .last_obs
                        .is_some_and(|obs| obs.playing[transition.to_deck]);
                    if incoming_playing {
                        self.finalize_transition(cmds, now_ms);
                    } else {
                        self.handle_emergency(cmds, now_ms);
                    }
                    return;
                }
            }
        }
        if let Some(now_playing) = &self.now_playing {
            if now_playing.deck == deck
                && matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext)
            {
                if self.prepared.is_some() {
                    self.start_immediate_cut(cmds, now_ms);
                } else if !self.finish_after_current {
                    self.handle_emergency(cmds, now_ms);
                } else {
                    self.handle_track_ended(deck, cmds, now_ms);
                }
            }
        }
    }

    fn run_tick(&mut self, cmds: &mut Vec<AutoDjCommand>, now_ms: u64) {
        if self.emergency.is_some() {
            self.drive_emergency(cmds, now_ms);
            return;
        }
        if self.outro.is_some() {
            self.drive_outro(cmds, now_ms);
            return;
        }
        if let Some(transition) = self.transition.clone() {
            match transition.phase {
                ActiveTransitionPhase::Syncing => {
                    if !self.transition_just_started {
                        self.drive_syncing(cmds, now_ms);
                    }
                    return;
                }
                ActiveTransitionPhase::Fading => {
                    if !self.transition_just_started {
                        self.drive_fading(cmds, now_ms);
                    }
                    return;
                }
                ActiveTransitionPhase::Aborting => {
                    self.drive_abort(cmds, now_ms);
                    return;
                }
                ActiveTransitionPhase::Outro | ActiveTransitionPhase::Emergency => return,
            }
        }
        if !matches!(self.phase, AutoDjPhase::Playing | AutoDjPhase::LoadingNext) {
            return;
        }
        if let (Some(plan), Some(prepared)) = (self.prepared_plan.clone(), self.prepared.clone()) {
            let position = self
                .now_playing
                .as_ref()
                .zip(self.last_obs.as_ref())
                .map_or(0.0, |(now, obs)| obs.audible_seconds(now.deck));
            if transition_due_seconds(&plan, self.config.tempo_ramp_ms)
                .is_some_and(|due| position >= due)
            {
                if plan.requires_sync && prepared.info.effective_bpm().is_some() {
                    self.start_syncing(cmds, now_ms);
                } else if plan.mode == TransitionMode::Cut {
                    self.start_cut_transition_with_plan(cmds, now_ms, plan);
                } else {
                    self.start_fade_transition(cmds, now_ms, false);
                }
                return;
            }
        }
        if self.finish_after_current {
            if let Some(exit) = self.finish_outro_exit_seconds() {
                let fade_seconds = self.config.fade_seconds.min(8.0);
                let start_secs = (exit - fade_seconds).max(0.0);
                let position = self
                    .now_playing
                    .as_ref()
                    .zip(self.last_obs.as_ref())
                    .map_or(0.0, |(now, obs)| obs.audible_seconds(now.deck));
                if position >= start_secs && !self.current_ended {
                    let fade_ms = self.finish_fade_ms();
                    self.start_outro(cmds, now_ms, fade_ms);
                    return;
                }
            }
        } else if self.prepared.is_none() && self.prepared_plan.is_none() && !self.current_ended {
            self.ensure_preload(cmds, now_ms);
        }
        if self.prepared.is_some() && self.prepared_plan.is_none() {
            self.replan_prepared(cmds, now_ms);
        }
    }

    fn cancel_transition_state(&mut self, cmds: &mut Vec<AutoDjCommand>) {
        if let Some(transition) = self.transition.take() {
            if transition.phase == ActiveTransitionPhase::Syncing
                || transition.phase == ActiveTransitionPhase::Fading
            {
                cmds.push(AutoDjCommand::SetSyncMode {
                    sync: [false, false],
                    master: 0,
                });
            }
        }
        self.abort = None;
        self.sync_ramp = None;
        self.sync_started_ms = None;
        self.sync_flags_sent = false;
        self.last_phase_error = None;
    }
}

fn transition_due_seconds(plan: &PlannedTransition, tempo_ramp_ms: u32) -> Option<f64> {
    if !plan.exit_seconds.is_finite() {
        return None;
    }
    let fade = if plan.mode == TransitionMode::Cut {
        0.0
    } else {
        plan.duration_seconds.max(0.0)
    };
    let ramp = if plan.requires_sync {
        f64::from(tempo_ramp_ms) / 1000.0
    } else {
        0.0
    };
    Some((plan.exit_seconds - fade - ramp).max(0.0))
}

fn bass_swap_levels(progress: f32) -> (f32, f32) {
    let p = progress.clamp(0.0, 1.0);
    if p < 0.5 {
        (0.0, -60.0)
    } else {
        let t = ((p - 0.5) / 0.5).clamp(0.0, 1.0);
        (-60.0 * t, -60.0 + 60.0 * t)
    }
}

// --- Persistance et tests ---

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use crate::library::PlaylistKind;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::deck::HotCueBank;

    fn approx(value: f32, expected: f32, tolerance: f32) {
        assert!(
            (value - expected).abs() <= tolerance,
            "valeur {value} attendue {expected} ± {tolerance}"
        );
    }

    fn approx64(value: f64, expected: f64, tolerance: f64) {
        assert!(
            (value - expected).abs() <= tolerance,
            "valeur {value} attendue {expected} ± {tolerance}"
        );
    }

    fn entry(
        id: i64,
        bpm: Option<f32>,
        key: Option<&str>,
        energy: Option<u8>,
        duration: Option<f64>,
    ) -> QueueEntry {
        QueueEntry {
            track_id: id,
            path: format!("track-{id}.wav"),
            title: format!("Titre {id}"),
            artist: format!("Artiste {id}"),
            duration_seconds: duration,
            bpm,
            musical_key: key.map(str::to_string),
            energy,
        }
    }

    fn full_entry(
        id: i64,
        bpm: f32,
        key: &str,
        energy: u8,
        duration: f64,
        artist: &str,
    ) -> QueueEntry {
        QueueEntry {
            track_id: id,
            path: format!("track-{id}.wav"),
            title: format!("Titre {id}"),
            artist: artist.to_string(),
            duration_seconds: Some(duration),
            bpm: Some(bpm),
            musical_key: Some(key.to_string()),
            energy: Some(energy),
        }
    }

    fn request(
        config: AutoDjConfig,
        entries: Vec<QueueEntry>,
        current: Option<i64>,
    ) -> SelectionRequest {
        SelectionRequest {
            request_id: 7,
            config,
            queue: AutoDjQueue::from_entries(QueueSource::Queue(Vec::new()), entries),
            current_track_id: current,
            session_played: Vec::new(),
            history: Vec::new(),
            unavailable: Vec::new(),
            now_ms: 0,
            purpose: SelectionPurpose::Next,
        }
    }

    fn grid(bpm: f32) -> BeatGrid {
        BeatGrid::new(0.0, bpm).expect("beatgrid")
    }

    fn info(bpm: Option<f32>, beatgrid: Option<BeatGrid>, duration: Option<f64>) -> TrackInfo {
        TrackInfo {
            bpm,
            beatgrid,
            hot_cues: HotCueBank::new(),
            duration_seconds: duration,
        }
    }

    fn named_cue(bank: &mut HotCueBank, slot: usize, seconds: f64, name: &str) {
        assert!(bank.set(slot, seconds));
        assert!(bank.rename(slot, name.to_string()));
    }

    struct TempDir {
        path: std::path::PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "seamless-autodj-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("répertoire temporaire");
            Self { path }
        }

        fn file(&self, name: &str) -> String {
            let file = self.path.join(name);
            fs::write(&file, b"RIFF").expect("fichier test");
            file.to_string_lossy().into_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_track_db(
        library: &Library,
        path: &str,
        title: &str,
        artist: &str,
        bpm: Option<f32>,
        key: Option<&str>,
        energy: Option<u8>,
        duration: Option<f64>,
    ) -> i64 {
        library
            .connection
            .execute(
                "INSERT INTO tracks (path, title, artist, album, duration_seconds, bpm,
                 musical_key, energy, added_at, updated_at)
                 VALUES (?1, ?2, ?3, 'Album', ?4, ?5, ?6, ?7, 0, 0)",
                rusqlite::params![
                    path,
                    title,
                    artist,
                    duration,
                    bpm.map(f64::from),
                    key,
                    energy.map(i64::from)
                ],
            )
            .expect("insertion piste");
        library.connection.last_insert_rowid()
    }

    #[test]
    fn config_defaults_bounds_and_sanitize_idempotent() {
        let defaults = AutoDjConfig::default();
        assert_eq!(defaults.fade_seconds, 6.0);
        assert_eq!(defaults.selection, SelectionMode::Sequential);
        assert_eq!(defaults.transition_policy, TransitionPolicy::Auto);
        assert_eq!(defaults.max_track_seconds, Some(360.0));
        assert_eq!(defaults.emergency_fade_ms, 1500);
        assert!(!defaults.allow_loop);
        assert!(defaults.force_smooth_curve);
        assert!(defaults.bass_swap);
        assert!(defaults.quantize_fade_to_bars);
        approx(defaults.weights.bpm, 0.40, 1e-6);
        approx(defaults.weights.key, 0.25, 1e-6);
        approx(defaults.weights.energy, 0.20, 1e-6);
        approx(defaults.weights.freshness, 0.15, 1e-6);

        let mut config = AutoDjConfig {
            fade_seconds: 99.0,
            quantize_fade_to_bars: false,
            bass_swap: false,
            force_smooth_curve: false,
            max_bpm_delta_percent: 0.1,
            max_semitones: 50.0,
            strict_key: true,
            weights: ScoreWeights {
                bpm: 2.0,
                key: 2.0,
                energy: 2.0,
                freshness: 2.0,
            },
            energy_drift_per_track: 120,
            min_track_seconds: 0.0,
            max_track_seconds: Some(1.0),
            anti_repeat_count: 100_000,
            min_repeat_minutes: 100_000,
            allow_loop: true,
            set_duration_minutes: Some(0),
            tail_guard_seconds: 99.0,
            tempo_ramp_ms: 999_999,
            sync_lock_threshold_beats: 0.0,
            sync_timeout_ms: 0,
            analysis_wait_ms: 999_999,
            max_load_attempts: 0,
            emergency_fade_ms: 1,
            implicit_takeover_on_manual: false,
            random_seed: Some(5),
            source: QueueSource::Crate(3),
            selection: SelectionMode::Smart,
            transition_policy: TransitionPolicy::Fixed(TransitionMode::Fade),
        };
        config.sanitize();
        assert_eq!(config.fade_seconds, 12.0);
        approx(config.max_bpm_delta_percent, 1.0, 1e-6);
        approx(config.max_semitones, 12.0, 1e-6);
        for weight in [
            config.weights.bpm,
            config.weights.key,
            config.weights.energy,
            config.weights.freshness,
        ] {
            approx(weight, 0.25, 1e-6);
        }
        assert_eq!(config.energy_drift_per_track, 20);
        assert_eq!(config.min_track_seconds, 1.0);
        assert_eq!(config.max_track_seconds, Some(30.0));
        assert_eq!(config.anti_repeat_count, 1000);
        assert_eq!(config.min_repeat_minutes, 1440);
        assert_eq!(config.set_duration_minutes, Some(1));
        assert_eq!(config.tail_guard_seconds, 5.0);
        assert_eq!(config.tempo_ramp_ms, 5000);
        approx(config.sync_lock_threshold_beats, 0.0005, 1e-6);
        assert_eq!(config.sync_timeout_ms, 100);
        assert_eq!(config.analysis_wait_ms, 10_000);
        assert_eq!(config.max_load_attempts, 1);
        assert_eq!(config.emergency_fade_ms, 500);

        let once = config.clone();
        config.sanitize();
        assert_eq!(config, once);

        let mut extremes = AutoDjConfig {
            fade_seconds: f64::NAN,
            emergency_fade_ms: 99_999,
            max_track_seconds: None,
            weights: ScoreWeights {
                bpm: 0.0,
                key: 0.0,
                energy: 0.0,
                freshness: 0.0,
            },
            energy_drift_per_track: -120,
            ..AutoDjConfig::default()
        };
        extremes.sanitize();
        assert_eq!(extremes.fade_seconds, 6.0);
        assert_eq!(extremes.emergency_fade_ms, 5000);
        assert_eq!(extremes.max_track_seconds, None);
        approx(extremes.weights.bpm, 0.40, 1e-6);
        assert_eq!(extremes.energy_drift_per_track, -20);
    }

    #[test]
    fn queue_source_and_config_json_roundtrip() {
        let sources = [
            QueueSource::Crate(42),
            QueueSource::Playlist(7),
            QueueSource::Queue(vec![1, 2, 3]),
            QueueSource::History { limit: 20 },
        ];
        for source in sources {
            let json = source.to_json();
            assert_eq!(QueueSource::from_json(&json), Some(source));
        }
        assert_eq!(
            QueueSource::from_json(&json!({"kind": "history"})),
            Some(QueueSource::History { limit: 20 })
        );
        assert_eq!(QueueSource::from_json(&json!({"kind": "unknown"})), None);
        assert_eq!(QueueSource::from_json(&json!({"kind": "crate"})), None);

        let config = AutoDjConfig {
            source: QueueSource::Crate(9),
            selection: SelectionMode::Smart,
            transition_policy: TransitionPolicy::Fixed(TransitionMode::TempoMatch),
            fade_seconds: 4.5,
            quantize_fade_to_bars: false,
            bass_swap: false,
            force_smooth_curve: false,
            max_bpm_delta_percent: 8.0,
            max_semitones: 4.0,
            strict_key: true,
            weights: ScoreWeights {
                bpm: 0.5,
                key: 0.2,
                energy: 0.2,
                freshness: 0.1,
            },
            energy_drift_per_track: -5,
            min_track_seconds: 10.0,
            max_track_seconds: None,
            anti_repeat_count: 4,
            min_repeat_minutes: 30,
            allow_loop: true,
            set_duration_minutes: Some(60),
            tail_guard_seconds: 1.0,
            tempo_ramp_ms: 600,
            sync_lock_threshold_beats: 0.003,
            sync_timeout_ms: 2500,
            analysis_wait_ms: 1200,
            max_load_attempts: 5,
            emergency_fade_ms: 2000,
            implicit_takeover_on_manual: false,
            random_seed: Some(987_654),
        };
        let text = config.to_json();
        assert_eq!(AutoDjConfig::from_json(&text), config);
        assert_eq!(AutoDjConfig::from_json("not json"), AutoDjConfig::default());
        assert_eq!(AutoDjConfig::from_json("{}"), AutoDjConfig::default());

        let partial = AutoDjConfig::from_json_value(&json!({
            "fade_seconds": 100.0,
            "weights": {"bpm": 1.0, "key": 1.0, "energy": 1.0, "freshness": 1.0},
            "source": {"kind": "queue", "track_ids": [4, 5]},
            "transition_policy": "cut",
            "selection": "smart",
            "max_track_seconds": null,
            "unknown_field": true
        }));
        assert_eq!(partial.fade_seconds, 12.0);
        approx(partial.weights.bpm, 0.25, 1e-6);
        assert_eq!(partial.source, QueueSource::Queue(vec![4, 5]));
        assert_eq!(
            partial.transition_policy,
            TransitionPolicy::Fixed(TransitionMode::Cut)
        );
        assert_eq!(partial.selection, SelectionMode::Smart);
        assert_eq!(partial.max_track_seconds, None);
        assert_eq!(partial.set_duration_minutes, None);
    }

    #[test]
    fn settings_persist_config_and_queue_with_unknown_ids_dropped() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        assert!(AutoDjConfig::load(&library)
            .expect("config absente")
            .is_none());
        assert!(AutoDjQueue::load(&library).expect("file absente").is_none());

        let dir = TempDir::new("persist");
        let path_a = dir.file("a.wav");
        let path_b = dir.file("b.wav");
        let id_a = insert_track_db(
            &library,
            &path_a,
            "A",
            "Art",
            Some(128.0),
            Some("8A"),
            Some(50),
            Some(180.0),
        );
        let id_b = insert_track_db(
            &library,
            &path_b,
            "B",
            "Art",
            Some(130.0),
            Some("9A"),
            Some(60),
            Some(200.0),
        );

        let mut config = AutoDjConfig::default();
        config.source = QueueSource::Queue(vec![id_a, id_b]);
        config.selection = SelectionMode::Smart;
        config.fade_seconds = 5.0;
        config.save(&mut library).expect("sauvegarde config");
        assert_eq!(
            AutoDjConfig::load(&library).expect("relecture config"),
            Some(config)
        );

        library
            .set_setting(
                QUEUE_SETTING_KEY,
                &json!({
                    "source": {"kind": "queue", "track_ids": [id_a, id_b, 999]},
                    "track_ids": [id_a, 999, id_b],
                    "cursor": 7
                })
                .to_string(),
            )
            .expect("écriture file");
        let loaded = AutoDjQueue::load(&library)
            .expect("relecture file")
            .expect("file présente");
        assert_eq!(loaded.source, QueueSource::Queue(vec![id_a, id_b, 999]));
        assert_eq!(
            loaded
                .entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            vec![id_a, id_b]
        );
        assert_eq!(loaded.cursor, 1);

        let mut queue = loaded;
        queue.cursor = 1;
        queue.save(&mut library).expect("sauvegarde file");
        assert_eq!(AutoDjQueue::load(&library).expect("reload"), Some(queue));

        library
            .set_setting(QUEUE_SETTING_KEY, "{corrompu")
            .expect("écriture corrompue");
        assert!(AutoDjQueue::load(&library)
            .expect("lecture tolérante")
            .is_none());
        library
            .set_setting(CONFIG_SETTING_KEY, "{corrompu")
            .expect("écriture config corrompue");
        assert_eq!(
            AutoDjConfig::load(&library).expect("config tolérante"),
            Some(AutoDjConfig::default())
        );
    }

    #[test]
    fn resolve_queue_sources_filters_playlists_crates_queue_and_history() {
        let mut library = Library::open_in_memory().expect("base mémoire");
        let dir = TempDir::new("resolve");
        let path_a = dir.file("a.wav");
        let path_b = dir.file("b.wav");
        let path_c = dir.file("c.wav");
        let missing_path = dir.path.join("absent.wav").to_string_lossy().into_owned();

        let id_a = insert_track_db(
            &library,
            &path_a,
            "A",
            "Art",
            Some(128.0),
            Some("8A"),
            Some(50),
            Some(180.0),
        );
        let id_b = insert_track_db(
            &library,
            &path_b,
            "B",
            "Art",
            Some(120.0),
            Some("9A"),
            Some(60),
            Some(200.0),
        );
        let id_c = insert_track_db(
            &library,
            &path_c,
            "C",
            "Art",
            Some(124.0),
            Some("10A"),
            Some(70),
            Some(150.0),
        );
        let id_missing = insert_track_db(
            &library,
            &missing_path,
            "Absent",
            "Art",
            None,
            None,
            None,
            None,
        );

        let crate_id = library.create_crate("Soirée").expect("crate");
        library
            .add_track_to_crate(crate_id, id_a)
            .expect("ajout crate");
        library
            .add_track_to_crate(crate_id, id_missing)
            .expect("ajout crate");
        library
            .add_track_to_crate(crate_id, id_b)
            .expect("ajout crate");
        let (entries, notices) = resolve_queue_source(&library, &QueueSource::Crate(crate_id))
            .expect("résolution crate");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            vec![id_a, id_b]
        );
        assert!(notices.iter().any(|notice| matches!(
            notice,
            AutoDjNotice::TrackUnavailable { track_id, .. } if *track_id == id_missing
        )));

        let playlist_id = library
            .create_playlist("Set", PlaylistKind::Manual, None)
            .expect("playlist");
        library
            .add_track_to_playlist(playlist_id, id_b)
            .expect("ajout playlist");
        library
            .add_track_to_playlist(playlist_id, id_c)
            .expect("ajout playlist");
        let (entries, notices) =
            resolve_queue_source(&library, &QueueSource::Playlist(playlist_id))
                .expect("résolution playlist");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            vec![id_b, id_c]
        );
        assert!(notices.is_empty());

        let (entries, notices) = resolve_queue_source(
            &library,
            &QueueSource::Queue(vec![id_c, 999, id_missing, id_a]),
        )
        .expect("résolution queue");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            vec![id_c, id_a]
        );
        assert_eq!(notices.len(), 2);
        assert!(notices.iter().any(|notice| matches!(
            notice,
            AutoDjNotice::TrackUnavailable { track_id, path } if *track_id == 999 && path.is_empty()
        )));
        assert!(notices.iter().any(|notice| matches!(
            notice,
            AutoDjNotice::TrackUnavailable { track_id, .. } if *track_id == id_missing
        )));

        library.record_history(id_a, 0).expect("historique");
        library.record_history(id_a, 0).expect("historique");
        library.record_history(id_b, 1).expect("historique");
        let history = library.recent_history(20).expect("historique récent");
        assert_eq!(history.len(), 3);
        let (entries, notices) =
            resolve_queue_source(&library, &QueueSource::History { limit: 20 })
                .expect("résolution historique");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.track_id)
                .collect::<Vec<_>>(),
            vec![id_a, id_b]
        );
        assert!(notices.is_empty());

        let empty = library.create_crate("Vide").expect("crate vide");
        let (entries, notices) =
            resolve_queue_source(&library, &QueueSource::Crate(empty)).expect("crate vide");
        assert!(entries.is_empty());
        assert!(notices.is_empty());
    }

    #[test]
    fn selection_smart_scores_bpm_key_energy_and_freshness() {
        let current = full_entry(1, 128.0, "8A", 60, 180.0, "A");
        let best = full_entry(2, 130.0, "9A", 62, 180.0, "B");
        let far_bpm = full_entry(3, 150.0, "8A", 60, 180.0, "C");
        let bad_key = full_entry(4, 128.0, "11A", 60, 180.0, "D");
        let recent = full_entry(5, 128.0, "8A", 60, 180.0, "E");
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        let mut req = request(
            config,
            vec![current, best.clone(), far_bpm, bad_key, recent.clone()],
            Some(1),
        );
        req.session_played = vec![5];
        let selection = select_next(&req).expect("sélection");
        assert_eq!(selection.track.id, 2);
        assert_eq!(selection.fallback_level, 0);
        assert!(selection.key_compatible);
        assert!(matches!(selection.reason, SelectionReason::Scored { .. }));
        let expected_delta = 100.0 * (130.0 - 128.0) / 128.0;
        approx(selection.bpm_delta_percent, expected_delta as f32, 1e-4);
        let bpm_score = 1.0 - expected_delta as f32 / 6.0;
        let expected_score = 0.40 * bpm_score + 0.25 + 0.20 * (1.0 - 2.0 / 100.0) + 0.15;
        approx(selection.score, expected_score, 1e-4);
        assert_eq!(selection.track.title, best.title);
        assert_eq!(selection.request_id, 7);
    }

    #[test]
    fn selection_smart_normalizes_double_and_half_time() {
        let current = full_entry(1, 140.0, "8A", 50, 180.0, "A");
        let half = full_entry(2, 70.0, "8A", 50, 180.0, "B");
        let double = full_entry(3, 280.0, "8A", 50, 180.0, "C");
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        let req = request(config.clone(), vec![current.clone(), half, double], Some(1));
        let selection = select_next(&req).expect("sélection double temps");
        assert!(matches!(selection.track.id, 2 | 3));
        approx(selection.bpm_delta_percent, 0.0, 1e-4);
        assert_eq!(selection.fallback_level, 0);

        let req = request(
            config.clone(),
            vec![current.clone(), full_entry(2, 70.0, "8A", 50, 180.0, "B")],
            Some(1),
        );
        let selection = select_next(&req).expect("sélection demi-temps");
        assert_eq!(selection.track.id, 2);
        approx(selection.bpm_delta_percent, 0.0, 1e-4);

        let req = request(
            config,
            vec![current, full_entry(3, 280.0, "8A", 50, 180.0, "C")],
            Some(1),
        );
        let selection = select_next(&req).expect("sélection double temps").clone();
        assert_eq!(selection.track.id, 3);
        approx(selection.bpm_delta_percent, 0.0, 1e-4);
    }

    #[test]
    fn selection_smart_strict_key_and_cascade_fallbacks() {
        let current = full_entry(1, 128.0, "8A", 50, 180.0, "A");
        let bad_key = full_entry(2, 128.0, "11A", 50, 180.0, "B");
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        let relaxed = select_next(&request(
            config.clone(),
            vec![current.clone(), bad_key.clone()],
            Some(1),
        ))
        .expect("clé tolérée");
        assert_eq!(relaxed.track.id, 2);
        assert!(!relaxed.key_compatible);
        assert_eq!(relaxed.fallback_level, 0);

        config.strict_key = true;
        let fallback = select_next(&request(
            config.clone(),
            vec![current.clone(), bad_key],
            Some(1),
        ))
        .expect("repli clé");
        assert_eq!(fallback.track.id, 2);
        assert_eq!(fallback.fallback_level, 1);
        assert!(matches!(
            fallback.reason,
            SelectionReason::Fallback { level: 1, .. }
        ));

        let mut wide = config.clone();
        wide.strict_key = false;
        let far_bpm = full_entry(3, 140.0, "8A", 50, 180.0, "C");
        let fallback = select_next(&request(
            wide.clone(),
            vec![current.clone(), far_bpm],
            Some(1),
        ))
        .expect("repli bpm");
        assert_eq!(fallback.track.id, 3);
        assert_eq!(fallback.fallback_level, 2);
        approx(fallback.bpm_delta_percent, 100.0 * 12.0 / 128.0, 1e-3);

        let mut loop_config = config.clone();
        loop_config.allow_loop = true;
        loop_config.anti_repeat_count = 4;
        let played = full_entry(4, 128.0, "8A", 50, 180.0, "D");
        let _other_a = full_entry(50, 128.0, "8A", 50, 180.0, "X");
        let _other_b = full_entry(51, 128.0, "8A", 50, 180.0, "Y");
        let mut req = request(loop_config.clone(), vec![current.clone(), played], Some(1));
        req.session_played = vec![4, 50, 51];
        let fallback = select_next(&req).expect("repli anti-répétition");
        assert_eq!(fallback.track.id, 4);
        assert_eq!(fallback.fallback_level, 3);

        let only = full_entry(6, 128.0, "8A", 50, 180.0, "Z");
        let req = request(loop_config, vec![only], Some(6));
        let fallback = select_next(&req).expect("dernière piste");
        assert_eq!(fallback.track.id, 6);
        assert_eq!(fallback.fallback_level, 4);
        assert_eq!(fallback.reason, SelectionReason::OnlyRemaining);
    }

    #[test]
    fn selection_smart_respects_min_repeat_minutes_and_session_window() {
        let current = full_entry(1, 128.0, "8A", 50, 180.0, "A");
        let candidate = full_entry(2, 128.0, "8A", 50, 180.0, "B");
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        config.anti_repeat_count = 0;
        config.allow_loop = false;
        config.min_repeat_minutes = 45;
        let mut req = request(
            config.clone(),
            vec![current.clone(), candidate.clone()],
            Some(1),
        );
        req.history = vec![PlayedMark {
            track_id: 2,
            played_at_ms: Some(1_000_000),
        }];
        req.now_ms = 1_000_000 + 10 * 60_000;
        let recent = select_next(&req).expect("repli fenêtre temporelle");
        assert_eq!(recent.track.id, 2);
        assert_eq!(recent.fallback_level, 4);

        req.now_ms = 1_000_000 + 46 * 60_000;
        let old = select_next(&req).expect("fenêtre expirée");
        assert_eq!(old.track.id, 2);
        assert_eq!(old.fallback_level, 0);

        config.allow_loop = true;
        config.anti_repeat_count = 4;
        let mut req = request(config, vec![current, candidate], Some(1));
        req.session_played = vec![2];
        let window = select_next(&req).expect("repli fenêtre réduite");
        assert_eq!(window.track.id, 2);
        assert_eq!(window.fallback_level, 4);
    }

    #[test]
    fn selection_smart_avoids_same_artist_when_possible() {
        let current = full_entry(1, 128.0, "8A", 50, 180.0, "Meme");
        let same = full_entry(2, 128.0, "8A", 50, 180.0, "Meme");
        let other = full_entry(3, 129.0, "8A", 50, 180.0, "Autre");
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        let selection = select_next(&request(
            config.clone(),
            vec![current.clone(), same.clone(), other],
            Some(1),
        ))
        .expect("artiste différent");
        assert_eq!(selection.track.id, 3);
        assert_eq!(selection.fallback_level, 0);

        let selection =
            select_next(&request(config, vec![current, same], Some(1))).expect("seul même artiste");
        assert_eq!(selection.track.id, 2);
        assert_eq!(selection.fallback_level, 0);
    }

    #[test]
    fn selection_smart_penalizes_short_duration_and_skips_too_short() {
        let current = full_entry(1, 128.0, "8A", 50, 180.0, "A");
        let short = full_entry(2, 128.0, "8A", 50, 20.0, "B");
        let long = full_entry(3, 128.0, "8A", 50, 180.0, "C");
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        config.fade_seconds = 6.0;
        let only_short = select_next(&request(
            config.clone(),
            vec![current.clone(), short.clone()],
            Some(1),
        ))
        .expect("pénalité durée");
        let only_long = select_next(&request(
            config.clone(),
            vec![current.clone(), long.clone()],
            Some(1),
        ))
        .expect("référence durée");
        assert_eq!(only_short.track.id, 2);
        approx(only_short.score, only_long.score * 0.5, 1e-4);

        let mut req = request(
            config,
            vec![current, full_entry(4, 128.0, "8A", 50, 5.0, "D"), long],
            Some(1),
        );
        req.config.min_track_seconds = 8.0;
        let selection = select_next(&req).expect("morceau trop court ignoré");
        assert_eq!(selection.track.id, 3);

        let mut single = req;
        single.queue.entries = vec![
            single.queue.entries[0].clone(),
            full_entry(4, 128.0, "8A", 50, 5.0, "D"),
        ];
        single.queue.entries.remove(0);
        single.current_track_id = None;
        let selection = select_next(&single).expect("file d'un seul élément");
        assert_eq!(selection.track.id, 4);
    }

    #[test]
    fn selection_sequential_follows_order_skips_unreadable_and_loops() {
        let entries = vec![
            full_entry(1, 128.0, "8A", 50, 180.0, "A"),
            full_entry(2, 128.0, "8A", 50, 180.0, "B"),
            full_entry(3, 128.0, "8A", 50, 180.0, "C"),
        ];
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Sequential;

        let selection =
            select_next(&request(config.clone(), entries.clone(), None)).expect("départ file");
        assert_eq!(selection.track.id, 1);
        assert_eq!(selection.reason, SelectionReason::QueueOrder { index: 0 });
        assert_eq!(selection.score, 0.0);

        let mut req = request(config.clone(), entries.clone(), None);
        req.unavailable = vec![1];
        let selection = select_next(&req).expect("premier lisible");
        assert_eq!(selection.track.id, 2);
        assert_eq!(selection.reason, SelectionReason::QueueOrder { index: 1 });

        let selection =
            select_next(&request(config.clone(), entries.clone(), Some(2))).expect("suivant ordre");
        assert_eq!(selection.track.id, 3);
        assert_eq!(selection.reason, SelectionReason::QueueOrder { index: 2 });

        assert_eq!(
            select_next(&request(config.clone(), entries.clone(), Some(3))),
            Err(SelectionError::Exhausted)
        );

        config.allow_loop = true;
        config.anti_repeat_count = 2;
        let mut req = request(config.clone(), entries.clone(), Some(3));
        req.session_played = vec![1, 2, 3];
        let selection = select_next(&req).expect("bouclage");
        assert_eq!(selection.track.id, 1);
        assert!(matches!(
            selection.reason,
            SelectionReason::QueueLoop { .. }
        ));

        let mut dup = request(
            config.clone(),
            vec![
                full_entry(1, 128.0, "8A", 50, 180.0, "A"),
                full_entry(1, 128.0, "8A", 50, 180.0, "A"),
                full_entry(2, 128.0, "8A", 50, 180.0, "B"),
            ],
            Some(1),
        );
        dup.config.allow_loop = false;
        let selection = select_next(&dup).expect("répétition immédiate évitée");
        assert_eq!(selection.track.id, 2);

        assert_eq!(
            select_next(&request(config.clone(), Vec::new(), None)),
            Err(SelectionError::Exhausted)
        );
        let mut none = request(config, entries, None);
        none.unavailable = vec![1, 2, 3];
        assert_eq!(select_next(&none), Err(SelectionError::NoCandidate));
    }

    #[test]
    fn selection_is_strictly_deterministic() {
        let current = full_entry(1, 128.0, "8A", 50, 180.0, "A");
        let candidates = vec![
            full_entry(2, 128.0, "8A", 50, 180.0, "B"),
            full_entry(3, 128.0, "8A", 50, 180.0, "C"),
            full_entry(4, 128.0, "8A", 50, 180.0, "D"),
            full_entry(5, 128.0, "8A", 50, 180.0, "E"),
        ];
        let mut config = AutoDjConfig::default();
        config.selection = SelectionMode::Smart;
        let mut entries = vec![current];
        entries.extend(candidates);
        let req = request(config.clone(), entries.clone(), Some(1));
        let first = select_next(&req).expect("déterminisme");
        for _ in 0..20 {
            assert_eq!(select_next(&req).expect("répétition"), first);
        }
        let mut seeded = config;
        seeded.random_seed = Some(42);
        let seeded_req = request(seeded, entries, Some(1));
        let run_a = select_next(&seeded_req).expect("graine A");
        let run_b = select_next(&seeded_req).expect("graine B");
        assert_eq!(run_a, run_b);
        assert_eq!(run_a.request_id, seeded_req.request_id);
    }

    #[test]
    fn plan_auto_table_rules_and_bar_quantization() {
        let from_entry = full_entry(1, 128.0, "8A", 60, 180.0, "A");
        let to_entry = full_entry(2, 128.0, "9A", 60, 180.0, "B");
        let from_info = info(Some(128.0), Some(grid(128.0)), Some(180.0));
        let to_info = info(Some(128.0), Some(grid(128.0)), Some(180.0));
        let mut config = AutoDjConfig::default();

        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::TempoMatch);
        approx64(plan.duration_seconds, 5.625, 1e-6);
        approx64(plan.exit_seconds, 173.4375, 1e-6);
        approx64(plan.entry_seconds, 0.0, 1e-6);
        assert!(plan.requires_sync);
        assert!(plan.use_bass_swap);
        approx(plan.tempo_ratio, 1.0, 1e-6);
        approx(plan.semitones, 0.0, 1e-6);
        assert!(matches!(
            plan.reason,
            TransitionReason::AutoTempoMatch { .. }
        ));

        config.quantize_fade_to_bars = false;
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 0.0);
        approx64(plan.duration_seconds, 6.0, 1e-6);
        config.quantize_fade_to_bars = true;

        let missing_grid = info(Some(128.0), None, Some(180.0));
        let plan = plan_transition(
            &config,
            &from_entry,
            &from_info,
            &to_entry,
            &missing_grid,
            0.0,
        );
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoFade {
                detail: FadeReason::MissingAnalysis
            }
        );
        assert!(!plan.requires_sync);
        assert!(plan.use_bass_swap);

        let far_entry = full_entry(3, 200.0, "8A", 60, 180.0, "C");
        let far_info = info(Some(200.0), Some(grid(200.0)), Some(180.0));
        let plan = plan_transition(&config, &from_entry, &from_info, &far_entry, &far_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoFade {
                detail: FadeReason::ExcessiveTempoDelta
            }
        );
        approx(plan.semitones, 0.0, 1e-6);
        approx(plan.tempo_ratio, 1.0, 1e-6);

        let calm_from = full_entry(4, 128.0, "8A", 20, 180.0, "D");
        let calm_to = full_entry(5, 128.0, "9A", 20, 180.0, "E");
        let plan = plan_transition(&config, &calm_from, &from_info, &calm_to, &to_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoFade {
                detail: FadeReason::Calm
            }
        );
        approx64(plan.duration_seconds, 9.375, 1e-6);
        assert!(plan.use_bass_swap);

        let high_from = full_entry(6, 128.0, "8A", 80, 180.0, "F");
        let high_to = full_entry(7, 128.0, "9A", 80, 180.0, "G");
        let plan = plan_transition(&config, &high_from, &from_info, &high_to, &to_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::TempoMatch);
        approx64(plan.duration_seconds, 3.75, 1e-6);

        config.quantize_fade_to_bars = false;
        let short_from = full_entry(8, 128.0, "8A", 50, 12.0, "H");
        let short_to = full_entry(9, 128.0, "9A", 50, 12.0, "I");
        let short_from_info = info(Some(128.0), Some(grid(128.0)), Some(12.0));
        let short_to_info = info(Some(128.0), Some(grid(128.0)), Some(12.0));
        let plan = plan_transition(
            &config,
            &short_from,
            &short_from_info,
            &short_to,
            &short_to_info,
            0.0,
        );
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoFade {
                detail: FadeReason::ShortTrack
            }
        );
        approx64(plan.duration_seconds, 3.0, 1e-6);

        let tight_from = full_entry(10, 128.0, "8A", 50, 16.0, "J");
        let tight_to = full_entry(11, 128.0, "9A", 50, 16.0, "K");
        let tight_from_info = info(Some(128.0), Some(grid(128.0)), Some(16.0));
        let tight_to_info = info(Some(128.0), Some(grid(128.0)), Some(16.0));
        let plan = plan_transition(
            &config,
            &tight_from,
            &tight_from_info,
            &tight_to,
            &tight_to_info,
            0.0,
        );
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoFade {
                detail: FadeReason::TightDuration
            }
        );
        approx64(plan.duration_seconds, 3.0, 1e-6);

        let tiny_from = full_entry(12, 128.0, "8A", 50, 6.0, "L");
        let tiny_from_info = info(Some(128.0), Some(grid(128.0)), Some(6.0));
        let plan = plan_transition(
            &config,
            &tiny_from,
            &tiny_from_info,
            &to_entry,
            &to_info,
            0.0,
        );
        assert_eq!(plan.mode, TransitionMode::Cut);
        approx64(plan.duration_seconds, 0.0, 1e-9);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoCut {
                detail: CutReason::VeryShortTrack
            }
        );
        assert!(!plan.use_bass_swap);

        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 174.0);
        assert_eq!(plan.mode, TransitionMode::Cut);
        assert_eq!(
            plan.reason,
            TransitionReason::AutoCut {
                detail: CutReason::NearTrackEnd
            }
        );

        let short_fade =
            plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 172.0);
        assert_eq!(short_fade.mode, TransitionMode::Cut);
        assert_eq!(
            short_fade.reason,
            TransitionReason::AutoCut {
                detail: CutReason::NearTrackEnd
            }
        );
    }

    #[test]
    fn plan_fixed_policies_and_tempo_match_degradation() {
        let from_entry = full_entry(1, 120.0, "8A", 50, 180.0, "A");
        let to_entry = full_entry(2, 125.0, "9A", 50, 180.0, "B");
        let from_info = info(Some(120.0), Some(grid(120.0)), Some(180.0));
        let to_info = info(Some(125.0), Some(grid(125.0)), Some(180.0));
        let mut config = AutoDjConfig::default();
        config.quantize_fade_to_bars = false;
        config.fade_seconds = 5.0;

        config.transition_policy = TransitionPolicy::Fixed(TransitionMode::Cut);
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::Cut);
        assert_eq!(plan.reason, TransitionReason::Fixed(TransitionMode::Cut));
        assert_eq!(plan.duration_seconds, 0.0);
        assert!(!plan.requires_sync);

        config.transition_policy = TransitionPolicy::Fixed(TransitionMode::Fade);
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert_eq!(plan.reason, TransitionReason::Fixed(TransitionMode::Fade));
        approx64(plan.duration_seconds, 5.0, 1e-6);
        assert!(!plan.requires_sync);

        config.transition_policy = TransitionPolicy::Fixed(TransitionMode::TempoMatch);
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::TempoMatch);
        assert_eq!(
            plan.reason,
            TransitionReason::Fixed(TransitionMode::TempoMatch)
        );
        assert!(plan.requires_sync);
        let expected_semitones = 12.0 * (120.0_f32 / 125.0_f32).log2();
        approx(plan.semitones, expected_semitones, 1e-5);
        approx(plan.tempo_ratio, 120.0 / 125.0, 1e-6);

        let no_bpm = info(None, None, Some(180.0));
        let no_bpm_entry = full_entry(3, 0.0, "8A", 50, 180.0, "C");
        let plan = plan_transition(
            &config,
            &from_entry,
            &from_info,
            &no_bpm_entry,
            &no_bpm,
            0.0,
        );
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert!(matches!(
            &plan.reason,
            TransitionReason::DegradedFromTempoMatch { cause } if cause.contains("BPM")
        ));
        assert!(!plan.requires_sync);

        let far_entry = full_entry(4, 200.0, "8A", 50, 180.0, "D");
        let far_info = info(Some(200.0), Some(grid(200.0)), Some(180.0));
        let plan = plan_transition(&config, &from_entry, &from_info, &far_entry, &far_info, 0.0);
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert!(matches!(
            &plan.reason,
            TransitionReason::DegradedFromTempoMatch { cause } if cause.contains("max_semitones")
        ));

        let calm_from = full_entry(5, 120.0, "8A", 20, 180.0, "E");
        let calm_to = full_entry(6, 0.0, "8A", 20, 180.0, "F");
        let calm_info = info(Some(120.0), Some(grid(120.0)), Some(180.0));
        let calm_no_bpm = info(None, None, Some(180.0));
        let plan = plan_transition(&config, &calm_from, &calm_info, &calm_to, &calm_no_bpm, 0.0);
        approx64(plan.duration_seconds, 7.5, 1e-6);
    }

    #[test]
    fn plan_entry_exit_hot_cues_beatgrid_snap_and_max_track() {
        let mut config = AutoDjConfig::default();
        config.transition_policy = TransitionPolicy::Fixed(TransitionMode::Fade);
        config.quantize_fade_to_bars = false;
        config.fade_seconds = 4.0;

        let from_entry = full_entry(1, 120.0, "8A", 50, 200.0, "A");
        let to_entry = full_entry(2, 120.0, "9A", 50, 180.0, "B");
        let mut from_info = info(None, None, Some(200.0));
        named_cue(&mut from_info.hot_cues, 0, 150.0, "Outro long");
        let mut to_info = info(None, None, Some(180.0));
        named_cue(&mut to_info.hot_cues, 1, 8.0, "Intro Mix");
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &to_info, 0.0);
        approx64(plan.exit_seconds, 150.0, 1e-6);
        approx64(plan.entry_seconds, 8.0, 1e-6);
        assert!(!plan.use_bass_swap);

        let grid_info = info(None, Some(BeatGrid::new(2.0, 120.0).unwrap()), Some(180.0));
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &grid_info, 0.0);
        approx64(plan.entry_seconds, 2.0, 1e-6);

        let late_info = info(None, Some(BeatGrid::new(20.0, 120.0).unwrap()), Some(180.0));
        let plan = plan_transition(&config, &from_entry, &from_info, &to_entry, &late_info, 0.0);
        approx64(plan.entry_seconds, 0.0, 1e-6);

        let short_to = full_entry(3, 120.0, "9A", 50, 10.0, "C");
        let mut short_info = info(None, None, Some(10.0));
        named_cue(&mut short_info.hot_cues, 0, 5.0, "Intro");
        let plan = plan_transition(
            &config,
            &from_entry,
            &from_info,
            &short_to,
            &short_info,
            0.0,
        );
        approx64(plan.entry_seconds, 4.0, 1e-6);

        let offset_grid = BeatGrid::new(0.25, 120.0).unwrap();
        let snap_from_info = info(Some(120.0), Some(offset_grid), Some(100.0));
        let snap_from_entry = full_entry(4, 120.0, "8A", 50, 100.0, "D");
        let to_simple = info(Some(120.0), Some(grid(120.0)), Some(180.0));
        let plan = plan_transition(
            &config,
            &snap_from_entry,
            &snap_from_info,
            &to_entry,
            &to_simple,
            0.0,
        );
        approx64(plan.exit_seconds, 95.25, 1e-6);

        let mut capped = config.clone();
        capped.max_track_seconds = Some(360.0);
        let long_entry = full_entry(5, 120.0, "8A", 50, 600.0, "E");
        let long_info = info(Some(120.0), None, Some(600.0));
        let plan = plan_transition(&capped, &long_entry, &long_info, &to_entry, &to_info, 0.0);
        approx64(plan.exit_seconds, 356.0, 1e-6);
    }

    #[test]
    fn ramps_smoothstep_and_bass_swap_endpoints() {
        approx(smoothstep(0.0), 0.0, 1e-7);
        approx(smoothstep(1.0), 1.0, 1e-7);
        approx(smoothstep(0.5), 0.5, 1e-7);
        let mut previous = 0.0;
        for step in 0..=100 {
            let p = step as f32 / 100.0;
            let expected = p * p * (3.0 - 2.0 * p);
            approx(smoothstep(p), expected, 1e-6);
            assert!(smoothstep(p) >= previous - 1e-6);
            previous = smoothstep(p);
        }
        approx(ramp_progress(100, 50, 100), 0.5, 1e-6);
        approx(ramp_progress(200, 50, 100), 1.0, 1e-6);
        approx(ramp_progress(100, 0, 0), 1.0, 1e-6);

        let (from_db, to_db) = bass_swap_levels(0.0);
        assert_eq!(from_db, 0.0);
        assert_eq!(to_db, -60.0);
        let (from_db, to_db) = bass_swap_levels(0.49);
        assert_eq!(from_db, 0.0);
        assert_eq!(to_db, -60.0);
        let (from_db, to_db) = bass_swap_levels(0.75);
        approx(from_db, -30.0, 1e-4);
        approx(to_db, -30.0, 1e-4);
        let (from_db, to_db) = bass_swap_levels(1.0);
        assert_eq!(to_db, 0.0);
        approx(from_db, -60.0, 1e-4);
    }

    struct Rig {
        machine: AutoDjMachine,
        obs: PlaybackObservation,
        notices: Vec<AutoDjNotice>,
        history: Vec<(i64, usize)>,
        requests: Vec<SelectionRequest>,
        loads: Vec<(usize, i64, f64, bool)>,
        now_ms: u64,
    }

    impl Rig {
        fn new(config: AutoDjConfig, entries: Vec<QueueEntry>) -> Self {
            let queue = AutoDjQueue::from_entries(QueueSource::Queue(Vec::new()), entries);
            Self {
                machine: AutoDjMachine::new(config, queue),
                obs: PlaybackObservation::default(),
                notices: Vec::new(),
                history: Vec::new(),
                requests: Vec::new(),
                loads: Vec::new(),
                now_ms: 0,
            }
        }

        fn simple(config: AutoDjConfig, count: i64, duration: f64) -> Self {
            let entries = (1..=count)
                .map(|id| full_entry(id, 120.0, "8A", 50, duration, &format!("Artiste {id}")))
                .collect();
            Self::new(config, entries)
        }

        fn advance_playback(&mut self, now_ms: u64) {
            let delta = now_ms.saturating_sub(self.now_ms);
            if delta > 0 {
                let dt = delta as f64 / 1000.0;
                for deck in 0..2 {
                    if self.obs.playing[deck] {
                        let pitch = 2.0_f64.powf(f64::from(self.obs.pitch_semitones[deck]) / 12.0);
                        let rate = f64::from(self.obs.current_rate[deck]) * pitch;
                        let frames = (dt * f64::from(self.obs.sample_rate) * rate).round() as u64;
                        self.obs.audible_frames[deck] += frames;
                        self.obs.position_frames[deck] += frames;
                    }
                }
            }
            self.now_ms = now_ms;
            self.obs.now_ms = now_ms;
        }

        fn apply(&mut self, commands: &[AutoDjCommand]) {
            for command in commands {
                match command {
                    AutoDjCommand::Load {
                        deck,
                        track_id,
                        entry_seconds,
                        start_paused,
                        ..
                    } => {
                        self.loads
                            .push((*deck, *track_id, *entry_seconds, *start_paused));
                        self.obs.playing[*deck] = false;
                        let frames = (*entry_seconds * f64::from(self.obs.sample_rate)) as u64;
                        self.obs.audible_frames[*deck] = frames;
                        self.obs.position_frames[*deck] = frames;
                    }
                    AutoDjCommand::Play { deck } => self.obs.playing[*deck] = true,
                    AutoDjCommand::Pause { deck } | AutoDjCommand::Stop { deck } => {
                        self.obs.playing[*deck] = false;
                    }
                    AutoDjCommand::Seek { deck, frames } => {
                        self.obs.audible_frames[*deck] = *frames;
                        self.obs.position_frames[*deck] = *frames;
                    }
                    AutoDjCommand::SetCrossfader(value) => self.obs.crossfader = *value,
                    AutoDjCommand::SetCurve(curve) => self.obs.curve = *curve,
                    AutoDjCommand::SetDeckVolume { deck, volume } => {
                        self.obs.deck_volumes[*deck] = *volume;
                    }
                    AutoDjCommand::SetEqLowDb { deck, db } => self.obs.eq_low_db[*deck] = *db,
                    AutoDjCommand::SetPitchSemitones { deck, semitones } => {
                        self.obs.pitch_semitones[*deck] = *semitones;
                    }
                    AutoDjCommand::SetSyncMode { sync, master } => {
                        self.obs.sync = *sync;
                        self.obs.sync_master = *master;
                    }
                    AutoDjCommand::RestoreManual(saved) => {
                        self.obs.crossfader = saved.crossfader;
                        self.obs.curve = saved.curve;
                        self.obs.deck_volumes = saved.deck_volumes;
                        self.obs.eq_low_db = saved.eq_low_db;
                        self.obs.pitch_semitones = saved.pitch_semitones;
                        self.obs.sync = saved.sync;
                        self.obs.sync_master = saved.sync_master;
                    }
                    AutoDjCommand::RecordHistory { track_id, deck } => {
                        self.history.push((*track_id, *deck));
                    }
                    AutoDjCommand::RequestSelection(request) => {
                        self.requests.push(request.clone());
                    }
                    AutoDjCommand::Notify(notice) => self.notices.push(notice.clone()),
                    AutoDjCommand::EmergencyFade { .. } => {}
                }
            }
        }

        fn step_inner(&mut self, event: AutoDjEvent, now_ms: u64) -> Vec<AutoDjCommand> {
            self.now_ms = now_ms;
            self.obs.now_ms = now_ms;
            let commands = self.machine.step(event, now_ms);
            self.apply(&commands);
            commands
        }

        fn event(&mut self, event: AutoDjEvent, now_ms: u64) -> Vec<AutoDjCommand> {
            self.advance_playback(now_ms);
            self.step_inner(event, now_ms)
        }

        fn tick(&mut self, now_ms: u64) -> Vec<AutoDjCommand> {
            self.advance_playback(now_ms);
            let observation = self.obs;
            self.step_inner(AutoDjEvent::PlaybackTick(observation), now_ms)
        }

        fn run_ticks(&mut self, duration_ms: u64) -> Vec<AutoDjCommand> {
            let end = self.now_ms + duration_ms;
            let mut all = Vec::new();
            while self.now_ms < end {
                let next = (self.now_ms + 16).min(end);
                all.extend(self.tick(next));
            }
            all
        }

        fn start(&mut self, now_ms: u64) -> Vec<AutoDjCommand> {
            self.tick(now_ms);
            self.event(AutoDjEvent::Start, now_ms)
        }

        fn ready_pending(&mut self, now_ms: u64) -> Vec<AutoDjCommand> {
            let pending = self
                .machine
                .pending_load
                .clone()
                .expect("chargement en attente");
            self.event(
                AutoDjEvent::TrackReady {
                    deck: pending.deck,
                    track_id: pending.entry.track_id,
                },
                now_ms,
            )
        }

        fn details_pending(
            &mut self,
            now_ms: u64,
            bpm: Option<f32>,
            beatgrid: Option<BeatGrid>,
            hot_cues: HotCueBank,
        ) -> Vec<AutoDjCommand> {
            let (deck, track_id) = if let Some(pending) = &self.machine.pending_load {
                (pending.deck, pending.entry.track_id)
            } else if let Some(prepared) = &self.machine.prepared {
                (prepared.deck, prepared.entry.track_id)
            } else {
                panic!("piste en attente de détails");
            };
            self.event(
                AutoDjEvent::DeckDetailsReady {
                    deck,
                    track_id,
                    bpm,
                    beatgrid,
                    hot_cues,
                },
                now_ms,
            )
        }

        fn answer_selection(&mut self, now_ms: u64) -> Vec<AutoDjCommand> {
            let request = self.requests.last().cloned().expect("requête de sélection");
            match select_next(&request) {
                Ok(selection) => self.event(AutoDjEvent::SelectionReady(selection), now_ms),
                Err(_) => self.event(AutoDjEvent::SelectionExhausted, now_ms),
            }
        }

        fn prepare_initial(&mut self, now_ms: u64) {
            self.start(now_ms);
            self.ready_pending(now_ms);
        }

        fn set_now_position(&mut self, seconds: f64) {
            let deck = self
                .machine
                .now_playing
                .as_ref()
                .expect("morceau courant")
                .deck;
            let frames = (seconds * f64::from(self.obs.sample_rate)).round() as u64;
            self.obs.audible_frames[deck] = frames;
            self.obs.position_frames[deck] = frames;
        }

        fn fast_fade_config() -> AutoDjConfig {
            AutoDjConfig {
                transition_policy: TransitionPolicy::Fixed(TransitionMode::Fade),
                fade_seconds: 1.0,
                quantize_fade_to_bars: false,
                bass_swap: false,
                tail_guard_seconds: 0.5,
                ..AutoDjConfig::default()
            }
        }

        fn tempo_config() -> AutoDjConfig {
            AutoDjConfig {
                transition_policy: TransitionPolicy::Fixed(TransitionMode::TempoMatch),
                fade_seconds: 1.0,
                quantize_fade_to_bars: false,
                bass_swap: false,
                tail_guard_seconds: 0.5,
                tempo_ramp_ms: 400,
                analysis_wait_ms: 500,
                ..AutoDjConfig::default()
            }
        }
    }

    #[test]
    fn start_rejects_empty_queue_missing_output_and_unreadable_entries() {
        let mut empty = Rig::new(AutoDjConfig::default(), Vec::new());
        let cmds = empty.start(0);
        assert_eq!(empty.machine.phase, AutoDjPhase::Error);
        assert_eq!(empty.machine.last_error, Some(AutoDjError::QueueEmpty));
        assert!(matches!(
            cmds.as_slice(),
            [AutoDjCommand::Notify(AutoDjNotice::StartRejected(_))]
        ));

        let mut no_output = Rig::simple(AutoDjConfig::default(), 1, 20.0);
        no_output.obs.output_active = false;
        let cmds = no_output.start(0);
        assert_eq!(no_output.machine.phase, AutoDjPhase::Error);
        assert_eq!(
            no_output.machine.last_error,
            Some(AutoDjError::OutputUnavailable)
        );
        assert!(matches!(
            cmds.first(),
            Some(AutoDjCommand::Notify(AutoDjNotice::StartRejected(_)))
        ));

        let mut entries = vec![entry(1, None, None, None, None)];
        entries[0].path.clear();
        let mut unreadable = Rig::new(AutoDjConfig::default(), entries);
        let cmds = unreadable.start(0);
        assert_eq!(unreadable.machine.phase, AutoDjPhase::Error);
        assert_eq!(
            unreadable.machine.last_error,
            Some(AutoDjError::NoReadableTrack)
        );
        assert!(matches!(
            cmds.first(),
            Some(AutoDjCommand::Notify(AutoDjNotice::StartRejected(_)))
        ));
    }

    #[test]
    fn full_flow_fades_to_next_then_outro_to_idle() {
        let mut rig = Rig::new(
            Rig::fast_fade_config(),
            vec![
                full_entry(1, 120.0, "8A", 50, 30.0, "A"),
                full_entry(2, 120.0, "8A", 50, 30.0, "B"),
            ],
        );
        let cmds = rig.start(0);
        assert_eq!(rig.machine.phase, AutoDjPhase::Preparing);
        assert!(matches!(
            cmds.as_slice(),
            [
                AutoDjCommand::Load {
                    deck: 0,
                    track_id: 1,
                    start_paused: true,
                    ..
                },
                AutoDjCommand::Notify(AutoDjNotice::Started)
            ]
        ));

        let cmds = rig.ready_pending(0);
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
        assert!(matches!(
            cmds.as_slice(),
            [
                AutoDjCommand::SetCurve(_),
                AutoDjCommand::SetSyncMode { .. },
                AutoDjCommand::SetCrossfader(0.0),
                AutoDjCommand::SetDeckVolume {
                    deck: 0,
                    volume: 1.0
                },
                AutoDjCommand::SetEqLowDb { deck: 0, db: 0.0 },
                AutoDjCommand::SetPitchSemitones {
                    deck: 0,
                    semitones: 0.0
                },
                AutoDjCommand::Play { deck: 0 },
                AutoDjCommand::RecordHistory {
                    track_id: 1,
                    deck: 0
                },
                AutoDjCommand::Notify(AutoDjNotice::TrackLoaded { .. }),
                AutoDjCommand::RequestSelection(_),
            ]
        ));
        assert_eq!(rig.history, vec![(1, 0)]);

        rig.answer_selection(16);
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
        assert!(matches!(rig.loads.last(), Some((1, 2, _, true))));
        rig.ready_pending(32);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        let plan = rig.machine.prepared_plan.clone().expect("plan préparé");
        assert_eq!(plan.mode, TransitionMode::Fade);
        approx64(plan.exit_seconds, 28.5, 1e-6);
        let due = transition_due_seconds(&plan, 400).unwrap();
        assert!(rig.machine.ms_until_transition().is_some());

        rig.set_now_position(due - 0.1);
        rig.tick(rig.now_ms + 16);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        rig.set_now_position(due + 0.01);
        let cmds = rig.tick(rig.now_ms + 16);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionStarted {
                mode: TransitionMode::Fade,
                ..
            })
        )));
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::RecordHistory {
                track_id: 2,
                deck: 1
            }
        )));
        assert!(rig.machine.ms_until_transition().is_none());

        let cmds = rig.run_ticks(1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
        let now = rig.machine.now_playing.as_ref().expect("morceau suivant");
        assert_eq!(now.deck, 1);
        assert_eq!(now.entry.track_id, 2);
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Stop { deck: 0 })));
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionCompleted)
        )));
        assert_eq!(rig.machine.stats().transitions_completed, 1);

        let cmds = rig.answer_selection(rig.now_ms);
        assert!(cmds.is_empty());
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        assert!(rig.machine.finish_after_current);

        let exit = rig.machine.finish_outro_exit_seconds().unwrap();
        let start_secs = exit - rig.machine.config.fade_seconds.min(8.0);
        rig.set_now_position(start_secs + 0.01);
        rig.tick(rig.now_ms + 16);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        assert!(rig.machine.outro.is_some());
        let cmds = rig.run_ticks(1200);
        assert_eq!(rig.machine.phase, AutoDjPhase::Idle);
        assert!(rig.machine.now_playing.is_none());
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::RestoreManual(_))));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Stopped))));
        assert!(rig
            .machine
            .session
            .ended_ms
            .is_some_and(|ended| ended <= rig.now_ms));
    }

    #[test]
    fn takeover_restores_manual_state_and_emits_nothing_afterwards() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.obs.crossfader = 0.25;
        rig.obs.curve = CrossfaderCurve::Scratch;
        rig.obs.deck_volumes = [0.8, 0.5];
        rig.obs.eq_low_db = [-2.0, 1.0];
        rig.obs.pitch_semitones = [0.3, -0.2];
        rig.obs.sync = [true, false];
        rig.obs.sync_master = 1;
        rig.tick(0);
        rig.event(AutoDjEvent::Start, 0);
        rig.ready_pending(0);
        let cmds = rig.event(AutoDjEvent::UserTakeover, 500);
        assert_eq!(rig.machine.phase, AutoDjPhase::Takeover);
        assert!(matches!(
            cmds.as_slice(),
            [
                AutoDjCommand::RestoreManual(_),
                AutoDjCommand::Notify(AutoDjNotice::Takeover)
            ]
        ));
        assert_eq!(rig.obs.crossfader, 0.25);
        assert_eq!(rig.obs.curve, CrossfaderCurve::Scratch);
        assert_eq!(rig.obs.deck_volumes, [0.8, 0.5]);
        assert_eq!(rig.obs.pitch_semitones, [0.3, -0.2]);
        assert_eq!(rig.machine.stats().takeovers, 1);
        for _ in 0..60 {
            let cmds = rig.tick(rig.now_ms + 16);
            assert!(cmds.is_empty(), "commande après takeover : {cmds:?}");
        }
        assert_eq!(rig.machine.phase, AutoDjPhase::Takeover);
        let cmds = rig.event(AutoDjEvent::Stop, rig.now_ms + 16);
        assert_eq!(rig.machine.phase, AutoDjPhase::Idle);
        assert!(matches!(
            cmds.as_slice(),
            [AutoDjCommand::Notify(AutoDjNotice::Stopped)]
        ));
    }

    #[test]
    fn implicit_takeover_triggers_on_manual_controls_above_threshold() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        rig.obs.crossfader = 0.04;
        let cmds = rig.tick(100);
        assert_eq!(rig.machine.phase, AutoDjPhase::Takeover);
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Takeover))));

        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        rig.obs.pitch_semitones[0] = 0.25;
        rig.tick(100);
        assert_eq!(rig.machine.phase, AutoDjPhase::Takeover);

        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.machine.config.implicit_takeover_on_manual = false;
        rig.prepare_initial(0);
        rig.obs.crossfader = 0.2;
        rig.tick(100);
        assert_ne!(rig.machine.phase, AutoDjPhase::Takeover);
    }

    #[test]
    fn pause_resume_shifts_session_and_timers() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        let started_ms = rig.machine.now_playing.as_ref().unwrap().started_ms;
        let exit_before = rig.machine.prepared_plan.as_ref().unwrap().exit_seconds;
        let cmds = rig.event(AutoDjEvent::UserPause, 1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Paused);
        assert!(matches!(
            cmds.as_slice(),
            [
                AutoDjCommand::Pause { deck: 0 },
                AutoDjCommand::Pause { deck: 1 },
                AutoDjCommand::Notify(AutoDjNotice::Paused)
            ]
        ));
        assert!(!rig.obs.playing[0] && !rig.obs.playing[1]);
        let cmds = rig.tick(3000);
        assert!(cmds.is_empty());
        let cmds = rig.event(AutoDjEvent::UserResume, 4000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        assert_eq!(rig.machine.session.paused_ms, 3000);
        assert_eq!(
            rig.machine.now_playing.as_ref().unwrap().started_ms,
            started_ms + 3000
        );
        assert_eq!(
            rig.machine.prepared_plan.as_ref().unwrap().exit_seconds,
            exit_before
        );
        assert!(cmds.contains(&AutoDjCommand::Play { deck: 0 }));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Resumed))));
        assert_eq!(rig.machine.session.elapsed_ms(4000), 1000);

        let mut paused_initial = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        paused_initial.start(0);
        paused_initial.event(AutoDjEvent::UserPause, 100);
        assert_eq!(paused_initial.machine.phase, AutoDjPhase::Paused);
        let cmds = paused_initial.ready_pending(200);
        assert_eq!(paused_initial.machine.phase, AutoDjPhase::Paused);
        assert!(cmds.contains(&AutoDjCommand::Pause { deck: 0 }));
        assert!(paused_initial.machine.now_playing.is_some());
        let cmds = paused_initial.event(AutoDjEvent::UserResume, 500);
        assert_eq!(paused_initial.machine.phase, AutoDjPhase::LoadingNext);
        assert!(cmds.contains(&AutoDjCommand::Play { deck: 0 }));
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::RecordHistory {
                track_id: 1,
                deck: 0
            }
        )));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::RequestSelection(_))));
    }

    #[test]
    fn stop_runs_outro_and_restores_manual_state() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.obs.deck_volumes = [0.9, 0.7];
        rig.obs.crossfader = 0.0;
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        let cmds = rig.event(AutoDjEvent::Stop, 500);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        assert!(rig.machine.outro.is_some());
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 1 }));
        assert!(cmds.contains(&AutoDjCommand::SetCrossfader(0.0)));
        assert!(cmds.contains(&AutoDjCommand::SetDeckVolume {
            deck: 0,
            volume: 1.0
        }));
        let cmds = rig.run_ticks(1100);
        assert_eq!(rig.machine.phase, AutoDjPhase::Idle);
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 0 }));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Stopped))));
        assert_eq!(rig.obs.deck_volumes, [0.9, 0.7]);
        assert_eq!(rig.obs.crossfader, 0.0);
        assert_eq!(rig.obs.curve, CrossfaderCurve::Smooth);

        let mut error_rig = Rig::simple(AutoDjConfig::default(), 1, 20.0);
        error_rig.start(0);
        error_rig.event(
            AutoDjEvent::LoadFailed {
                deck: 0,
                track_id: 1,
                error: "x".into(),
            },
            10,
        );
        assert_eq!(error_rig.machine.phase, AutoDjPhase::Error);
        let cmds = error_rig.event(AutoDjEvent::Stop, 20);
        assert_eq!(error_rig.machine.phase, AutoDjPhase::Idle);
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 0 }));
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 1 }));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::RestoreManual(_))));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Stopped))));
    }

    #[test]
    fn emergency_fade_ramps_to_silence_and_restores_manual() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.obs.deck_volumes = [1.0, 0.8];
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        let cmds = rig.event(AutoDjEvent::EmergencyFade, 1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        assert!(cmds.contains(&AutoDjCommand::EmergencyFade { duration_ms: 1500 }));
        assert!(cmds.contains(&AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0
        }));
        assert!(rig
            .notices
            .iter()
            .any(|notice| matches!(notice, AutoDjNotice::EmergencyFade)));
        let cmds = rig.tick(1000 + 750);
        assert!(cmds.contains(&AutoDjCommand::SetDeckVolume {
            deck: 0,
            volume: 0.5
        }));
        approx(rig.obs.deck_volumes[0], 0.5, 1e-4);
        approx(rig.obs.deck_volumes[1], 0.4, 1e-4);
        let cmds = rig.tick(2500);
        assert_eq!(rig.machine.phase, AutoDjPhase::Idle);
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 0 }));
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 1 }));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::RestoreManual(_))));
        approx(rig.obs.deck_volumes[0], 1.0, 1e-6);
        approx(rig.obs.deck_volumes[1], 0.8, 1e-6);
        assert_eq!(rig.machine.stats().emergency_fades, 1);
        let cmds = rig.event(AutoDjEvent::EmergencyFade, 2516);
        assert!(cmds.is_empty());
    }

    #[test]
    fn initial_load_failures_skip_error_and_retry() {
        let mut config = Rig::fast_fade_config();
        config.max_load_attempts = 2;
        let mut rig = Rig::simple(config, 2, 30.0);
        rig.start(0);
        let cmds = rig.event(
            AutoDjEvent::LoadFailed {
                deck: 0,
                track_id: 1,
                error: "illisible".into(),
            },
            16,
        );
        assert!(rig.machine.unreadable.contains(&1));
        assert_eq!(rig.machine.load_failures, 1);
        assert!(rig
            .machine
            .pending_load
            .as_ref()
            .is_some_and(|pending| pending.entry.track_id == 2));
        assert!(matches!(
            cmds.first(),
            Some(AutoDjCommand::Notify(AutoDjNotice::TrackSkipped {
                track_id: 1,
                ..
            }))
        ));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Load { track_id: 2, .. })));
        let cmds = rig.event(
            AutoDjEvent::LoadFailed {
                deck: 0,
                track_id: 2,
                error: "illisible".into(),
            },
            32,
        );
        assert_eq!(rig.machine.phase, AutoDjPhase::Error);
        assert_eq!(rig.machine.last_error, Some(AutoDjError::NoReadableTrack));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Error(_)))));
        let cmds = rig.event(AutoDjEvent::Retry, 48);
        assert_eq!(rig.machine.phase, AutoDjPhase::Preparing);
        assert!(rig.machine.unreadable.is_empty());
        assert_eq!(rig.machine.load_failures, 0);
        assert!(matches!(
            cmds.as_slice(),
            [AutoDjCommand::Load {
                deck: 0,
                track_id: 1,
                ..
            }]
        ));
    }

    #[test]
    fn preload_failures_end_in_error_after_outro() {
        let mut config = Rig::fast_fade_config();
        config.max_load_attempts = 2;
        let mut rig = Rig::simple(config, 3, 30.0);
        rig.prepare_initial(0);
        rig.answer_selection(16);
        let pending = rig.machine.pending_load.clone().unwrap();
        rig.event(
            AutoDjEvent::LoadFailed {
                deck: pending.deck,
                track_id: pending.entry.track_id,
                error: "illisible".into(),
            },
            32,
        );
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
        assert!(rig.requests.len() >= 2);
        let next_request = rig.requests.last().unwrap().clone();
        let selection = select_next(&next_request).expect("troisième piste");
        rig.event(AutoDjEvent::SelectionReady(selection), 48);
        let pending = rig.machine.pending_load.clone().unwrap();
        let cmds = rig.event(
            AutoDjEvent::LoadFailed {
                deck: pending.deck,
                track_id: pending.entry.track_id,
                error: "illisible".into(),
            },
            64,
        );
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        assert!(rig.machine.finish_after_current);
        assert_eq!(
            rig.machine.error_after_outro,
            Some(AutoDjError::NoReadableTrack)
        );
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Notify(AutoDjNotice::Error(_)))));
        rig.set_now_position(27.0);
        rig.run_ticks(2000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Error);
        assert_eq!(rig.machine.last_error, Some(AutoDjError::NoReadableTrack));
    }

    #[test]
    fn selection_failure_while_playing_ends_error_after_outro() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        rig.event(AutoDjEvent::SelectionFailed("boom".into()), 16);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        assert!(rig.machine.finish_after_current);
        assert_eq!(
            rig.machine.error_after_outro,
            Some(AutoDjError::Selection("boom".into()))
        );
        rig.set_now_position(27.6);
        rig.run_ticks(1200);
        assert_eq!(rig.machine.phase, AutoDjPhase::Error);
        assert_eq!(
            rig.machine.last_error,
            Some(AutoDjError::Selection("boom".into()))
        );
    }

    #[test]
    fn tempo_match_syncs_locks_fades_and_finalizes() {
        let mut rig = Rig::simple(Rig::tempo_config(), 3, 30.0);
        rig.start(0);
        rig.details_pending(0, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        rig.ready_pending(0);
        rig.answer_selection(16);
        rig.details_pending(16, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        rig.ready_pending(32);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        let plan = rig.machine.prepared_plan.clone().unwrap();
        assert_eq!(plan.mode, TransitionMode::TempoMatch);
        assert!(plan.requires_sync);
        let due = transition_due_seconds(&plan, rig.machine.config.tempo_ramp_ms).unwrap();
        rig.set_now_position(due + 0.01);
        let cmds = rig.tick(1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Syncing);
        assert!(rig
            .machine
            .transition
            .as_ref()
            .is_some_and(|transition| transition.phase == ActiveTransitionPhase::Syncing));
        assert!(cmds.contains(&AutoDjCommand::Play { deck: 1 }));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::Seek { deck: 1, .. })));
        assert!(rig.machine.ms_until_transition().is_none());
        let mut locked = false;
        let mut all = Vec::new();
        for _ in 0..100 {
            let cmds = rig.tick(rig.now_ms + 16);
            all.extend(cmds);
            if rig
                .machine
                .transition
                .as_ref()
                .is_some_and(|transition| transition.phase == ActiveTransitionPhase::Fading)
            {
                locked = true;
                break;
            }
        }
        assert!(
            locked,
            "phase non verrouillée : {:?}",
            rig.machine.last_phase_error
        );
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        assert!(all.iter().any(|command| matches!(
            command,
            AutoDjCommand::SetSyncMode {
                sync: [false, true],
                master: 1
            }
        )));
        let cmds = rig.run_ticks(1200);
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
        assert_eq!(rig.machine.now_playing.as_ref().unwrap().entry.track_id, 2);
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionCompleted)
        )));
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 0 }));
        assert!(rig.requests.len() >= 2);
    }

    #[test]
    fn sync_timeout_degrades_tempo_match_to_fade() {
        let mut config = Rig::tempo_config();
        config.tempo_ramp_ms = 400;
        config.sync_timeout_ms = 100;
        let mut rig = Rig::simple(config, 2, 30.0);
        rig.start(0);
        rig.details_pending(0, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        rig.ready_pending(0);
        rig.answer_selection(16);
        rig.details_pending(16, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        rig.ready_pending(32);
        let plan = rig.machine.prepared_plan.clone().unwrap();
        let due = transition_due_seconds(&plan, rig.machine.config.tempo_ramp_ms).unwrap();
        rig.set_now_position(due + 0.01);
        rig.tick(1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Syncing);
        let cmds = rig.tick(1150);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionDegraded(_))
        )));
        assert!(cmds.contains(&AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0
        }));
        let plan = rig.machine.prepared_plan.clone().unwrap();
        assert_eq!(plan.mode, TransitionMode::Fade);
        assert!(!plan.requires_sync);
        assert!(matches!(
            plan.reason,
            TransitionReason::DegradedFromTempoMatch { .. }
        ));
    }

    #[test]
    fn abort_on_entrant_underrun_ramps_back_and_repreloads() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 3, 30.0);
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        let plan = rig.machine.prepared_plan.clone().unwrap();
        let due = transition_due_seconds(&plan, 400).unwrap();
        rig.set_now_position(due + 0.01);
        rig.tick(1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        let cmds = rig.tick(1200);
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::SetCrossfader(_))));
        rig.obs.deck_underruns[1] += 1;
        let cmds = rig.tick(1320);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        assert!(rig.machine.abort.is_some());
        assert_eq!(
            rig.machine.transition.as_ref().unwrap().phase,
            ActiveTransitionPhase::Aborting
        );
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionAborted)
        )));
        assert!(cmds.contains(&AutoDjCommand::SetSyncMode {
            sync: [false, false],
            master: 0
        }));
        assert!(cmds.contains(&AutoDjCommand::SetPitchSemitones {
            deck: 1,
            semitones: 0.0
        }));
        rig.obs.deck_underruns[1] = 0;
        let cmds = rig.tick(1624);
        assert!(rig.machine.abort.is_none());
        assert!(rig.machine.transition.is_none());
        assert!(rig.machine.prepared.is_none());
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 1 }));
        assert!(cmds.contains(&AutoDjCommand::SetCrossfader(0.0)));
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::RequestSelection(_))));
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
    }

    #[test]
    fn stalled_entrant_during_syncing_is_aborted_and_cleaned() {
        let mut rig = Rig::simple(Rig::tempo_config(), 2, 30.0);
        rig.start(0);
        rig.details_pending(0, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        rig.ready_pending(0);
        rig.answer_selection(16);
        rig.details_pending(16, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        rig.ready_pending(32);
        let plan = rig.machine.prepared_plan.clone().unwrap();
        let due = transition_due_seconds(&plan, rig.machine.config.tempo_ramp_ms).unwrap();
        rig.set_now_position(due + 0.01);
        rig.tick(1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Syncing);
        rig.obs.playing[1] = false;
        let cmds = rig.tick(1320);
        assert_eq!(rig.machine.phase, AutoDjPhase::Playing);
        assert!(rig.machine.transition.is_none());
        assert!(rig.machine.prepared.is_none());
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 1 }));
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionAborted)
        )));
        rig.tick(1336);
        assert!(rig.requests.len() >= 2);
    }

    #[test]
    fn track_ended_with_prepared_track_cuts_immediately() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        rig.set_now_position(29.9);
        rig.obs.playing[0] = false;
        let cmds = rig.tick(1000);
        assert_eq!(rig.machine.phase, AutoDjPhase::Crossfading);
        let plan = rig.machine.prepared_plan.clone().unwrap();
        assert_eq!(plan.mode, TransitionMode::Cut);
        assert!(cmds.iter().any(|command| matches!(
            command,
            AutoDjCommand::Notify(AutoDjNotice::TransitionStarted {
                mode: TransitionMode::Cut,
                ..
            })
        )));
        let cmds = rig.tick(1016);
        assert_eq!(rig.machine.phase, AutoDjPhase::LoadingNext);
        assert_eq!(rig.machine.now_playing.as_ref().unwrap().entry.track_id, 2);
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 0 }));
    }

    #[test]
    fn queue_update_discards_preload_and_config_update_replans() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 3, 30.0);
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        assert!(rig.machine.prepared.is_some());
        let new_tracks: Vec<Track> = vec![
            full_entry(1, 120.0, "8A", 50, 30.0, "A").to_track(),
            full_entry(4, 120.0, "8A", 50, 30.0, "D").to_track(),
        ];
        let cmds = rig.event(AutoDjEvent::QueueUpdated(new_tracks), 48);
        assert!(cmds.contains(&AutoDjCommand::Stop { deck: 1 }));
        assert!(rig.machine.prepared.is_none());
        assert_eq!(rig.machine.queue.entries.len(), 2);
        assert_eq!(rig.machine.queue.entries[1].track_id, 4);
        assert!(cmds
            .iter()
            .any(|command| matches!(command, AutoDjCommand::RequestSelection(_))));

        rig.tick(64);
        rig.answer_selection(80);
        rig.ready_pending(96);
        assert_eq!(rig.machine.prepared.as_ref().unwrap().entry.track_id, 4);
        let before = rig.machine.prepared_plan.clone().unwrap();
        approx64(before.duration_seconds, 1.0, 1e-6);
        let mut config = rig.machine.config.clone();
        config.fade_seconds = 2.0;
        rig.event(AutoDjEvent::ConfigUpdated(config), 112);
        let after = rig.machine.prepared_plan.clone().unwrap();
        approx64(after.duration_seconds, 2.0, 1e-6);
    }

    #[test]
    fn details_update_prepared_plan_and_deadline_is_tracked() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        rig.answer_selection(16);
        rig.ready_pending(32);
        let deadline = rig.machine.prepared_analysis_deadline_ms;
        assert_eq!(
            deadline,
            Some(32 + u64::from(rig.machine.config.analysis_wait_ms))
        );
        let plan_before = rig.machine.prepared_plan.clone().unwrap();
        assert!(!plan_before.requires_sync);
        rig.details_pending(48, Some(128.0), Some(grid(128.0)), HotCueBank::new());
        let prepared = rig.machine.prepared.as_ref().unwrap();
        assert_eq!(prepared.info.effective_bpm(), Some(128.0));
        assert!(prepared.info.beatgrid.is_some());
        let plan_after = rig.machine.prepared_plan.clone().unwrap();
        assert_eq!(plan_after.mode, TransitionMode::Fade);
    }

    #[test]
    fn set_duration_target_journal_capacity_and_status() {
        let mut rig = Rig::simple(Rig::fast_fade_config(), 2, 30.0);
        rig.prepare_initial(0);
        let status = rig.machine.status();
        assert_eq!(status.phase, AutoDjPhase::LoadingNext);
        assert_eq!(status.current.as_ref().unwrap().track_id, 1);
        assert_eq!(status.queue_len, 2);
        assert!(status.ms_until_transition.is_none());

        rig.machine.config.set_duration_minutes = Some(1);
        rig.machine.session.started_ms = Some(0);
        rig.machine.check_set_duration(60_000);
        assert!(rig.machine.finish_after_current);

        for index in 0..(JOURNAL_CAPACITY + 5) {
            let mut cmds = Vec::new();
            rig.machine
                .notify(AutoDjNotice::Fallback { level: index as u8 }, &mut cmds);
            assert_eq!(cmds.len(), 1);
        }
        assert_eq!(rig.machine.journal().len(), JOURNAL_CAPACITY);
        assert!(matches!(
            rig.machine.journal().back(),
            Some(AutoDjNotice::Fallback { level }) if *level as usize == JOURNAL_CAPACITY + 4
        ));
    }

    #[test]
    fn machine_replay_is_deterministic() {
        fn scenario() -> (Vec<AutoDjCommand>, AutoDjPhase, AutoDjStatus) {
            let mut rig = Rig::simple(Rig::fast_fade_config(), 3, 30.0);
            let mut log = Vec::new();
            log.extend(rig.start(0));
            log.extend(rig.ready_pending(0));
            log.extend(rig.answer_selection(16));
            log.extend(rig.ready_pending(32));
            rig.set_now_position(27.6);
            log.extend(rig.run_ticks(1500));
            log.extend(rig.answer_selection(rig.now_ms));
            log.extend(rig.event(AutoDjEvent::UserPause, rig.now_ms + 16));
            log.extend(rig.event(AutoDjEvent::UserResume, rig.now_ms + 516));
            (log, rig.machine.phase.clone(), rig.machine.status())
        }
        let first = scenario();
        let second = scenario();
        assert_eq!(first.0, second.0);
        assert_eq!(first.1, second.1);
        assert_eq!(first.2, second.2);
    }
}
