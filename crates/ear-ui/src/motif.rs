//! Éditeur des notes d'un motif, ouvert depuis son texte dans la zone des
//! notes, au bas de l'écran (voir [`crate::dock`]) : le texte où se trouve le curseur (une section, ou ce qui précède la
//! première), déroulé sur sa boucle comme il serait joué. Glisser une note de haut en bas change
//! sa hauteur, de gauche à droite sa durée `:d` ; le rythme, lui, ne s'écrit
//! que dans le texte. Chaque geste réécrit un seul mot du texte, qui reste la
//! seule source : un mot joué plusieurs fois (`c3*4`) change partout.
//!
//! La grille se zoome sur ses deux dimensions : pincer (ou ⌘ + molette) étire
//! le temps, la même chose avec ⌥ (ou ⌥ + molette) les hauteurs.

use std::ops::Range;

use ear_patch::{
    MotifNote, MotifSection, NodeId, ProgramError, note_name, set_motif_duration, set_motif_pitch,
};
use egui::{
    Align, Align2, Color32, CursorIcon, EventFilter, FontId, Id, Key, Layout, Modifiers, Pos2,
    Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

/// Hauteur d'une rangée (un demi-ton), avant mise à l'échelle.
const CELL_HEIGHT: f32 = 7.0;
/// Rangées de la grille : toutes les notes MIDI.
const ROWS: usize = 128;
/// Échelle de la grille dans sa zone.
const SCALE: f32 = 1.4;
/// Largeur d'un temps, au moins : au-delà de la largeur offerte, la grille
/// défile.
const BEAT_WIDTH: f32 = 24.0;
/// Bornes du zoom, en points : la plus large d'un temps, et les hauteurs
/// extrêmes d'une rangée.
const WIDEST_BEAT: f32 = 640.0;
const LOWEST_ROW: f32 = 3.0;
const TALLEST_ROW: f32 = 40.0;
/// Zoom d'un point de molette.
const WHEEL_ZOOM: f32 = 0.005;
/// Place d'un numéro de mesure, au moins : en deçà, un sur deux, sur quatre…
const NUMBER_ROOM: f32 = 24.0;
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
    /// Le texte où la note est écrite, cette note réécrite.
    Apply(Target, String),
    /// Faire entendre cette note : celle qu'on déplace.
    Sound(u8),
    /// Rendre le clavier au texte, les notes restant ouvertes.
    Text,
    /// Fermer ces notes.
    Close,
}

/// Texte où s'écrit une note.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// Celui du module dont l'éditeur est ouvert.
    Own,
    /// Celui d'un module « Phrases » : la note vient d'une phrase appelée.
    Phrases(NodeId),
}

/// Où s'écrit une note affichée.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub target: Target,
    /// Le texte de ce module, et le mot de la note dans ce texte.
    pub text: String,
    pub span: Range<usize>,
    /// Rang, dans ce module, du texte où elle est écrite (voir
    /// [`ear_patch::motif_section_at`]).
    pub rank: usize,
    /// La phrase où elle est écrite, si elle vient d'un appel, et les
    /// demi-tons dont les appels l'ont transposée.
    pub phrase: Option<String>,
    pub shift: i32,
}

/// Ce que l'éditeur demande au module qu'il montre.
pub(crate) trait Host {
    /// Les notes à montrer ; avec `edited`, celles que donnerait ce texte à
    /// la place de celui où s'écrit une note.
    fn unfold(&self, edited: Option<(&Place, &str)>) -> Result<MotifSection, ProgramError>;
    /// La note peut être réécrite : ici, ou dans le module de sa phrase.
    fn writable(&self, note: &MotifNote) -> bool;
    /// Où elle s'écrit.
    fn place(&self, note: &MotifNote) -> Option<Place>;
    /// Où en est la lecture dans les notes de `section`, en temps ; `None` si
    /// elle ne les joue pas.
    fn playhead(&self, section: &MotifSection) -> Option<f64>;
}

/// Zoom choisi : la largeur d'un temps et la hauteur d'une rangée, en points.
/// Tant qu'une dimension n'a pas été zoomée, elle suit la place offerte.
#[derive(Copy, Clone, Default)]
struct Zoom {
    beat: Option<f32>,
    cell: Option<f32>,
}

