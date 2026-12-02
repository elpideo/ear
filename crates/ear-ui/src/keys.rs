//! Clavier de piano à l'écran, affiché dans le module « Clavier ».

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// Note MIDI de la touche la plus à gauche (do 3).
pub(crate) const FIRST_NOTE: u8 = 48;
const OCTAVES: usize = 2;
const WHITE_KEYS: usize = 7 * OCTAVES;
/// Demi-tons des touches blanches dans une octave.
const WHITE_SEMITONES: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Touches blanches suivies d'une touche noire.
const HAS_SHARP: [bool; 7] = [true, true, false, true, true, true, false];
/// Largeur d'une touche noire, en fraction d'une touche blanche.
const BLACK_WIDTH: f32 = 0.6;
/// Hauteur d'une touche noire, en fraction de la hauteur du clavier.
const BLACK_HEIGHT: f32 = 0.6;

const WHITE_KEY_SIZE: Vec2 = vec2(17.0, 64.0);

fn white_note(index: usize) -> u8 {
    FIRST_NOTE + 12 * (index / 7) as u8 + WHITE_SEMITONES[index % 7]
}

/// Position horizontale (en touches blanches) de la touche noire qui suit la
/// touche blanche `index`.
fn black_span(index: usize) -> (f32, f32) {
    let center = index as f32 + 1.0;
    (center - BLACK_WIDTH / 2.0, center + BLACK_WIDTH / 2.0)
}

/// Note de la touche située en `(x, y)`, où `x` est compté en touches
/// blanches depuis la gauche et `y` va de 0 (haut) à 1 (bas).
pub(crate) fn note_at(x: f32, y: f32) -> Option<u8> {
    if !(0.0..WHITE_KEYS as f32).contains(&x) || !(0.0..=1.0).contains(&y) {
        return None;
    }
    if y <= BLACK_HEIGHT {
        for index in (0..WHITE_KEYS).filter(|i| HAS_SHARP[i % 7]) {
            let (left, right) = black_span(index);
            if (left..right).contains(&x) {
                return Some(white_note(index) + 1);
            }
        }
    }
    Some(white_note(x as usize))
}

/// Dessine le clavier. `lit` donne les notes à montrer enfoncées, un bit par
/// note MIDI. Renvoie la note sous le pointeur tant que le bouton de la
/// souris est tenu sur le clavier : glisser d'une touche à l'autre change de
/// note.
pub(crate) fn keyboard(ui: &mut Ui, scale: f32, lit: u128) -> Option<u8> {
    let is_lit = |note: u8| lit >> note & 1 == 1;
    let key = WHITE_KEY_SIZE * scale;
    let size = vec2(key.x * WHITE_KEYS as f32, key.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    let under_pointer = response
        .is_pointer_button_down_on()
        .then(|| response.interact_pointer_pos())
        .flatten()
        .and_then(|pos| note_at((pos.x - rect.left()) / key.x, (pos.y - rect.top()) / key.y));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let accent = ui.visuals().selection.bg_fill;
        let outline = Stroke::new(scale, Color32::from_gray(60));
        let radius = CornerRadius::same((2.0 * scale) as u8);
        for index in 0..WHITE_KEYS {
            let left = rect.left() + index as f32 * key.x;
            let key_rect = Rect::from_min_size(pos2(left, rect.top()), key);
            let fill = if is_lit(white_note(index)) {
                accent
            } else {
                Color32::from_gray(236)
            };
            painter.rect(key_rect, radius, fill, outline, StrokeKind::Inside);
        }
        for index in (0..WHITE_KEYS).filter(|i| HAS_SHARP[i % 7]) {
            let (left, right) = black_span(index);
            let key_rect = Rect::from_min_max(
                pos2(rect.left() + left * key.x, rect.top()),
                pos2(
                    rect.left() + right * key.x,
                    rect.top() + BLACK_HEIGHT * key.y,
                ),
            );
            let fill = if is_lit(white_note(index) + 1) {
                accent
            } else {
                Color32::from_gray(24)
            };
            painter.rect(key_rect, radius, fill, outline, StrokeKind::Inside);
        }
    }
    response.on_hover_text("Cliquer pour jouer, glisser pour passer d'une touche à l'autre.");
    under_pointer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_keys_follow_the_major_scale() {
        let notes: Vec<u8> = (0..8)
            .map(|i| note_at(i as f32 + 0.5, 0.9).unwrap())
            .collect();
        assert_eq!(notes, [48, 50, 52, 53, 55, 57, 59, 60]);
        assert_eq!(note_at(13.5, 0.9), Some(71), "dernière touche : si 4");
    }

    #[test]
    fn black_keys_sit_between_the_right_white_keys() {
        // Entre do et ré : do dièse, mais seulement dans la partie haute.
        assert_eq!(note_at(1.0, 0.3), Some(49));
        assert_eq!(note_at(0.9, 0.9), Some(48));
        assert_eq!(note_at(1.1, 0.9), Some(50));
        // Pas de touche noire entre mi et fa, ni entre si et do.
        assert_eq!(note_at(2.95, 0.3), Some(52));
        assert_eq!(note_at(3.05, 0.3), Some(53));
        assert_eq!(note_at(7.0, 0.3), Some(60));
        // La dièse de la seconde octave.
        assert_eq!(note_at(13.0, 0.3), Some(70));
    }

    #[test]
    fn every_note_of_the_range_can_be_played() {
        let mut reachable = std::collections::BTreeSet::new();
        for x in 0..WHITE_KEYS * 20 {
            for y in [0.3, 0.9] {
                reachable.extend(note_at(x as f32 / 20.0, y));
            }
        }
        let expected: Vec<u8> = (FIRST_NOTE..FIRST_NOTE + 24).collect();
        assert_eq!(reachable.into_iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn outside_the_keyboard_plays_nothing() {
        assert_eq!(note_at(-0.1, 0.5), None);
        assert_eq!(note_at(WHITE_KEYS as f32, 0.5), None);
        assert_eq!(note_at(3.0, 1.2), None);
    }
}
