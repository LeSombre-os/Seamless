//! Contrôle de lecture atomique partagé entre UI, worker et callback.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};

/// Sentinelle d'absence de demande de seek.
const NO_SEEK: u64 = u64::MAX;
/// Déplacement maximal du scratch, en trames (3 s à 48 kHz).
const MAX_SCRATCH_OFFSET: i64 = 144_000;

/// Paramètres atomiques d'une platine.
#[derive(Debug)]
pub struct PlaybackControl {
    pitch_semitones: AtomicU32,
    sync_correction: AtomicU32,
    current_rate: AtomicU32,
    key_lock: AtomicBool,
    scratch: AtomicBool,
    scratch_offset: AtomicI64,
    slip: AtomicBool,
    slip_target: AtomicU64,
    seek_request: AtomicU64,
    seek_lock: AtomicBool,
    seek_request_generation: AtomicU64,
    seek_generation: AtomicU64,
    seek_target: AtomicU64,
    seek_ack: AtomicU64,
    seek_ack_target: AtomicU64,
    seek_drain_ack: AtomicU64,
    seek_handshake: AtomicBool,
    seek_preroll: AtomicU64,
    position_frames: AtomicU64,
    audible_position_frames: AtomicU64,
    stretch_input_latency: AtomicU32,
    stretch_output_latency: AtomicU32,
    braking: AtomicBool,
    brake_ms: AtomicU32,
    start_ms: AtomicU32,
    loop_start: AtomicU64,
    loop_end: AtomicU64,
    loop_active: AtomicBool,
}

impl Default for PlaybackControl {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackControl {
    /// Crée un contrôle neutre : pitch 0, correction 0, Key Lock actif.
    pub fn new() -> Self {
        Self {
            pitch_semitones: AtomicU32::new(0.0_f32.to_bits()),
            sync_correction: AtomicU32::new(0.0_f32.to_bits()),
            current_rate: AtomicU32::new(1.0_f32.to_bits()),
            key_lock: AtomicBool::new(true),
            scratch: AtomicBool::new(false),
            scratch_offset: AtomicI64::new(0),
            slip: AtomicBool::new(false),
            slip_target: AtomicU64::new(0),
            seek_request: AtomicU64::new(NO_SEEK),
            seek_lock: AtomicBool::new(false),
            seek_request_generation: AtomicU64::new(0),
            seek_generation: AtomicU64::new(0),
            seek_target: AtomicU64::new(0),
            seek_ack: AtomicU64::new(0),
            seek_ack_target: AtomicU64::new(0),
            seek_drain_ack: AtomicU64::new(0),
            seek_handshake: AtomicBool::new(false),
            seek_preroll: AtomicU64::new(0),
            position_frames: AtomicU64::new(0),
            audible_position_frames: AtomicU64::new(0),
            stretch_input_latency: AtomicU32::new(0),
            stretch_output_latency: AtomicU32::new(0),
            braking: AtomicBool::new(false),
            brake_ms: AtomicU32::new(250),
            start_ms: AtomicU32::new(50),
            loop_start: AtomicU64::new(0),
            loop_end: AtomicU64::new(0),
            loop_active: AtomicBool::new(false),
        }
    }

    /// Règle le pitch en demi-tons, borné à ±24.
    pub fn set_pitch_semitones(&self, semitones: f32) {
        let clamped = semitones.clamp(-24.0, 24.0);
        self.pitch_semitones
            .store(clamped.to_bits(), Ordering::Relaxed);
    }

    /// Pitch courant en demi-tons.
    pub fn pitch_semitones(&self) -> f32 {
        f32::from_bits(self.pitch_semitones.load(Ordering::Relaxed))
    }

    /// Taux de base imposé par le pitch, indépendamment du sync.
    pub fn base_rate(&self) -> f32 {
        2.0_f32.powf(self.pitch_semitones() / 12.0)
    }

    /// Règle la correction de sync, bornée à ±2 %.
    pub fn set_sync_correction(&self, correction: f32) {
        let clamped = correction.clamp(-0.02, 0.02);
        self.sync_correction
            .store(clamped.to_bits(), Ordering::Relaxed);
    }

    /// Correction de sync courante.
    pub fn sync_correction(&self) -> f32 {
        f32::from_bits(self.sync_correction.load(Ordering::Relaxed))
    }

    /// Taux demandé au worker : pitch multiplié par la correction de sync.
    pub fn target_rate(&self) -> f32 {
        self.base_rate() * (1.0 + self.sync_correction())
    }

    /// Publie le taux réellement appliqué par le worker.
    pub fn publish_rate(&self, rate: f32) {
        self.current_rate.store(rate.to_bits(), Ordering::Relaxed);
    }

