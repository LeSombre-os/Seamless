//! Thème visuel « pupitre de nuit / flight deck » de Seamless V2.
//!
//! Palette, typographie, styles de boutons et composants graphiques (pastilles
//! de statut, liseré de signal, VU-mètre segmenté) partagés par l'interface.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, TextStyle,
};

/// Encre : fond général de l'application (`#080B10`).
pub(crate) const ENCRE: Color32 = Color32::from_rgb(0x08, 0x0B, 0x10);
/// Surface : cartes de deck, mixeur et racks (`#121821`).
pub(crate) const SURFACE: Color32 = Color32::from_rgb(0x12, 0x18, 0x21);
/// Surface haute : survol, en-têtes de racks (`#1A2330`).
pub(crate) const SURFACE_HAUTE: Color32 = Color32::from_rgb(0x1A, 0x23, 0x30);
/// Grille : bordures et séparateurs (`#263140`).
pub(crate) const GRILLE: Color32 = Color32::from_rgb(0x26, 0x31, 0x40);
/// Ambre signal : transport, actif, alertes douces (`#F5A623`).
pub(crate) const AMBRE_SIGNAL: Color32 = Color32::from_rgb(0xF5, 0xA6, 0x23);
/// Cyan cue : accent secondaire et sortie cue (`#4CC9F0`).
pub(crate) const CYAN_CUE: Color32 = Color32::from_rgb(0x4C, 0xC9, 0xF0);
/// Alerte : erreurs et danger (`#EF476F`).
pub(crate) const ALERTE: Color32 = Color32::from_rgb(0xEF, 0x47, 0x6F);
/// Texte principal (`#E7EDF5`).
pub(crate) const TEXTE: Color32 = Color32::from_rgb(0xE7, 0xED, 0xF5);
/// Texte faible (`#8B98AB`).
pub(crate) const TEXTE_FAIBLE: Color32 = Color32::from_rgb(0x8B, 0x98, 0xAB);
/// Variante désaturée de l'ambre pour le deck C (`#C69A52`).
pub(crate) const AMBRE_DESATURE: Color32 = Color32::from_rgb(0xC6, 0x9A, 0x52);
/// Variante désaturée du cyan pour le deck D (`#69AEC3`).
pub(crate) const CYAN_DESATURE: Color32 = Color32::from_rgb(0x69, 0xAE, 0xC3);
/// Fond de sélection (ambre profond).
pub(crate) const SELECTION: Color32 = Color32::from_rgb(0x4A, 0x38, 0x18);
/// Nombre de segments d'un VU-mètre.
pub(crate) const VU_SEGMENTS: usize = 24;
/// Seuil bas de fréquence d'affichage (FPS) avant alerte.
const FPS_WARN: f32 = 50.0;
/// Seuil critique de fréquence d'affichage (FPS).
const FPS_ALERT: f32 = 30.0;
/// Seuil d'alerte douce pour les compteurs d'erreurs (xruns, underruns).
const ERREUR_WARN: u64 = 3;

