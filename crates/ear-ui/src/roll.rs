//! Grille du piano roll, affichée dans le module du même nom.

use ear_patch::ClipNote;
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// Note MIDI de la ligne du bas (do 3).
pub(crate) const LOWEST_NOTE: u8 = 48;
/// Nombre de lignes : deux octaves.
pub(crate) const ROWS: usize = 24;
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

/// Dessine la grille. Un clic pose ou retire une note ; glisser vers la
/// droite en posant une note l'allonge. Renvoie les notes si elles ont
/// changé.
pub(crate) fn piano_roll(
    ui: &mut Ui,
    scale: f32,
    bars: usize,
    notes: &[ClipNote],
) -> Option<Vec<ClipNote>> {
    let steps = bars * 4 * STEPS_PER_BEAT;
    let cell = vec2(CELL_WIDTH, CELL_HEIGHT) * scale;
    let size = vec2(cell.x * steps as f32, cell.y * ROWS as f32);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());

    let cell_at = |pos: egui::Pos2| -> Option<(usize, u8)> {
        if !rect.contains(pos) {
            return None;
        }
        let step = ((pos.x - rect.left()) / cell.x) as usize;
        let row = ((pos.y - rect.top()) / cell.y) as usize;
        let note = LOWEST_NOTE + (ROWS - 1 - row.min(ROWS - 1)) as u8;
        Some((step.min(steps - 1), note))
    };

    // Le geste en cours : la note posée au clic, pour pouvoir l'allonger.
    // Elle est repérée par sa case de départ, car les notes sont retriées.
    let dragging = response.id.with("ear-roll-drag");
    let mut edited: Option<Vec<ClipNote>> = None;
    let pointer = response.interact_pointer_pos();
    if response.drag_started() || response.clicked() {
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
        let accent = ui.visuals().selection.bg_fill;
        painter.rect_filled(rect, 0.0, Color32::from_gray(38));
        for row in 0..ROWS {
            let note = LOWEST_NOTE + (ROWS - 1 - row) as u8;
            if is_black(note) {
                let top = rect.top() + row as f32 * cell.y;
                let band = Rect::from_min_size(pos2(rect.left(), top), vec2(size.x, cell.y));
                painter.rect_filled(band, 0.0, Color32::from_gray(28));
            }
        }
        for step in 0..=steps {
            let x = rect.left() + step as f32 * cell.x;
            let gray = match step {
                s if s % (4 * STEPS_PER_BEAT) == 0 => 110,
                s if s % STEPS_PER_BEAT == 0 => 70,
                _ => 48,
            };
            painter.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(scale, Color32::from_gray(gray)),
            );
        }
        let shown = edited.as_deref().unwrap_or(notes);
        for note in shown {
            let Some(row) = (LOWEST_NOTE..LOWEST_NOTE + ROWS as u8)
                .contains(&note.note)
                .then(|| ROWS - 1 - (note.note - LOWEST_NOTE) as usize)
            else {
                continue;
            };
            let left = rect.left() + note.start / STEP * cell.x;
            let right = (left + note.length / STEP * cell.x).min(rect.right());
            let top = rect.top() + row as f32 * cell.y;
            let bar = Rect::from_min_max(pos2(left, top), pos2(right, top + cell.y));
            painter.rect(
                bar.shrink(scale * 0.5),
                1.0,
                accent,
                Stroke::new(scale, Color32::from_gray(20)),
                StrokeKind::Inside,
            );
        }
    }
    response.on_hover_text(
        "Cliquer pour poser ou retirer une note ; glisser vers la droite pour l'allonger.\n\
         Deux octaves à partir du do 3, une case par double croche.",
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
}
