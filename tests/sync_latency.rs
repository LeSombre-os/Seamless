//! Test d'intégration : sync tempo + phase de deux platines simulées avec latence.
//!
//! Reproduit la boucle de `apply_tempo_sync` (`src/ui/app.rs`) et la publication de
//! position du worker (`src/audio/stretch.rs`) sans périphérique audio. Il vérifie que
//! la phase, calculée sur la position audible compensée, reste sous 1 ms après 60 s
//! simulées, alors qu'une position brute laisse subsister l'écart de latence entre
//! les deux platines.

use seamless::analysis::BeatGrid;
use seamless::deck::{phase_error, sync_deck_pair, PlaybackControl, SyncController};

const SAMPLE_RATE: f64 = 48_000.0;
/// Cadence UI (60 FPS) utilisée comme pas de temps.
const UI_DT: f64 = 1.0 / 60.0;
const SIMULATED_SECONDS: f64 = 60.0;
/// Durée d'observation après verrouillage pour le pire écart audible.
const SETTLE_TAIL_SECONDS: f64 = 10.0;

const MASTER_BPM: f32 = 128.0;
const FOLLOWER_BPM: f32 = 124.2;

/// Gains et borne repris de `SeamlessApp::new` et de `SyncController`.
const KP: f32 = 0.4;
const KI: f32 = 0.05;
const MAX_CORRECTION: f32 = 0.02;

/// Latences internes d'un worker de stretch simulé, en trames source.
struct Latency {
    /// Équivalent de `Stretch::input_latency()` en trames.
    input_frames: u64,
    /// Remplissage du ring de sortie du worker, en trames.
    queued_frames: u64,
    /// Équivalent de `Stretch::output_latency()` en trames.
    output_frames: u64,
}

impl Latency {
    /// Même formule que `audible_position_frames` dans `src/audio/stretch.rs`.
    fn audible_frames(&self, position_frames: u64, rate: f32) -> u64 {
        let output_delay =
            ((self.queued_frames as f32 + self.output_frames as f32) * rate.max(0.0)).round();
        let output_delay = output_delay.max(0.0) as u64;
        position_frames
            .saturating_sub(self.input_frames)
            .saturating_sub(output_delay)
    }
}

/// Platine simulée : beatgrid, latences et contrôle atomique partagé.
struct SimDeck {
    control: PlaybackControl,
    grid: BeatGrid,
    latency: Latency,
    position_frames: f64,
}

impl SimDeck {
    fn new(grid: BeatGrid, latency: Latency) -> Self {
        Self {
            control: PlaybackControl::new(),
            grid,
            latency,
            position_frames: 0.0,
        }
    }

    /// Étape worker : avance la position au taux demandé et publie taux et positions.
    fn render(&mut self) {
        let rate = self.control.target_rate().clamp(0.5, 2.0);
        self.position_frames += rate as f64 * UI_DT * SAMPLE_RATE;
        let raw = self.position_frames as u64;
        let audible = self.latency.audible_frames(raw, rate);
        self.control.publish_position(raw);
        self.control.publish_audible_position(audible);
        self.control.publish_rate(rate);
    }

    /// Phase lue par l'UI, sur la position audible compensée ou sur la position brute.
    fn phase(&self, compensated: bool) -> f32 {
        let frames = if compensated {
            self.control.audible_position_frames()
        } else {
            self.control.position_frames()
        };
        let seconds = frames as f64 / SAMPLE_RATE;
        self.grid.phase_at(seconds).expect("phase beatgrid")
    }
}

/// Écarts de phase mesurés en fin de simulation, en millisecondes au tempo maître.
struct SyncOutcome {
    /// Écart entre les positions audibles finales (ce qui est entendu).
    audible_offset_ms: f64,
    /// Pire écart audible sur les 10 dernières secondes.
    tail_max_audible_offset_ms: f64,
    /// Écart entre les positions brutes finales (ce que voit un contrôleur non compensé).
    raw_offset_ms: f64,
}

/// Convertit un écart de phase en beats vers des millisecondes au tempo maître.
fn offset_ms(error_beats: f32) -> f64 {
    error_beats.abs() as f64 * 60_000.0 / MASTER_BPM as f64
}

