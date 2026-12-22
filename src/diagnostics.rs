//! Télémétrie locale des xruns, underruns et latences connues du moteur audio.
//!
//! Tout est collecté hors du callback audio : le moteur publie des atomics
//! (aucune allocation, aucun lock, aucune I/O) et ce module les agrège côté UI.
//! Le journal circulaire est préalloué et ne conserve que les deltas de
//! compteurs, ce qui permet de vérifier une session club sans serveur ni réseau.

use crate::audio::engine::{EngineHandle, DECK_COUNT, MASTER_TAP_COUNT};
use crate::dsp::effects::{EffectKind, EFFECT_SLOTS};

/// Nombre d'événements conservés par le journal circulaire.
pub const JOURNAL_CAPACITY: usize = 64;

/// Compteur d'erreur suivi par le journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterKind {
    /// Xrun signalé par un callback de backend.
    Xrun,
    /// Underrun d'une platine (`0..DECK_COUNT`).
    DeckUnderrun(usize),
    /// Dépassement du ring cue.
    CueOverflow,
    /// Underrun de la sortie cue.
    CueUnderrun,
    /// Erreur de périphérique ou de callback.
    DeviceError,
    /// Blocs perdus par une prise master (`0..MASTER_TAP_COUNT`).
    MasterTapOverflow(usize),
}

/// Instantané des compteurs et latences connues, lu hors callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioSnapshot {
    /// Xruns signalés par les backends.
    pub xruns: u64,
    /// Underruns par platine.
    pub deck_underruns: [u64; DECK_COUNT],
    /// Platines réellement en lecture dans le callback.
    pub deck_playing: [bool; DECK_COUNT],
    /// Dépassements du ring cue.
    pub cue_overflows: u64,
    /// Underruns de la sortie cue.
    pub cue_underruns: u64,
    /// Erreurs de périphérique ou de callback.
    pub device_errors: u64,
    /// Blocs perdus par prise master.
    pub master_tap_overflows: [u64; MASTER_TAP_COUNT],
    /// Prises master branchées au moteur.
    pub master_tap_attached: usize,
    /// Prises master actives (alimentées).
    pub master_tap_active: usize,
    /// Emplacements d'effets de platine non bypass.
    pub deck_effect_slots_active: usize,
    /// Emplacements d'effets master non bypass.
    pub master_effect_slots_active: usize,
    /// Pads sampler actifs à la fin du dernier bloc.
    pub sampler_active_pads: usize,
    /// Un Loop Recorder capture actuellement.
    pub sampler_recording: bool,
    /// Taux d'échantillonnage du moteur.
    pub sample_rate: u32,
    /// Taille du dernier bloc rendu, en trames.
    pub buffer_frames: u32,
    /// Look-ahead du limiteur master, en trames.
    pub limiter_latency_frames: u32,
}

impl AudioSnapshot {
    /// Lit les atomics du moteur sans bloquer ni allouer.
    pub fn capture(handle: &EngineHandle) -> Self {
        let shared = handle.shared();
        let mut deck_effect_slots_active = 0;
        for deck in 0..DECK_COUNT {
            for slot in 0..EFFECT_SLOTS {
                if handle.deck_effect(deck, slot).0 != EffectKind::Bypass {
                    deck_effect_slots_active += 1;
                }
            }
        }
        let mut master_effect_slots_active = 0;
        for slot in 0..EFFECT_SLOTS {
            if handle.master_effect(slot).0 != EffectKind::Bypass {
                master_effect_slots_active += 1;
            }
        }
        let mut master_tap_attached = 0;
        let mut master_tap_active = 0;
        for index in 0..MASTER_TAP_COUNT {
            if handle.master_tap_attached(index) {
                master_tap_attached += 1;
            }
            if handle.master_tap_active(index) {
                master_tap_active += 1;
            }
        }
        Self {
            xruns: shared.xruns(),
            deck_underruns: std::array::from_fn(|deck| shared.deck_underruns(deck)),
            deck_playing: std::array::from_fn(|deck| shared.deck_playing(deck)),
            cue_overflows: shared.cue_overflows(),
            cue_underruns: shared.cue_underruns(),
            device_errors: shared.device_errors(),
            master_tap_overflows: std::array::from_fn(|index| shared.master_tap_overflows(index)),
            master_tap_attached,
            master_tap_active,
            deck_effect_slots_active,
            master_effect_slots_active,
            sampler_active_pads: shared.sampler_active_pads(),
            sampler_recording: handle.sampler_recording(),
            sample_rate: handle.sample_rate(),
            buffer_frames: shared.buffer_frames(),
            limiter_latency_frames: handle.limiter_latency_frames(),
        }
    }

