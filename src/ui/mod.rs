//! Interface minimale de la Phase 1 (egui/eframe).

mod app;
#[cfg(feature = "phase6")]
mod phase6;
mod waveform;

/// Lance la fenêtre principale.
pub fn run() -> eframe::Result<()> {
    app::run()
}
