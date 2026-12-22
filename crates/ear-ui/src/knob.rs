//! Potentiomètre rotatif.

use std::f32::consts::PI;

use ear_patch::Param;
use egui::{Color32, Sense, Shape, Stroke, Ui, Vec2, pos2};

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

/// Texte `shown` d'un réglage : en rouge quand son câble lui donne une
/// valeur hors de ses limites.
pub(crate) fn driven_text(
    ui: &Ui,
    param: &Param,
    driven: Option<f32>,
    shown: String,
) -> egui::RichText {
    let text = egui::RichText::new(shown);
    match driven {
        Some(value) if !param.in_range(value) => text.color(ui.visuals().error_fg_color),
        _ => text,
    }
}

/// Angle de l'aiguille, en radians dans le repère de l'écran : de bas-gauche
/// à bas-droite en passant par le haut.
fn angle(t: f32) -> f32 {
    0.75 * PI + t * 1.5 * PI
}

/// Diamètre d'un potentiomètre, avant mise à l'échelle.
pub(crate) const KNOB_DIAMETER: f32 = 34.0;

/// Course de molette qui fait un pas d'un réglage à valeurs entières, en
/// points : un cran de molette.
const WHEEL_STEP: f32 = 40.0;

/// La molette sur un potentiomètre survolé : vers le haut, la valeur monte.
/// Un réglage à valeurs entières avance d'un pas par cran ; les autres de
/// 2 % de leur course, dix fois moins avec Maj.
fn wheel(ui: &Ui, response: &egui::Response, param: &Param, value: &mut f32) {
    let (turned, fine) = ui.input(|i| (i.raw_scroll_delta.y, i.modifiers.shift));
    let memory = response.id.with("wheel");
    if turned == 0.0 {
        return;
    }
    if !param.integer {
        let speed = if fine { 0.000_05 } else { 0.000_5 };
        *value = param.denormalize(param.normalize(*value) + turned * speed);
        return;
    }
    // Les petits mouvements d'un pavé tactile s'ajoutent jusqu'à un pas.
    let travel = ui.data(|d| d.get_temp::<f32>(memory)).unwrap_or(0.0) + turned;
    let steps = (travel / WHEEL_STEP).trunc();
    ui.data_mut(|d| d.insert_temp(memory, travel - steps * WHEEL_STEP));
    *value = param.clamp(*value + steps);
}

/// Dessine un potentiomètre. Glisser verticalement ou tourner la molette
/// pour régler (Maj pour un réglage fin), double-clic pour revenir à la
/// valeur par défaut ; la
/// valeur se saisit au clavier sous le potentiomètre (voir [`value_field`]). Renvoie
/// `true` si la valeur a changé, et la réponse du contrôle.
///
/// `driven` : la valeur que donne un câble, dans l'unité du réglage. L'aiguille
/// la suit, en rouge si elle sort des limites, et un point sur l'arc marque
/// la valeur réglée à la main.
pub(crate) fn knob(
    ui: &mut Ui,
    param: &Param,
    value: &mut f32,
    driven: Option<f32>,
    accent: Color32,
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
    } else if response.hovered() {
        wheel(ui, &response, param, value);
    }

    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let refused = driven.is_some_and(|v| !param.in_range(v));
        let (accent, needle) = if refused {
            let red = ui.visuals().error_fg_color;
            (red, red)
        } else {
            (accent, visuals.fg_stroke.color)
        };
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
        let t = param.normalize(driven.unwrap_or(*value));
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
            Stroke::new(2.0 * scale, needle),
        );
        if driven.is_some() {
            let set = point(param.normalize(*value), radius);
            painter.circle_filled(set, 2.2 * scale, visuals.fg_stroke.color);
        }
    }
    let received = match driven {
        Some(v) if !param.in_range(v) => format!(
            "\nReçu par le câble : {}, hors limites ({} à {}) ; le module s'arrête à {}.",
            format_value(param, v),
            format_value(param, param.min),
            format_value(param, param.max),
            format_value(param, param.clamp(v)),
        ),
        Some(v) => format!("\nReçu par le câble : {}", format_value(param, v)),
        None => String::new(),
    };
    let response = response.on_hover_text(format!(
        "{} : {}{received}\nGlisser ou tourner la molette pour régler (Maj : réglage fin), \
         double-clic pour réinitialiser.",
        param.label,
        format_value(param, *value)
    ));
    (*value != before, response)
}

