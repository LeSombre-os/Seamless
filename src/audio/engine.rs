//! Moteur audio quatre platines, sampler, paramètres atomiques et limiteur master.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::audio::sampler::{PadConfig, Sampler, SamplerSample, SAMPLER_PADS, SAMPLER_TOTAL_PADS};
use crate::deck::{sync_deck_pair, Deck};
use crate::dsp::effects::{EffectChain, EffectKind, EFFECT_SLOTS};
use crate::dsp::{gains, BipolarFilter, CrossfaderCurve, EqBand, Limiter, Meter, ThreeBandEq};

/// Nombre de platines gérées par le moteur.
pub const DECK_COUNT: usize = 4;
const MAX_BLOCK: usize = 2048;
const RETIRE_CAPACITY: usize = 64;
/// Nombre de prises master disponibles pour l'enregistrement et la diffusion.
pub const MASTER_TAP_COUNT: usize = 2;
/// Durée maximale d'un enregistrement Loop Recorder en secondes.
pub const MAX_CAPTURE_SECONDS: usize = 30;

/// Source enregistrée par le Loop Recorder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSource {
    /// Sortie post-effets d'une platine (`0..4`).
    Deck(usize),
    /// Sortie master post-limiteur.
    Master,
}

/// Erreur de communication avec le moteur audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandError;

impl std::fmt::Display for CommandError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("file de commandes audio saturée")
    }
}

impl std::error::Error for CommandError {}

/// Commande envoyée du fil UI vers le callback audio.
#[derive(Debug)]
pub enum EngineCommand {
    /// Branche une source audio sur une platine (`0..4`).
    Attach {
        /// Index de la platine (`0..4`).
        deck: usize,
        /// Consommateur du ring buffer de décodage.
        consumer: Consumer<f32>,
    },
    /// Démarre une platine.
    Play(usize),
    /// Met une platine en pause.
    Pause(usize),
    /// Arrête une platine.
    Stop(usize),
    /// Freine puis arrête une platine après `frames` trames de sortie.
    Brake {
        /// Index de la platine.
        deck: usize,
        /// Durée du freinage en trames de sortie.
        frames: usize,
    },
    /// Demande un seek (placeholder Phase 1).
    Seek(usize, f64),
    /// Renseigne le tempo analysé d'une platine (`None` si inconnu).
    SetTrackInfo {
        /// Index de la platine.
        deck: usize,
        /// Tempo en BPM.
        bpm: Option<f32>,
    },
    /// Met à jour les demandes de sync A/B et le maître (`0` auto, `1` A, `2` B).
    SetSync {
        /// Sync actif par platine A/B.
        sync: [bool; 2],
        /// Mode de maître.
        master: u8,
    },
    /// Assigne ou retire le sample d'un pad (`index` global `0..128`).
    SetSamplerSample {
        /// Index global du pad.
        index: usize,
        /// Sample préalloué (ou `None` pour vider le pad).
        sample: Option<Arc<SamplerSample>>,
    },
    /// Configure un pad du sampler.
    SetSamplerConfig {
        /// Index global du pad.
        index: usize,
        /// Configuration bornée.
        config: PadConfig,
    },
    /// Déclenche un pad.
    TriggerSampler {
        /// Index global du pad.
        index: usize,
        /// Vélocité linéaire.
        velocity: f32,
    },
    /// Relâche un pad Gate.
    ReleaseSampler {
        /// Index global du pad.
        index: usize,
    },
    /// Démarre un enregistrement Loop Recorder vers un pad.
    StartSamplerCapture {
        /// Index global du pad cible.
        index: usize,
        /// Source capturée.
        source: CaptureSource,
        /// Sample préalloué à remplir par le callback.
        sample: Arc<SamplerSample>,
    },
    /// Branche une prise master post-limiteur (`index` dans `0..MASTER_TAP_COUNT`).
    AttachMasterTap {
        /// Index de la prise.
        index: usize,
        /// Producteur lock-free alimenté par le callback.
        producer: Producer<f32>,
    },
    /// Retire une prise master ; le producteur est libéré hors callback.
    DetachMasterTap {
        /// Index de la prise.
        index: usize,
    },
}

/// Instantané des vu-mètres pour l'UI.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MeterSnapshot {
    /// Peak master.
    pub master_peak: f32,
    /// RMS master.
    pub master_rms: f32,
    /// Peak cue.
    pub cue_peak: f32,
    /// RMS cue.
    pub cue_rms: f32,
    /// Gain courant du limiteur.
    pub limiter_gain: f32,
}

/// État partagé entre le callback audio et l'UI par atomics.
#[derive(Debug)]
pub struct EngineShared {
    crossfader: AtomicU32,
    crossfader_curve: AtomicU8,
    thru: AtomicU8,
    master_volume: AtomicU32,
    deck_volume: [AtomicU32; DECK_COUNT],
    eq_gain_db: [[AtomicU32; 3]; DECK_COUNT],
    filter_knob: [AtomicU32; DECK_COUNT],
    filter_resonance: [AtomicU32; DECK_COUNT],
    deck_effect_kind: [[AtomicU8; EFFECT_SLOTS]; DECK_COUNT],
    deck_effect_amount: [[AtomicU32; EFFECT_SLOTS]; DECK_COUNT],
    deck_effect_mix: [[AtomicU32; EFFECT_SLOTS]; DECK_COUNT],
    master_effect_kind: [AtomicU8; EFFECT_SLOTS],
    master_effect_amount: [AtomicU32; EFFECT_SLOTS],
    master_effect_mix: [AtomicU32; EFFECT_SLOTS],
    cue_deck: AtomicU8,
    master_beat_phase: AtomicU32,
    sampler_recording: AtomicBool,
    master_tap_active: [AtomicBool; MASTER_TAP_COUNT],
    master_tap_attached: [AtomicBool; MASTER_TAP_COUNT],
    master_tap_overflows: [AtomicU64; MASTER_TAP_COUNT],
    master_peak: AtomicU32,
    master_rms: AtomicU32,
    cue_peak: AtomicU32,
    cue_rms: AtomicU32,
    limiter_gain: AtomicU32,
    xruns: AtomicU64,
    deck_underruns: [AtomicU64; DECK_COUNT],
    deck_playing: [AtomicBool; DECK_COUNT],
    buffer_frames: AtomicU32,
    sampler_active_pads: AtomicU32,
    track_bpm: [AtomicU32; DECK_COUNT],
    sync_enabled: [AtomicBool; 2],
    sync_master: AtomicU8,
    cue_overflows: AtomicU64,
    cue_underruns: AtomicU64,
    device_errors: AtomicU64,
}

