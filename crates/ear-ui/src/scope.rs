//! Écran de l'oscilloscope.

use egui::{Color32, Sense, Shape, Stroke, Ui, pos2, vec2};

const WIDTH: f32 = 240.0;
const HEIGHT: f32 = 96.0;

/// Rang du premier point à afficher pour une image stable : le premier
/// passage par zéro en montant de la première moitié de la trace. S'il n'y
/// en a pas (signal lent ou continu), on montre la moitié la plus récente.
pub(crate) fn trigger(trace: &[f32]) -> usize {
    let half = trace.len() / 2;
    trace[..(half + 1).min(trace.len())]
        .windows(2)
        .position(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .map_or(half, |index| index + 1)
}

/// Dessine la trace reçue du moteur ; sans trace, un écran vide.
pub(crate) fn scope(ui: &mut Ui, scale: f32, trace: Option<&[f32]>) {
    let size = vec2(WIDTH, HEIGHT) * scale;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0 * scale, Color32::from_gray(18));
    let middle = rect.center().y;
    painter.line_segment(
        [pos2(rect.left(), middle), pos2(rect.right(), middle)],
        Stroke::new(scale, Color32::from_gray(60)),
    );
    let Some(trace) = trace.filter(|t| t.len() >= 4) else {
        return;
    };
    let start = trigger(trace);
    let shown = &trace[start..(start + trace.len() / 2).min(trace.len())];
    let step = rect.width() / (shown.len().max(2) - 1) as f32;
    let points = shown
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            let y = middle - value.clamp(-1.0, 1.0) * rect.height() * 0.45;
            pos2(rect.left() + index as f32 * step, y)
        })
        .collect();
    painter.add(Shape::line(
        points,
        Stroke::new(1.5 * scale, ui.visuals().selection.bg_fill),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trace_starts_on_a_rising_zero_crossing() {
        let wave: Vec<f32> = (0..256).map(|i| ((i as f32 - 20.0) * 0.1).sin()).collect();
        let start = trigger(&wave);
        assert!(wave[start - 1] < 0.0 && wave[start] >= 0.0);
        assert!(start <= 128);
        // Décalée, la même onde s'affiche à la même phase.
        let shifted: Vec<f32> = (0..256).map(|i| ((i as f32 - 37.0) * 0.1).sin()).collect();
        let other = trigger(&shifted);
        assert!((wave[start] - shifted[other]).abs() < 0.1);
    }

    #[test]
    fn a_flat_signal_shows_its_most_recent_half() {
        assert_eq!(trigger(&[0.5; 256]), 128);
        assert_eq!(trigger(&[]), 0);
    }
}
