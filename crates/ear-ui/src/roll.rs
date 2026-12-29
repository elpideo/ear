//! Grille du piano roll, affichée dans le module du même nom.

use ear_patch::ClipNote;
use egui::{Align2, Color32, FontId, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

/// Do 3, le repère de la grille : la ligne du bas à l'ouverture.
pub(crate) const MIDDLE_C: u8 = 48;
/// Nombre de lignes affichées : deux octaves.
pub(crate) const ROWS: usize = 24;
/// Plus haute ligne du bas : la grille ne dépasse pas la note MIDI 119.
pub(crate) const HIGHEST_LOW: u8 = 96;

const LABEL_WIDTH: f32 = 22.0;
/// Pas de la grille par noire (doubles croches).
pub(crate) const STEPS_PER_BEAT: usize = 4;
const STEP: f32 = 1.0 / STEPS_PER_BEAT as f32;

const CELL_WIDTH: f32 = 13.0;
const CELL_HEIGHT: f32 = 7.0;

/// Demi-tons des touches noires dans une octave.
fn is_black(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}

/// Rang de la note qui occupe la case (`step`, `note`), s'il y en a une.
pub(crate) fn note_at(notes: &[ClipNote], step: usize, note: u8) -> Option<usize> {
    let time = step as f32 * STEP;
    notes
        .iter()
        .position(|n| n.note == note && n.start <= time + 1e-4 && time + 1e-4 < n.start + n.length)
}

/// Pose une note d'un pas sur la case, ou retire celle qui s'y trouve.
/// Renvoie le rang de la note posée.
pub(crate) fn toggle(notes: &mut Vec<ClipNote>, step: usize, note: u8) -> Option<usize> {
    if let Some(index) = note_at(notes, step, note) {
        notes.remove(index);
        return None;
    }
    notes.push(ClipNote {
        start: step as f32 * STEP,
        length: STEP,
        note,
        velocity: 1.0,
        controls: [0.0; 3],
    });
    Some(notes.len() - 1)
}

/// Étire la note `index` jusqu'à la case `step` comprise (au moins un pas).
pub(crate) fn stretch(notes: &mut [ClipNote], index: usize, step: usize) {
    if let Some(note) = notes.get_mut(index) {
        let first = (note.start / STEP).round() as usize;
        note.length = (step.max(first) - first + 1) as f32 * STEP;
    }
}

/// Vélocité d'une note partie de `start` après un glissé de `dy` points vers
/// le bas, à l'échelle `scale` : la hauteur de la grille parcourt toute
/// l'étendue. Jamais nulle : la note se tairait sans avoir disparu.
pub(crate) fn dragged_velocity(start: f32, dy: f32, scale: f32) -> f32 {
    let range = CELL_HEIGHT * ROWS as f32 * scale * 0.5;
    ((start - dy / range) * 100.0).round().clamp(5.0, 100.0) / 100.0
}

/// Nom d'une note de do, pour la colonne des octaves : « C3 » pour 48,
/// comme dans la mini-notation du Motif.
pub(crate) fn octave_label(note: u8) -> String {
    format!("C{}", i32::from(note) / 12 - 1)
}

/// Dessine la grille, deux octaves à partir de la note `low`. Un clic pose
/// ou retire une note ; glisser en posant une note l'allonge, et glisser
/// une note posée change sa longueur. ⌥ + glisser une note de haut en bas
/// change sa vélocité. Renvoie les notes si elles ont changé.
pub(crate) fn piano_roll(
    ui: &mut Ui,
    scale: f32,
    bars: usize,
    bar: f64,
    notes: &[ClipNote],
    low: u8,
    accent: Color32,
) -> Option<Vec<ClipNote>> {
    // Pas d'une mesure : entier pour tous les chiffrages (14 en 7/8).
    let bar_steps = ((bar * STEPS_PER_BEAT as f64).round() as usize).max(1);
    let steps = bars * bar_steps;
    let cell = vec2(CELL_WIDTH, CELL_HEIGHT) * scale;
    let grid = vec2(cell.x * steps as f32, cell.y * ROWS as f32);
    let label_width = LABEL_WIDTH * scale;
    let (whole, _) = ui.allocate_exact_size(vec2(label_width + grid.x, grid.y), Sense::hover());
    let labels = Rect::from_min_size(whole.min, vec2(label_width, grid.y));
    let rect = Rect::from_min_size(pos2(labels.right(), whole.top()), grid);
    let response = ui.interact(rect, ui.id().with("ear-roll-grid"), Sense::click_and_drag());
    let size = grid;

    let cell_at = |pos: egui::Pos2| -> Option<(usize, u8)> {
        if !rect.contains(pos) {
            return None;
        }
        let step = ((pos.x - rect.left()) / cell.x) as usize;
        let row = ((pos.y - rect.top()) / cell.y) as usize;
        let note = low + (ROWS - 1 - row.min(ROWS - 1)) as u8;
        Some((step.min(steps - 1), note))
    };

    // Le geste en cours : la note posée au clic, pour pouvoir l'allonger.
    // Elle est repérée par sa case de départ, car les notes sont retriées.
    let dragging = response.id.with("ear-roll-drag");
    // Vélocité en cours de réglage : case de départ, note, vélocité et
    // hauteur du pointeur au début du geste.
    let striking = response.id.with("ear-roll-velocity");
    let mut edited: Option<Vec<ClipNote>> = None;
    let pointer = response.interact_pointer_pos();
    let alt = ui.input(|i| i.modifiers.alt);
    let grabbed = (response.drag_started())
        .then(|| pointer.and_then(cell_at))
        .flatten()
        .and_then(|(step, note)| note_at(notes, step, note).map(|index| (index, note)));
    if let (Some((index, note)), true, Some(pos)) = (grabbed, alt, pointer) {
        let first = (notes[index].start / STEP).round() as usize;
        ui.data_mut(|d| d.insert_temp(striking, (first, note, notes[index].velocity, pos.y)));
    } else if let Some((first, note, start, from)) =
        ui.data(|d| d.get_temp::<(usize, u8, f32, f32)>(striking))
    {
        if response.drag_stopped() || !response.dragged() {
            ui.data_mut(|d| d.remove::<(usize, u8, f32, f32)>(striking));
        } else if let Some(pos) = pointer {
            let mut new = notes.to_vec();
            if let Some(index) = note_at(&new, first, note) {
                new[index].velocity = dragged_velocity(start, pos.y - from, scale);
                if new != notes {
                    edited = Some(new);
                }
            }
        }
    } else if let Some((index, note)) = grabbed {
        // Glisser une note posée : changer sa longueur, sans la retirer.
        let first = (notes[index].start / STEP).round() as usize;
        ui.data_mut(|d| d.insert_temp(dragging, (first, note)));
    } else if response.drag_started() || response.clicked() {
        if let Some((step, note)) = pointer.and_then(cell_at) {
            let mut new = notes.to_vec();
            let placed = toggle(&mut new, step, note).is_some();
            ui.data_mut(|d| {
                if placed && response.drag_started() {
                    d.insert_temp(dragging, (step, note));
                } else {
                    d.remove::<(usize, u8)>(dragging);
                }
            });
            edited = Some(new);
        }
    } else if response.dragged() {
        let origin = ui.data(|d| d.get_temp::<(usize, u8)>(dragging));
        if let (Some((first, note)), Some(pos)) = (origin, pointer) {
            let step = (((pos.x - rect.left()) / cell.x).max(0.0) as usize).min(steps - 1);
            let mut new = notes.to_vec();
            if let Some(index) = note_at(&new, first, note) {
                stretch(&mut new, index, step);
                if new != notes {
                    edited = Some(new);
                }
            }
        }
    } else if response.drag_stopped() {
        ui.data_mut(|d| d.remove::<(usize, u8)>(dragging));
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let marker = ui.visuals().warn_fg_color;
        painter.rect_filled(rect, 0.0, Color32::from_gray(38));
        for row in 0..ROWS {
            let note = low + (ROWS - 1 - row) as u8;
            let top = rect.top() + row as f32 * cell.y;
            let band = Rect::from_min_size(pos2(rect.left(), top), vec2(size.x, cell.y));
            if note == MIDDLE_C {
                // Le do 3, repère de la grille.
                painter.rect_filled(band, 0.0, marker.gamma_multiply(0.18));
            } else if is_black(note) {
                painter.rect_filled(band, 0.0, Color32::from_gray(28));
            }
            if note % 12 == 0 {
                // Chaque do : son nom, et le bas de l'octave marqué.
                let color = if note == MIDDLE_C {
                    marker
                } else {
                    Color32::from_gray(150)
                };
                painter.text(
                    pos2(labels.right() - 3.0 * scale, band.center().y),
                    Align2::RIGHT_CENTER,
                    octave_label(note),
                    FontId::proportional(9.0 * scale),
                    color,
                );
                let width = if note == MIDDLE_C { 1.5 } else { 1.0 };
                painter.line_segment(
                    [pos2(labels.left(), band.bottom()), band.right_bottom()],
                    Stroke::new(width * scale, color.gamma_multiply(0.7)),
                );
            }
        }
        for step in 0..=steps {
            let x = rect.left() + step as f32 * cell.x;
            let gray = match step {
                s if s % bar_steps == 0 => 110,
                s if s % STEPS_PER_BEAT == 0 => 70,
                _ => 48,
            };
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(scale, Color32::from_gray(gray)),
            );
        }
        let shown = edited.as_deref().unwrap_or(notes);
        let hovered = response
            .hover_pos()
            .and_then(cell_at)
            .and_then(|(step, note)| note_at(shown, step, note));
        for (index, note) in shown.iter().enumerate() {
            let left = rect.left() + note.start / STEP * cell.x;
            let right = (left + note.length / STEP * cell.x).min(rect.right());
            let Some(row) = (low..low + ROWS as u8)
                .contains(&note.note)
                .then(|| ROWS - 1 - (note.note - low) as usize)
            else {
                // Hors de vue : un petit triangle au bord, du côté de la
                // note, au moment où elle joue.
                let above = note.note >= low + ROWS as u8;
                let x = (left + (right - left).min(cell.x) * 0.5).min(rect.right());
                let (tip, base) = if above {
                    (rect.top(), rect.top() + 4.0 * scale)
                } else {
                    (rect.bottom(), rect.bottom() - 4.0 * scale)
                };
                painter.add(Shape::convex_polygon(
                    vec![
                        pos2(x, tip),
                        pos2(x + 3.5 * scale, base),
                        pos2(x - 3.5 * scale, base),
                    ],
                    accent,
                    Stroke::NONE,
                ));
                continue;
            };
            let top = rect.top() + row as f32 * cell.y;
            let bar = Rect::from_min_max(pos2(left, top), pos2(right, top + cell.y));
            // Plus claire : plus forte.
            let fill = Color32::from_gray(38).lerp_to_gamma(accent, 0.3 + 0.7 * note.velocity);
            painter.rect_filled(bar.shrink(scale * 0.5), 1.0, fill);
            // L'entourage n'est que sous le pointeur.
            if hovered == Some(index) {
                painter.rect_stroke(
                    bar.shrink(scale * 0.5),
                    1.0,
                    Stroke::new(scale, Color32::WHITE),
                    StrokeKind::Outside,
                );
            }
        }
    }
    response.on_hover_text(
        "Clic sur une case vide : poser une note ; clic sur une note : la retirer.\n\
         Glisser une note (ou en la posant) : changer sa longueur.\n\
         Option + glisser une note vers le haut ou le bas : sa vélocité (plus claire : plus forte).\n\
         Une case par double croche ; ▲ ▼ : changer d'octave.",
    );
    edited
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_a_cell_places_then_removes_a_note() {
        let mut notes = Vec::new();
        assert_eq!(toggle(&mut notes, 4, 60), Some(0));
        assert_eq!(
            notes,
            [ClipNote {
                start: 1.0,
                length: 0.25,
                note: 60,
                velocity: 1.0,
                controls: [0.0; 3],
            }]
        );
        assert_eq!(note_at(&notes, 4, 60), Some(0));
        assert_eq!(note_at(&notes, 5, 60), None);
        assert_eq!(note_at(&notes, 4, 61), None);
        assert_eq!(toggle(&mut notes, 4, 60), None);
        assert!(notes.is_empty());
    }

    #[test]
    fn dragging_stretches_the_note_but_never_below_one_step() {
        let mut notes = Vec::new();
        let index = toggle(&mut notes, 2, 64).unwrap();
        stretch(&mut notes, index, 5);
        assert_eq!((notes[0].start, notes[0].length), (0.5, 1.0));
        // Toute la longueur de la note répond au clic.
        assert_eq!(note_at(&notes, 5, 64), Some(0));
        assert_eq!(note_at(&notes, 6, 64), None);
        stretch(&mut notes, index, 0);
        assert_eq!(notes[0].length, 0.25);
        // Cliquer au milieu d'une note longue la retire.
        stretch(&mut notes, index, 5);
        assert_eq!(toggle(&mut notes, 4, 64), None);
        assert!(notes.is_empty());
    }

    #[test]
    fn dragging_up_strikes_harder_and_never_silences_a_note() {
        assert_eq!(dragged_velocity(1.0, 0.0, 1.0), 1.0);
        assert!(dragged_velocity(1.0, 30.0, 1.0) < 1.0);
        assert!(dragged_velocity(0.5, -30.0, 1.0) > 0.5);
        assert_eq!(dragged_velocity(0.5, -1_000.0, 1.0), 1.0);
        assert_eq!(dragged_velocity(0.5, 1_000.0, 1.0), 0.05);
        // Zoomé, le même geste à l'écran donne la même vélocité.
        assert_eq!(
            dragged_velocity(1.0, 60.0, 2.0),
            dragged_velocity(1.0, 30.0, 1.0)
        );
    }

    #[test]
    fn each_c_is_named_as_in_the_pattern_notation() {
        assert_eq!(octave_label(MIDDLE_C), "C3");
        assert_eq!(octave_label(60), "C4");
        assert_eq!(octave_label(0), "C-1");
    }
}