impl EngineShared {
    fn new() -> Self {
        Self {
            crossfader: AtomicU32::new(0.5_f32.to_bits()),
            crossfader_curve: AtomicU8::new(CrossfaderCurve::Smooth.as_index()),
            thru: AtomicU8::new(0),
            master_volume: AtomicU32::new(1.0_f32.to_bits()),
            deck_volume: std::array::from_fn(|_| AtomicU32::new(1.0_f32.to_bits())),
            eq_gain_db: std::array::from_fn(|_| {
                std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits()))
            }),
            filter_knob: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            filter_resonance: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            deck_effect_kind: std::array::from_fn(|_| {
                std::array::from_fn(|_| AtomicU8::new(EffectKind::Bypass.as_index()))
            }),
            deck_effect_amount: std::array::from_fn(|_| {
                std::array::from_fn(|_| AtomicU32::new(0.5_f32.to_bits()))
            }),
            deck_effect_mix: std::array::from_fn(|_| {
                std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits()))
            }),
            master_effect_kind: std::array::from_fn(|_| {
                AtomicU8::new(EffectKind::Bypass.as_index())
            }),
            master_effect_amount: std::array::from_fn(|_| AtomicU32::new(0.5_f32.to_bits())),
            master_effect_mix: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            cue_deck: AtomicU8::new(1),
            master_beat_phase: AtomicU32::new(0.0_f32.to_bits()),
            sampler_recording: AtomicBool::new(false),
            master_tap_active: std::array::from_fn(|_| AtomicBool::new(false)),
            master_tap_attached: std::array::from_fn(|_| AtomicBool::new(false)),
            master_tap_overflows: std::array::from_fn(|_| AtomicU64::new(0)),
            master_peak: AtomicU32::new(0.0_f32.to_bits()),
            master_rms: AtomicU32::new(0.0_f32.to_bits()),
            cue_peak: AtomicU32::new(0.0_f32.to_bits()),
            cue_rms: AtomicU32::new(0.0_f32.to_bits()),
            limiter_gain: AtomicU32::new(1.0_f32.to_bits()),
            xruns: AtomicU64::new(0),
            deck_underruns: std::array::from_fn(|_| AtomicU64::new(0)),
            deck_playing: std::array::from_fn(|_| AtomicBool::new(false)),
            buffer_frames: AtomicU32::new(0),
            sampler_active_pads: AtomicU32::new(0),
            track_bpm: std::array::from_fn(|_| AtomicU32::new(0)),
            sync_enabled: [AtomicBool::new(false), AtomicBool::new(false)],
            sync_master: AtomicU8::new(0),
            cue_overflows: AtomicU64::new(0),
            cue_underruns: AtomicU64::new(0),
            device_errors: AtomicU64::new(0),
        }
    }

    /// Signale un xrun depuis un callback de backend.
    pub fn report_xrun(&self) {
        self.xruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Signale un dépassement du ring cue.
    pub fn report_cue_overflow(&self) {
        self.cue_overflows.fetch_add(1, Ordering::Relaxed);
    }

    /// Signale un manque d'échantillons cue.
    pub fn report_cue_underrun(&self) {
        self.cue_underruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Signale une erreur de périphérique ou de callback.
    pub fn report_device_error(&self) {
        self.device_errors.fetch_add(1, Ordering::Relaxed);
    }

    /// Nombre de xruns constatés.
    pub fn xruns(&self) -> u64 {
        self.xruns.load(Ordering::Relaxed)
    }

    /// Underruns d'une platine.
    pub fn deck_underruns(&self, deck: usize) -> u64 {
        self.deck_underruns[deck.min(DECK_COUNT - 1)].load(Ordering::Relaxed)
    }

    /// Indique si une platine est en lecture.
    pub fn deck_playing(&self, deck: usize) -> bool {
        self.deck_playing[deck.min(DECK_COUNT - 1)].load(Ordering::Relaxed)
    }

    /// Taille du dernier bloc rendu, en trames.
    pub fn buffer_frames(&self) -> u32 {
        self.buffer_frames.load(Ordering::Relaxed)
    }

    /// Nombre de pads sampler actifs à la fin du dernier bloc rendu.
    pub fn sampler_active_pads(&self) -> usize {
        self.sampler_active_pads.load(Ordering::Relaxed) as usize
    }

    /// Tempo analysé connu pour une platine.
    pub fn track_bpm(&self, deck: usize) -> Option<f32> {
        let raw = self.track_bpm[deck.min(DECK_COUNT - 1)].load(Ordering::Relaxed);
        if raw == 0 {
            return None;
        }
        let bpm = f32::from_bits(raw);
        (bpm.is_finite() && bpm > 0.0).then_some(bpm)
    }

    /// Platine routée vers la sortie cue.
    pub fn cue_deck(&self) -> usize {
        (self.cue_deck.load(Ordering::Relaxed) as usize).min(DECK_COUNT - 1)
    }

    /// Couple maître/suiveur de sync calculé depuis les flags et le mode maître.
    pub fn sync_pair(&self) -> Option<(usize, usize)> {
        sync_deck_pair(
            [
                self.sync_enabled[0].load(Ordering::Relaxed),
                self.sync_enabled[1].load(Ordering::Relaxed),
            ],
            self.sync_master.load(Ordering::Relaxed),
        )
    }

    /// Dépassements du ring cue.
    pub fn cue_overflows(&self) -> u64 {
        self.cue_overflows.load(Ordering::Relaxed)
    }

    /// Underruns de la sortie cue.
    pub fn cue_underruns(&self) -> u64 {
        self.cue_underruns.load(Ordering::Relaxed)
    }

    /// Nombre de blocs perdus par saturation d'une prise master.
    pub fn master_tap_overflows(&self, index: usize) -> u64 {
        self.master_tap_overflows
            .get(index)
            .map_or(0, |value| value.load(Ordering::Relaxed))
    }

    /// Active ou suspend l'alimentation d'une prise master.
    ///
    /// Accessible sans poignée moteur pour que le `Drop` d'une session puisse
    /// couper la prise même si l'UI ne finalise pas explicitement.
    pub fn set_master_tap_active(&self, index: usize, active: bool) {
        if let Some(slot) = self.master_tap_active.get(index) {
            slot.store(active, Ordering::Relaxed);
        }
    }

    /// Erreurs de périphérique.
    pub fn device_errors(&self) -> u64 {
        self.device_errors.load(Ordering::Relaxed)
    }
}

/// Poignée UI du moteur.
#[derive(Debug)]
pub struct EngineHandle {
    shared: Arc<EngineShared>,
    commands: Producer<EngineCommand>,
    retired: Consumer<Consumer<f32>>,
    retired_samples: Consumer<Arc<SamplerSample>>,
    retired_taps: Consumer<Producer<f32>>,
    sample_rate: u32,
    limiter_latency_frames: u32,
}

impl EngineHandle {
    /// État partagé pour les lectures et écritures atomiques.
    pub fn shared(&self) -> &Arc<EngineShared> {
        &self.shared
    }

    /// Taux d'échantillonnage du moteur.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Latence de look-ahead du limiteur master, en trames.
    pub fn limiter_latency_frames(&self) -> u32 {
        self.limiter_latency_frames
    }

    /// Libère hors callback les sources retirées par le moteur.
    pub fn drain_retired(&mut self) {
        while let Ok(consumer) = self.retired.pop() {
            drop(consumer);
        }
        while let Ok(sample) = self.retired_samples.pop() {
            drop(sample);
        }
        while let Ok(tap) = self.retired_taps.pop() {
            drop(tap);
        }
    }

    /// Platine routée vers la sortie cue.
    pub fn cue_deck(&self) -> usize {
        self.shared.cue_deck()
    }

    /// Règle la platine routée vers la sortie cue.
    pub fn set_cue_deck(&self, deck: usize) {
        self.shared
            .cue_deck
            .store(deck.min(DECK_COUNT - 1) as u8, Ordering::Relaxed);
    }

    /// Phase de beat maître utilisée par le sampler (`0.0..1.0`).
    pub fn master_beat_phase(&self) -> f32 {
        load_f32(&self.shared.master_beat_phase)
    }

    /// Règle la phase de beat maître (`0.0..1.0`).
    pub fn set_master_beat_phase(&self, phase: f32) {
        let phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
        store_f32(&self.shared.master_beat_phase, phase);
    }

    /// Indique si un Loop Recorder capture actuellement.
    pub fn sampler_recording(&self) -> bool {
        self.shared.sampler_recording.load(Ordering::Relaxed)
    }

    /// Assigne ou retire le sample d'un pad (`bank` 0..8, `pad` 0..16).
    pub fn set_sampler_sample(
        &mut self,
        bank: usize,
        pad: usize,
        sample: Option<Arc<SamplerSample>>,
    ) -> Result<(), CommandError> {
        let index = Sampler::pad_index(bank, pad);
        self.commands
            .push(EngineCommand::SetSamplerSample { index, sample })
            .map_err(|_| CommandError)
    }

    /// Configure un pad du sampler.
    pub fn set_sampler_config(
        &mut self,
        bank: usize,
        pad: usize,
        config: PadConfig,
    ) -> Result<(), CommandError> {
        let index = Sampler::pad_index(bank, pad);
        self.commands
            .push(EngineCommand::SetSamplerConfig {
                index,
                config: config.sanitized(),
            })
            .map_err(|_| CommandError)
    }

    /// Déclenche un pad du sampler.
    pub fn trigger_sampler(
        &mut self,
        bank: usize,
        pad: usize,
        velocity: f32,
    ) -> Result<(), CommandError> {
        let index = Sampler::pad_index(bank, pad);
        self.commands
            .push(EngineCommand::TriggerSampler { index, velocity })
            .map_err(|_| CommandError)
    }

    /// Relâche un pad Gate.
    pub fn release_sampler(&mut self, bank: usize, pad: usize) -> Result<(), CommandError> {
        let index = Sampler::pad_index(bank, pad);
        self.commands
            .push(EngineCommand::ReleaseSampler { index })
            .map_err(|_| CommandError)
    }

    /// Démarre un Loop Recorder vers un pad (`frames` borné à 30 s).
    pub fn start_sampler_capture(
        &mut self,
        bank: usize,
        pad: usize,
        source: CaptureSource,
        frames: usize,
    ) -> Result<(), CommandError> {
        let index = Sampler::pad_index(bank, pad);
        let max_frames = self.sample_rate as usize * MAX_CAPTURE_SECONDS;
        let frames = frames.clamp(1, max_frames.max(1));
        let sample = Arc::new(SamplerSample {
            sample_rate: self.sample_rate,
            bpm: None,
            left: vec![0.0; frames],
            right: vec![0.0; frames],
        });
        self.commands
            .push(EngineCommand::StartSamplerCapture {
                index,
                source,
                sample,
            })
            .map_err(|_| CommandError)
    }

    /// Branche une prise master post-limiteur sans bloquer le callback.
    pub fn attach_master_tap(
        &mut self,
        index: usize,
        producer: Producer<f32>,
    ) -> Result<(), CommandError> {
        if index >= MASTER_TAP_COUNT {
            return Err(CommandError);
        }
        self.commands
            .push(EngineCommand::AttachMasterTap { index, producer })
            .map_err(|_| CommandError)?;
        Ok(())
    }

    /// Détache une prise master ; le callback libère l'ancien producteur hors temps réel.
    pub fn detach_master_tap(&mut self, index: usize) -> Result<(), CommandError> {
        if index >= MASTER_TAP_COUNT {
            return Err(CommandError);
        }
        self.commands
            .push(EngineCommand::DetachMasterTap { index })
            .map_err(|_| CommandError)?;
        Ok(())
    }

    /// Active ou suspend l'alimentation d'une prise master.
    pub fn set_master_tap_active(&self, index: usize, active: bool) {
        self.shared.set_master_tap_active(index, active);
    }

    /// Indique si une prise master est active.
    pub fn master_tap_active(&self, index: usize) -> bool {
        self.shared
            .master_tap_active
            .get(index)
            .is_some_and(|slot| slot.load(Ordering::Relaxed))
    }

    /// Indique si une prise master est branchée au moteur.
    pub fn master_tap_attached(&self, index: usize) -> bool {
        self.shared
            .master_tap_attached
            .get(index)
            .is_some_and(|slot| slot.load(Ordering::Relaxed))
    }

    /// Nombre de blocs perdus par saturation d'une prise master.
    pub fn master_tap_overflows(&self, index: usize) -> u64 {
        self.shared.master_tap_overflows(index)
    }

    /// Position du crossfader, de `0.0` (A) à `1.0` (B).
    pub fn crossfader(&self) -> f32 {
        load_f32(&self.shared.crossfader)
    }

    /// Règle la position du crossfader.
    pub fn set_crossfader(&self, position: f32) {
        self.shared
            .crossfader
            .store(position.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Courbe du crossfader.
    pub fn curve(&self) -> CrossfaderCurve {
        CrossfaderCurve::from_index(self.shared.crossfader_curve.load(Ordering::Relaxed))
    }

    /// Règle la courbe du crossfader.
    pub fn set_curve(&self, curve: CrossfaderCurve) {
        self.shared
            .crossfader_curve
            .store(curve.as_index(), Ordering::Relaxed);
    }

    /// Indique si le mode Thru est actif.
    pub fn thru(&self) -> bool {
        self.shared.thru.load(Ordering::Relaxed) != 0
    }

    /// Active ou désactive le mode Thru.
    pub fn set_thru(&self, enabled: bool) {
        self.shared.thru.store(u8::from(enabled), Ordering::Relaxed);
    }

    /// Volume master linéaire.
    pub fn master_volume(&self) -> f32 {
        load_f32(&self.shared.master_volume)
    }

    /// Règle le volume master.
    pub fn set_master_volume(&self, volume: f32) {
        self.shared
            .master_volume
            .store(volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    /// Volume d'une platine.
    pub fn deck_volume(&self, deck: usize) -> f32 {
        load_f32(&self.shared.deck_volume[deck.min(DECK_COUNT - 1)])
    }

    /// Règle le volume d'une platine.
    pub fn set_deck_volume(&self, deck: usize, volume: f32) {
        self.shared.deck_volume[deck.min(DECK_COUNT - 1)]
            .store(volume.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    /// Gain dB d'une bande d'égalisation.
    pub fn eq_gain_db(&self, deck: usize, band: EqBand) -> f32 {
        load_f32(&self.shared.eq_gain_db[deck.min(DECK_COUNT - 1)][band as usize])
    }

    /// Règle le gain dB d'une bande d'égalisation.
    pub fn set_eq_gain_db(&self, deck: usize, band: EqBand, gain_db: f32) {
        self.shared.eq_gain_db[deck.min(DECK_COUNT - 1)][band as usize]
            .store(gain_db.clamp(-60.0, 6.0).to_bits(), Ordering::Relaxed);
    }

    /// Position du filtre bipolaire.
    pub fn filter_knob(&self, deck: usize) -> f32 {
        load_f32(&self.shared.filter_knob[deck.min(DECK_COUNT - 1)])
    }

    /// Règle la position du filtre bipolaire.
    pub fn set_filter_knob(&self, deck: usize, knob: f32) {
        self.shared.filter_knob[deck.min(DECK_COUNT - 1)]
            .store(knob.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Résonance du filtre.
    pub fn filter_resonance(&self, deck: usize) -> f32 {
        load_f32(&self.shared.filter_resonance[deck.min(DECK_COUNT - 1)])
    }

    /// Règle la résonance du filtre.
    pub fn set_filter_resonance(&self, deck: usize, resonance: f32) {
        self.shared.filter_resonance[deck.min(DECK_COUNT - 1)]
            .store(resonance.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Configure un emplacement d'effet de platine.
    pub fn set_deck_effect(
        &self,
        deck: usize,
        slot: usize,
        kind: EffectKind,
        amount: f32,
        mix: f32,
    ) {
        let deck = deck.min(DECK_COUNT - 1);
        let slot = slot.min(EFFECT_SLOTS - 1);
        self.shared.deck_effect_kind[deck][slot].store(kind.as_index(), Ordering::Relaxed);
        store_f32(
            &self.shared.deck_effect_amount[deck][slot],
            amount.clamp(0.0, 1.0),
        );
        store_f32(
            &self.shared.deck_effect_mix[deck][slot],
            mix.clamp(0.0, 1.0),
        );
    }

    /// Lit la configuration d'un emplacement d'effet de platine.
    pub fn deck_effect(&self, deck: usize, slot: usize) -> (EffectKind, f32, f32) {
        let deck = deck.min(DECK_COUNT - 1);
        let slot = slot.min(EFFECT_SLOTS - 1);
        (
            EffectKind::from_index(
                self.shared.deck_effect_kind[deck][slot].load(Ordering::Relaxed),
            ),
            load_f32(&self.shared.deck_effect_amount[deck][slot]),
            load_f32(&self.shared.deck_effect_mix[deck][slot]),
        )
    }

    /// Configure un emplacement d'effet master.
    pub fn set_master_effect(&self, slot: usize, kind: EffectKind, amount: f32, mix: f32) {
        let slot = slot.min(EFFECT_SLOTS - 1);
        self.shared.master_effect_kind[slot].store(kind.as_index(), Ordering::Relaxed);
        store_f32(
            &self.shared.master_effect_amount[slot],
            amount.clamp(0.0, 1.0),
        );
        store_f32(&self.shared.master_effect_mix[slot], mix.clamp(0.0, 1.0));
    }

    /// Lit la configuration d'un emplacement d'effet master.
    pub fn master_effect(&self, slot: usize) -> (EffectKind, f32, f32) {
        let slot = slot.min(EFFECT_SLOTS - 1);
        (
            EffectKind::from_index(self.shared.master_effect_kind[slot].load(Ordering::Relaxed)),
            load_f32(&self.shared.master_effect_amount[slot]),
            load_f32(&self.shared.master_effect_mix[slot]),
        )
    }

    /// Dernier instantané des vu-mètres.
    pub fn meters(&self) -> MeterSnapshot {
        MeterSnapshot {
            master_peak: load_f32(&self.shared.master_peak),
            master_rms: load_f32(&self.shared.master_rms),
            cue_peak: load_f32(&self.shared.cue_peak),
            cue_rms: load_f32(&self.shared.cue_rms),
            limiter_gain: load_f32(&self.shared.limiter_gain),
        }
    }

    /// Nombre de xruns constatés.
    pub fn xruns(&self) -> u64 {
        self.shared.xruns()
    }

    /// Underruns d'une platine.
    pub fn deck_underruns(&self, deck: usize) -> u64 {
        self.shared.deck_underruns(deck)
    }

    /// Indique si une platine est réellement en lecture dans le callback.
    pub fn deck_playing(&self, deck: usize) -> bool {
        self.shared.deck_playing(deck)
    }

    /// Renseigne le tempo analysé d'une platine (`None` si inconnu).
    pub fn set_track_info(&mut self, deck: usize, bpm: Option<f32>) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::SetTrackInfo {
                deck: deck.min(DECK_COUNT - 1),
                bpm,
            })
            .map_err(|_| CommandError)
    }

    /// Tempo analysé connu pour une platine.
    pub fn track_bpm(&self, deck: usize) -> Option<f32> {
        self.shared.track_bpm(deck)
    }

    /// Met à jour les demandes de sync et le mode de maître.
    pub fn set_sync(&mut self, sync: [bool; 2], master: u8) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::SetSync {
                sync,
                master: master.min(2),
            })
            .map_err(|_| CommandError)
    }

    /// Couple maître/suiveur de sync géré par le moteur.
    pub fn sync_pair(&self) -> Option<(usize, usize)> {
        self.shared.sync_pair()
    }

    /// Dépassements du ring cue.
    pub fn cue_overflows(&self) -> u64 {
        self.shared.cue_overflows()
    }

    /// Underruns de la sortie cue.
    pub fn cue_underruns(&self) -> u64 {
        self.shared.cue_underruns()
    }

    /// Erreurs de périphérique.
    pub fn device_errors(&self) -> u64 {
        self.shared.device_errors()
    }

    /// Branche une source sur une platine.
    pub fn attach_deck(
        &mut self,
        deck: usize,
        consumer: Consumer<f32>,
    ) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::Attach {
                deck: deck.min(DECK_COUNT - 1),
                consumer,
            })
            .map_err(|_| CommandError)
    }

    /// Démarre une platine.
    pub fn play(&mut self, deck: usize) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::Play(deck.min(DECK_COUNT - 1)))
            .map_err(|_| CommandError)
    }

    /// Met une platine en pause.
    pub fn pause(&mut self, deck: usize) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::Pause(deck.min(DECK_COUNT - 1)))
            .map_err(|_| CommandError)
    }

    /// Arrête une platine.
    pub fn stop(&mut self, deck: usize) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::Stop(deck.min(DECK_COUNT - 1)))
            .map_err(|_| CommandError)
    }

    /// Freine une platine puis l'arrête après `frames` trames de sortie.
    pub fn brake(&mut self, deck: usize, frames: usize) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::Brake {
                deck: deck.min(DECK_COUNT - 1),
                frames,
            })
            .map_err(|_| CommandError)
    }

    /// Demande un seek (placeholder Phase 1).
    pub fn seek(&mut self, deck: usize, seconds: f64) -> Result<(), CommandError> {
        self.commands
            .push(EngineCommand::Seek(
                deck.min(DECK_COUNT - 1),
                seconds.max(0.0),
            ))
            .map_err(|_| CommandError)
    }
}

