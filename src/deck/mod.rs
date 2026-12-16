//! Platine de lecture temps réel alimentée par un ring buffer lock-free.

pub mod control;
pub mod pads;
pub mod sync;

use rtrb::Consumer;

pub use control::PlaybackControl;
pub use pads::{
    beat_jump_target, default_cue_store_path, load_hot_cues, save_hot_cues, slice_range, HotCue,
    HotCueBank, LoopRoll, SlipClock, HOT_CUE_SLOTS, SLICER_SLICES,
};
pub use sync::{phase_error, sync_deck_pair, SyncController};

/// État de lecture d'une platine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    /// Aucune lecture.
    Stopped,
    /// Lecture active.
    Playing,
    /// Lecture en pause, position conservée.
    Paused,
}

/// Platine stéréo.
#[derive(Debug)]
pub struct Deck {
    consumer: Option<Consumer<f32>>,
    state: PlaybackState,
    volume: f32,
    underruns: u64,
    pitch_percent: f32,
    loop_enabled: bool,
    seek_seconds: f64,
    brake_frames: usize,
}

impl Default for Deck {
    fn default() -> Self {
        Self::new()
    }
}

impl Deck {
    /// Crée une platine vide.
    pub fn new() -> Self {
        Self {
            consumer: None,
            state: PlaybackState::Stopped,
            volume: 1.0,
            underruns: 0,
            pitch_percent: 0.0,
            loop_enabled: false,
            seek_seconds: 0.0,
            brake_frames: 0,
        }
    }

    /// Branche une nouvelle source audio et remet la platine en lecture.
    pub fn attach(&mut self, consumer: Consumer<f32>) {
        self.consumer = Some(consumer);
        self.state = PlaybackState::Playing;
        self.underruns = 0;
        self.brake_frames = 0;
    }

    /// Remplace la source et retourne l'ancienne sans la détruire dans le callback.
    #[cfg(feature = "audio")]
    pub(crate) fn replace_consumer(&mut self, consumer: Consumer<f32>) -> Option<Consumer<f32>> {
        self.state = PlaybackState::Playing;
        self.underruns = 0;
        self.brake_frames = 0;
        self.consumer.replace(consumer)
    }

    /// Retire la source et la retourne pour libération hors callback.
    #[cfg(feature = "audio")]
    pub(crate) fn take_consumer(&mut self) -> Option<Consumer<f32>> {
        self.state = PlaybackState::Stopped;
        self.brake_frames = 0;
        self.consumer.take()
    }

    /// Démarre la lecture.
    pub fn play(&mut self) {
        if self.consumer.is_some() {
            self.state = PlaybackState::Playing;
            self.brake_frames = 0;
        }
    }

    /// Lance un freinage sur `frames` trames de sortie, puis arrête la platine.
    pub fn brake(&mut self, frames: usize) {
        if self.state == PlaybackState::Playing && frames > 0 {
            self.brake_frames = frames;
        } else {
            self.state = PlaybackState::Stopped;
            self.brake_frames = 0;
        }
    }

    /// Met la lecture en pause.
    pub fn pause(&mut self) {
        if self.state == PlaybackState::Playing {
            self.state = PlaybackState::Paused;
        }
    }

    /// Arrête la lecture et vide la source.
    pub fn stop(&mut self) {
        self.state = PlaybackState::Stopped;
        self.consumer = None;
        self.brake_frames = 0;
    }

    /// État courant.
    pub fn state(&self) -> PlaybackState {
        self.state
    }

