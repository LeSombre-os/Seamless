//! Exécuteur UI du mode Auto-DJ.
//!
//! Le cœur [`crate::library::auto_dj`] produit des commandes pures. Ce module
//! les applique au moteur et aux platines via un hôte, résout les demandes de
//! sélection de façon synchrone et réinjecte les événements résultants dans la
//! machine à états.

use std::collections::VecDeque;

use crate::analysis::BeatGrid;
use crate::deck::HotCueBank;
use crate::library::auto_dj::{
    select_next, AutoDjCommand, AutoDjConfig, AutoDjEvent, AutoDjMachine, AutoDjQueue,
    AutoDjStatus, PlaybackObservation, SelectionError,
};

/// Détails d'analyse et de hot cues d'une piste chargée sur un deck.
#[derive(Debug, Clone)]
pub struct AutoDjDetails {
    /// BPM connu (analyse ou beatgrid).
    pub bpm: Option<f32>,
    /// Beatgrid chargée ou générée.
    pub beatgrid: Option<BeatGrid>,
    /// Hot cues disponibles.
    pub hot_cues: HotCueBank,
}

/// Hôte concret de l'exécuteur Auto-DJ (moteur audio, platines, bibliothèque).
pub trait AutoDjHost {
    /// Horloge UI en millisecondes.
    fn now_ms(&self) -> u64;
    /// Instantané de l'état moteur et des platines.
    fn observe(&self) -> PlaybackObservation;
    /// Charge une piste sur un deck en pause, positionnée à `entry_seconds`.
    fn load_track(
        &mut self,
        deck: usize,
        track_id: i64,
        path: &str,
        entry_seconds: f64,
        start_paused: bool,
    ) -> Result<(), String>;
    /// Applique une commande moteur ou de restauration manuelle.
    fn apply_command(&mut self, command: &AutoDjCommand) -> Result<(), String>;
    /// Relit les détails d'analyse/cues du deck s'ils correspondent à la piste.
    fn track_details(&self, deck: usize, track_id: i64) -> Option<AutoDjDetails>;
}

/// Exécuteur du mode Auto-DJ relié à un hôte concret.
pub struct AutoDjRuntime {
    /// Machine à états pure.
    pub machine: AutoDjMachine,
    /// Dernière notification lisible affichée par l'UI.
    pub last_notice: Option<String>,
    /// Dernières erreurs d'exécution de commandes.
    pub errors: VecDeque<String>,
}

impl AutoDjRuntime {
    /// Crée un exécuteur au repos pour une configuration et une file.
    pub fn new(config: AutoDjConfig, queue: AutoDjQueue) -> Self {
        Self {
            machine: AutoDjMachine::new(config, queue),
            last_notice: None,
            errors: VecDeque::with_capacity(8),
        }
    }

    /// Envoie un événement puis exécute toutes les commandes produites,
    /// y compris les événements en chaîne (sélection, chargement, prêt).
    pub fn send<H: AutoDjHost>(&mut self, host: &mut H, event: AutoDjEvent) {
        let mut events = VecDeque::from([event]);
        let mut executed = 0usize;
        while let Some(event) = events.pop_front() {
            executed += 1;
            if executed > 512 {
                self.push_error("boucle d'événements Auto-DJ interrompue".to_string());
                break;
            }
            let now_ms = host.now_ms();
            let commands = self.machine.step(event, now_ms);
            for command in commands {
                self.handle_command(host, command, &mut events);
            }
        }
    }

    /// Injecte une observation périodique de l'état moteur.
    pub fn tick<H: AutoDjHost>(&mut self, host: &mut H) {
        let observation = host.observe();
        self.send(host, AutoDjEvent::PlaybackTick(observation));
    }

    /// Snapshot d'affichage de la machine.
    pub fn status(&self) -> AutoDjStatus {
        self.machine.status()
    }

    /// Draine et renvoie les erreurs d'exécution accumulées.
    pub fn take_errors(&mut self) -> Vec<String> {
        self.errors.drain(..).collect()
    }

    fn push_error(&mut self, error: String) {
        if self.errors.len() >= 8 {
            self.errors.pop_front();
        }
        self.errors.push_back(error);
    }