struct SamplerCapture {
    index: usize,
    source: CaptureSource,
    sample: Option<Arc<SamplerSample>>,
    written: usize,
    frames: usize,
}

/// Moteur audio possédé par le callback.
pub struct Engine {
    shared: Arc<EngineShared>,
    commands: Consumer<EngineCommand>,
    sample_rate: f32,
    decks: [Deck; DECK_COUNT],
    equalizers: [ThreeBandEq; DECK_COUNT],
    filters: [BipolarFilter; DECK_COUNT],
    deck_effects: [EffectChain<EFFECT_SLOTS>; DECK_COUNT],
    master_effects: EffectChain<EFFECT_SLOTS>,
    sampler: Sampler,
    capture: Option<SamplerCapture>,
    beat_phase: f32,
    limiter: Limiter,
    cue_limiter: Limiter,
    master_meter: Meter,
    cue_meter: Meter,
    retire: Producer<Consumer<f32>>,
    retire_samples: Producer<Arc<SamplerSample>>,
    retire_taps: Producer<Producer<f32>>,
    master_taps: [Option<Producer<f32>>; MASTER_TAP_COUNT],
    deck_buffers: [Vec<f32>; DECK_COUNT],
    cue_l: Vec<f32>,
    cue_r: Vec<f32>,
    master_l: Vec<f32>,
    master_r: Vec<f32>,
}

