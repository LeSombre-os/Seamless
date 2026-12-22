//! Dessin des formes d'onde colorisées par bandes, aux couleurs du thème.

use eframe::egui::{self, Color32, Pos2, Sense, Stroke};

use super::theme;
use crate::analysis::WaveformPeak;

/// Dessine une forme d'onde et retourne la position cliquée (0..1).
pub(crate) fn draw(
    ui: &mut egui::Ui,
    peaks: &[WaveformPeak],
    progress: f32,
    accent: Color32,
) -> Option<f32> {
    let dark = ui.visuals().dark_mode;
    let desired = egui::vec2(ui.available_width(), 100.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let painter = ui.painter_at(rect);
    let background = if dark {
        theme::ENCRE
    } else {
        theme::LIGHT_SURFACE
    };
    let border = theme::line_color(ui);
    painter.rect_filled(rect, egui::CornerRadius::same(5), background);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink2(egui::vec2(6.0, 6.0));
    painter.line_segment(
        [
            Pos2::new(inner.left(), rect.center().y),
            Pos2::new(inner.right(), rect.center().y),
        ],
        Stroke::new(1.0, border),
    );

    if peaks.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Aucune forme d'onde",
            egui::FontId::proportional(14.0),
            theme::muted_color(ui),
        );
    } else {
        let columns = rect.width().max(1.0) as usize;
        let per_column = peaks.len().div_ceil(columns).max(1);
        let low_color = theme::color_for(ui, theme::AMBRE_SIGNAL);
        let mid_color = theme::color_for(ui, theme::CYAN_CUE);
        let high_color = theme::color_for(ui, theme::TEXTE_FAIBLE);
        let silent_color = theme::color_for(ui, theme::GRILLE);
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
            let low = low.clamp(0.0, 1.0);
            let mid = mid.clamp(0.0, 1.0);
            let high = high.clamp(0.0, 1.0);
            let total = low + mid + high;
            let color = if total < 0.01 {
                silent_color
            } else {
                let channel = |a: u8, b: u8, c: u8| {
                    ((f32::from(a) * low + f32::from(b) * mid + f32::from(c) * high) / total)
                        .round() as u8
                };
                Color32::from_rgb(
                    channel(low_color.r(), mid_color.r(), high_color.r()),
                    channel(low_color.g(), mid_color.g(), high_color.g()),
                    channel(low_color.b(), mid_color.b(), high_color.b()),
                )
            };
            let half = amplitude.clamp(0.0, 1.0) * rect.height() * 0.42;
            let x = rect.left() + column as f32 + 0.5;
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
            Pos2::new(playhead, rect.top() + 2.0),
            Pos2::new(playhead, rect.bottom() - 2.0),
        ],
        Stroke::new(2.0, accent),
    );
    painter.circle_filled(Pos2::new(playhead, rect.top() + 5.0), 3.0, accent);

    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        response
            .interact_pointer_pos()
            .map(|position| ((position.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0))
    } else {
        None
    }
}