    /// Somme de tous les compteurs d'erreur (indicateur de santé global).
    pub fn error_total(&self) -> u64 {
        let mut total = self.xruns;
        for count in self.deck_underruns {
            total = total.saturating_add(count);
        }
        total = total.saturating_add(self.cue_overflows);
        total = total.saturating_add(self.cue_underruns);
        total = total.saturating_add(self.device_errors);
        for count in self.master_tap_overflows {
            total = total.saturating_add(count);
        }
        total
    }

    /// Nombre de platines en lecture.
    pub fn playing_decks(&self) -> usize {
        self.deck_playing.iter().filter(|playing| **playing).count()
    }

    /// Latence du dernier bloc de sortie en millisecondes (`0` si inconnue).
    pub fn buffer_latency_ms(&self) -> f32 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.buffer_frames as f32 * 1_000.0 / self.sample_rate as f32
    }

    /// Look-ahead du limiteur en millisecondes (`0` si inconnue).
    pub fn limiter_latency_ms(&self) -> f32 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.limiter_latency_frames as f32 * 1_000.0 / self.sample_rate as f32
    }

    /// Latence interne connue (bloc + limiteur), hors pilote et périphérique.
    pub fn known_latency_ms(&self) -> f32 {
        self.buffer_latency_ms() + self.limiter_latency_ms()
    }
}

/// Événement de journal : un compteur a augmenté entre deux instantanés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticsEvent {
    /// Compteur concerné.
    pub kind: CounterKind,
    /// Valeur totale après l'augmentation.
    pub total: u64,
    /// Augmentation depuis l'instantané précédent.
    pub delta: u64,
    /// Taille du bloc au moment de l'observation.
    pub buffer_frames: u32,
    /// Taux d'échantillonnage au moment de l'observation.
    pub sample_rate: u32,
}

/// Journal circulaire préalloué des deltas de compteurs.
///
/// Le premier `observe` sert de référence et ne journalise rien. Les appels
/// suivants n'enregistrent que les compteurs qui ont augmenté ; l'horodatage
/// est laissé à l'appelant (UI), qui seul connaît son horloge.
#[derive(Debug)]
pub struct DiagnosticsMonitor {
    last: Option<AudioSnapshot>,
    journal: [Option<DiagnosticsEvent>; JOURNAL_CAPACITY],
    cursor: usize,
    len: usize,
}

impl DiagnosticsMonitor {
    /// Construit un journal vide, sans allocation.
    pub const fn new() -> Self {
        Self {
            last: None,
            journal: [None; JOURNAL_CAPACITY],
            cursor: 0,
            len: 0,
        }
    }

    /// Compare un instantané au précédent et journalise les compteurs accrus.
    ///
    /// Retourne le nombre d'événements ajoutés (`0` au premier appel).
    pub fn observe(&mut self, snapshot: AudioSnapshot) -> usize {
        let previous = self.last.replace(snapshot);
        let Some(previous) = previous else {
            return 0;
        };
        let mut recorded = 0;
        recorded += self.record(CounterKind::Xrun, snapshot.xruns, previous.xruns, &snapshot);
        for deck in 0..DECK_COUNT {
            recorded += self.record(
                CounterKind::DeckUnderrun(deck),
                snapshot.deck_underruns[deck],
                previous.deck_underruns[deck],
                &snapshot,
            );
        }
        recorded += self.record(
            CounterKind::CueOverflow,
            snapshot.cue_overflows,
            previous.cue_overflows,
            &snapshot,
        );
        recorded += self.record(
            CounterKind::CueUnderrun,
            snapshot.cue_underruns,
            previous.cue_underruns,
            &snapshot,
        );
        recorded += self.record(
            CounterKind::DeviceError,
            snapshot.device_errors,
            previous.device_errors,
            &snapshot,
        );
        for index in 0..MASTER_TAP_COUNT {
            recorded += self.record(
                CounterKind::MasterTapOverflow(index),
                snapshot.master_tap_overflows[index],
                previous.master_tap_overflows[index],
                &snapshot,
            );
        }
        recorded
    }

    /// Dernier instantané observé.
    pub fn last(&self) -> Option<AudioSnapshot> {
        self.last
    }