/// Applique la palette, la typographie et les styles de widgets au contexte egui.
pub(crate) fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.dark_mode = true;
    visuals.panel_fill = ENCRE;
    visuals.window_fill = SURFACE;
    visuals.window_stroke = Stroke::new(1.0, GRILLE);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.extreme_bg_color = ENCRE;
    visuals.text_edit_bg_color = Some(Color32::from_rgb(0x0C, 0x11, 0x18));
    visuals.faint_bg_color = SURFACE_HAUTE;
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(TEXTE_FAIBLE);
    visuals.hyperlink_color = CYAN_CUE;
    visuals.warn_fg_color = AMBRE_SIGNAL;
    visuals.error_fg_color = ALERTE;
    visuals.selection = egui::style::Selection {
        bg_fill: SELECTION,
        stroke: Stroke::new(1.0, TEXTE),
    };
    visuals.collapsing_header_frame = true;
    visuals.indent_has_left_vline = false;
    visuals.slider_trailing_fill = true;

    let radius = CornerRadius::same(4);
    visuals.widgets.noninteractive = egui::style::WidgetVisuals {
        bg_fill: SURFACE,
        weak_bg_fill: SURFACE_HAUTE,
        bg_stroke: Stroke::new(1.0, GRILLE),
        fg_stroke: Stroke::new(1.0, TEXTE),
        corner_radius: radius,
        expansion: 0.0,
    };
    visuals.widgets.inactive = egui::style::WidgetVisuals {
        bg_fill: SURFACE,
        weak_bg_fill: SURFACE,
        bg_stroke: Stroke::new(1.0, GRILLE),
        fg_stroke: Stroke::new(1.0, TEXTE),
        corner_radius: radius,
        expansion: 0.0,
    };
    visuals.widgets.hovered = egui::style::WidgetVisuals {
        bg_fill: SURFACE_HAUTE,
        weak_bg_fill: SURFACE_HAUTE,
        bg_stroke: Stroke::new(1.0, AMBRE_SIGNAL),
        fg_stroke: Stroke::new(1.0, TEXTE),
        corner_radius: radius,
        expansion: 1.0,
    };
    visuals.widgets.active = egui::style::WidgetVisuals {
        bg_fill: GRILLE,
        weak_bg_fill: GRILLE,
        bg_stroke: Stroke::new(1.0, AMBRE_SIGNAL),
        fg_stroke: Stroke::new(1.0, TEXTE),
        corner_radius: radius,
        expansion: 0.0,
    };
    visuals.widgets.open = visuals.widgets.active;
    ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(20.0, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        );
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.interact_size = egui::vec2(40.0, 24.0);
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.slider_width = 120.0;
        style.spacing.indent = 16.0;
    });
}

/// Mélange linéaire de deux couleurs (0 = `first`, 1 = `second`).
pub(crate) fn mix(first: Color32, second: Color32, amount: f32) -> Color32 {
    let t = amount.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| (a as f32 * (1.0 - t) + b as f32 * t).round() as u8;
    Color32::from_rgb(
        channel(first.r(), second.r()),
        channel(first.g(), second.g()),
        channel(first.b(), second.b()),
    )
}

/// Couleur d'identité d'un deck : A ambre, B cyan, C/D désaturés.
pub(crate) fn deck_color(index: usize) -> Color32 {
    match index {
        0 => AMBRE_SIGNAL,
        1 => CYAN_CUE,
        2 => AMBRE_DESATURE,
        _ => CYAN_DESATURE,
    }
}

/// Couleur de texte principale respectant `dark_mode`.
pub(crate) fn text_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        TEXTE
    } else {
        ui.visuals().text_color()
    }
}

/// Couleur de texte secondaire respectant `dark_mode`.
pub(crate) fn muted_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        TEXTE_FAIBLE
    } else {
        ui.visuals().weak_text_color()
    }
}

/// Couleur des bordures et séparateurs respectant `dark_mode`.
pub(crate) fn line_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        GRILLE
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke.color
    }
}

/// Cadre de carte arrondie avec liseré de bordure teinté par l'accent.
pub(crate) fn card_frame(ui: &egui::Ui, accent: Color32) -> egui::Frame {
    let dark = ui.visuals().dark_mode;
    let fill = if dark {
        SURFACE
    } else {
        ui.visuals().faint_bg_color
    };
    let stroke_color = if dark {
        mix(GRILLE, accent, 0.22)
    } else {
        line_color(ui)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke_color))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin {
            left: 16,
            right: 10,
            top: 10,
            bottom: 10,
        })
}

/// Peint le liseré de signal vertical coloré à gauche d'une carte de deck.
pub(crate) fn signal_strip(ui: &egui::Ui, rect: egui::Rect, accent: Color32) {
    if rect.height() < 20.0 {
        return;
    }
    let strip = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 6.0, rect.top() + 10.0),
        egui::vec2(4.0, rect.height() - 20.0),
    );
    ui.painter()
        .rect_filled(strip, CornerRadius::same(2), accent);
}