/// Valeur saisie au clavier pour `param`, dans l'unité affichée ou sa
/// version de base : « 2 kHz », « 2k » ou « 2000 » pour 2 000 Hz, « 0,5 »
/// avec une virgule. `None` si le texte n'est pas un nombre.
pub(crate) fn parse_value(param: &Param, text: &str) -> Option<f32> {
    let text = text.trim().to_lowercase().replace(',', ".");
    let unit = param.unit.to_lowercase();
    let text = text.strip_suffix(unit.as_str()).unwrap_or(&text).trim();
    let (text, factor) = match text.strip_suffix('k') {
        Some(rest) => (rest.trim(), 1_000.0),
        None => (text, 1.0),
    };
    let value: f32 = text.parse().ok()?;
    value.is_finite().then(|| param.clamp(value * factor))
}

/// Texte proposé à la saisie : la valeur, sans unité ni arrondi d'affichage.
fn editable_text(value: f32) -> String {
    let text = format!("{value:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_owned()
}

/// Valeur d'un réglage, sous son contrôle : `shown` au repos, un champ de
/// saisie après un double-clic. Entrée ou un clic ailleurs valide, Échap
/// annule. Renvoie `true` si `value` a changé.
pub(crate) fn value_field(
    ui: &mut Ui,
    salt: impl std::hash::Hash,
    param: &Param,
    value: &mut f32,
    shown: egui::RichText,
) -> bool {
    let memory = ui.id().with(("ear-value", salt));
    let editing = ui.data(|d| d.get_temp::<String>(memory));
    let Some(mut text) = editing else {
        let response = ui
            .add(egui::Label::new(shown.small()).sense(Sense::click()))
            .on_hover_text("Double-clic : saisir une valeur");
        if response.double_clicked() {
            ui.data_mut(|d| d.insert_temp(memory, editable_text(*value)));
        }
        return false;
    };
    let edit = memory.with("edit");
    let response = ui.add(
        egui::TextEdit::singleline(&mut text)
            .id(edit)
            .font(egui::TextStyle::Small)
            .horizontal_align(egui::Align::Center)
            .desired_width(ui.available_width() - 6.0),
    );
    if !response.has_focus() && !response.lost_focus() {
        response.request_focus();
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.remove::<String>(memory));
        return false;
    }
    if response.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(memory));
        if let Some(typed) = parse_value(param, &text) {
            let changed = typed != *value;
            *value = typed;
            return changed;
        }
        return false;
    }
    ui.data_mut(|d| d.insert_temp(memory, text));
    false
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

    #[test]
    fn typed_values_are_read_in_their_unit() {
        let cutoff = &ModuleKind::Filter.params()[0];
        assert_eq!(parse_value(cutoff, "440"), Some(440.0));
        assert_eq!(parse_value(cutoff, " 2 kHz "), Some(2_000.0));
        assert_eq!(parse_value(cutoff, "2,5k"), Some(2_500.0));
        assert_eq!(
            parse_value(cutoff, "1e9"),
            Some(20_000.0),
            "ramené dans les limites"
        );
        assert_eq!(parse_value(cutoff, "beaucoup"), None);
        assert_eq!(parse_value(cutoff, "NaN"), None);
        let sustain = &ModuleKind::Envelope.params()[2];
        assert_eq!(parse_value(sustain, "0,25"), Some(0.25));
        assert_eq!(editable_text(0.25), "0.25");
        assert_eq!(editable_text(440.0), "440");
    }
}
