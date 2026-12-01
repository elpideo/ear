//! Potentiomètre rotatif.

use std::f32::consts::PI;

use ear_patch::{Param, Scale};
use egui::{Sense, Shape, Stroke, Ui, Vec2, pos2};

/// Position du potentiomètre, de 0 à 1, pour une valeur du paramètre.
pub(crate) fn to_normalized(param: &Param, value: f32) -> f32 {
    let t = match param.scale {
        Scale::Linear => (value - param.min) / (param.max - param.min),
        Scale::Logarithmic => (value / param.min).ln() / (param.max / param.min).ln(),
    };
    t.clamp(0.0, 1.0)
}

/// Valeur du paramètre pour une position du potentiomètre.
pub(crate) fn from_normalized(param: &Param, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let value = match param.scale {
        Scale::Linear => param.min + t * (param.max - param.min),
        Scale::Logarithmic => param.min * (param.max / param.min).powf(t),
    };
    param.clamp(value)
}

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
/// `true` si la valeur a changé.
pub(crate) fn knob(ui: &mut Ui, param: &Param, value: &mut f32, scale: f32) -> bool {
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
        let t = to_normalized(param, *value) - response.drag_delta().y * speed;
        *value = from_normalized(param, t);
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
        let t = to_normalized(param, *value);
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
    response.on_hover_text(format!(
        "{} : {}\nGlisser pour régler (Maj : réglage fin), double-clic pour réinitialiser.",
        param.label,
        format_value(param, *value)
    ));
    *value != before
}

#[cfg(test)]
mod tests {
    use ear_patch::ModuleKind;

    use super::*;

    #[test]
    fn normalization_round_trips_for_every_parameter() {
        for kind in ModuleKind::ALL {
            for param in kind.params() {
                assert_eq!(to_normalized(param, param.min), 0.0, "{}", param.id);
                assert!((to_normalized(param, param.max) - 1.0).abs() < 1e-6);
                assert_eq!(from_normalized(param, 0.0), param.min);
                assert_eq!(from_normalized(param, 1.0), param.max);
                let t = to_normalized(param, param.default);
                let back = from_normalized(param, t);
                let tolerance = (param.max - param.min) * 1e-4;
                assert!((back - param.default).abs() <= tolerance, "{}", param.id);
            }
        }
    }

    #[test]
    fn logarithmic_knobs_spread_octaves_evenly() {
        let cutoff = &ModuleKind::Filter.params()[0];
        let middle = from_normalized(cutoff, 0.5);
        // Milieu géométrique de 20 Hz et 20 kHz.
        assert!((middle - 632.5).abs() < 1.0, "{middle}");
    }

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