/// Indicateur de transport lumineux (pastille colorée si lecture active).
pub(crate) fn transport_light(ui: &mut egui::Ui, playing: bool, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
    let center = rect.center();
    if playing {
        ui.painter().circle_filled(
            center,
            6.5,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 70),
        );
        ui.painter().circle_filled(center, 3.8, accent);
    } else {
        ui.painter()
            .circle_stroke(center, 3.8, Stroke::new(1.2, muted_color(ui)));
    }
}

/// Titre de section en majuscules avec espacement de lettres et ligne de séparation.
pub(crate) fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .strong()
            .size(13.0)
            .extra_letter_spacing(1.4)
            .color(text_color(ui)),
    );
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 2.0), egui::Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0, line_color(ui)),
    );
    ui.add_space(2.0);
}

/// Pastille de statut : point coloré, libellé discret et valeur monospace.
pub(crate) fn status_pill(ui: &mut egui::Ui, label: &str, value: &str, accent: Color32) {
    let fill = if ui.visuals().dark_mode {
        SURFACE
    } else {
        ui.visuals().faint_bg_color
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, line_color(ui)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.5, accent);
                ui.label(RichText::new(label).small().color(muted_color(ui)));
                ui.label(
                    RichText::new(value)
                        .monospace()
                        .size(11.5)
                        .strong()
                        .color(text_color(ui)),
                );
            });
        });
}

/// Style de bouton principal : fond plein accentué, texte Encre contrasté.
pub(crate) fn button_primary(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
    let response = ui.add(
        egui::Button::new(RichText::new(text).strong().color(ENCRE))
            .fill(accent)
            .stroke(Stroke::new(1.0, accent))
            .corner_radius(CornerRadius::same(5))
            .min_size(egui::vec2(0.0, 28.0)),
    );
    if response.hovered() || response.has_focus() {
        paint_focus_ring(ui, response.rect);
    }
    response
}

/// Style de bouton secondaire : surface du thème, retour visuel standard egui.
pub(crate) fn button_secondary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let color = text_color(ui);
    ui.add(
        egui::Button::new(RichText::new(text).color(color))
            .corner_radius(CornerRadius::same(5))
            .min_size(egui::vec2(0.0, 26.0)),
    )
}

/// Bouton compact (listes, actions secondaires) avec cible de clic de 24 px.
pub(crate) fn button_small(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let color = text_color(ui);
    ui.add(
        egui::Button::new(RichText::new(text).size(12.5).color(color))
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(26.0, 24.0)),
    )
}

/// Style de bouton contour accentué (actions d'arrêt ou de danger).
pub(crate) fn button_outline(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
    let response = ui.add(
        egui::Button::new(RichText::new(text).strong().color(accent))
            .stroke(Stroke::new(1.0, accent))
            .corner_radius(CornerRadius::same(5))
            .min_size(egui::vec2(0.0, 26.0)),
    );
    if response.hovered() || response.has_focus() {
        paint_focus_ring(ui, response.rect);
    }
    response
}

fn paint_focus_ring(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(
        rect.expand(1.0),
        CornerRadius::same(6),
        Stroke::new(1.0, text_color(ui)),
        egui::StrokeKind::Outside,
    );
}

/// Couleur d'un compteur d'erreurs selon son seuil (0 neutre, doux, critique).
pub(crate) fn xrun_color(count: u64) -> Color32 {
    if count == 0 {
        TEXTE_FAIBLE
    } else if count <= ERREUR_WARN {
        AMBRE_SIGNAL
    } else {
        ALERTE
    }
}

/// Couleur du compteur FPS selon le seuil (0 = pas encore mesuré).
pub(crate) fn fps_color(fps: f32) -> Color32 {
    if fps <= 0.0 {
        TEXTE_FAIBLE
    } else if fps >= FPS_WARN {
        CYAN_CUE
    } else if fps >= FPS_ALERT {
        AMBRE_SIGNAL
    } else {
        ALERTE
    }
}

/// État d'un segment de VU-mètre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VuSegment {
    /// Segment éteint.
    Off,
    /// Segment allumé au niveau RMS.
    Rms,
    /// Segment allumé au niveau peak (tête de crête).
    Peak,
}

