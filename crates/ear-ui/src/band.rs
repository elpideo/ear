//! Le bandeau de départ, en tête d'un module qui attend un départ ou tourne
//! en boucle : le bouton (« À la demande ») ou, à sa place, le logo du mode,
//! le sélecteur de mode empilé, la barre de lecture et la granularité. Il ne
//! dit rien de l'état en toutes lettres : le bouton le montre. D'un mode à
//! l'autre, rien ne change de place.

use std::f32::consts::TAU;

use ear_patch::Playhead;
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    TextStyle, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::theme;

/// Côté du bouton de départ, avant mise à l'échelle.
const BUTTON: f32 = 56.0;
/// Hauteur d'une position du sélecteur, avant mise à l'échelle.
const ROW: f32 = 25.0;
/// Marge intérieure du sélecteur, et écart entre ses positions.
const INSET: f32 = 2.0;
/// Écart entre les éléments du bandeau.
const GAP: f32 = 12.0;
/// Largeur de la barre de lecture quand le module est étroit.
const BAR: f32 = 80.0;
const BAR_HEIGHT: f32 = 12.0;
/// Largeur de la colonne « Granularité ».
const GRAIN: f32 = 96.0;
/// Fond du bouton d'un module qui finit avant de se taire.
const ENDING: Color32 = Color32::from_rgb(0x05, 0x08, 0x07);

/// Une position du sélecteur de mode : son nom et son explication.
pub(crate) type Choice = (&'static str, &'static str);

/// La place à gauche du sélecteur.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Slot {
    /// « À la demande » : le bouton de départ, `true` quand il est donné.
    Button(bool),
    /// « En boucle » : son logo, qui ne se clique pas.
    Loop,
    /// « Une fois » : de même.
    Once,
}

/// Le bandeau d'un module.
pub(crate) struct Band<'a> {
    /// Distingue les bandeaux entre eux.
    pub id: Id,
    pub ribbon: Color32,
    pub choices: &'a [Choice],
    pub chosen: usize,
    pub slot: Slot,
    pub playhead: Playhead,
    /// Granularité choisie, en mode « À la demande ».
    pub grain: Option<usize>,
    /// Le module peut passer « À la demande » : la colonne « Granularité »
    /// garde sa place dans ses autres modes.
    pub grain_room: bool,
    /// Largeur de ce qui est dessiné sous le bandeau : il la remplit.
    pub width: f32,
}

/// Ce qu'on a fait sur un bandeau, et où ses prises se posent.
pub(crate) struct Shown {
    pub chosen: Option<usize>,
    pub clicked: bool,
    pub grain: Option<usize>,
    /// Place du bouton, ou du logo.
    pub slot: Rect,
    pub selector: Rect,
}

/// Ce que montre le bouton.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Look {
    /// En attente : le bouton seul.
    Waiting,
    /// Départ donné, lecture à l'arrêt.
    Armed,
    /// Départ dans tant de temps : il les compte en clignotant.
    Coming(f32),
    /// Il joue ; `held` : un clic l'arrête.
    Playing { held: bool },
    /// Il finit, puis se tait.
    Ending,
}

impl Look {
    pub fn new(held: bool, playhead: Playhead) -> Self {
        match playhead {
            Playhead::Coming(beats) => Look::Coming(beats),
            Playhead::Playing { ending: true, .. } if !held => Look::Ending,
            Playhead::Playing { .. } => Look::Playing { held },
            Playhead::Silent | Playhead::Armed if held => Look::Armed,
            Playhead::Silent | Playhead::Armed => Look::Waiting,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Look::Waiting => {
                "Départ. Le module commence à la prochaine division (voir « Granularité »), \
                 et reprend à chaque fin tant que le départ est donné. Sa prise, à gauche, \
                 reçoit un câble : une touche, une courbe, un autre motif."
            }
            Look::Armed => {
                "Départ donné : le module partira avec la lecture, s'il est relié à la sortie. \
                 Cliquez pour l'annuler."
            }
            Look::Coming(_) => "Il va partir. Cliquez pour annuler un départ donné ici.",
            Look::Playing { held: true } => {
                "Il joue. Cliquez pour l'arrêter : il va au bout, puis se tait."
            }
            Look::Playing { held: false } => {
                "Il joue sur un départ donné d'ailleurs (frise, Box, groupe). Cliquez pour \
                 le faire reprendre à la fin."
            }
            Look::Ending => "Il finit, puis se tait. Cliquez pour le faire reprendre.",
        }
    }
}