impl Engine {
    /// Construit le moteur et sa poignée UI.
    pub fn new(sample_rate: f32) -> (Self, EngineHandle) {
        let sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let (commands, command_consumer) = RingBuffer::new(64);
        let (retire, retired) = RingBuffer::new(RETIRE_CAPACITY);
        let (retire_samples, retired_samples) = RingBuffer::new(RETIRE_CAPACITY);
        let (retire_taps, retired_taps) = RingBuffer::new(RETIRE_CAPACITY);
        let shared = Arc::new(EngineShared::new());
        let limiter = Limiter::new(sample_rate);
        let limiter_latency_frames = limiter.latency_frames() as u32;
        let engine = Self {
            shared: Arc::clone(&shared),
            commands: command_consumer,
            sample_rate,
            retire,
            retire_samples,
            retire_taps,
            master_taps: std::array::from_fn(|_| None),
            decks: std::array::from_fn(|_| Deck::new()),
            equalizers: std::array::from_fn(|_| ThreeBandEq::new(sample_rate)),
            filters: std::array::from_fn(|_| BipolarFilter::new(sample_rate)),
            deck_effects: std::array::from_fn(|_| EffectChain::new(sample_rate)),
            master_effects: EffectChain::new(sample_rate),
            sampler: Sampler::new(sample_rate),
            capture: None,
            beat_phase: 0.0,
            limiter,
            cue_limiter: Limiter::new(sample_rate),
            master_meter: Meter::new(sample_rate),
            cue_meter: Meter::new(sample_rate),
            deck_buffers: std::array::from_fn(|_| vec![0.0; MAX_BLOCK * 2]),
            cue_l: vec![0.0; MAX_BLOCK],
            cue_r: vec![0.0; MAX_BLOCK],
            master_l: vec![0.0; MAX_BLOCK],
            master_r: vec![0.0; MAX_BLOCK],
        };
        let handle = EngineHandle {
            shared,
            commands,
            retired,
            retired_samples,
            retired_taps,
            sample_rate: sample_rate.round().max(1.0) as u32,
            limiter_latency_frames,
        };
        (engine, handle)
    }