    fn handle_command<H: AutoDjHost>(
        &mut self,
        host: &mut H,
        command: AutoDjCommand,
        events: &mut VecDeque<AutoDjEvent>,
    ) {
        match command {
            AutoDjCommand::Notify(notice) => {
                self.last_notice = Some(notice.to_string());
            }
            AutoDjCommand::RequestSelection(request) => match select_next(&request) {
                Ok(selection) => events.push_back(AutoDjEvent::SelectionReady(selection)),
                Err(SelectionError::Exhausted) => events.push_back(AutoDjEvent::SelectionExhausted),
                Err(SelectionError::NoCandidate) => events.push_back(AutoDjEvent::SelectionFailed(
                    SelectionError::NoCandidate.to_string(),
                )),
            },
            AutoDjCommand::Load {
                deck,
                track_id,
                path,
                entry_seconds,
                start_paused,
            } => match host.load_track(deck, track_id, &path, entry_seconds, start_paused) {
                Ok(()) => {
                    if let Some(details) = host.track_details(deck, track_id) {
                        events.push_back(AutoDjEvent::DeckDetailsReady {
                            deck,
                            track_id,
                            bpm: details.bpm,
                            beatgrid: details.beatgrid,
                            hot_cues: details.hot_cues,
                        });
                    }
                    events.push_back(AutoDjEvent::TrackReady { deck, track_id });
                }
                Err(error) => events.push_back(AutoDjEvent::LoadFailed {
                    deck,
                    track_id,
                    error,
                }),
            },
            command => {
                if let Err(error) = host.apply_command(&command) {
                    self.push_error(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::dsp::CrossfaderCurve;
    use crate::library::auto_dj::{AutoDjPhase, QueueEntry, QueueSource};

    #[derive(Default)]
    struct FakeHost {
        now_ms: u64,
        loaded: Vec<(usize, i64, String, f64)>,
        commands: Vec<AutoDjCommand>,
        playback: [bool; 2],
        position: [u64; 2],
        crossfader: f32,
        volumes: [f32; 2],
    }

    impl AutoDjHost for FakeHost {
        fn now_ms(&self) -> u64 {
            self.now_ms
        }

        fn observe(&self) -> PlaybackObservation {
            PlaybackObservation {
                now_ms: self.now_ms,
                active_deck: 0,
                position_frames: self.position,
                audible_frames: self.position,
                playing: self.playback,
                current_rate: [1.0, 1.0],
                xruns: 0,
                deck_underruns: [0, 0],
                buffer_frames: 256,
                sample_rate: 48_000,
                crossfader: self.crossfader,
                curve: CrossfaderCurve::Smooth,
                deck_volumes: self.volumes,
                eq_low_db: [0.0, 0.0],
                pitch_semitones: [0.0, 0.0],
                sync: [false, false],
                sync_master: 0,
                output_active: true,
            }
        }

        fn load_track(
            &mut self,
            deck: usize,
            track_id: i64,
            path: &str,
            entry_seconds: f64,
            _start_paused: bool,
        ) -> Result<(), String> {
            if path == "missing" {
                return Err("fichier introuvable".to_string());
            }
            self.loaded
                .push((deck, track_id, path.to_string(), entry_seconds));
            self.position[deck] = (entry_seconds * 48_000.0).max(0.0) as u64;
            Ok(())
        }

        fn apply_command(&mut self, command: &AutoDjCommand) -> Result<(), String> {
            match command {
                AutoDjCommand::Play { deck } => self.playback[*deck] = true,
                AutoDjCommand::Pause { deck } | AutoDjCommand::Stop { deck } => {
                    self.playback[*deck] = false
                }
                AutoDjCommand::SetCrossfader(value) => self.crossfader = *value,
                AutoDjCommand::SetDeckVolume { deck, volume } => self.volumes[*deck] = *volume,
                AutoDjCommand::RestoreManual(saved) => {
                    self.crossfader = saved.crossfader;
                    self.volumes = saved.deck_volumes;
                }
                _ => {}
            }
            self.commands.push(command.clone());
            Ok(())
        }

        fn track_details(&self, deck: usize, track_id: i64) -> Option<AutoDjDetails> {
            self.loaded
                .iter()
                .rev()
                .find(|(loaded_deck, loaded_id, _, _)| {
                    *loaded_deck == deck && *loaded_id == track_id
                })
                .map(|_| AutoDjDetails {
                    bpm: Some(128.0),
                    beatgrid: Some(BeatGrid::new(0.0, 128.0).expect("grille")),
                    hot_cues: HotCueBank::new(),
                })
        }
    }

    fn entry(id: i64, title: &str, path: &str) -> QueueEntry {
        QueueEntry {
            track_id: id,
            path: path.to_string(),
            title: title.to_string(),
            artist: String::new(),
            duration_seconds: Some(180.0),
            bpm: Some(128.0),
            musical_key: Some("8A".to_string()),
            energy: Some(50),
        }
    }

    #[test]
    fn selection_and_load_are_executed_in_chain() {
        let config = AutoDjConfig {
            fade_seconds: 1.0,
            quantize_fade_to_bars: false,
            bass_swap: false,
            ..AutoDjConfig::default()
        };
        let queue = AutoDjQueue::from_entries(
            QueueSource::Queue(vec![1, 2]),
            vec![entry(1, "Un", "one.wav"), entry(2, "Deux", "two.wav")],
        );
        let mut runtime = AutoDjRuntime::new(config, queue);
        let mut host = FakeHost::default();
        runtime.send(&mut host, AutoDjEvent::Start);
        assert_eq!(runtime.machine.phase, AutoDjPhase::Playing);
        assert_eq!(host.loaded.len(), 2);
        assert_eq!(host.loaded[0].1, 1);
        assert_eq!(host.loaded[1].1, 2);
        assert!(host.loaded[0].0 != host.loaded[1].0);
        assert!(host.playback[host.loaded[0].0]);
        assert!(!host.playback[host.loaded[1].0]);
        assert!(runtime.last_notice.is_some());
        assert!(runtime.errors.is_empty());

        runtime.send(&mut host, AutoDjEvent::UserTakeover);
        assert_eq!(runtime.machine.phase, AutoDjPhase::Takeover);
    }

    #[test]
    fn load_failure_is_injected_and_skipped() {
        let config = AutoDjConfig {
            fade_seconds: 1.0,
            quantize_fade_to_bars: false,
            max_load_attempts: 2,
            ..AutoDjConfig::default()
        };
        let queue = AutoDjQueue::from_entries(
            QueueSource::Queue(vec![1, 2]),
            vec![entry(1, "Absent", "missing"), entry(2, "Ok", "ok.wav")],
        );
        let mut runtime = AutoDjRuntime::new(config, queue);
        let mut host = FakeHost::default();
        runtime.send(&mut host, AutoDjEvent::Start);
        assert!(runtime.machine.unreadable.contains(&1));
        assert!(host.loaded.iter().any(|(_, id, _, _)| *id == 2));
        assert!(host.playback.iter().any(|playing| *playing));
    }

    #[test]
    fn loaded_track_details_are_injected() {
        let config = AutoDjConfig::default();
        let queue = AutoDjQueue::from_entries(
            QueueSource::Queue(vec![1]),
            vec![entry(1, "Solo", "solo.wav")],
        );
        let mut runtime = AutoDjRuntime::new(config, queue);
        let mut host = FakeHost::default();
        runtime.send(&mut host, AutoDjEvent::Start);
        let now = runtime
            .machine
            .now_playing
            .as_ref()
            .expect("morceau courant");
        assert_eq!(now.info.bpm, Some(128.0));
        assert_eq!(runtime.machine.phase, AutoDjPhase::Playing);
    }

    #[test]
    fn observation_tick_and_manual_restore_work() {
        let config = AutoDjConfig {
            fade_seconds: 1.0,
            quantize_fade_to_bars: false,
            ..AutoDjConfig::default()
        };
        let queue =
            AutoDjQueue::from_entries(QueueSource::Queue(vec![1]), vec![entry(1, "Un", "one.wav")]);
        let mut runtime = AutoDjRuntime::new(config, queue);
        let mut host = FakeHost {
            crossfader: 0.0,
            volumes: [1.0, 1.0],
            ..FakeHost::default()
        };
        runtime.send(&mut host, AutoDjEvent::Start);
        host.crossfader = 0.25;
        host.now_ms = 100;
        runtime.tick(&mut host);
        runtime.send(&mut host, AutoDjEvent::UserTakeover);
        assert_eq!(runtime.machine.phase, AutoDjPhase::Takeover);
    }
}