impl Band<'_> {
    /// Largeur la plus petite du bandeau.
    fn least_width(&self, selector: f32, scale: f32) -> f32 {
        let mut width = selector + (BUTTON + GAP + GAP + BAR) * scale;
        if self.grain_room {
            width += (GAP + GRAIN) * scale;
        }
        width
    }

    pub fn show(&self, ui: &mut Ui, scale: f32) -> Shown {
        let selector = selector_size(ui, self.choices, scale);
        let width = self.width.max(self.least_width(selector.x, scale));
        let height = selector.y.max(BUTTON * scale);
        let (place, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let middle = place.center().y;
        let side = BUTTON * scale;
        let slot = Rect::from_min_size(pos2(place.left(), middle - side / 2.0), Vec2::splat(side));
        let mut clicked = false;
        match self.slot {
            Slot::Button(held) => {
                let look = Look::new(held, self.playhead);
                clicked = start_button(ui, self.id, slot, look, self.ribbon, scale).clicked();
            }
            Slot::Loop => badge(ui, self.id, slot, false, scale),
            Slot::Once => badge(ui, self.id, slot, true, scale),
        }
        let left = slot.right() + GAP * scale;
        let rect = Rect::from_min_size(pos2(left, middle - selector.y / 2.0), selector);
        let chosen = paint_selector(
            ui,
            self.id,
            rect,
            self.choices,
            self.chosen,
            self.ribbon,
            scale,
        );
        let mut right = place.right();
        let mut grain = None;
        if self.grain_room {
            let column = Rect::from_min_max(
                pos2(right - GRAIN * scale, place.top()),
                pos2(right, place.bottom()),
            );
            if let Some(current) = self.grain {
                grain = grain_column(ui, self.id, column, current, scale);
            }
            right = column.left() - GAP * scale;
        }
        // En attente, la barre n'a rien à dire ; sa place reste.
        let progress = match self.playhead {
            Playhead::Playing { progress, .. } => Some(progress),
            Playhead::Coming(_) => Some(0.0),
            Playhead::Silent | Playhead::Armed => {
                (!matches!(self.slot, Slot::Button(_))).then_some(0.0)
            }
        };
        if let Some(progress) = progress {
            let bar = Rect::from_min_max(
                pos2(
                    rect.right() + GAP * scale,
                    middle - BAR_HEIGHT * scale / 2.0,
                ),
                pos2(right, middle + BAR_HEIGHT * scale / 2.0),
            );
            let radius = CornerRadius::same((BAR_HEIGHT * scale / 2.0) as u8);
            let painter = ui.painter();
            painter.rect_filled(bar, radius, theme::BACKGROUND);
            let done = bar.width() * progress.clamp(0.0, 1.0);
            if done > 0.0 {
                let mut filled = bar;
                filled.set_width(done);
                painter.rect_filled(filled, radius, theme::LIVE);
            }
        }
        Shown {
            chosen,
            clicked,
            grain,
            slot,
            selector: rect,
        }
    }
}

/// Le bouton de départ, dans `rect`.
fn start_button(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    look: Look,
    ribbon: Color32,
    scale: f32,
) -> Response {
    let response = ui.interact(rect, id.with("start"), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, "Départ"));
    // Le clignotement suit les temps : plein sur chacun, et quatre fois plus
    // vite sur le dernier avant le départ.
    let alpha = match look {
        Look::Coming(beats) => {
            ui.ctx().request_repaint();
            let turns = if beats <= 1.0 { beats * 4.0 } else { beats };
            0.18 + 0.82 * (0.5 + 0.5 * (turns * TAU).cos())
        }
        _ => 1.0,
    };
    let (fill, edge, mark) = match look {
        Look::Waiting => (Color32::TRANSPARENT, ribbon, theme::INK),
        Look::Armed => (soft(ribbon), ribbon, theme::INK),
        Look::Coming(_) | Look::Playing { .. } => (ribbon, ribbon, theme::BACKGROUND),
        Look::Ending => (ENDING, ENDING, theme::INK),
    };
    let edge = if response.hovered() { theme::INK } else { edge };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same((8.0 * scale) as u8),
        fill.gamma_multiply(alpha),
        Stroke::new(2.0 * scale, edge.gamma_multiply(alpha)),
        StrokeKind::Inside,
    );
    let center = rect.center();
    match look {
        Look::Coming(beats) => {
            let left = (beats - 1e-3).ceil().max(1.0);
            painter.text(
                center,
                Align2::CENTER_CENTER,
                format!("{left:.0}"),
                FontId::proportional(32.0 * scale),
                mark.gamma_multiply(alpha),
            );
        }
        Look::Playing { held: true } => {
            let square = Rect::from_center_size(center, Vec2::splat(14.0 * scale));
            painter.rect_filled(square, CornerRadius::same(scale as u8), mark);
        }
        _ => {
            let points = [(-6.0, -10.0), (10.0, 0.0), (-6.0, 10.0)]
                .map(|(x, y)| center + vec2(x, y) * scale);
            painter.add(Shape::convex_polygon(points.to_vec(), mark, Stroke::NONE));
        }
    }
    response.on_hover_text(look.hint())
}

