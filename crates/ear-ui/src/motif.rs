//! Éditeur des notes d'un motif, ouvert depuis son texte dans une fenêtre à
//! part : le texte où se trouve le curseur (une section, ou ce qui précède la
//! première), déroulé sur sa boucle comme il serait joué. Glisser une note de haut en bas change
//! sa hauteur, de gauche à droite sa durée `:d` ; le rythme, lui, ne s'écrit
//! que dans le texte. Chaque geste réécrit un seul mot du texte, qui reste la
//! seule source : un mot joué plusieurs fois (`c3*4`) change partout.

use std::ops::Range;

use ear_patch::{Form, MotifNote, MotifSection, note_name, set_motif_duration, set_motif_pitch};
use egui::{
    Align, Align2, Color32, CursorIcon, EventFilter, FontId, Id, Key, Layout, Modifiers, Pos2,
    Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

/// Hauteur d'une rangée (un demi-ton), avant mise à l'échelle.
const CELL_HEIGHT: f32 = 7.0;
/// Rangées de la grille : toutes les notes MIDI.
const ROWS: usize = 128;
/// Échelle de la grille dans sa fenêtre.
const SCALE: f32 = 1.4;
/// Largeur d'un temps, au moins : au-delà de la largeur offerte, la grille
/// défile.
const BEAT_WIDTH: f32 = 24.0;
/// Largeur de la zone du bord droit d'une note qui règle sa durée.
const EDGE: f32 = 5.0;
/// Chemin du pointeur avant qu'un glissé ne choisisse entre hauteur et durée.
const SLOP: f32 = 3.0;
/// Pas des durées posées à la souris, en part du pas de la note.
const SNAP: f64 = 0.25;
/// Plus grande durée `:d`.
const LONGEST: f64 = 16.0;

/// Ce que demande un geste dans l'éditeur.
pub(crate) enum MotifAction {
    /// Le texte du motif, une note réécrite.
    Apply(String),
    /// Faire entendre cette note : celle qu'on déplace.
    Sound(u8),
    /// Rendre le clavier au texte, la fenêtre restant ouverte.
    Text,
    /// Fermer la fenêtre.
    Close,
}

/// Ce que règle un glissé.
#[derive(Copy, Clone, PartialEq)]
enum Kind {
    Pitch,
    Length,
}

/// Glissé en cours sur une note.
#[derive(Clone)]
struct Gesture {
    /// Le texte du motif au début du geste.
    text: String,
    /// Le mot de la note dans ce texte, sa hauteur, sa durée `:d` et la
    /// longueur de son pas, en temps.
    span: Range<usize>,
    note: u8,
    duration: f64,
    step: f64,
    /// Où le bouton a été enfoncé.
    from: Pos2,
    /// Ce que le geste règle, une fois choisi.
    kind: Option<Kind>,
    /// Le texte que le geste donnerait, relâché maintenant.
    candidate: Option<String>,
    /// Ce qu'il règle, en clair, près du pointeur.
    readout: String,
    /// La dernière hauteur qu'il a fait entendre.
    sounded: Option<u8>,
}

/// Mémoire d'egui où est noté l'éditeur qui a le clavier.
fn keyboard() -> Id {
    Id::new("ear-motif-keyboard")
}

/// Vrai quand un éditeur de motif a le clavier : Tab est pour lui.
pub(crate) fn has_keyboard(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(|memory| memory.focused());
    focused.is_some() && focused == ctx.data(|d| d.get_temp::<Id>(keyboard()))
}

/// Demande à l'éditeur de mémoire `memory` de prendre le clavier et de se
/// placer sur ses notes à son prochain affichage : il vient d'être ouvert.
pub(crate) fn open(ui: &Ui, memory: Id) {
    ui.data_mut(|d| {
        d.insert_temp(memory.with("fresh"), true);
        d.remove::<Gesture>(memory.with("gesture"));
    });
    focus(ui, memory);
}

/// Demande à l'éditeur de mémoire `memory`, déjà ouvert, de prendre le
/// clavier.
pub(crate) fn focus(ui: &Ui, memory: Id) {
    ui.data_mut(|d| d.insert_temp(memory.with("focus"), true));
}

/// Fenêtre de l'éditeur, de mémoire `memory` : à son ouverture, la moitié
/// basse de l'écran. Elle se déplace et s'étire ; `open` passe à `false`
/// quand elle est fermée.
pub(crate) fn window<R>(
    ctx: &egui::Context,
    memory: Id,
    open: &mut bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let screen = ctx.screen_rect();
    let half = Rect::from_min_max(pos2(screen.left(), screen.center().y), screen.max);
    egui::Window::new("Notes du motif")
        .id(memory.with("window"))
        .open(open)
        .collapsible(false)
        .default_rect(half.shrink(8.0))
        .show(ctx, contents)
        .and_then(|shown| shown.inner)
}

/// Hauteur à laquelle mène un glissé de `dy` points vers le bas depuis
/// `note`, les rangées faisant `cell` points.
pub(crate) fn dragged_pitch(note: u8, dy: f32, cell: f32) -> u8 {
    (i32::from(note) - (dy / cell).round() as i32).clamp(0, 127) as u8
}

/// Durée à laquelle mène un glissé de `dx` points vers la droite depuis
/// `duration`, le pas de la note faisant `step` points : par quarts de pas,
/// jamais nulle.
pub(crate) fn dragged_duration(duration: f64, dx: f32, step: f32) -> f64 {
    let wanted = duration + f64::from(dx / step.max(1.0));
    ((wanted / SNAP).round() * SNAP).clamp(SNAP, LONGEST)
}

/// Rang de la note sous le point (`beat`, `pitch`) : la dernière dessinée,
/// et d'abord une note qui s'écrit ici.
pub(crate) fn note_at(notes: &[MotifNote], beat: f64, pitch: u8) -> Option<usize> {
    let under = |note: &&MotifNote| {
        note.note == pitch && note.start <= beat && beat < note.start + note.length
    };
    let last = |called: bool| notes.iter().rposition(|n| under(&n) && n.called == called);
    last(false).or_else(|| last(true))
}

/// Durée en clair : « :d0.5 ».
fn duration_label(duration: f64) -> String {
    let text = format!("{duration:.2}");
    format!(":d{}", text.trim_end_matches('0').trim_end_matches('.'))
}

/// Titre de l'éditeur : ce qu'il montre, et sa longueur.
pub(crate) fn title(section: &MotifSection, sections: bool) -> String {
    let what = match (section.names.is_empty(), sections) {
        (false, _) => section.names.join(", "),
        (true, true) => "Avant les sections".to_owned(),
        (true, false) => "Notes".to_owned(),
    };
    let bars = match section.cycles {
        1 => "1 mesure".to_owned(),
        cycles => format!("{cycles} mesures"),
    };
    format!("{what} · {bars}")
}

/// Demi-tons des touches noires dans une octave.
fn is_black(note: u8) -> bool {
    matches!(note % 12, 1 | 3 | 6 | 8 | 10)
}

/// Affiche l'éditeur du texte de rang `rank` (voir
/// [`ear_patch::motif_section_at`]) du motif `text`, dans toute la place
/// offerte. `sections` : le motif est écrit par sections. Renvoie le geste
/// fait : une note réécrite, une note à faire entendre, le clavier rendu au
/// texte (Tab) ou la fermeture (Échap).
#[allow(clippy::too_many_arguments)]
pub(crate) fn motif_editor(
    ui: &mut Ui,
    memory: Id,
    text: &str,
    rank: usize,
    sections: bool,
    seed: u64,
    form: &Form,
    accent: Color32,
) -> Option<MotifAction> {
    let scale = SCALE;
    let gesture_id = memory.with("gesture");
    // Un geste commencé sur un autre texte (une annulation) est oublié.
    let mut gesture = ui
        .data(|d| d.get_temp::<Gesture>(gesture_id))
        .filter(|gesture| gesture.text == text);
    let shown = gesture.as_ref().and_then(|g| g.candidate.as_deref());
    let section = ear_patch::motif_section(shown.unwrap_or(text), rank, seed, form);
    let small = |text: &str| egui::RichText::new(text).small();
    let mut action = None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), ui.spacing().interact_size.y),
        Layout::left_to_right(Align::Center),
        |ui| {
            if let Ok(section) = &section {
                ui.label(small(&title(section, sections)).strong());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(small("Tab : le texte · Échap : fermer").weak());
            });
        },
    );
    let section = match section {
        Ok(section) => section,
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, small(&error.message));
            return action;
        }
    };

    let size = ui.available_size().max(vec2(80.0, 40.0));
    let cell = CELL_HEIGHT * scale;
    let beats = section.cycles as f64 * section.bar;
    let beat = (size.x / beats as f32).max(BEAT_WIDTH * scale);
    let grid = vec2(beat * beats as f32, cell * ROWS as f32);
    let top_of = |note: u8| (ROWS - 1 - usize::from(note)) as f32 * cell;
    let fresh = ui.data_mut(|d| d.remove_temp::<bool>(memory.with("fresh")));
    let focus = ui.data_mut(|d| d.remove_temp::<bool>(memory.with("focus")));
    let style = std::mem::replace(
        &mut ui.spacing_mut().scroll,
        egui::style::ScrollStyle {
            bar_width: 6.0 * scale,
            handle_min_length: 16.0 * scale,
            bar_inner_margin: 2.0 * scale,
            bar_outer_margin: 2.0 * scale,
            ..egui::style::ScrollStyle::solid()
        },
    );
    let margin = std::mem::take(&mut ui.visuals_mut().clip_rect_margin);
    let mut area = egui::ScrollArea::both()
        .id_salt(memory.with("scroll"))
        .max_width(size.x)
        .max_height(size.y)
        .auto_shrink([false, false])
        .drag_to_scroll(false);
    if fresh.is_some() {
        // À l'ouverture, les notes au milieu du cadre.
        let pitches = section.notes.iter().map(|note| note.note);
        let low = pitches.clone().min().unwrap_or(60);
        let high = pitches.max().unwrap_or(60);
        let middle = (top_of(low) + cell + top_of(high)) / 2.0;
        area = area.scroll_offset(vec2(0.0, (middle - size.y / 2.0).max(0.0)));
    }
    let frame = ui.painter().add(egui::Shape::Noop);
    let shown = area.show(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(grid, Sense::hover());
        let response = ui.interact(rect, memory.with("grid"), Sense::click_and_drag());
        let place = |pos: Pos2| {
            let beat = f64::from((pos.x - rect.left()) / beat);
            let row = ((pos.y - rect.top()) / cell).floor();
            let pitch = (ROWS as f32 - 1.0 - row).clamp(0.0, 127.0) as u8;
            (beat, pitch)
        };
        let box_of = |note: &MotifNote| {
            let left = rect.left() + note.start as f32 * beat;
            let width = (note.length as f32 * beat).max(2.0 * scale);
            let top = rect.top() + top_of(note.note);
            Rect::from_min_size(pos2(left, top), vec2(width, cell))
        };
        let on_edge = |note: &MotifNote, pos: Pos2| {
            let bar = box_of(note);
            bar.width() > 2.5 * EDGE * scale && pos.x >= bar.right() - EDGE * scale
        };
        let pointer = ui.input(|i| i.pointer.interact_pos());

        // Le clavier : pris à l'ouverture et au clic, rendu par Tab ou Échap.
        if focus.is_some() || response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.has_focus() {
            let filter = EventFilter {
                tab: true,
                escape: true,
                ..EventFilter::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
            ui.data_mut(|d| d.insert_temp(keyboard(), response.id));
            let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            if pressed(Key::Tab) {
                action = Some(MotifAction::Text);
            } else if pressed(Key::Escape) {
                action = Some(MotifAction::Close);
            }
        }

        // Un clic sur une note la fait entendre.
        if response.clicked()
            && let Some(pos) = pointer
        {
            let (beat, pitch) = place(pos);
            if note_at(&section.notes, beat, pitch).is_some() {
                action = Some(MotifAction::Sound(pitch));
            }
        }
        // Le geste : commencé sur une note qui s'écrit ici.
        if response.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let grabbed = origin.and_then(|origin| {
                let (beat, pitch) = place(origin);
                let index = note_at(&section.notes, beat, pitch)?;
                Some((origin, &section.notes[index]))
            });
            gesture = grabbed
                .filter(|(_, note)| !note.called)
                .map(|(origin, note)| Gesture {
                    text: text.to_owned(),
                    span: note.span.clone(),
                    note: note.note,
                    duration: note.duration,
                    step: note.step,
                    from: origin,
                    kind: on_edge(note, origin).then_some(Kind::Length),
                    candidate: None,
                    readout: String::new(),
                    sounded: None,
                });
        }
        if let (Some(gesture), Some(pos), true) = (&mut gesture, pointer, response.dragged()) {
            let delta = pos - gesture.from;
            if gesture.kind.is_none() && delta.length() > SLOP * scale {
                let sideways = delta.x.abs() > delta.y.abs();
                gesture.kind = Some(if sideways { Kind::Length } else { Kind::Pitch });
            }
            let span = gesture.span.clone();
            (gesture.candidate, gesture.readout) = match gesture.kind {
                Some(Kind::Pitch) => {
                    let note = dragged_pitch(gesture.note, delta.y, cell);
                    let moved = (note != gesture.note)
                        .then(|| set_motif_pitch(&gesture.text, span, note))
                        .flatten();
                    // Chaque hauteur traversée s'entend.
                    if gesture.sounded.replace(note) != Some(note) {
                        action = Some(MotifAction::Sound(note));
                    }
                    (moved, note_name(note))
                }
                Some(Kind::Length) => {
                    let step = gesture.step as f32 * beat;
                    let duration = dragged_duration(gesture.duration, delta.x, step);
                    let moved = ((duration - gesture.duration).abs() > 1e-9)
                        .then(|| set_motif_duration(&gesture.text, rank, span, duration))
                        .flatten();
                    (moved, duration_label(duration))
                }
                None => (None, String::new()),
            };
            ui.ctx().request_repaint();
        }
        if response.drag_stopped() || (gesture.is_some() && !response.dragged()) {
            let done = gesture.take().and_then(|gesture| gesture.candidate);
            if let Some(text) = done {
                action = Some(MotifAction::Apply(text));
            }
        }

        // La note survolée, ou celle du geste : tout ce que joue son mot
        // s'éclaire avec elle.
        let hovered = pointer
            .filter(|_| response.hovered() && gesture.is_none())
            .and_then(|pos| {
                let (beat, pitch) = place(pos);
                let index = note_at(&section.notes, beat, pitch)?;
                Some((pos, &section.notes[index]))
            });
        let lit = match (&gesture, hovered) {
            (Some(gesture), _) => Some(gesture.span.start),
            (None, Some((_, note))) => Some(note.span.start),
            (None, None) => None,
        };
        let icon = match (gesture.as_ref().map(|g| g.kind), hovered) {
            (Some(Some(Kind::Pitch)), _) => Some(CursorIcon::ResizeVertical),
            (Some(Some(Kind::Length)), _) => Some(CursorIcon::ResizeHorizontal),
            (Some(None), _) => Some(CursorIcon::Grabbing),
            (None, Some((pos, note))) if !note.called => Some(match on_edge(note, pos) {
                true => CursorIcon::ResizeHorizontal,
                false => CursorIcon::Grab,
            }),
            _ => None,
        };
        if let Some(icon) = icon {
            ui.ctx().set_cursor_icon(icon);
        }

        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let view = ui.clip_rect();
            let marker = ui.visuals().warn_fg_color;
            painter.rect_filled(rect, 0.0, Color32::from_gray(38));
            for note in 0..ROWS as u8 {
                let top = rect.top() + top_of(note);
                if top > view.bottom() || top + cell < view.top() {
                    continue;
                }
                let band = Rect::from_min_size(pos2(rect.left(), top), vec2(grid.x, cell));
                if is_black(note) {
                    painter.rect_filled(band, 0.0, Color32::from_gray(28));
                }
                if note % 12 == 0 {
                    painter.line_segment(
                        [band.left_bottom(), band.right_bottom()],
                        Stroke::new(scale, Color32::from_gray(70)),
                    );
                }
            }
            // Les mesures, et leurs temps.
            let bar = section.bar;
            let mut at = 0.0;
            while at <= beats + 1e-9 {
                let x = rect.left() + at as f32 * beat;
                let within = at.rem_euclid(bar);
                let starts_bar = within < 1e-9 || bar - within < 1e-9;
                let gray = if starts_bar { 110 } else { 56 };
                painter.line_segment(
                    [pos2(x, rect.top()), pos2(x, rect.bottom())],
                    Stroke::new(scale, Color32::from_gray(gray)),
                );
                // Une mesure qui ne finit pas sur un temps (7/8) repart.
                at = if within + 1.0 > bar + 1e-9 {
                    at - within + bar
                } else {
                    at + 1.0
                };
            }
            for note in &section.notes {
                let bar = box_of(note).intersect(rect);
                if !view.intersects(bar) {
                    continue;
                }
                // Grisé : une note qui ne s'écrit pas ici. Sinon, plus
                // claire : plus forte.
                let fill = match note.called {
                    true => Color32::from_gray(96),
                    false => {
                        Color32::from_gray(38).lerp_to_gamma(accent, 0.3 + 0.7 * note.velocity)
                    }
                };
                let together = lit == Some(note.span.start);
                let stroke = match (together, note.called) {
                    (true, false) => Stroke::new(1.5 * scale, Color32::WHITE),
                    (true, true) => Stroke::new(scale, Color32::from_gray(170)),
                    (false, _) => Stroke::new(scale, Color32::from_gray(20)),
                };
                painter.rect(
                    bar.shrink(scale * 0.5),
                    1.0,
                    fill,
                    stroke,
                    StrokeKind::Inside,
                );
            }
            // Le nom de chaque do, au bord gauche de ce qui est visible.
            for note in (0..ROWS as u8).step_by(12) {
                let y = rect.top() + top_of(note) + cell / 2.0;
                if y < view.top() || y > view.bottom() {
                    continue;
                }
                let color = if note == crate::roll::MIDDLE_C {
                    marker
                } else {
                    Color32::from_gray(150)
                };
                painter.text(
                    pos2(view.left() + 3.0 * scale, y),
                    Align2::LEFT_CENTER,
                    crate::roll::octave_label(note),
                    FontId::proportional(9.0 * scale),
                    color,
                );
            }
            // Ce que règle le geste, près du pointeur.
            if let (Some(gesture), Some(pos)) = (&gesture, pointer)
                && !gesture.readout.is_empty()
            {
                let at = pos + vec2(10.0, -12.0) * scale;
                let font = FontId::monospace(10.0 * scale);
                let galley = painter.layout_no_wrap(gesture.readout.clone(), font, Color32::WHITE);
                let back = Rect::from_min_size(at, galley.size()).expand(2.0 * scale);
                painter.rect_filled(back, 2.0, Color32::from_black_alpha(200));
                painter.galley(at, galley, Color32::WHITE);
            }
        }

        let hint = match hovered {
            Some((_, note)) if note.called => format!(
                "« {} » : une phrase appelée. Ses notes s'écrivent dans son module « Phrases ».",
                &text[note.span.clone()]
            ),
            Some((_, note)) => format!(
                "« {} » · {} · {}\n\
                 Glisser de haut en bas : sa hauteur. Glisser de gauche à droite, ou son bord \
                 droit : sa durée.",
                &text[note.span.clone()],
                note_name(note.note),
                duration_label(note.duration),
            ),
            None => "Les notes du texte, comme elles seront jouées.\n\
                     Glisser une note de haut en bas : sa hauteur ; de gauche à droite : sa \
                     durée (:d), sans déplacer les autres.\n\
                     Un mot joué plusieurs fois change partout. En gris : les notes d'une phrase \
                     appelée.\n\
                     Tab : revenir au texte ; Échap : fermer."
                .to_owned(),
        };
        if gesture.is_none() {
            response.on_hover_text(hint);
        }
    });
    ui.spacing_mut().scroll = style;
    ui.visuals_mut().clip_rect_margin = margin;
    let visuals = ui.visuals();
    let outline = egui::epaint::RectShape::stroke(
        shown.inner_rect,
        visuals.widgets.inactive.corner_radius,
        visuals.widgets.inactive.bg_stroke,
        StrokeKind::Inside,
    );
    ui.painter().set(frame, outline);
    ui.data_mut(|d| match gesture {
        Some(gesture) => d.insert_temp(gesture_id, gesture),
        None => d.remove::<Gesture>(gesture_id),
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start: f64, length: f64, pitch: u8, called: bool) -> MotifNote {
        MotifNote {
            start,
            length,
            step: length,
            duration: 1.0,
            note: pitch,
            velocity: 1.0,
            span: 0..2,
            called,
        }
    }

    #[test]
    fn dragging_up_raises_the_note_by_one_row_at_a_time() {
        assert_eq!(dragged_pitch(60, 0.0, 7.0), 60);
        assert_eq!(dragged_pitch(60, -7.0, 7.0), 61);
        assert_eq!(dragged_pitch(60, 15.0, 7.0), 58);
        // Zoomé, le même chemin à l'écran compte autant de rangées.
        assert_eq!(dragged_pitch(60, -28.0, 14.0), 62);
        assert_eq!(dragged_pitch(126, -700.0, 7.0), 127);
        assert_eq!(dragged_pitch(1, 700.0, 7.0), 0);
    }

    #[test]
    fn dragging_sideways_sets_the_duration_by_quarters_of_the_step() {
        // Un pas de 40 points : 10 points par quart.
        assert_eq!(dragged_duration(1.0, 0.0, 40.0), 1.0);
        assert_eq!(dragged_duration(1.0, -20.0, 40.0), 0.5);
        assert_eq!(dragged_duration(1.0, 24.0, 40.0), 1.5);
        // Une durée écrite à la main rejoint les quarts.
        assert_eq!(dragged_duration(0.3, 4.0, 40.0), 0.5);
        // Jamais nulle, jamais au-delà de ce que lit le motif.
        assert_eq!(dragged_duration(1.0, -400.0, 40.0), 0.25);
        assert_eq!(dragged_duration(1.0, 4000.0, 40.0), 16.0);
    }

    #[test]
    fn the_pointer_takes_the_note_written_here_before_a_called_one() {
        let notes = [
            note(0.0, 2.0, 60, false),
            note(1.0, 1.0, 60, true),
            note(2.0, 1.0, 62, true),
        ];
        assert_eq!(note_at(&notes, 0.5, 60), Some(0));
        assert_eq!(note_at(&notes, 1.5, 60), Some(0));
        assert_eq!(note_at(&notes, 2.5, 62), Some(2));
        assert_eq!(note_at(&notes, 2.0, 60), None);
        assert_eq!(note_at(&notes, 0.5, 61), None);
    }

    #[test]
    fn the_title_says_what_is_shown() {
        let mut section = MotifSection {
            notes: Vec::new(),
            cycles: 1,
            bar: 4.0,
            names: Vec::new(),
        };
        assert_eq!(title(&section, false), "Notes · 1 mesure");
        assert_eq!(title(&section, true), "Avant les sections · 1 mesure");
        section.names = vec!["B".to_owned(), "pont".to_owned()];
        section.cycles = 4;
        assert_eq!(title(&section, true), "B, pont · 4 mesures");
    }
}
