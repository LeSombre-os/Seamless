//! Interface minimale de la Phase 1 (egui/eframe).

mod app;
mod waveform;

/// Lance la fenêtre principale.
pub fn run() -> eframe::Result<()> {
    app::run()
}