    /// Événements du plus ancien au plus récent.
    pub fn events(&self) -> impl Iterator<Item = DiagnosticsEvent> + '_ {
        let start = if self.len == JOURNAL_CAPACITY {
            self.cursor
        } else {
            0
        };
        (0..self.len).filter_map(move |offset| self.journal[(start + offset) % JOURNAL_CAPACITY])
    }

    /// Nombre d'événements conservés.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Indique si le journal est vide.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Vide le journal et oublie l'instantané de référence.
    pub fn clear(&mut self) {
        self.last = None;
        self.journal = [None; JOURNAL_CAPACITY];
        self.cursor = 0;
        self.len = 0;
    }

    fn record(
        &mut self,
        kind: CounterKind,
        total: u64,
        previous: u64,
        snapshot: &AudioSnapshot,
    ) -> usize {
        let delta = total.saturating_sub(previous);
        if delta == 0 {
            return 0;
        }
        self.journal[self.cursor] = Some(DiagnosticsEvent {
            kind,
            total,
            delta,
            buffer_frames: snapshot.buffer_frames,
            sample_rate: snapshot.sample_rate,
        });
        self.cursor = (self.cursor + 1) % JOURNAL_CAPACITY;
        self.len = (self.len + 1).min(JOURNAL_CAPACITY);
        1
    }
}

impl Default for DiagnosticsMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::engine::Engine;
    use rtrb::RingBuffer;

    fn snapshot_with(xruns: u64, deck0: u64) -> AudioSnapshot {
        AudioSnapshot {
            xruns,
            deck_underruns: [deck0, 0, 0, 0],
            deck_playing: [false; DECK_COUNT],
            cue_overflows: 0,
            cue_underruns: 0,
            device_errors: 0,
            master_tap_overflows: [0; MASTER_TAP_COUNT],
            master_tap_attached: 0,
            master_tap_active: 0,
            deck_effect_slots_active: 0,
            master_effect_slots_active: 0,
            sampler_active_pads: 0,
            sampler_recording: false,
            sample_rate: 48_000,
            buffer_frames: 256,
            limiter_latency_frames: 72,
        }
    }

    #[test]
    fn capture_reports_latency_and_empty_counters() {
        let (_engine, handle) = Engine::new(48_000.0);
        let snapshot = AudioSnapshot::capture(&handle);
        assert_eq!(snapshot.xruns, 0);
        assert_eq!(snapshot.buffer_frames, 0);
        assert_eq!(snapshot.sample_rate, 48_000);
        assert_eq!(snapshot.limiter_latency_frames, 72);
        assert_eq!(snapshot.known_latency_ms(), 1.5);
        assert_eq!(snapshot.error_total(), 0);
    }

    #[test]
    fn capture_tracks_render_block_and_deck_underruns() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let (_producer, consumer) = RingBuffer::new(2);
        handle.attach_deck(0, consumer).expect("attach");
        let mut master = vec![0.0; 512];
        let mut cue = vec![0.0; 512];
        engine.render(&mut master, &mut cue);
        let snapshot = AudioSnapshot::capture(&handle);
        assert_eq!(snapshot.buffer_frames, 256);
        assert_eq!(snapshot.deck_underruns[0], 1);
        assert_eq!(snapshot.error_total(), 1);
        assert!((snapshot.buffer_latency_ms() - 5.333_333).abs() < 1e-3);
    }

    #[test]
    fn monitor_ignores_first_snapshot_then_journals_deltas() {
        let mut monitor = DiagnosticsMonitor::new();
        assert_eq!(monitor.observe(snapshot_with(0, 0)), 0);
        assert!(monitor.is_empty());

        assert_eq!(monitor.observe(snapshot_with(2, 1)), 2);
        assert_eq!(monitor.len(), 2);
        let events = monitor.events().collect::<Vec<_>>();
        assert_eq!(events[0].kind, CounterKind::Xrun);
        assert_eq!(events[0].delta, 2);
        assert_eq!(events[1].kind, CounterKind::DeckUnderrun(0));
        assert_eq!(events[1].delta, 1);

        assert_eq!(monitor.observe(snapshot_with(2, 1)), 0);
    }

    #[test]
    fn journal_wraps_and_keeps_newest_events() {
        let mut monitor = DiagnosticsMonitor::new();
        monitor.observe(snapshot_with(0, 0));
        for xruns in 1..=(JOURNAL_CAPACITY as u64 + 8) {
            monitor.observe(snapshot_with(xruns, 0));
        }
        assert_eq!(monitor.len(), JOURNAL_CAPACITY);
        let events = monitor.events().collect::<Vec<_>>();
        assert_eq!(events.len(), JOURNAL_CAPACITY);
        assert_eq!(events.last().map(|event| event.total), Some(72));
        assert_eq!(
            events.first().map(|event| event.total),
            Some(72 - JOURNAL_CAPACITY as u64 + 1)
        );

        monitor.clear();
        assert!(monitor.is_empty());
        assert_eq!(monitor.last(), None);
    }
}
