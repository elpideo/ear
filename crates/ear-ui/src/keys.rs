//! Clavier de piano à l'écran, affiché dans le module « Clavier ».

use egui::{
    Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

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

/// Force d'une note jouée à la hauteur `y` de sa touche (0 en haut, 1 en
/// bas) : plus bas, plus fort, comme sur un piano où le bras de levier
/// grandit. Une touche noire s'arrête plus haut.
pub(crate) fn velocity_at(note: u8, y: f32) -> f32 {
    let black = matches!(note % 12, 1 | 3 | 6 | 8 | 10);
    let depth = if black { y / BLACK_HEIGHT } else { y };
    0.3 + 0.7 * depth.clamp(0.0, 1.0)
}

/// Dessine le clavier. `lit` donne les notes à montrer enfoncées, un bit par
/// note MIDI. Renvoie la note sous le pointeur, et la force que donne la
/// hauteur du pointeur sur la touche, tant que le bouton de la souris est
/// tenu sur le clavier : glisser d'une touche à l'autre change de note.
pub(crate) fn keyboard(ui: &mut Ui, scale: f32, lit: u128) -> Option<(u8, f32)> {
    let is_lit = |note: u8| lit >> note & 1 == 1;
    let key = WHITE_KEY_SIZE * scale;
    let size = vec2(key.x * WHITE_KEYS as f32, key.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    let under_pointer = response
        .is_pointer_button_down_on()
        .then(|| response.interact_pointer_pos())
        .flatten()
        .and_then(|pos| {
            let y = (pos.y - rect.top()) / key.y;
            let note = note_at((pos.x - rect.left()) / key.x, y)?;
            Some((note, velocity_at(note, y)))
        });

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
    response.on_hover_text(
        "Cliquer pour jouer, glisser pour passer d'une touche à l'autre.\n\
         Plus bas sur la touche : plus fort.",
    );
    under_pointer
}

/// Largeur de la colonne des notes jouées.
const NAMES_WIDTH: f32 = 78.0;
/// Notes montrées au plus l'une sous l'autre ; au-delà, la dernière ligne
/// compte les autres.
const NAMED_NOTES: usize = 5;

/// Nom d'une note en notation anglo-saxonne, avec son octave (do central :
/// C4, comme dans le Motif), et en notation classique. Celle-ci va sans
/// octave : selon les usages, le do central y est do 3 ou do 4.
pub(crate) fn note_names(note: i32) -> (String, &'static str) {
    const ENGLISH: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    const CLASSICAL: [&str; 12] = [
        "Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si",
    ];
    let name = note.rem_euclid(12) as usize;
    let octave = note.div_euclid(12) - 1;
    (format!("{}{octave}", ENGLISH[name]), CLASSICAL[name])
}

/// Noms des notes jouées, à droite du clavier, la plus aiguë en haut. `held`
/// donne les touches tenues, un bit par note MIDI, que le module décale de
/// `octaves`. La colonne garde sa place quand rien n'est joué : le module ne
/// change pas de taille.
pub(crate) fn played_notes(ui: &mut Ui, scale: f32, held: u128, octaves: i32) {
    let size = vec2(NAMES_WIDTH, WHITE_KEY_SIZE.y) * scale;
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let names: Vec<_> = (0..128)
        .rev()
        .filter(|note| held >> note & 1 == 1)
        .map(|note| note_names(note + 12 * octaves))
        .collect();
    let strong = ui.visuals().strong_text_color();
    let text = ui.visuals().text_color();
    // Trois notes ou moins s'écrivent plus gros.
    let (font, row) = match names.len() {
        0..=3 => (16.0, size.y / 3.0),
        _ => (11.0, size.y / NAMED_NOTES as f32),
    };
    let font_id = FontId::proportional(font * scale);
    let left = rect.left() + 2.0 * scale;
    let painter = ui.painter();
    let shown = if names.len() > NAMED_NOTES {
        NAMED_NOTES - 1
    } else {
        names.len()
    };
    for (line, (english, classical)) in names[..shown].iter().enumerate() {
        let y = rect.top() + (line as f32 + 0.5) * row;
        let write = |x: f32, name: &str, color| {
            painter.text(
                pos2(x, y),
                Align2::LEFT_CENTER,
                name,
                font_id.clone(),
                color,
            );
        };
        write(left, english, strong);
        write(left + 2.6 * font * scale, classical, text);
    }
    if shown < names.len() {
        painter.text(
            pos2(left, rect.bottom() - 0.5 * row),
            Align2::LEFT_CENTER,
            format!("+ {}", names.len() - shown),
            font_id,
            text,
        );
    }
    let all: Vec<String> = names
        .iter()
        .map(|(english, classical)| format!("{english} · {classical}"))
        .collect();
    response.on_hover_text(if all.is_empty() {
        "Notes jouées, décalage d'octave compris.".to_owned()
    } else {
        all.join("\n")
    });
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
    fn notes_are_named_in_both_notations() {
        let named = |note| {
            let (english, classical) = note_names(note);
            format!("{english} {classical}")
        };
        assert_eq!(named(60), "C4 Do");
        assert_eq!(named(69), "A4 La");
        assert_eq!(named(56), "G#3 Sol#");
        assert_eq!(named(62), "D4 Ré");
        // Décalées, des notes sortent de l'étendue MIDI.
        assert_eq!(named(0), "C-1 Do");
        assert_eq!(named(-1), "B-2 Si");
        assert_eq!(named(127 + 36), "G12 Sol");
    }

    #[test]
    fn a_key_plays_louder_lower_down() {
        assert!(velocity_at(60, 0.1) < velocity_at(60, 0.5));
        assert_eq!(velocity_at(60, 1.0), 1.0);
        // Le bas d'une touche noire vaut le bas d'une blanche.
        assert_eq!(velocity_at(61, BLACK_HEIGHT), 1.0);
        assert!(velocity_at(61, 0.0) >= 0.3);
    }

    #[test]
    fn outside_the_keyboard_plays_nothing() {
        assert_eq!(note_at(-0.1, 0.5), None);
        assert_eq!(note_at(WHITE_KEYS as f32, 0.5), None);
        assert_eq!(note_at(3.0, 1.2), None);
    }
}