    /// Règle le volume linéaire.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 2.0);
    }

    /// Volume courant.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Règle le pitch en pourcentage (placeholder Phase 1).
    pub fn set_pitch_percent(&mut self, percent: f32) {
        self.pitch_percent = percent.clamp(-50.0, 50.0);
    }

    /// Pitch courant en pourcentage.
    pub fn pitch_percent(&self) -> f32 {
        self.pitch_percent
    }

    /// Active ou désactive la boucle (placeholder Phase 1).
    pub fn set_loop_enabled(&mut self, enabled: bool) {
        self.loop_enabled = enabled;
    }

    /// Indique si la boucle est active.
    pub fn loop_enabled(&self) -> bool {
        self.loop_enabled
    }

    /// Nombre d'underruns constatés.
    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    /// Demande une position de lecture (placeholder Phase 1, le décodeur
    /// applique le seek hors du callback).
    pub fn seek(&mut self, seconds: f64) {
        self.seek_seconds = seconds.max(0.0);
    }

    /// Dernière position demandée en secondes.
    pub fn seek_seconds(&self) -> f64 {
        self.seek_seconds
    }

    /// Échantillons encore disponibles dans le ring buffer.
    pub fn buffered_samples(&self) -> usize {
        self.consumer
            .as_ref()
            .map_or(0, |consumer| consumer.slots())
    }

    /// Rend un bloc stéréo entrelacé sans allocation.
    pub fn render(&mut self, output: &mut [f32]) {
        output.fill(0.0);
        if self.state != PlaybackState::Playing {
            return;
        }
        let Some(consumer) = self.consumer.as_mut() else {
            return;
        };
        let frames = output.as_chunks_mut::<2>().0.len();
        let playable = if self.brake_frames > 0 {
            frames.min(self.brake_frames)
        } else {
            frames
        };
        for frame in output.as_chunks_mut::<2>().0[..playable].iter_mut() {
            if consumer.slots() < 2 {
                self.underruns = self.underruns.saturating_add(1);
                break;
            }
            let left = consumer.pop().unwrap_or(0.0);
            let right = consumer.pop().unwrap_or(0.0);
            frame[0] = left * self.volume;
            frame[1] = right * self.volume;
        }
        if self.brake_frames > 0 {
            self.brake_frames = self.brake_frames.saturating_sub(playable);
            if self.brake_frames == 0 {
                self.state = PlaybackState::Stopped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtrb::RingBuffer;

    fn deck_with_frames(frames: &[(f32, f32)]) -> Deck {
        let (mut producer, consumer) = RingBuffer::new(16);
        for &(left, right) in frames {
            producer.push(left).expect("left");
            producer.push(right).expect("right");
        }
        let mut deck = Deck::new();
        deck.attach(consumer);
        deck
    }

    #[test]
    fn renders_attached_frames() {
        let mut deck = deck_with_frames(&[(0.5, -0.5), (0.25, -0.25)]);
        let mut output = [0.0_f32; 4];
        deck.render(&mut output);
        assert_eq!(output, [0.5, -0.5, 0.25, -0.25]);
        assert_eq!(deck.underruns(), 0);
    }

    #[test]
    fn underrun_is_counted() {
        let mut deck = deck_with_frames(&[(0.5, -0.5)]);
        let mut output = [0.0_f32; 6];
        deck.render(&mut output);
        assert_eq!(deck.underruns(), 1);
    }

    #[test]
    fn partial_stereo_frame_is_not_consumed() {
        let (mut producer, consumer) = RingBuffer::new(8);
        producer.push(0.5).expect("left");
        let mut deck = Deck::new();
        deck.attach(consumer);
        let mut output = [1.0_f32; 2];
        deck.render(&mut output);
        assert_eq!(output, [0.0, 0.0]);
        assert_eq!(deck.underruns(), 1);
        assert_eq!(deck.buffered_samples(), 1);
    }

    #[test]
    fn pause_freezes_output() {
        let mut deck = deck_with_frames(&[(0.5, -0.5)]);
        deck.pause();
        let mut output = [0.0_f32; 2];
        deck.render(&mut output);
        assert_eq!(output, [0.0, 0.0]);
        assert_eq!(deck.buffered_samples(), 2);
    }

    #[test]
    fn volume_is_applied() {
        let mut deck = deck_with_frames(&[(1.0, -1.0)]);
        deck.set_volume(0.5);
        let mut output = [0.0_f32; 2];
        deck.render(&mut output);
        assert_eq!(output, [0.5, -0.5]);
    }

    #[test]
    fn brake_stops_after_configured_frames() {
        let mut deck = deck_with_frames(&[(0.5, -0.5), (0.25, -0.25), (0.1, -0.1), (0.2, -0.2)]);
        deck.brake(2);
        let mut output = [1.0_f32; 6];
        deck.render(&mut output);
        assert_eq!(deck.state(), PlaybackState::Stopped);
        assert_eq!(output, [0.5, -0.5, 0.25, -0.25, 0.0, 0.0]);
        assert_eq!(deck.buffered_samples(), 4);
    }
}