    /// Taux réellement appliqué.
    pub fn current_rate(&self) -> f32 {
        f32::from_bits(self.current_rate.load(Ordering::Relaxed))
    }

    /// Active ou coupe le Key Lock.
    pub fn set_key_lock(&self, enabled: bool) {
        self.key_lock.store(enabled, Ordering::Relaxed);
    }

    /// État du Key Lock.
    pub fn key_lock(&self) -> bool {
        self.key_lock.load(Ordering::Relaxed)
    }

    /// Active ou coupe le scratch.
    pub fn set_scratch(&self, enabled: bool) {
        self.scratch.store(enabled, Ordering::Relaxed);
    }

    /// État du scratch.
    pub fn scratch(&self) -> bool {
        self.scratch.load(Ordering::Relaxed)
    }

    /// Déplacement du scratch relativement au point de départ, borné à ±3 s.
    pub fn set_scratch_offset(&self, frames: i64) {
        self.scratch_offset.store(
            frames.clamp(-MAX_SCRATCH_OFFSET, MAX_SCRATCH_OFFSET),
            Ordering::Relaxed,
        );
    }

    /// Déplacement courant du scratch en trames.
    pub fn scratch_offset(&self) -> i64 {
        self.scratch_offset.load(Ordering::Relaxed)
    }

    /// Active ou coupe le mode Slip.
    pub fn set_slip(&self, enabled: bool) {
        self.slip.store(enabled, Ordering::Relaxed);
    }

    /// État du mode Slip.
    pub fn slip(&self) -> bool {
        self.slip.load(Ordering::Relaxed)
    }

    /// Publie la position virtuelle à rejoindre à la fin du Slip.
    pub fn set_slip_target(&self, frames: u64) {
        self.slip_target.store(frames, Ordering::Relaxed);
    }

    /// Position virtuelle du Slip.
    pub fn slip_target(&self) -> u64 {
        self.slip_target.load(Ordering::Relaxed)
    }

    fn lock_seek(&self) {
        while self
            .seek_lock
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::hint::spin_loop();
        }
    }

    fn unlock_seek(&self) {
        self.seek_lock.store(false, Ordering::Release);
    }

    /// Demande un seek en trames ; la dernière demande écrase la précédente.
    pub fn request_seek(&self, frames: u64) {
        self.lock_seek();
        let generation = self.seek_generation.load(Ordering::Relaxed).wrapping_add(1);
        self.seek_request_generation
            .store(generation, Ordering::Relaxed);
        self.seek_target.store(frames, Ordering::Relaxed);
        self.seek_generation.store(generation, Ordering::Release);
        self.seek_request.store(frames, Ordering::Relaxed);
        self.unlock_seek();
    }

    /// Consomme la demande de seek avec sa génération, une seule fois.
    pub(crate) fn take_seek_with_generation(&self) -> Option<(u64, u64)> {
        self.lock_seek();
        let frames = self.seek_request.swap(NO_SEEK, Ordering::Relaxed);
        let generation = self.seek_request_generation.load(Ordering::Relaxed);
        self.unlock_seek();
        (frames != NO_SEEK).then_some((frames, generation))
    }

    /// Consomme la demande de seek, une seule fois.
    pub fn take_seek_request(&self) -> Option<u64> {
        self.take_seek_with_generation().map(|(frames, _)| frames)
    }

    /// Dernière génération de seek demandée.
    pub fn seek_generation(&self) -> u64 {
        self.seek_generation.load(Ordering::Acquire)
    }

    /// Dernière cible de seek demandée, en trames.
    pub fn seek_target(&self) -> u64 {
        self.seek_target.load(Ordering::Relaxed)
    }

    /// Signale que le décodeur a traité la génération et publié la cible atteinte.
    pub fn acknowledge_seek(&self, generation: u64, target_frames: u64) {
        self.seek_ack_target.store(target_frames, Ordering::Relaxed);
        self.seek_ack.store(generation, Ordering::Release);
    }

    /// Dernière génération acquittée par le décodeur.
    pub fn seek_ack(&self) -> u64 {
        self.seek_ack.load(Ordering::Acquire)
    }

    /// Cible atteinte associée au dernier acquittement décodeur.
    pub fn seek_ack_target(&self) -> u64 {
        self.seek_ack_target.load(Ordering::Relaxed)
    }

    /// Signale que le worker a vidé son ring source pour cette génération.
    pub fn acknowledge_seek_drain(&self, generation: u64) {
        self.seek_drain_ack.store(generation, Ordering::Release);
    }

    /// Dernière génération vidée par le worker.
    pub fn seek_drain_ack(&self) -> u64 {
        self.seek_drain_ack.load(Ordering::Acquire)
    }