/// Calcule l'état d'un segment de VU-mètre selon RMS et peak (0..1).
pub(crate) fn vu_segment(index: usize, count: usize, rms: f32, peak: f32) -> VuSegment {
    let fraction = (index + 1) as f32 / count.max(1) as f32;
    let rms = if rms.is_finite() {
        rms.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let peak = if peak.is_finite() {
        peak.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if fraction <= rms {
        VuSegment::Rms
    } else if fraction <= peak {
        VuSegment::Peak
    } else {
        VuSegment::Off
    }
}

/// Dessine un VU-mètre horizontal segmenté (RMS allumé, tête de crête, zone rouge).
pub(crate) fn vu_meter(ui: &mut egui::Ui, label: &str, rms: f32, peak: f32, accent: Color32) {
    let muted = muted_color(ui);
    let value_color = text_color(ui);
    let off_color = if ui.visuals().dark_mode {
        SURFACE_HAUTE
    } else {
        ui.visuals().widgets.inactive.bg_fill
    };
    let peak_color = text_color(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).monospace().strong().color(muted));
        let bar_width = (ui.available_width() - 170.0).max(48.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(bar_width, 14.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let gap = 2.0;
        let seg_width =
            ((rect.width() - gap * (VU_SEGMENTS as f32 - 1.0)) / VU_SEGMENTS as f32).max(1.0);
        for index in 0..VU_SEGMENTS {
            let x = rect.left() + index as f32 * (seg_width + gap);
            let segment = egui::Rect::from_min_size(
                egui::pos2(x, rect.top() + 2.0),
                egui::vec2(seg_width, rect.height() - 4.0),
            );
            let clip_zone = index >= VU_SEGMENTS - 2;
            let color = match vu_segment(index, VU_SEGMENTS, rms, peak) {
                VuSegment::Off => off_color,
                VuSegment::Rms if clip_zone => ALERTE,
                VuSegment::Peak if clip_zone => ALERTE,
                VuSegment::Rms => accent,
                VuSegment::Peak => peak_color,
            };
            painter.rect_filled(segment, CornerRadius::same(1), color);
        }
        let text = format!(
            "PK {:3.0}% · RMS {:3.0}%",
            peak.clamp(0.0, 1.0) * 100.0,
            rms.clamp(0.0, 1.0) * 100.0
        );
        ui.label(
            RichText::new(text)
                .monospace()
                .size(11.5)
                .color(value_color),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let normalized = f32::from(value) / 255.0;
            if normalized <= 0.04045 {
                normalized / 12.92
            } else {
                ((normalized + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast_ratio(first: Color32, second: Color32) -> f32 {
        let a = relative_luminance(first);
        let b = relative_luminance(second);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn palette_matches_specification() {
        assert_eq!(ENCRE, Color32::from_rgb(0x08, 0x0B, 0x10));
        assert_eq!(SURFACE, Color32::from_rgb(0x12, 0x18, 0x21));
        assert_eq!(GRILLE, Color32::from_rgb(0x26, 0x31, 0x40));
        assert_eq!(AMBRE_SIGNAL, Color32::from_rgb(0xF5, 0xA6, 0x23));
        assert_eq!(CYAN_CUE, Color32::from_rgb(0x4C, 0xC9, 0xF0));
        assert_eq!(ALERTE, Color32::from_rgb(0xEF, 0x47, 0x6F));
        assert_eq!(TEXTE, Color32::from_rgb(0xE7, 0xED, 0xF5));
        assert_eq!(TEXTE_FAIBLE, Color32::from_rgb(0x8B, 0x98, 0xAB));
    }

    #[test]
    fn text_contrast_meets_wcag_aa_on_dark_surfaces() {
        assert!(contrast_ratio(TEXTE, ENCRE) >= 7.0);
        assert!(contrast_ratio(TEXTE, SURFACE) >= 7.0);
        assert!(contrast_ratio(TEXTE_FAIBLE, SURFACE) >= 4.5);
        assert!(contrast_ratio(TEXTE_FAIBLE, ENCRE) >= 4.5);
        assert!(contrast_ratio(TEXTE, SELECTION) >= 4.5);
    }

    #[test]
    fn accent_fills_keep_readable_ink_text() {
        assert!(contrast_ratio(ENCRE, AMBRE_SIGNAL) >= 4.5);
        assert!(contrast_ratio(ENCRE, CYAN_CUE) >= 4.5);
        assert!(contrast_ratio(ENCRE, ALERTE) >= 4.5);
        assert!(contrast_ratio(AMBRE_SIGNAL, SURFACE) >= 4.5);
        assert!(contrast_ratio(ALERTE, SURFACE) >= 4.5);
    }

    #[test]
    fn deck_colors_are_deterministic_and_distinct() {
        assert_eq!(deck_color(0), AMBRE_SIGNAL);
        assert_eq!(deck_color(1), CYAN_CUE);
        assert_eq!(deck_color(2), AMBRE_DESATURE);
        assert_eq!(deck_color(3), CYAN_DESATURE);
        assert_eq!(deck_color(2), deck_color(2));
        assert_ne!(deck_color(2), deck_color(0));
        assert_ne!(deck_color(3), deck_color(1));
        assert_eq!(deck_color(4), CYAN_DESATURE);
    }

    #[test]
    fn status_thresholds_follow_palette() {
        assert_eq!(xrun_color(0), TEXTE_FAIBLE);
        assert_eq!(xrun_color(1), AMBRE_SIGNAL);
        assert_eq!(xrun_color(ERREUR_WARN), AMBRE_SIGNAL);
        assert_eq!(xrun_color(ERREUR_WARN + 1), ALERTE);
        assert_eq!(fps_color(0.0), TEXTE_FAIBLE);
        assert_eq!(fps_color(60.0), CYAN_CUE);
        assert_eq!(fps_color(40.0), AMBRE_SIGNAL);
        assert_eq!(fps_color(20.0), ALERTE);
    }

    #[test]
    fn vu_segments_reflect_rms_peak_and_clamp() {
        assert_eq!(vu_segment(0, 4, 0.0, 0.0), VuSegment::Off);
        assert_eq!(vu_segment(0, 4, 0.5, 0.5), VuSegment::Rms);
        assert_eq!(vu_segment(2, 4, 0.5, 0.8), VuSegment::Peak);
        assert_eq!(vu_segment(3, 4, 0.5, 0.8), VuSegment::Off);
        assert_eq!(vu_segment(0, 4, 2.0, 2.0), VuSegment::Rms);
        assert_eq!(vu_segment(0, 4, f32::NAN, f32::NAN), VuSegment::Off);
    }

    #[test]
    fn mix_is_bounded_and_linear() {
        assert_eq!(mix(ENCRE, TEXTE, 0.0), ENCRE);
        assert_eq!(mix(ENCRE, TEXTE, 1.0), TEXTE);
        assert_eq!(mix(ENCRE, TEXTE, 2.0), TEXTE);
        assert_eq!(
            mix(GRILLE, AMBRE_SIGNAL, 0.5),
            mix(GRILLE, AMBRE_SIGNAL, 0.5)
        );
    }

    #[test]
    fn apply_theme_is_deterministic_and_dark() {
        let ctx = egui::Context::default();
        apply_theme(&ctx);
        let first = ctx.style_of(egui::Theme::Dark);
        apply_theme(&ctx);
        let second = ctx.style_of(egui::Theme::Dark);
        assert_eq!(first.visuals.panel_fill, ENCRE);
        assert_eq!(first.visuals, second.visuals);
        assert!(second.visuals.dark_mode);
        assert_eq!(second.visuals.weak_text_color(), TEXTE_FAIBLE);
        assert_eq!(
            second
                .text_styles
                .get(&TextStyle::Monospace)
                .map(|font| &font.family),
            Some(&FontFamily::Monospace)
        );
        assert_eq!(
            second
                .text_styles
                .get(&TextStyle::Body)
                .map(|font| &font.family),
            Some(&FontFamily::Proportional)
        );
    }
}