    /// Nombre de frames de look-ahead du limiteur.
    pub fn limiter_latency_frames(&self) -> usize {
        self.limiter.latency_frames()
    }

    /// État partagé utilisé par les callbacks de backend.
    pub fn shared(&self) -> &Arc<EngineShared> {
        &self.shared
    }

    /// Traite les commandes UI sans allocation ni désallocation.
    fn drain_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            match command {
                EngineCommand::Attach { deck, consumer } => {
                    if let Some(old) =
                        self.decks[deck.min(DECK_COUNT - 1)].replace_consumer(consumer)
                    {
                        self.retire_consumer(old);
                    }
                }
                EngineCommand::Play(deck) => self.decks[deck.min(DECK_COUNT - 1)].play(),
                EngineCommand::Pause(deck) => self.decks[deck.min(DECK_COUNT - 1)].pause(),
                EngineCommand::Stop(deck) => {
                    if let Some(old) = self.decks[deck.min(DECK_COUNT - 1)].take_consumer() {
                        self.retire_consumer(old);
                    }
                }
                EngineCommand::Brake { deck, frames } => {
                    self.decks[deck.min(DECK_COUNT - 1)].brake(frames);
                }
                EngineCommand::Seek(deck, seconds) => {
                    self.decks[deck.min(DECK_COUNT - 1)].seek(seconds)
                }
                EngineCommand::SetTrackInfo { deck, bpm } => {
                    let value = bpm.filter(|value| value.is_finite() && *value > 0.0);
                    store_f32(
                        &self.shared.track_bpm[deck.min(DECK_COUNT - 1)],
                        value.unwrap_or(0.0),
                    );
                }
                EngineCommand::SetSync { sync, master } => {
                    for deck in 0..2 {
                        self.shared.sync_enabled[deck].store(sync[deck], Ordering::Relaxed);
                    }
                    self.shared
                        .sync_master
                        .store(master.min(2), Ordering::Relaxed);
                }
                EngineCommand::SetSamplerSample { index, sample } => {
                    let index = index.min(SAMPLER_TOTAL_PADS - 1);
                    let bank = index / SAMPLER_PADS;
                    let pad = index % SAMPLER_PADS;
                    if let Some(old) = self.sampler.set_sample(bank, pad, sample) {
                        self.retire_sample(old);
                    }
                }
                EngineCommand::SetSamplerConfig { index, config } => {
                    let index = index.min(SAMPLER_TOTAL_PADS - 1);
                    self.sampler
                        .set_config(index / SAMPLER_PADS, index % SAMPLER_PADS, config);
                }
                EngineCommand::TriggerSampler { index, velocity } => {
                    let index = index.min(SAMPLER_TOTAL_PADS - 1);
                    let bpm = self.master_bpm();
                    self.sampler.trigger(
                        index / SAMPLER_PADS,
                        index % SAMPLER_PADS,
                        velocity,
                        self.beat_phase,
                        bpm,
                    );
                }
                EngineCommand::ReleaseSampler { index } => {
                    let index = index.min(SAMPLER_TOTAL_PADS - 1);
                    self.sampler
                        .release(index / SAMPLER_PADS, index % SAMPLER_PADS);
                }
                EngineCommand::StartSamplerCapture {
                    index,
                    source,
                    sample,
                } => {
                    if let Some(old) = self.capture.take() {
                        if let Some(sample) = old.sample {
                            self.retire_sample(sample);
                        }
                    }
                    let frames = sample.frames();
                    if frames > 0 {
                        self.capture = Some(SamplerCapture {
                            index: index.min(SAMPLER_TOTAL_PADS - 1),
                            source,
                            sample: Some(sample),
                            written: 0,
                            frames,
                        });
                    } else {
                        self.retire_sample(sample);
                    }
                }
                EngineCommand::AttachMasterTap { index, producer } => {
                    if let Some(slot) = self.master_taps.get_mut(index) {
                        if let Some(old) = slot.replace(producer) {
                            self.retire_tap(old);
                        }
                        if let Some(attached) = self.shared.master_tap_attached.get(index) {
                            attached.store(true, Ordering::Relaxed);
                        }
                    } else {
                        self.retire_tap(producer);
                    }
                }
                EngineCommand::DetachMasterTap { index } => {
                    if let Some(slot) = self.master_taps.get_mut(index) {
                        if let Some(old) = slot.take() {
                            self.retire_tap(old);
                        }
                        if let Some(attached) = self.shared.master_tap_attached.get(index) {
                            attached.store(false, Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }

    fn master_bpm(&self) -> f32 {
        (0..DECK_COUNT)
            .find_map(|deck| self.shared.track_bpm(deck))
            .unwrap_or(120.0)
    }

    /// Confie un sample retiré à l'UI ; en cas de saturation extrême, la fuite
    /// est préférée à une désallocation dans le callback.
    fn retire_sample(&mut self, sample: Arc<SamplerSample>) {
        if let Err(rtrb::PushError::Full(sample)) = self.retire_samples.push(sample) {
            std::mem::forget(sample);
        }
    }

    /// Confie une source retirée à l'UI ; en cas de saturation extrême, la fuite
    /// est préférée à une désallocation dans le callback.
    fn retire_consumer(&mut self, consumer: Consumer<f32>) {
        if let Err(rtrb::PushError::Full(consumer)) = self.retire.push(consumer) {
            std::mem::forget(consumer);
        }
    }

    /// Confie un producteur de prise retiré à l'UI ; fuite préférée à une
    /// désallocation dans le callback si la file de retrait est saturée.
    fn retire_tap(&mut self, tap: Producer<f32>) {
        if let Err(rtrb::PushError::Full(tap)) = self.retire_taps.push(tap) {
            std::mem::forget(tap);
        }
    }

    /// Alimente les prises master actives sans bloquer ni allouer.
    fn push_master_taps(&mut self, frames: usize) {
        for (index, slot) in self.master_taps.iter_mut().enumerate() {
            if !self.shared.master_tap_active[index].load(Ordering::Relaxed) {
                continue;
            }
            let Some(tap) = slot.as_mut() else {
                continue;
            };
            let mut dropped = 0_u64;
            if tap.slots() >= frames * 2 {
                for frame in 0..frames {
                    let _ = tap.push(self.master_l[frame]);
                    let _ = tap.push(self.master_r[frame]);
                }
            } else {
                for frame in 0..frames {
                    if tap.slots() >= 2 {
                        let _ = tap.push(self.master_l[frame]);
                        let _ = tap.push(self.master_r[frame]);
                    } else {
                        dropped += 1;
                    }
                }
            }
            if dropped > 0 {
                self.shared.master_tap_overflows[index].fetch_add(dropped, Ordering::Relaxed);
            }
        }
    }

    /// Rend un bloc master et cue entrelacés stéréo, sans allocation.
    pub fn render(&mut self, master: &mut [f32], cue: &mut [f32]) {
        self.beat_phase = load_f32(&self.shared.master_beat_phase);
        self.drain_commands();
        master.fill(0.0);
        cue.fill(0.0);
        let frames = (master.len() / 2).min(cue.len() / 2);
        self.shared
            .buffer_frames
            .store(frames.min(u32::MAX as usize) as u32, Ordering::Relaxed);
        let crossfader = load_f32(&self.shared.crossfader);
        let curve =
            CrossfaderCurve::from_index(self.shared.crossfader_curve.load(Ordering::Relaxed));
        let (gain_a, gain_b) = if self.shared.thru.load(Ordering::Relaxed) != 0 {
            (1.0, 1.0)
        } else {
            gains(curve, crossfader)
        };
        let master_volume = load_f32(&self.shared.master_volume);
        let mut deck_bpms = [120.0_f32; DECK_COUNT];
        for deck_index in 0..DECK_COUNT {
            self.decks[deck_index].set_volume(load_f32(&self.shared.deck_volume[deck_index]));
            for band in [EqBand::Low, EqBand::Mid, EqBand::High] {
                self.equalizers[deck_index].set_gain_db(
                    band,
                    load_f32(&self.shared.eq_gain_db[deck_index][band as usize]),
                );
            }
            self.filters[deck_index].set_knob(load_f32(&self.shared.filter_knob[deck_index]));
            self.filters[deck_index]
                .set_resonance(load_f32(&self.shared.filter_resonance[deck_index]));
            deck_bpms[deck_index] = self.shared.track_bpm(deck_index).unwrap_or(120.0);
            for slot in 0..EFFECT_SLOTS {
                let kind = EffectKind::from_index(
                    self.shared.deck_effect_kind[deck_index][slot].load(Ordering::Relaxed),
                );
                let amount = load_f32(&self.shared.deck_effect_amount[deck_index][slot]);
                let mix = load_f32(&self.shared.deck_effect_mix[deck_index][slot]);
                self.deck_effects[deck_index].set_slot(slot, kind, amount, mix);
            }
        }
        for slot in 0..EFFECT_SLOTS {
            let kind = EffectKind::from_index(
                self.shared.master_effect_kind[slot].load(Ordering::Relaxed),
            );
            let amount = load_f32(&self.shared.master_effect_amount[slot]);
            let mix = load_f32(&self.shared.master_effect_mix[slot]);
            self.master_effects.set_slot(slot, kind, amount, mix);
        }
        let master_bpm = self.master_bpm();
        let cue_deck = self.shared.cue_deck();

        let mut offset = 0;
        while offset < frames {
            let count = (frames - offset).min(MAX_BLOCK);
            for deck_index in 0..DECK_COUNT {
                self.decks[deck_index].render(&mut self.deck_buffers[deck_index][..count * 2]);
            }
            for deck_index in 0..DECK_COUNT {
                for index in 0..count {
                    let base = index * 2;
                    let left = self.deck_buffers[deck_index][base];
                    let right = self.deck_buffers[deck_index][base + 1];
                    let (left, right) = self.equalizers[deck_index].process_stereo(left, right);
                    let (left, right) = self.filters[deck_index].process_stereo(left, right);
                    let (left, right) = self.deck_effects[deck_index].process_stereo(
                        left,
                        right,
                        deck_bpms[deck_index],
                    );
                    self.deck_buffers[deck_index][base] = left;
                    self.deck_buffers[deck_index][base + 1] = right;
                }
            }
            for index in 0..count {
                let base = index * 2;
                let mut mixed_left = 0.0_f32;
                let mut mixed_right = 0.0_f32;
                for (deck_index, buffer) in self.deck_buffers.iter().enumerate() {
                    let gain = match deck_index {
                        0 => gain_a,
                        1 => gain_b,
                        _ => 1.0,
                    };
                    mixed_left += buffer[base] * gain;
                    mixed_right += buffer[base + 1] * gain;
                }
                self.master_l[index] = mixed_left * master_volume;
                self.master_r[index] = mixed_right * master_volume;
                self.cue_l[index] = self.deck_buffers[cue_deck][base];
                self.cue_r[index] = self.deck_buffers[cue_deck][base + 1];
            }
            self.sampler.process_block(
                &mut self.master_l[..count],
                &mut self.master_r[..count],
                &mut self.cue_l[..count],
                &mut self.cue_r[..count],
                master_bpm,
            );
            for index in 0..count {
                let (left, right) = self.master_effects.process_stereo(
                    self.master_l[index],
                    self.master_r[index],
                    master_bpm,
                );
                self.master_l[index] = left;
                self.master_r[index] = right;
            }
            self.limiter
                .process(&mut self.master_l[..count], &mut self.master_r[..count]);
            self.cue_limiter
                .process(&mut self.cue_l[..count], &mut self.cue_r[..count]);
            self.push_master_taps(count);

            if let Some(mut capture) = self.capture.take() {
                let remaining = capture.frames.saturating_sub(capture.written);
                let take = remaining.min(count);
                if take > 0 {
                    if let Some(sample_arc) = capture.sample.as_mut() {
                        if let Some(sample) = Arc::get_mut(sample_arc) {
                            let start = capture.written;
                            match capture.source {
                                CaptureSource::Deck(deck) => {
                                    let deck = deck.min(DECK_COUNT - 1);
                                    for frame in 0..take {
                                        sample.left[start + frame] =
                                            self.deck_buffers[deck][frame * 2];
                                        sample.right[start + frame] =
                                            self.deck_buffers[deck][frame * 2 + 1];
                                    }
                                }
                                CaptureSource::Master => {
                                    for frame in 0..take {
                                        sample.left[start + frame] = self.master_l[frame];
                                        sample.right[start + frame] = self.master_r[frame];
                                    }
                                }
                            }
                        }
                    }
                    capture.written += take;
                }
                if capture.written >= capture.frames {
                    if let Some(sample) = capture.sample.take() {
                        let index = capture.index.min(SAMPLER_TOTAL_PADS - 1);
                        let bank = index / SAMPLER_PADS;
                        let pad = index % SAMPLER_PADS;
                        if let Some(old) = self.sampler.set_sample(bank, pad, Some(sample)) {
                            self.retire_sample(old);
                        }
                    }
                } else {
                    self.capture = Some(capture);
                }
            }

            self.beat_phase = (self.beat_phase
                + count as f32 / self.sample_rate * master_bpm / 60.0)
                .rem_euclid(1.0);
            for index in 0..count {
                let frame = (offset + index) * 2;
                master[frame] = self.master_l[index];
                master[frame + 1] = self.master_r[index];
                let cue_frame = (offset + index) * 2;
                cue[cue_frame] = self.cue_l[index];
                cue[cue_frame + 1] = self.cue_r[index];
                self.master_meter
                    .push_stereo(self.master_l[index], self.master_r[index]);
                self.cue_meter
                    .push_stereo(self.cue_l[index], self.cue_r[index]);
            }
            offset += count;
        }
        store_f32(&self.shared.master_beat_phase, self.beat_phase);
        store_f32(&self.shared.master_peak, self.master_meter.peak());
        store_f32(&self.shared.master_rms, self.master_meter.rms());
        store_f32(&self.shared.cue_peak, self.cue_meter.peak());
        store_f32(&self.shared.cue_rms, self.cue_meter.rms());
        store_f32(&self.shared.limiter_gain, self.limiter.current_gain());
        self.shared
            .sampler_recording
            .store(self.capture.is_some(), Ordering::Relaxed);
        self.shared.sampler_active_pads.store(
            self.sampler.active_count().min(u32::MAX as usize) as u32,
            Ordering::Relaxed,
        );
        for deck in 0..DECK_COUNT {
            self.shared.deck_underruns[deck].store(self.decks[deck].underruns(), Ordering::Relaxed);
            self.shared.deck_playing[deck].store(
                self.decks[deck].state() == crate::deck::PlaybackState::Playing,
                Ordering::Relaxed,
            );
            if self.decks[deck].state() == crate::deck::PlaybackState::Stopped {
                if let Some(consumer) = self.decks[deck].take_consumer() {
                    self.retire_consumer(consumer);
                }
            }
        }
    }
}

fn load_f32(value: &AtomicU32) -> f32 {
    f32::from_bits(value.load(Ordering::Relaxed))
}

fn store_f32(value: &AtomicU32, sample: f32) {
    value.store(sample.to_bits(), Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    fn engine_with_tone(sample_rate: f32, amplitude: f32) -> (Engine, EngineHandle) {
        let (mut engine, mut handle) = Engine::new(sample_rate);
        let (mut producer, consumer) = RingBuffer::new(48_000 * 2);
        for index in 0..48_000 {
            let sample =
                amplitude * (2.0 * std::f32::consts::PI * 440.0 * index as f32 / sample_rate).sin();
            producer.push(sample).expect("left");
            producer.push(sample).expect("right");
        }
        handle.attach_deck(0, consumer).expect("attach");
        engine.drain_commands();
        (engine, handle)
    }

    #[test]
    fn crossfader_at_a_plays_deck_a() {
        let (mut engine, handle) = engine_with_tone(48_000.0, 0.25);
        handle.set_crossfader(0.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn master_never_exceeds_ceiling() {
        let (mut engine, handle) = engine_with_tone(48_000.0, 4.0);
        handle.set_master_volume(2.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        let peak = master.iter().fold(0.0_f32, |acc, s| acc.max(s.abs()));
        assert!(peak <= engine.limiter.ceiling() + 1e-6, "peak = {peak}");
    }

    #[test]
    fn cue_contains_deck_b_before_crossfader() {
        let (mut engine, handle) = engine_with_tone(48_000.0, 0.25);
        handle.set_crossfader(0.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        assert!(cue.iter().all(|sample| sample.abs() < 1e-6));
    }

    #[test]
    fn cue_is_limited_on_deck_b() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        for (deck, frequency) in [(0, 440.0_f32), (1, 660.0_f32)] {
            let (mut producer, consumer) = RingBuffer::new(96_000);
            for index in 0..48_000 {
                let sample =
                    2.0 * (2.0 * std::f32::consts::PI * frequency * index as f32 / 48_000.0).sin();
                producer.push(sample).expect("left");
                producer.push(sample).expect("right");
            }
            handle.attach_deck(deck, consumer).expect("attach");
        }
        handle.set_crossfader(0.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        for _ in 0..4 {
            engine.render(&mut master, &mut cue);
        }
        let cue_peak = cue
            .iter()
            .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        assert!(cue_peak > 0.1, "cue silencieux");
        assert!(
            cue_peak <= engine.cue_limiter.ceiling() + 1e-6,
            "cue peak = {cue_peak}"
        );
    }

    #[test]
    fn limiter_latency_uses_the_engine_rate() {
        let (engine, _handle) = Engine::new(96_000.0);
        assert_eq!(engine.limiter_latency_frames(), 144);
    }

    #[test]
    fn deck_underruns_are_exposed_to_the_ui() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let (_producer, consumer) = RingBuffer::new(2);
        handle.attach_deck(0, consumer).expect("attach");
        let mut master = vec![0.0; 8];
        let mut cue = vec![0.0; 8];
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.deck_underruns(0), 1);
    }

    #[test]
    fn commands_drive_playback_state() {
        let (mut engine, mut handle) = engine_with_tone(48_000.0, 0.25);
        handle.pause(0).expect("pause");
        engine.drain_commands();
        assert_eq!(engine.decks[0].state(), crate::deck::PlaybackState::Paused);
        handle.play(0).expect("play");
        engine.drain_commands();
        assert_eq!(engine.decks[0].state(), crate::deck::PlaybackState::Playing);
        handle.seek(0, -3.0).expect("seek");
        engine.drain_commands();
        assert_eq!(engine.decks[0].seek_seconds(), 0.0);
        handle.stop(0).expect("stop");
        engine.drain_commands();
        assert_eq!(engine.decks[0].state(), crate::deck::PlaybackState::Stopped);
    }

    #[test]
    fn sync_and_track_info_are_managed_by_engine() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let mut master = vec![0.0; 16];
        let mut cue = vec![0.0; 16];
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.track_bpm(0), None);
        assert_eq!(handle.sync_pair(), None);
        handle.set_track_info(0, Some(128.0)).expect("bpm");
        handle.set_track_info(1, Some(124.0)).expect("bpm");
        handle.set_sync([false, true], 0).expect("sync");
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.track_bpm(0), Some(128.0));
        assert_eq!(handle.sync_pair(), Some((0, 1)));
        handle.set_sync([true, false], 2).expect("sync");
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.sync_pair(), Some((1, 0)));
        handle.set_sync([true, true], 1).expect("sync");
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.sync_pair(), Some((0, 1)));
        handle.set_sync([true, false], 1).expect("sync");
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.sync_pair(), None);
        handle.set_track_info(0, Some(f32::NAN)).expect("bpm");
        engine.render(&mut master, &mut cue);
        assert_eq!(handle.track_bpm(0), None);
    }

    #[test]
    fn deck_playing_is_exposed_to_the_ui() {
        let (mut engine, mut handle) = engine_with_tone(48_000.0, 0.25);
        let mut master = vec![0.0; 512 * 2];
        let mut cue = vec![0.0; 512 * 2];
        assert!(!handle.deck_playing(0));
        engine.render(&mut master, &mut cue);
        assert!(handle.deck_playing(0));
        handle.pause(0).expect("pause");
        engine.render(&mut master, &mut cue);
        assert!(!handle.deck_playing(0));
        handle.play(0).expect("play");
        engine.render(&mut master, &mut cue);
        assert!(handle.deck_playing(0));
        handle.brake(0, 32).expect("brake");
        engine.render(&mut master, &mut cue);
        assert!(!handle.deck_playing(0));
    }

    #[test]
    fn brake_stops_deck_and_retires_consumer() {
        let (mut engine, mut handle) = engine_with_tone(48_000.0, 0.25);
        handle.set_crossfader(0.0);
        handle.brake(0, 256).expect("brake");
        let mut master = vec![0.0; 256 * 2];
        let mut cue = vec![0.0; 256 * 2];
        engine.render(&mut master, &mut cue);
        assert_eq!(engine.decks[0].state(), crate::deck::PlaybackState::Stopped);
        assert!(engine.decks[0].take_consumer().is_none());
        assert!(master.iter().any(|sample| sample.abs() > 0.01));
    }

    #[test]
    fn settings_are_clamped_and_visible() {
        let (_engine, handle) = Engine::new(48_000.0);
        handle.set_crossfader(-1.0);
        assert_eq!(handle.crossfader(), 0.0);
        handle.set_crossfader(2.0);
        assert_eq!(handle.crossfader(), 1.0);
        handle.set_curve(CrossfaderCurve::Dip);
        assert_eq!(handle.curve(), CrossfaderCurve::Dip);
        handle.set_thru(true);
        assert!(handle.thru());
        handle.set_master_volume(3.0);
        assert_eq!(handle.master_volume(), 2.0);
        handle.set_deck_volume(0, 0.5);
        assert_eq!(handle.deck_volume(0), 0.5);
        handle.set_eq_gain_db(0, EqBand::Low, -80.0);
        assert_eq!(handle.eq_gain_db(0, EqBand::Low), -60.0);
        handle.set_filter_knob(0, 0.4);
        assert_eq!(handle.filter_knob(0), 0.4);
        handle.set_filter_resonance(0, 0.7);
        assert_eq!(handle.filter_resonance(0), 0.7);
    }

    #[test]
    fn thru_mixes_both_decks_and_updates_meters() {
        let (mut engine, handle) = engine_with_tone(48_000.0, 0.25);
        handle.set_thru(true);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|sample| sample.abs() > 0.01));
        let meters = handle.meters();
        assert!(meters.master_peak > 0.0);
        assert!(meters.master_rms > 0.0);
        assert!(meters.limiter_gain <= 1.0);
    }

    #[test]
    fn render_handles_blocks_larger_than_the_scratch_size() {
        let (mut engine, _handle) = Engine::new(48_000.0);
        let mut master = vec![0.0; (MAX_BLOCK + 32) * 2];
        let mut cue = vec![0.0; (MAX_BLOCK + 32) * 2];
        engine.render(&mut master, &mut cue);
        assert_eq!(master.len(), (MAX_BLOCK + 32) * 2);
        assert_eq!(cue.len(), (MAX_BLOCK + 32) * 2);
    }

    #[test]
    fn effect_settings_are_clamped_and_visible() {
        let (_engine, handle) = Engine::new(48_000.0);
        handle.set_deck_effect(0, 0, EffectKind::Echo, 2.0, -1.0);
        assert_eq!(handle.deck_effect(0, 0), (EffectKind::Echo, 1.0, 0.0));
        handle.set_master_effect(2, EffectKind::Filter, 0.5, 0.7);
        assert_eq!(handle.master_effect(2), (EffectKind::Filter, 0.5, 0.7));
    }

    #[test]
    fn deck_effect_changes_output_and_limiter_stays_last() {
        let (mut engine, handle) = engine_with_tone(48_000.0, 0.25);
        handle.set_crossfader(0.0);
        handle.set_deck_effect(0, 0, EffectKind::Noise, 1.0, 1.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|sample| sample.abs() > 0.01));
        let peak = master.iter().fold(0.0_f32, |acc, s| acc.max(s.abs()));
        assert!(peak <= engine.limiter.ceiling() + 1e-6, "peak = {peak}");
    }

    #[test]
    fn master_effect_is_applied_before_limiter() {
        let (mut engine, handle) = engine_with_tone(48_000.0, 0.25);
        handle.set_crossfader(0.0);
        handle.set_master_effect(0, EffectKind::Noise, 1.0, 1.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|sample| sample.abs() > 0.01));
        let peak = master.iter().fold(0.0_f32, |acc, s| acc.max(s.abs()));
        assert!(peak <= engine.limiter.ceiling() + 1e-6, "peak = {peak}");
    }

    #[test]
    fn command_queue_reports_saturation() {
        let (_engine, mut handle) = Engine::new(48_000.0);
        for _ in 0..64 {
            handle.play(0).expect("commande");
        }
        assert!(handle.play(0).is_err());
    }

    fn attach_tone(engine: &mut Engine, handle: &mut EngineHandle, deck: usize, amplitude: f32) {
        let (mut producer, consumer) = RingBuffer::new(48_000 * 2);
        for frame in 0..48_000 {
            let sample =
                (std::f32::consts::TAU * 440.0 * frame as f32 / 48_000.0).sin() * amplitude;
            producer.push(sample).expect("left");
            producer.push(sample).expect("right");
        }
        handle.attach_deck(deck, consumer).expect("attach");
        engine.drain_commands();
    }

    fn sampler_sample(bpm: Option<f32>, amplitude: f32) -> Arc<SamplerSample> {
        let mut mono = Vec::with_capacity(4_096);
        for frame in 0..4_096 {
            mono.push((std::f32::consts::TAU * 880.0 * frame as f32 / 48_000.0).sin() * amplitude);
        }
        Arc::new(SamplerSample::from_mono(48_000, bpm, &mono))
    }

    #[test]
    fn sampler_pad_routes_to_master_and_cue() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        let sample = Arc::new(SamplerSample::from_mono(48_000, None, &vec![0.25; 2_048]));
        handle
            .set_sampler_sample(0, 0, Some(Arc::clone(&sample)))
            .expect("sample");
        handle
            .set_sampler_config(
                0,
                0,
                PadConfig {
                    master: true,
                    cue: false,
                    ..PadConfig::default()
                },
            )
            .expect("config");
        handle.trigger_sampler(0, 0, 1.0).expect("trigger");
        let mut master = vec![0.0; 2 * 1_024];
        let mut cue = vec![0.0; 2 * 1_024];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|value| value.abs() > 0.05));
        assert!(cue.iter().all(|value| value.abs() < 1e-4));

        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle
            .set_sampler_sample(0, 0, Some(sample))
            .expect("sample");
        handle
            .set_sampler_config(
                0,
                0,
                PadConfig {
                    master: false,
                    cue: true,
                    ..PadConfig::default()
                },
            )
            .expect("config");
        handle.trigger_sampler(0, 0, 1.0).expect("trigger");
        let mut master = vec![0.0; 2 * 1_024];
        let mut cue = vec![0.0; 2 * 1_024];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().all(|value| value.abs() < 1e-4));
        assert!(cue.iter().any(|value| value.abs() > 0.05));
    }

    #[test]
    fn loop_recorder_captures_deck_and_master_into_pad() {
        for source in [CaptureSource::Deck(0), CaptureSource::Master] {
            let (mut engine, mut handle) = Engine::new(48_000.0);
            attach_tone(&mut engine, &mut handle, 0, 0.2);
            handle
                .start_sampler_capture(2, 5, source, 512)
                .expect("capture");
            let mut master = vec![0.0; 2 * 1_024];
            let mut cue = vec![0.0; 2 * 1_024];
            engine.render(&mut master, &mut cue);
            assert!(!handle.sampler_recording(), "capture non terminée");
            handle.set_deck_volume(0, 0.0);
            handle.trigger_sampler(2, 5, 1.0).expect("trigger");
            let mut master = vec![0.0; 2 * 1_024];
            let mut cue = vec![0.0; 2 * 1_024];
            engine.render(&mut master, &mut cue);
            assert!(
                master.iter().any(|value| value.abs() > 0.02),
                "pad capturé silencieux pour {source:?}"
            );
            handle.drain_retired();
        }
    }

    #[test]
    fn four_decks_mix_crossfader_and_cue_selection() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        attach_tone(&mut engine, &mut handle, 2, 0.25);
        handle.set_crossfader(0.0);
        handle.set_deck_volume(2, 0.5);
        assert_eq!(handle.deck_volume(2), 0.5);
        let mut master = vec![0.0; 2 * 2_048];
        let mut cue = vec![0.0; 2 * 2_048];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|value| value.abs() > 0.02));
        assert!(cue.iter().all(|value| value.abs() < 1e-4));
        handle.set_cue_deck(2);
        let mut master = vec![0.0; 2 * 2_048];
        let mut cue = vec![0.0; 2 * 2_048];
        engine.render(&mut master, &mut cue);
        assert!(cue.iter().any(|value| value.abs() > 0.02));
    }

    #[test]
    fn deck_c_filter_effect_and_master_limiter_stay_bounded() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        attach_tone(&mut engine, &mut handle, 2, 0.25);
        handle.set_crossfader(0.0);
        handle.set_filter_knob(2, 0.8);
        handle.set_filter_resonance(2, 0.7);
        handle.set_deck_effect(2, 0, EffectKind::Noise, 1.0, 1.0);
        handle.set_master_volume(2.0);
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        assert!(master.iter().any(|value| value.abs() > 0.01));
        let peak = master
            .iter()
            .fold(0.0_f32, |acc, value| acc.max(value.abs()));
        assert!(peak <= engine.limiter.ceiling() + 1e-6, "peak = {peak}");
    }

    #[test]
    fn sampler_trigger_reads_and_advances_master_beat_phase() {
        let (mut engine, mut handle) = Engine::new(48_000.0);
        handle.set_master_beat_phase(0.25);
        let sample = sampler_sample(Some(120.0), 0.1);
        handle
            .set_sampler_sample(0, 1, Some(sample))
            .expect("sample");
        handle.trigger_sampler(0, 1, 1.0).expect("trigger");
        let mut master = vec![0.0; 2 * 4_800];
        let mut cue = vec![0.0; 2 * 4_800];
        engine.render(&mut master, &mut cue);
        let phase = handle.master_beat_phase();
        assert!((phase - 0.45).abs() < 0.001, "phase = {phase}");
        handle.drain_retired();
    }
}
