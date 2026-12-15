//! Dessin des formes d'onde colorisées par bandes.

use eframe::egui::{self, Color32, Pos2, Sense, Stroke};

use crate::analysis::WaveformPeak;

/// Dessine une forme d'onde et retourne la position cliquée (0..1).
pub(crate) fn draw(ui: &mut egui::Ui, peaks: &[WaveformPeak], progress: f32) -> Option<f32> {
    let desired = egui::vec2(ui.available_width(), 96.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, Color32::from_rgb(12, 14, 20));

    if peaks.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Aucune forme d'onde",
            egui::FontId::proportional(14.0),
            Color32::GRAY,
        );
    } else {
        let columns = rect.width().max(1.0) as usize;
        let per_column = peaks.len().div_ceil(columns).max(1);
        for column in 0..columns {
            let start = column * per_column;
            if start >= peaks.len() {
                break;
            }
            let end = (start + per_column).min(peaks.len());
            let mut amplitude = 0.0_f32;
            let mut low = 0.0_f32;
            let mut mid = 0.0_f32;
            let mut high = 0.0_f32;
            for peak in &peaks[start..end] {
                amplitude = amplitude.max(peak.amplitude);
                low = low.max(peak.low);
                mid = mid.max(peak.mid);
                high = high.max(peak.high);
            }
            let color = if low + mid + high < 0.01 {
                Color32::from_rgb(80, 84, 96)
            } else {
                Color32::from_rgb(
                    (low.clamp(0.0, 1.0) * 255.0) as u8,
                    (mid.clamp(0.0, 1.0) * 255.0) as u8,
                    (high.clamp(0.0, 1.0) * 255.0) as u8,
                )
            };
            let half = amplitude.clamp(0.0, 1.0) * rect.height() * 0.45;
            let x = rect.left() + column as f32;
            painter.line_segment(
                [
                    Pos2::new(x, rect.center().y - half),
                    Pos2::new(x, rect.center().y + half),
                ],
                Stroke::new(1.0, color),
            );
        }
    }

    let playhead = rect.left() + progress.clamp(0.0, 1.0) * rect.width();
    painter.line_segment(
        [
            Pos2::new(playhead, rect.top()),
            Pos2::new(playhead, rect.bottom()),
        ],
        Stroke::new(2.0, Color32::WHITE),
    );

    if response.clicked() {
        response
            .interact_pointer_pos()
            .map(|position| ((position.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0))
    } else {
        None
    }
}
