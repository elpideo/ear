//! Habillage de l'éditeur : un thème sombre, à l'accent chaud, pour donner
//! à egui un air d'instrument plutôt que d'outil.

use egui::{Color32, Context, CornerRadius, Stroke, Theme, Visuals};

/// Couleur d'accent : potentiomètres, notes, sélection.
pub const ACCENT: Color32 = Color32::from_rgb(0xF2, 0x9D, 0x35);
/// Fond des champs, et du plan de travail.
pub const BACKGROUND: Color32 = Color32::from_rgb(0x12, 0x13, 0x17);
const PANEL: Color32 = Color32::from_rgb(0x1B, 0x1D, 0x22);
const MODULE: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x35);
const CONTROL: Color32 = Color32::from_rgb(0x3A, 0x3E, 0x49);
const TEXT: Color32 = Color32::from_rgb(0xE4, 0xE6, 0xEB);

/// Applique le thème d'Ear au contexte egui. À appeler une fois, à
/// l'ouverture de l'éditeur.
///
/// Ear n'a qu'un affichage, sombre : sans ce choix, egui suivrait le système
/// et prendrait son propre thème clair quand celui-ci passe en clair.
pub fn apply_theme(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = MODULE;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.faint_bg_color = MODULE;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x1B, 0x1D, 0x22));
    visuals.hyperlink_color = ACCENT;
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x4A, 0x4F, 0x5C));

    let radius = CornerRadius::same(5);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = MODULE;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x4A, 0x4F, 0x5C));
    widgets.noninteractive.corner_radius = radius;
    widgets.inactive.bg_fill = CONTROL;
    widgets.inactive.weak_bg_fill = CONTROL;
    widgets.inactive.corner_radius = radius;
    widgets.hovered.bg_fill = Color32::from_rgb(0x4A, 0x4F, 0x5C);
    widgets.hovered.weak_bg_fill = Color32::from_rgb(0x4A, 0x4F, 0x5C);
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    widgets.hovered.corner_radius = radius;
    widgets.active.bg_fill = Color32::from_rgb(0x56, 0x5C, 0x6B);
    widgets.active.weak_bg_fill = Color32::from_rgb(0x56, 0x5C, 0x6B);
    widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    widgets.active.corner_radius = radius;
    widgets.open.bg_fill = CONTROL;
    widgets.open.corner_radius = radius;
    ctx.set_visuals_of(Theme::Dark, visuals);

    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 3.0);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_is_dark_with_the_accent_color() {
        let ctx = Context::default();
        apply_theme(&ctx);
        let visuals = ctx.style().visuals.clone();
        assert!(visuals.dark_mode);
        assert_eq!(visuals.selection.bg_fill, ACCENT);
        assert_eq!(visuals.panel_fill, PANEL);
    }

    #[test]
    fn a_light_system_leaves_the_theme_dark() {
        for before in [true, false] {
            let ctx = Context::default();
            let light = || egui::RawInput {
                system_theme: Some(Theme::Light),
                ..Default::default()
            };
            // Système déjà clair à l'ouverture, ou qui le devient ensuite.
            if before {
                let _ = ctx.run(light(), |_| {});
            }
            apply_theme(&ctx);
            let _ = ctx.run(light(), |_| {});
            assert_eq!(ctx.theme(), Theme::Dark);
            assert_eq!(ctx.style().visuals.panel_fill, PANEL);
        }
    }
}