/// Joue 60 s simulées ; `compensated` choisit la position lue par le correcteur PI.
///
/// `shortcut: ring de sortie simulé à remplissage constant et rampe de démarrage ignorée,
/// le jitter réel du worker et la latence périphérique restent à mesurer sur matériel (MT-P2-03).`
fn run_simulation(compensated: bool) -> SyncOutcome {
    let (master_index, follower_index) =
        sync_deck_pair([true, true], 1).expect("couple maître A → suiveur B");
    assert_eq!((master_index, follower_index), (0, 1));
    let mut decks = [
        SimDeck::new(
            BeatGrid::new(0.12, MASTER_BPM).expect("beatgrid maître"),
            Latency {
                input_frames: 5_760,
                queued_frames: 1_024,
                output_frames: 1_440,
            },
        ),
        SimDeck::new(
            BeatGrid::new(0.37, FOLLOWER_BPM).expect("beatgrid suiveur"),
            Latency {
                input_frames: 5_760,
                queued_frames: 3_072,
                output_frames: 1_440,
            },
        ),
    ];
    let mut controller = SyncController::new(KP, KI, MAX_CORRECTION);
    let total_steps = (SIMULATED_SECONDS / UI_DT).round() as usize;
    let tail_steps = (SETTLE_TAIL_SECONDS / UI_DT).round() as usize;
    let mut tail_max_audible_offset_ms = 0.0_f64;
    for step in 0..total_steps {
        // Équivalent de `apply_tempo_sync` : pitch du suiveur aligné sur le taux courant
        // du maître, puis PI sur les phases lues.
        let master_rate = decks[master_index].control.current_rate().max(0.01);
        let semitones =
            (12.0 * (MASTER_BPM * master_rate / FOLLOWER_BPM).log2()).clamp(-12.0, 12.0);
        decks[follower_index].control.set_pitch_semitones(semitones);
        decks[master_index].control.set_sync_correction(0.0);

        let master_phase = decks[master_index].phase(compensated);
        let follower_phase = decks[follower_index].phase(compensated);
        let error = phase_error(master_phase, follower_phase);
        let correction = controller.update(error, UI_DT as f32);
        decks[follower_index]
            .control
            .set_sync_correction(correction);

        // Les deux workers avancent et publient avec la correction de ce tick.
        for deck in &mut decks {
            deck.render();
        }

        if step + tail_steps >= total_steps {
            let audible_error = phase_error(
                decks[master_index].phase(true),
                decks[follower_index].phase(true),
            );
            tail_max_audible_offset_ms = tail_max_audible_offset_ms.max(offset_ms(audible_error));
        }
    }
    let audible_offset_ms = offset_ms(phase_error(
        decks[master_index].phase(true),
        decks[follower_index].phase(true),
    ));
    let raw_offset_ms = offset_ms(phase_error(
        decks[master_index].phase(false),
        decks[follower_index].phase(false),
    ));
    SyncOutcome {
        audible_offset_ms,
        tail_max_audible_offset_ms,
        raw_offset_ms,
    }
}

#[test]
fn compensated_sync_holds_audible_phase_under_one_millisecond() {
    let outcome = run_simulation(true);
    assert!(
        outcome.audible_offset_ms < 1.0,
        "écart audible final = {:.3} ms (pire sur 10 s = {:.3} ms)",
        outcome.audible_offset_ms,
        outcome.tail_max_audible_offset_ms
    );
    assert!(
        outcome.tail_max_audible_offset_ms < 1.0,
        "pire écart audible sur les 10 dernières secondes = {:.3} ms",
        outcome.tail_max_audible_offset_ms
    );
}

#[test]
fn uncompensated_position_leaves_latency_offset_despite_locked_loop() {
    let compensated = run_simulation(true);
    let uncompensated = run_simulation(false);
    assert!(
        uncompensated.raw_offset_ms < 1.0,
        "la boucle non compensée verrouille bien la position brute : {:.3} ms",
        uncompensated.raw_offset_ms
    );
    assert!(
        uncompensated.audible_offset_ms > 20.0,
        "écart audible sans compensation = {:.3} ms",
        uncompensated.audible_offset_ms
    );
    assert!(
        uncompensated.audible_offset_ms > compensated.audible_offset_ms + 20.0,
        "compensé {:.3} ms contre non compensé {:.3} ms",
        compensated.audible_offset_ms,
        uncompensated.audible_offset_ms
    );
}