/// Le logo du mode, à la place du bouton : un creux sans filet, pour qu'on ne
/// le prenne pas pour une commande. `once` : « Une fois », sinon « En boucle ».
pub(crate) fn badge(ui: &mut Ui, id: Id, rect: Rect, once: bool, scale: f32) {
    let response = ui.interact(rect, id.with("badge"), Sense::hover());
    let (name, hint) = match once {
        true => ("Logo « Une fois »", "Une fois : il ne reprend pas."),
        false => ("Logo « En boucle »", "En boucle : il reprend à la fin."),
    };
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, enabled, name));
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same((8.0 * scale) as u8),
        theme::BACKGROUND,
    );
    // Tracés sur une grille de 24, rendus sur 32 points.
    let place = |(x, y): (f32, f32)| rect.center() + vec2(x - 12.0, y - 12.0) * scale * 4.0 / 3.0;
    let width = 2.4 * scale;
    let paths = if once {
        vec![
            vec![(3.0, 12.0), (16.0, 12.0)],
            vec![(11.0, 6.5), (16.5, 12.0), (11.0, 17.5)],
            vec![(21.0, 5.0), (21.0, 19.0)],
        ]
    } else {
        // Un quart de rond de rayon 4, depuis l'angle `from`, en quarts de tour.
        let turn = |x: f32, y: f32, from: f32| {
            (0..=6).map(move |step| {
                let (sin, cos) = ((from + step as f32 / 6.0) * TAU / 4.0).sin_cos();
                (x + 4.0 * cos, y + 4.0 * sin)
            })
        };
        let mut top = vec![(3.0, 11.0)];
        top.extend(turn(7.0, 10.0, 2.0));
        top.push((21.0, 6.0));
        let mut bottom = vec![(21.0, 13.0)];
        bottom.extend(turn(17.0, 14.0, 0.0));
        bottom.push((3.0, 18.0));
        vec![
            vec![(17.0, 2.0), (21.0, 6.0), (17.0, 10.0)],
            top,
            vec![(7.0, 22.0), (3.0, 18.0), (7.0, 14.0)],
            bottom,
        ]
    };
    for path in paths {
        let points: Vec<_> = path.into_iter().map(place).collect();
        // Des bouts ronds, que les traits d'egui n'ont pas.
        for end in [points.first(), points.last()].into_iter().flatten() {
            painter.circle_filled(*end, width / 2.0, theme::SECONDARY);
        }
        painter.add(Shape::line(points, Stroke::new(width, theme::SECONDARY)));
    }
    response.on_hover_text(hint);
}

/// Teinte douce d'un ruban, sur le fond du module.
fn soft(ribbon: Color32) -> Color32 {
    theme::MODULE.lerp_to_gamma(ribbon, 0.28)
}

fn label_font(ui: &Ui) -> FontId {
    TextStyle::Body.resolve(ui.style())
}

/// Taille du sélecteur empilé de ces positions.
pub(crate) fn selector_size(ui: &Ui, choices: &[Choice], scale: f32) -> Vec2 {
    let font = label_font(ui);
    let widest = choices
        .iter()
        .map(|(label, _)| {
            let galley = ui
                .painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), theme::INK);
            galley.size().x
        })
        .fold(0.0, f32::max);
    let rows = choices.len() as f32;
    vec2(
        widest + (2.0 * 10.0 + 2.0 * INSET) * scale,
        (rows * ROW + (rows - 1.0) * INSET + 2.0 * INSET) * scale,
    )
}

