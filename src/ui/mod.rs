//! Interface egui/eframe et thème visuel « pupitre de nuit ».

mod app;
#[cfg(feature = "phase6")]
mod phase6;
mod theme;
mod waveform;

/// Lance la fenêtre principale.
pub fn run() -> eframe::Result<()> {
    app::run()
}