    /// Active le handshake décodeur/worker autour des seeks.
    pub fn set_seek_handshake(&self, enabled: bool) {
        self.seek_handshake.store(enabled, Ordering::Release);
    }

    /// État du handshake de seek.
    pub fn seek_handshake(&self) -> bool {
        self.seek_handshake.load(Ordering::Acquire)
    }

    /// Règle le nombre de trames de pré-roll lues avant la cible de seek.
    pub fn set_seek_preroll(&self, frames: u64) {
        self.seek_preroll.store(frames, Ordering::Release);
    }

    /// Nombre de trames de pré-roll pour le seek.
    pub fn seek_preroll(&self) -> u64 {
        self.seek_preroll.load(Ordering::Acquire)
    }

    /// Publie la position de lecture en trames.
    pub fn publish_position(&self, frames: u64) {
        self.position_frames.store(frames, Ordering::Relaxed);
    }

    /// Position de lecture courante en trames.
    pub fn position_frames(&self) -> u64 {
        self.position_frames.load(Ordering::Relaxed)
    }

    /// Publie la position audible estimée en trames (latence ring et stretch déduite).
    pub fn publish_audible_position(&self, frames: u64) {
        self.audible_position_frames
            .store(frames, Ordering::Relaxed);
    }

    /// Position audible estimée en trames.
    pub fn audible_position_frames(&self) -> u64 {
        self.audible_position_frames.load(Ordering::Relaxed)
    }

    /// Publie les latences internes du time-stretch (entrée, sortie) en trames.
    pub fn set_stretch_latency(&self, input_frames: usize, output_frames: usize) {
        let clamp = |frames: usize| frames.min(u32::MAX as usize) as u32;
        self.stretch_input_latency
            .store(clamp(input_frames), Ordering::Relaxed);
        self.stretch_output_latency
            .store(clamp(output_frames), Ordering::Relaxed);
    }

    /// Latences internes estimées du time-stretch (entrée, sortie) en trames.
    pub fn stretch_latency(&self) -> (u32, u32) {
        (
            self.stretch_input_latency.load(Ordering::Relaxed),
            self.stretch_output_latency.load(Ordering::Relaxed),
        )
    }

    /// Active ou coupe le freinage (vitesse ramenée à zéro).
    pub fn set_braking(&self, enabled: bool) {
        self.braking.store(enabled, Ordering::Relaxed);
    }

    /// État du freinage.
    pub fn braking(&self) -> bool {
        self.braking.load(Ordering::Relaxed)
    }

    /// Règle la durée du brake, bornée entre 50 et 2 000 ms.
    pub fn set_brake_ms(&self, milliseconds: u32) {
        self.brake_ms
            .store(milliseconds.clamp(50, 2_000), Ordering::Relaxed);
    }

    /// Durée du brake en millisecondes.
    pub fn brake_ms(&self) -> u32 {
        self.brake_ms.load(Ordering::Relaxed)
    }

    /// Règle la durée de la rampe de démarrage, bornée entre 50 et 2 000 ms.
    pub fn set_start_ms(&self, milliseconds: u32) {
        self.start_ms
            .store(milliseconds.clamp(50, 2_000), Ordering::Relaxed);
    }

    /// Durée de la rampe de démarrage en millisecondes.
    pub fn start_ms(&self) -> u32 {
        self.start_ms.load(Ordering::Relaxed)
    }

    /// Active une boucle sur `[start_frames, end_frames[` ; refuse une plage vide.
    pub fn set_loop(&self, start_frames: u64, end_frames: u64) -> bool {
        if start_frames >= end_frames {
            self.clear_loop();
            return false;
        }
        self.loop_active.store(false, Ordering::Release);
        self.loop_start.store(start_frames, Ordering::Relaxed);
        self.loop_end.store(end_frames, Ordering::Relaxed);
        self.loop_active.store(true, Ordering::Release);
        true
    }

    /// Désactive la boucle courante.
    pub fn clear_loop(&self) {
        self.loop_active.store(false, Ordering::Release);
    }