/// Ce que la grille montrait à l'image précédente.
#[derive(Copy, Clone)]
struct View {
    offset: Vec2,
    rect: Rect,
    /// La tête de lecture y était : le défilement la suit quand elle en sort.
    head_seen: bool,
}

/// Ce qui réunit les notes d'un même mot : la phrase où il est écrit, s'il
/// vient d'un appel, et sa place.
fn word(note: &MotifNote) -> (Option<&str>, usize) {
    match &note.origin {
        Some(origin) => (Some(origin.phrase.as_str()), origin.span.start),
        None => (None, note.span.start),
    }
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
    /// Où la note s'écrit, au début du geste, et le mot qui la donne (voir
    /// [`word`]).
    place: Place,
    word: (Option<String>, usize),
    /// Sa hauteur à l'écran, sa durée `:d` et la longueur de son pas, en
    /// temps.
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
/// et d'abord une note qui peut être réécrite (`writable`).
pub(crate) fn note_at(
    notes: &[MotifNote],
    beat: f64,
    pitch: u8,
    writable: impl Fn(&MotifNote) -> bool,
) -> Option<usize> {
    let under = |note: &&MotifNote| {
        note.note == pitch && note.start <= beat && beat < note.start + note.length
    };
    let last = |wanted: bool| {
        let fits = |note: &MotifNote| under(&note) && writable(note) == wanted;
        notes.iter().rposition(fits)
    };
    last(true).or_else(|| last(false))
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

/// Affiche l'éditeur des notes que donne `host` (un motif, ou une phrase),
/// dans toute la place offerte, sous le nom `name` de son module. `sections` :
/// le texte est écrit par sections. Renvoie le geste fait : une note réécrite,
/// une note à faire entendre, le clavier rendu au texte (Tab) ou la
/// fermeture (×). Échap est lu par la zone des notes, qui sait laquelle
/// fermer.
pub(crate) fn motif_editor(
    ui: &mut Ui,
    memory: Id,
    host: &dyn Host,
    name: &str,
    sections: bool,
    accent: Color32,
) -> Option<MotifAction> {
    let scale = SCALE;
    let gesture_id = memory.with("gesture");
    let mut gesture = ui.data(|d| d.get_temp::<Gesture>(gesture_id));
    let edited = gesture.as_ref().and_then(|gesture| {
        let candidate = gesture.candidate.as_deref()?;
        Some((&gesture.place, candidate))
    });
    let section = host.unfold(edited);
    let writable = |note: &MotifNote| host.writable(note);
    let small = |text: &str| egui::RichText::new(text).small();
    let mut action = None;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), ui.spacing().interact_size.y),
        Layout::right_to_left(Align::Center),
        |ui| {
            if ui
                .small_button("×")
                .on_hover_text("Fermer (Échap)")
                .clicked()
            {
                action = Some(MotifAction::Close);
            }
            // Dans une colonne étroite, le nom passe avant les raccourcis.
            if ui.available_width() > 420.0 {
                ui.label(small("Tab : revenir au texte · Échap : fermer").weak());
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let shown = match &section {
                    Ok(section) => format!("{name} · {}", title(section, sections)),
                    Err(_) => name.to_owned(),
                };
                ui.add(egui::Label::new(small(&shown).strong()).truncate());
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
    let beats = section.cycles as f64 * section.bar;
    // Sans zoom, un temps prend ce que laisse la boucle, et une rangée sa
    // hauteur d'origine. Le zoom va jusqu'à la boucle entière en largeur, et
    // à toutes les notes en hauteur.
    let fit = size.x / beats as f32;
    let plain_beat = fit.max(BEAT_WIDTH * scale);
    let beat_range = (fit.min(plain_beat), WIDEST_BEAT.max(fit));
    let cell_range = ((size.y / ROWS as f32).max(LOWEST_ROW), TALLEST_ROW);
    let zoom_id = memory.with("zoom");
    let mut zoom: Zoom = ui.data(|d| d.get_temp(zoom_id)).unwrap_or_default();
    let beat_of = |zoom: Zoom| {
        let beat = zoom.beat.unwrap_or(plain_beat);
        beat.clamp(beat_range.0, beat_range.1)
    };
    let cell_of = |zoom: Zoom| {
        let cell = zoom.cell.unwrap_or(CELL_HEIGHT * scale);
        cell.clamp(cell_range.0.min(cell_range.1), cell_range.1)
    };
    let view_id = memory.with("view");
    let view = ui.data(|d| d.get_temp::<View>(view_id));
    // Où le défilement doit aller : autour du pointeur après un zoom, ou
    // après la tête de lecture sortie de la vue.
    let mut scrolled = None;
    if let Some(view) = view
        && ui.rect_contains_pointer(view.rect)
        && let Some(pointer) = ui.input(|i| i.pointer.hover_pos())
    {
        // Pincer et ⌘ + molette arrivent d'egui comme un zoom ; ⌥ choisit
        // les hauteurs, et ⌥ + molette les zoome aussi.
        let (mut factor, pitch) = ui.input(|i| (i.zoom_delta(), i.modifiers.alt));
        if pitch {
            let wheel = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta));
            factor *= ((wheel.x + wheel.y) * WHEEL_ZOOM).exp();
        }
        if factor != 1.0 {
            let (beat, cell) = (beat_of(zoom), cell_of(zoom));
            if pitch {
                zoom.cell = Some(cell_of(Zoom {
                    cell: Some(cell * factor),
                    ..zoom
                }));
            } else {
                zoom.beat = Some(beat_of(Zoom {
                    beat: Some(beat * factor),
                    ..zoom
                }));
            }
            // Le point sous le pointeur reste en place.
            let at = pointer - view.rect.min;
            let grown = vec2(beat_of(zoom) / beat, cell_of(zoom) / cell);
            scrolled = Some((view.offset + at) * grown - at);
            ui.data_mut(|d| d.insert_temp(zoom_id, zoom));
            ui.ctx().request_repaint();
        }
    }
    let (beat, cell) = (beat_of(zoom), cell_of(zoom));
    let grid = vec2(beat * beats as f32, cell * ROWS as f32);
    let top_of = |note: u8| (ROWS - 1 - usize::from(note)) as f32 * cell;
    let playhead = host.playhead(&section);
    if let (Some(at), Some(view), true) = (playhead, view, gesture.is_none())
        && view.head_seen
        && scrolled.is_none()
    {
        let x = at as f32 * beat;
        if x < view.offset.x || x > view.offset.x + view.rect.width() {
            scrolled = Some(vec2(x - view.rect.width() * 0.05, view.offset.y));
        }
    }
    if playhead.is_some() {
        ui.ctx().request_repaint();
    }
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
        scrolled = Some(vec2(0.0, middle - size.y / 2.0));
    }
    if let Some(offset) = scrolled {
        area = area.scroll_offset(offset.max(Vec2::ZERO));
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
            }
        }

        // Un clic sur une note la fait entendre.
        if response.clicked()
            && let Some(pos) = pointer
        {
            let (beat, pitch) = place(pos);
            if note_at(&section.notes, beat, pitch, writable).is_some() {
                action = Some(MotifAction::Sound(pitch));
            }
        }
        // Le geste : commencé sur une note qui peut être réécrite.
        if response.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).or(pointer);
            let grabbed = origin.and_then(|origin| {
                let (beat, pitch) = place(origin);
                let index = note_at(&section.notes, beat, pitch, writable)?;
                let note = &section.notes[index];
                Some((origin, note, host.place(note)?))
            });
            gesture = grabbed.map(|(origin, note, place)| {
                let (phrase, at) = word(note);
                Gesture {
                    place,
                    word: (phrase.map(str::to_owned), at),
                    note: note.note,
                    duration: note.duration,
                    step: note.step,
                    from: origin,
                    kind: on_edge(note, origin).then_some(Kind::Length),
                    candidate: None,
                    readout: String::new(),
                    sounded: None,
                }
            });
        }
        if let (Some(gesture), Some(pos), true) = (&mut gesture, pointer, response.dragged()) {
            let delta = pos - gesture.from;
            if gesture.kind.is_none() && delta.length() > SLOP * scale {
                let sideways = delta.x.abs() > delta.y.abs();
                gesture.kind = Some(if sideways { Kind::Length } else { Kind::Pitch });
            }
            let place = &gesture.place;
            let span = place.span.clone();
            (gesture.candidate, gesture.readout) = match gesture.kind {
                Some(Kind::Pitch) => {
                    let note = dragged_pitch(gesture.note, delta.y, cell);
                    // Dans sa phrase, la note s'écrit sans la transposition
                    // de ses appels.
                    let written = u8::try_from(i32::from(note) - place.shift).ok();
                    let moved = written
                        .filter(|_| note != gesture.note)
                        .and_then(|written| set_motif_pitch(&place.text, span, written));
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
                        .then(|| set_motif_duration(&place.text, place.rank, span, duration))
                        .flatten();
                    (moved, duration_label(duration))
                }
                None => (None, String::new()),
            };
            ui.ctx().request_repaint();
        }
        if response.drag_stopped() || (gesture.is_some() && !response.dragged()) {
            let done = gesture.take();
            let done = done.and_then(|gesture| Some((gesture.place.target, gesture.candidate?)));
            if let Some((target, text)) = done {
                action = Some(MotifAction::Apply(target, text));
            }
        }

        // La note survolée, ou celle du geste : tout ce que joue son mot
        // s'éclaire avec elle.
        let hovered = pointer
            .filter(|_| response.hovered() && gesture.is_none())
            .and_then(|pos| {
                let (beat, pitch) = place(pos);
                let index = note_at(&section.notes, beat, pitch, writable)?;
                Some((pos, &section.notes[index]))
            });
        let lit = match (&gesture, hovered) {
            (Some(gesture), _) => Some((gesture.word.0.as_deref(), gesture.word.1)),
            (None, Some((_, note))) => Some(word(note)),
            (None, None) => None,
        };
        let icon = match (gesture.as_ref().map(|g| g.kind), hovered) {
            (Some(Some(Kind::Pitch)), _) => Some(CursorIcon::ResizeVertical),
            (Some(Some(Kind::Length)), _) => Some(CursorIcon::ResizeHorizontal),
            (Some(None), _) => Some(CursorIcon::Grabbing),
            (None, Some((pos, note))) if writable(note) => Some(match on_edge(note, pos) {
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
                // Très dézoomée, la grille ne garde que les mesures.
                if starts_bar || beat >= 6.0 {
                    painter.line_segment(
                        [pos2(x, rect.top()), pos2(x, rect.bottom())],
                        Stroke::new(scale, Color32::from_gray(gray)),
                    );
                }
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
                // Grisé : une note qui ne peut pas être réécrite. Sinon,
                // plus claire : plus forte ; et celle d'une phrase appelée,
                // un peu en retrait.
                let strength = 0.3 + 0.7 * note.velocity;
                let fill = match (writable(note), note.origin.is_some()) {
                    (false, _) => Color32::from_gray(96),
                    (true, false) => Color32::from_gray(38).lerp_to_gamma(accent, strength),
                    (true, true) => Color32::from_gray(96).lerp_to_gamma(accent, 0.6 * strength),
                };
                // Sans entourage ; une note très brève garde au moins la
                // largeur d'un trait.
                let inner = bar.shrink(scale * 0.5);
                let right = inner.right().max(inner.left() + scale);
                let inner = Rect::from_min_max(inner.min, pos2(right, inner.bottom()));
                painter.rect_filled(inner, 1.0, fill);
                // L'entourage n'est que sous le pointeur, autour de tout ce
                // que joue le même mot.
                if lit == Some(word(note)) {
                    let color = match writable(note) {
                        true => Color32::WHITE,
                        false => Color32::from_gray(170),
                    };
                    painter.rect_stroke(inner, 1.0, Stroke::new(scale, color), StrokeKind::Outside);
                }
            }
            // Le nom de chaque do, au bord gauche de ce qui est visible.
            for note in (0..ROWS as u8).step_by(12) {
                let y = rect.top() + top_of(note) + cell / 2.0;
                if y < view.top() || y > view.bottom() - 14.0 * scale {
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
            // Le numéro des mesures, au bord bas de ce qui est visible.
            let wide = section.bar as f32 * beat;
            let mut every = 1;
            while wide * (every as f32) < NUMBER_ROOM && every < section.cycles {
                every *= 2;
            }
            let strip = Rect::from_min_max(
                pos2(view.left(), view.bottom() - 12.0 * scale),
                view.right_bottom(),
            );
            painter.rect_filled(strip, 0.0, Color32::from_black_alpha(140));
            for index in (0..section.cycles).step_by(every as usize) {
                let line = rect.left() + index as f32 * wide;
                // La barre passée hors de vue, son numéro reste au bord
                // tant que la suivante lui laisse la place.
                let x = line.max(view.left());
                if line + wide * every as f32 - x < 14.0 * scale || line > view.right() {
                    continue;
                }
                painter.text(
                    pos2(x + 3.0 * scale, strip.center().y),
                    Align2::LEFT_CENTER,
                    (index + 1).to_string(),
                    FontId::proportional(9.0 * scale),
                    Color32::from_gray(170),
                );
            }
            // La tête de lecture.
            if let Some(at) = playhead {
                let x = rect.left() + at as f32 * beat;
                painter.line_segment(
                    [pos2(x, view.top()), pos2(x, view.bottom())],
                    Stroke::new(1.5 * scale, crate::theme::LIVE),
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

        const GESTURES: &str = "Glisser de haut en bas : sa hauteur. Glisser de gauche à \
                                droite, ou son bord droit : sa durée.";
        let hint = match hovered.map(|(_, note)| (note, host.place(note))) {
            Some((_, None)) => "Une note d'une phrase appelée, écrite ailleurs : elle ne se \
                                modifie pas ici."
                .to_owned(),
            Some((note, Some(place))) => {
                let name = note_name(note.note);
                let duration = duration_label(note.duration);
                let written = place.text.get(place.span.clone()).unwrap_or("");
                match &place.phrase {
                    Some(phrase) => format!(
                        "« {written} » dans la phrase « {phrase} » · {name} · {duration}\n\
                         La modifier la change partout où la phrase est jouée.\n{GESTURES}"
                    ),
                    None => format!("« {written} » · {name} · {duration}\n{GESTURES}"),
                }
            }
            None => "Les notes du texte, comme elles seront jouées.\n\
                     Glisser une note de haut en bas : sa hauteur ; de gauche à droite : sa \
                     durée (:d), sans déplacer les autres.\n\
                     Un mot joué plusieurs fois change partout ; une note d'une phrase \
                     appelée, plus terne, change dans sa phrase.\n\
                     Pincer (ou ⌘ + molette) : zoom sur le temps ; avec Option (Alt) : sur les \
                     hauteurs.\n\
                     Tab : revenir au texte ; Échap : fermer."
                .to_owned(),
        };
        if gesture.is_none() {
            // Près du pointeur : la grille déborde de la vue, sous elle
            // l'infobulle partirait au coin de l'écran.
            response.on_hover_text_at_pointer(hint);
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
    let head_seen = playhead.is_some_and(|at| {
        let x = at as f32 * beat - shown.state.offset.x;
        (0.0..=shown.inner_rect.width()).contains(&x)
    });
    let view = View {
        offset: shown.state.offset,
        rect: shown.inner_rect,
        head_seen,
    };
    ui.data_mut(|d| d.insert_temp(view_id, view));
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
        let origin = called.then(|| ear_patch::PhraseOrigin {
            phrase: "theme".to_owned(),
            span: 0..2,
            shift: 0,
        });
        MotifNote {
            start,
            length,
            step: length,
            duration: 1.0,
            note: pitch,
            velocity: 1.0,
            span: 0..2,
            origin,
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
        let own = |note: &MotifNote| note.origin.is_none();
        assert_eq!(note_at(&notes, 0.5, 60, own), Some(0));
        assert_eq!(note_at(&notes, 1.5, 60, own), Some(0));
        assert_eq!(note_at(&notes, 2.5, 62, own), Some(2));
        assert_eq!(note_at(&notes, 2.0, 60, own), None);
        assert_eq!(note_at(&notes, 0.5, 61, own), None);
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
