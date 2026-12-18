//! Dessin du module « Vu-mètre » : le niveau crête du son qui le traverse,
//! en décibels.

use egui::{Align2, Color32, FontId, Id, Rect, Sense, Stroke, Ui, pos2, vec2};

const WIDTH: f32 = 200.0;
const BAR: f32 = 14.0;
const SCALE: f32 = 12.0;
/// Bas de l'échelle, en décibels : en dessous, la barre est vide.
pub(crate) const FLOOR: f32 = -48.0;
/// Haut de l'échelle : de quoi voir de combien le son dépasse.
pub(crate) const CEILING: f32 = 6.0;
/// Au-dessus, le son approche du plein niveau.
const LOUD: f32 = -6.0;
/// Temps pendant lequel la crête la plus forte reste marquée, en secondes.
const HOLD: f64 = 1.5;
/// Graduations écrites sous la barre.
const MARKS: [f32; 5] = [-48.0, -24.0, -12.0, -6.0, 0.0];

const GREEN: Color32 = Color32::from_rgb(90, 190, 110);
const YELLOW: Color32 = Color32::from_rgb(225, 190, 70);
const RED: Color32 = Color32::from_rgb(225, 80, 70);

/// Niveau en décibels d'une amplitude : 0 dB au plein niveau (1).
pub(crate) fn decibels(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

/// Place d'un niveau sur la barre, de 0 (vide) à 1 (pleine).
pub(crate) fn fill(decibels: f32) -> f32 {
    ((decibels - FLOOR) / (CEILING - FLOOR)).clamp(0.0, 1.0)
}

/// Texte du niveau : « −12.3 dB », ou « −∞ dB » pour le silence.
pub(crate) fn reading(level: f32) -> String {
    match decibels(level) {
        quiet if quiet <= -90.0 => "−∞ dB".to_owned(),
        loud if loud >= 0.0 => format!("+{loud:.1} dB"),
        other => format!("−{:.1} dB", -other),
    }
}

/// Dessine le vu-mètre de `id` : la barre du niveau, la crête retenue, puis
/// les deux en chiffres. `level` : amplitude crête, 1 au plein niveau.
pub(crate) fn meter(ui: &mut Ui, scale: f32, id: impl std::hash::Hash, level: f32) {
    let size = vec2(WIDTH, BAR + SCALE + 16.0) * scale;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    // La crête la plus forte reste marquée un moment, puis retombe.
    let memory = Id::new(("ear-meter", id));
    let now = ui.input(|i| i.time);
    let (mut held, mut since) = ui
        .data(|d| d.get_temp::<(f32, f64)>(memory))
        .unwrap_or((0.0, now));
    if level >= held || now - since > HOLD {
        (held, since) = (level, now);
    }
    ui.data_mut(|d| d.insert_temp(memory, (held, since)));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), BAR * scale));
    painter.rect_filled(bar, 3.0 * scale, Color32::from_gray(18));
    let x_of = |decibels: f32| bar.left() + fill(decibels) * bar.width();
    // Trois zones : calme, fort, trop fort.
    let now_db = decibels(level);
    for (from, to, color) in [
        (FLOOR, LOUD, GREEN),
        (LOUD, 0.0, YELLOW),
        (0.0, CEILING, RED),
    ] {
        let right = x_of(now_db.min(to));
        if right > x_of(from) {
            let zone = Rect::from_min_max(pos2(x_of(from), bar.top()), pos2(right, bar.bottom()));
            painter.rect_filled(zone.shrink2(vec2(0.0, 2.0 * scale)), 0.0, color);
        }
    }
    let held_db = decibels(held);
    if held_db > FLOOR {
        let color = match held_db {
            db if db >= 0.0 => RED,
            db if db >= LOUD => YELLOW,
            _ => GREEN,
        };
        let x = x_of(held_db);
        painter.line_segment(
            [pos2(x, bar.top()), pos2(x, bar.bottom())],
            Stroke::new(2.0 * scale, color),
        );
    }
    let weak = ui.visuals().weak_text_color();
    let font = FontId::proportional(9.0 * scale);
    for mark in MARKS {
        let x = x_of(mark);
        painter.line_segment(
            [pos2(x, bar.bottom()), pos2(x, bar.bottom() + 3.0 * scale)],
            Stroke::new(scale, weak),
        );
        let (align, text) = match mark {
            m if m == FLOOR => (Align2::LEFT_TOP, format!("{m:.0}")),
            m => (Align2::CENTER_TOP, format!("{m:.0}")),
        };
        painter.text(
            pos2(x, bar.bottom() + 3.0 * scale),
            align,
            text,
            font.clone(),
            weak,
        );
    }
    painter.text(
        pos2(rect.left(), rect.bottom()),
        Align2::LEFT_BOTTOM,
        reading(level),
        FontId::monospace(11.0 * scale),
        ui.visuals().text_color(),
    );
    painter.text(
        pos2(rect.right(), rect.bottom()),
        Align2::RIGHT_BOTTOM,
        format!("crête {}", reading(held)),
        FontId::monospace(11.0 * scale),
        weak,
    );
    // La crête retenue retombe sans que rien d'autre ne bouge.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_read_in_decibels() {
        assert_eq!(reading(1.0), "+0.0 dB");
        assert_eq!(reading(0.5), "−6.0 dB");
        assert_eq!(reading(2.0), "+6.0 dB");
        assert_eq!(reading(0.0), "−∞ dB");
        assert_eq!(fill(FLOOR - 10.0), 0.0);
        assert_eq!(fill(CEILING + 1.0), 1.0);
        assert!((fill(decibels(1.0)) - 48.0 / 54.0).abs() < 1e-6);
    }
}
