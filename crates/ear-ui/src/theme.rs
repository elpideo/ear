//! Habillage de l'éditeur : un thème sombre, où chaque piste porte un ruban
//! de couleur, comme sur une console de studio, qu'on retrouve sur ses
//! modules, sa ligne de frise et son bouton de la « Box ».

use egui::{
    Color32, Context, CornerRadius, Response, RichText, Stroke, Theme, Ui, Visuals, WidgetText,
};

/// Encre claire : le texte, ce qui est enfoncé, les câbles du son, et les
/// modules qui ne portent le ruban d'aucune piste.
pub const INK: Color32 = Color32::from_rgb(0xF1, 0xEE, 0xDF);
/// Rouge réservé à ce qui joue en ce moment.
pub const LIVE: Color32 = Color32::from_rgb(0xFF, 0x3B, 0x30);
/// Fond des champs, et du plan de travail.
pub const BACKGROUND: Color32 = Color32::from_rgb(0x14, 0x1B, 0x19);
const PANEL: Color32 = Color32::from_rgb(0x1C, 0x26, 0x23);
pub(crate) const MODULE: Color32 = Color32::from_rgb(0x23, 0x2D, 0x2A);
pub(crate) const CONTROL: Color32 = Color32::from_rgb(0x2F, 0x3B, 0x37);
const HOVERED: Color32 = Color32::from_rgb(0x3D, 0x4A, 0x45);
const PRESSED: Color32 = Color32::from_rgb(0x4B, 0x59, 0x53);
/// Fond d'un panneau : un voile de blanc à 5 %, posé sur le plan de travail.
pub(crate) const PANEL_FILL: Color32 = Color32::from_rgba_premultiplied(13, 13, 13, 13);
/// Nom d'un panneau, écrit en grand sur son fond.
pub(crate) const PANEL_MARK: Color32 = Color32::from_rgb(20, 25, 20);
/// Cadre et nom d'un panneau : un gris à 90 % de blanc.
pub(crate) const PANEL_INK: Color32 = Color32::from_gray(230);
/// Filets et contours discrets.
pub(crate) const LINE: Color32 = Color32::from_rgb(0x3D, 0x4A, 0x45);
/// Texte secondaire.
pub(crate) const SECONDARY: Color32 = Color32::from_rgb(0xA9, 0xB5, 0xAE);
/// Texte d'un champ encore vide : un gris à 50 %.
const PLACEHOLDER: Color32 = Color32::from_gray(128);
/// Fond d'un texte sélectionné : l'encre claire doit y rester lisible.
const SELECTION: Color32 = Color32::from_rgb(0x5C, 0x62, 0x5B);
/// Ruban d'une piste coupée.
pub(crate) const OFF: Color32 = Color32::from_rgb(0x5A, 0x66, 0x61);

/// Les rubans : un par groupe de pistes ou par piste sans groupe, dans
/// l'ordre de la frise. Au-delà, ils reprennent du premier.
pub const RIBBONS: [Color32; 6] = [
    Color32::from_rgb(0xFF, 0x5C, 0x8A),
    Color32::from_rgb(0x4B, 0xA3, 0xF5),
    Color32::from_rgb(0xF6, 0xD1, 0x3B),
    Color32::from_rgb(0xFF, 0x8A, 0x3C),
    Color32::from_rgb(0x46, 0xC6, 0x8B),
    Color32::from_rgb(0xB0, 0x8C, 0xFF),
];

/// Ruban de rang `rank` dans la frise.
pub fn ribbon(rank: usize) -> Color32 {
    RIBBONS[rank % RIBBONS.len()]
}

/// Ce qu'un champ vide montre en attendant la saisie. Sa couleur doit être
/// dite : sans elle, l'encre du thème l'emporte et le texte paraît saisi.
pub(crate) fn hint(text: impl Into<String>) -> RichText {
    RichText::new(text).color(PLACEHOLDER)
}

/// Bouton à deux états : enfoncé, il est plein d'encre claire et son texte
/// passe en sombre.
pub fn toggle(ui: &mut Ui, on: &mut bool, text: impl Into<WidgetText>) -> Response {
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.selection.bg_fill = INK;
        visuals.selection.stroke = Stroke::new(1.0_f32, BACKGROUND);
        if *on {
            visuals.override_text_color = Some(BACKGROUND);
        }
        ui.toggle_value(on, text)
    })
    .inner
}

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
    visuals.override_text_color = Some(INK);
    visuals.selection.bg_fill = SELECTION;
    visuals.selection.stroke = Stroke::new(1.0_f32, INK);
    visuals.hyperlink_color = RIBBONS[1];
    visuals.error_fg_color = LIVE;
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.window_stroke = Stroke::new(1.0_f32, LINE);

    let radius = CornerRadius::same(5);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = MODULE;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, SECONDARY);
    widgets.noninteractive.corner_radius = radius;
    widgets.inactive.bg_fill = CONTROL;
    widgets.inactive.weak_bg_fill = CONTROL;
    widgets.inactive.corner_radius = radius;
    widgets.hovered.bg_fill = HOVERED;
    widgets.hovered.weak_bg_fill = HOVERED;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, INK);
    widgets.hovered.corner_radius = radius;
    widgets.active.bg_fill = PRESSED;
    widgets.active.weak_bg_fill = PRESSED;
    widgets.active.bg_stroke = Stroke::new(1.0_f32, INK);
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
    fn the_theme_is_dark_and_keeps_selected_text_readable() {
        let ctx = Context::default();
        apply_theme(&ctx);
        let visuals = ctx.style().visuals.clone();
        assert!(visuals.dark_mode);
        assert_eq!(visuals.selection.bg_fill, SELECTION);
        assert_eq!(visuals.override_text_color, Some(INK));
        assert_eq!(visuals.panel_fill, PANEL);
    }

    #[test]
    fn an_empty_field_shows_its_hint_in_grey() {
        let ctx = Context::default();
        apply_theme(&ctx);
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add(egui::TextEdit::singleline(&mut String::new()).hint_text(hint("Nom")));
            });
        });
        let colors: Vec<Color32> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == "Nom" => Some(&text.galley),
                _ => None,
            })
            .flat_map(|galley| galley.job.sections.iter().map(|s| s.format.color))
            .collect();
        assert_eq!(colors, [PLACEHOLDER]);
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
