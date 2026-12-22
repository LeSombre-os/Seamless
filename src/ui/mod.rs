//! Interface egui/eframe et thème visuel « pupitre de nuit ».

mod app;
mod backup;
#[cfg(feature = "phase6")]
mod phase6;
mod preferences;
mod theme;
mod waveform;

/// Lance la fenêtre principale.
pub fn run() -> eframe::Result<()> {
    app::run()
}