/// Le sélecteur empilé, à la suite dans `ui`. Renvoie la position choisie à
/// l'instant, et sa place.
pub(crate) fn selector(
    ui: &mut Ui,
    id: Id,
    choices: &[Choice],
    chosen: usize,
    ribbon: Color32,
    scale: f32,
) -> (Option<usize>, Rect) {
    let size = selector_size(ui, choices, scale);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let picked = paint_selector(ui, id, rect, choices, chosen, ribbon, scale);
    (picked, rect)
}

/// La position choisie est teintée du ruban, avec son filet : la couleur
/// pleine reste au bouton, où elle dit que ça joue.
fn paint_selector(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    choices: &[Choice],
    chosen: usize,
    ribbon: Color32,
    scale: f32,
) -> Option<usize> {
    let font = label_font(ui);
    ui.painter().rect_filled(
        rect,
        CornerRadius::same((7.0 * scale) as u8),
        theme::BACKGROUND,
    );
    let radius = CornerRadius::same((5.0 * scale) as u8);
    let mut picked = None;
    for (rank, (label, hint)) in choices.iter().enumerate() {
        let top = rect.top() + (INSET + rank as f32 * (ROW + INSET)) * scale;
        let row = Rect::from_min_size(
            pos2(rect.left() + INSET * scale, top),
            vec2(rect.width() - 2.0 * INSET * scale, ROW * scale),
        );
        let response = ui.interact(row, id.with(("choice", rank)), Sense::click());
        let selected = rank == chosen;
        let enabled = ui.is_enabled();
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, selected, *label)
        });
        let painter = ui.painter();
        let ink = if selected {
            painter.rect(
                row,
                radius,
                soft(ribbon),
                Stroke::new(1.5 * scale, ribbon),
                StrokeKind::Inside,
            );
            theme::INK
        } else if response.hovered() {
            painter.rect_filled(row, radius, theme::CONTROL);
            theme::INK
        } else {
            theme::SECONDARY
        };
        painter.text(
            pos2(row.left() + 10.0 * scale, row.center().y),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            ink,
        );
        if response.on_hover_text(*hint).clicked() && !selected {
            picked = Some(rank);
        }
    }
    picked
}

/// « Granularité » et son menu, l'un au-dessus de l'autre, dans `column`.
fn grain_column(ui: &mut Ui, id: Id, column: Rect, current: usize, scale: f32) -> Option<usize> {
    let choices = ear_patch::CUE_GRAINS;
    let current = current.min(choices.len() - 1);
    let mut wanted = current;
    let content = Rect::from_center_size(column.center(), vec2(column.width(), 44.0 * scale));
    ui.allocate_new_ui(UiBuilder::new().max_rect(content), |ui| {
        ui.spacing_mut().item_spacing.y = 3.0 * scale;
        ui.label(
            egui::RichText::new("Granularité")
                .small()
                .color(theme::SECONDARY),
        )
        .on_hover_text(
            "Où un départ prend effet : au début d'une mesure, ou sur une division plus \
             fine. Elle vaut pour le bouton de départ, la Box et les départs qu'on pose \
             dans la frise ; la grille repart à chaque mesure.",
        );
        egui::ComboBox::from_id_salt(id.with("grain"))
            .selected_text(choices[current])
            .show_ui(ui, |ui| {
                for (rank, choice) in choices.iter().enumerate() {
                    ui.selectable_value(&mut wanted, rank, *choice);
                }
            });
    });
    (wanted != current).then_some(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_shows_what_the_module_does() {
        let playing = |ending| Playhead::Playing {
            progress: 0.5,
            ending,
        };
        assert_eq!(Look::new(false, Playhead::Silent), Look::Waiting);
        assert_eq!(Look::new(true, Playhead::Silent), Look::Armed);
        assert_eq!(Look::new(true, Playhead::Coming(2.0)), Look::Coming(2.0));
        assert_eq!(
            Look::new(true, playing(false)),
            Look::Playing { held: true }
        );
        assert_eq!(Look::new(false, playing(true)), Look::Ending);
        // Repris avant que le moteur l'ait su.
        assert_eq!(Look::new(true, playing(true)), Look::Playing { held: true });
        // Un départ posé dans la frise : il ne « finit » pas.
        assert_eq!(
            Look::new(false, playing(false)),
            Look::Playing { held: false }
        );
    }
}
