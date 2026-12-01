//! Potentiomètre rotatif.

use std::f32::consts::PI;

use ear_patch::Param;
use egui::{Sense, Shape, Stroke, Ui, Vec2, pos2};

/// Valeur lisible, avec son unité.
pub(crate) fn format_value(param: &Param, value: f32) -> String {
    if let Some(choice) = param.choices.get(value.round() as usize) {
        return (*choice).to_owned();
    }
    let (value, unit) = if param.unit == "Hz" && value >= 1_000.0 {
        (value / 1_000.0, "kHz")
    } else {
        (value, param.unit)
    };
    let number = match value.abs() {
        v if v < 10.0 => format!("{value:.2}"),
        v if v < 100.0 => format!("{value:.1}"),
        _ => format!("{value:.0}"),
    };
    if unit.is_empty() {
        number
    } else {
        format!("{number} {unit}")
    }
}

/// Angle de l'aiguille, en radians dans le repère de l'écran : de bas-gauche
/// à bas-droite en passant par le haut.
fn angle(t: f32) -> f32 {
    0.75 * PI + t * 1.5 * PI
}

/// Diamètre d'un potentiomètre, avant mise à l'échelle.
pub(crate) const KNOB_DIAMETER: f32 = 34.0;

/// Dessine un potentiomètre. Glisser verticalement pour régler (Maj pour un
/// réglage fin), double-clic pour revenir à la valeur par défaut. Renvoie
/// `true` si la valeur a changé, et la réponse du contrôle.
pub(crate) fn knob(
    ui: &mut Ui,
    param: &Param,
    value: &mut f32,
    scale: f32,
) -> (bool, egui::Response) {
    let diameter = KNOB_DIAMETER * scale;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click_and_drag());
    let before = *value;
    if response.double_clicked() {
        *value = param.default;
    } else if response.dragged() {
        let speed = if ui.input(|i| i.modifiers.shift) {
            0.001
        } else {
            0.006
        };
        // La course est mémorisée pendant le geste : sans cela, un paramètre
        // à valeurs entières arrondirait chaque petit déplacement à zéro.
        let travel = ui
            .data(|d| d.get_temp::<f32>(response.id))
            .filter(|_| !response.drag_started())
            .unwrap_or_else(|| param.normalize(*value));
        let travel = (travel - response.drag_delta().y * speed).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(response.id, travel));
        *value = param.denormalize(travel);
    } else if response.drag_stopped() {
        ui.data_mut(|d| d.remove::<f32>(response.id));
    }

    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let accent = ui.visuals().selection.bg_fill;
        let center = rect.center();
        let radius = diameter * 0.5 - 2.0 * scale;
        let point = |t: f32, r: f32| {
            let a = angle(t);
            pos2(center.x + r * a.cos(), center.y + r * a.sin())
        };
        let arc = |to: f32| -> Vec<_> {
            let steps = (to * 32.0).ceil().max(1.0) as usize;
            (0..=steps)
                .map(|i| point(to * i as f32 / steps as f32, radius))
                .collect()
        };
        let painter = ui.painter();
        let t = param.normalize(*value);
        painter.circle_filled(center, radius * 0.72, visuals.bg_fill);
        painter.add(Shape::line(
            arc(1.0),
            Stroke::new(
                2.0 * scale,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ),
        ));
        if t > 0.0 {
            painter.add(Shape::line(arc(t), Stroke::new(2.0 * scale, accent)));
        }
        painter.line_segment(
            [point(t, radius * 0.25), point(t, radius * 0.72)],
            Stroke::new(2.0 * scale, visuals.fg_stroke.color),
        );
    }
    let response = response.on_hover_text(format!(
        "{} : {}\nGlisser pour régler (Maj : réglage fin), double-clic pour réinitialiser.",
        param.label,
        format_value(param, *value)
    ));
    (*value != before, response)
}

#[cfg(test)]
mod tests {
    use ear_patch::ModuleKind;

    use super::*;

    #[test]
    fn values_are_formatted_for_reading() {
        let cutoff = &ModuleKind::Filter.params()[0];
        assert_eq!(format_value(cutoff, 440.0), "440 Hz");
        assert_eq!(format_value(cutoff, 2_000.0), "2.00 kHz");
        let waveform = &ModuleKind::Oscillator.params()[0];
        assert_eq!(format_value(waveform, 2.0), "Carré");
        let sustain = &ModuleKind::Envelope.params()[2];
        assert_eq!(format_value(sustain, 0.7), "0.70");
    }
}