    /// Plage de boucle active en trames, si elle est valide.
    pub fn loop_range(&self) -> Option<(u64, u64)> {
        if !self.loop_active.load(Ordering::Acquire) {
            return None;
        }
        let start = self.loop_start.load(Ordering::Relaxed);
        let end = self.loop_end.load(Ordering::Relaxed);
        (start < end).then_some((start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_maps_to_rate_and_clamps() {
        let control = PlaybackControl::new();
        control.set_pitch_semitones(12.0);
        assert!((control.base_rate() - 2.0).abs() < 1e-6);
        control.set_pitch_semitones(-12.0);
        assert!((control.base_rate() - 0.5).abs() < 1e-6);
        control.set_pitch_semitones(30.0);
        assert_eq!(control.pitch_semitones(), 24.0);
    }

    #[test]
    fn correction_is_bounded_and_applied() {
        let control = PlaybackControl::new();
        control.set_sync_correction(0.5);
        assert_eq!(control.sync_correction(), 0.02);
        control.set_sync_correction(-0.5);
        assert_eq!(control.sync_correction(), -0.02);
        control.set_pitch_semitones(12.0);
        control.set_sync_correction(0.01);
        assert!((control.target_rate() - 2.02).abs() < 1e-5);
    }

    #[test]
    fn seek_is_consumed_once() {
        let control = PlaybackControl::new();
        assert_eq!(control.take_seek_request(), None);
        control.request_seek(4_800);
        assert_eq!(control.take_seek_request(), Some(4_800));
        assert_eq!(control.take_seek_request(), None);
    }

    #[test]
    fn loop_range_is_set_and_cleared() {
        let control = PlaybackControl::new();
        assert_eq!(control.loop_range(), None);
        assert!(!control.set_loop(100, 100));
        assert!(!control.set_loop(200, 100));
        assert!(control.set_loop(100, 200));
        assert_eq!(control.loop_range(), Some((100, 200)));
        control.clear_loop();
        assert_eq!(control.loop_range(), None);
    }

    #[test]
    fn seek_handshake_tracks_generation_and_ack() {
        let control = PlaybackControl::new();
        assert!(!control.seek_handshake());
        control.set_seek_handshake(true);
        assert!(control.seek_handshake());
        control.request_seek(1_200);
        assert_eq!(control.seek_generation(), 1);
        assert_eq!(control.take_seek_with_generation(), Some((1_200, 1)));
        assert_eq!(control.take_seek_with_generation(), None);
        control.acknowledge_seek(1, 1_200);
        assert_eq!(control.seek_ack(), 1);
        assert_eq!(control.seek_ack_target(), 1_200);
        assert!(control.seek_drain_ack() < control.seek_ack());
        control.acknowledge_seek_drain(1);
        assert!(control.seek_drain_ack() >= control.seek_ack());
        control.request_seek(9_600);
        assert_eq!(control.seek_generation(), 2);
        assert_eq!(control.take_seek_request(), Some(9_600));
    }

    #[test]
    fn published_values_are_visible() {
        let control = PlaybackControl::new();
        control.publish_rate(1.25);
        control.publish_position(9_600);
        control.publish_audible_position(4_800);
        control.set_stretch_latency(5_760, 1_440);
        assert_eq!(control.current_rate(), 1.25);
        assert_eq!(control.position_frames(), 9_600);
        assert_eq!(control.audible_position_frames(), 4_800);
        assert_eq!(control.stretch_latency(), (5_760, 1_440));
        assert!(control.key_lock());
        control.set_key_lock(false);
        control.set_scratch(true);
        assert!(!control.key_lock());
        assert!(control.scratch());
    }

    #[test]
    fn slip_state_and_target_are_visible() {
        let control = PlaybackControl::new();
        assert!(!control.slip());
        assert_eq!(control.slip_target(), 0);
        control.set_slip_target(48_000);
        control.set_slip(true);
        assert!(control.slip());
        assert_eq!(control.slip_target(), 48_000);
        control.set_slip(false);
        assert!(!control.slip());
    }

    #[test]
    fn scratch_offset_is_clamped_and_visible() {
        let control = PlaybackControl::new();
        control.set_scratch_offset(42_000);
        assert_eq!(control.scratch_offset(), 42_000);
        control.set_scratch_offset(i64::MAX);
        assert_eq!(control.scratch_offset(), MAX_SCRATCH_OFFSET);
        control.set_scratch_offset(i64::MIN);
        assert_eq!(control.scratch_offset(), -MAX_SCRATCH_OFFSET);
    }

    #[test]
    fn brake_and_start_are_bounded_and_visible() {
        let control = PlaybackControl::new();
        assert_eq!(control.brake_ms(), 250);
        assert_eq!(control.start_ms(), 50);
        assert!(!control.braking());
        control.set_brake_ms(10);
        assert_eq!(control.brake_ms(), 50);
        control.set_brake_ms(5_000);
        assert_eq!(control.brake_ms(), 2_000);
        control.set_start_ms(10);
        assert_eq!(control.start_ms(), 50);
        control.set_start_ms(5_000);
        assert_eq!(control.start_ms(), 2_000);
        control.set_braking(true);
        assert!(control.braking());
        control.set_braking(false);
        assert!(!control.braking());
    }
}
