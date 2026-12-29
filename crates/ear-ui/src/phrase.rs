//! Aperçu d'une phrase dans son module « Phrases » : ses notes sur une
//! grille, le temps de gauche à droite et la hauteur de bas en haut. Il ne
//! se modifie pas : la phrase s'écrit dans le texte. Quand l'hôte sait la
//! jouer, un bouton la fait entendre seule, avec l'instrument choisi à côté.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use ear_patch::{
    AuditionSound, DRUMS, Form, MIDI_KITS, Pattern, ProgramError, SectionBlock, note_name,
};
use egui::{Align, Align2, Color32, FontId, Layout, Sense, Stroke, Ui, pos2, vec2};

use crate::viewer::{Listened, instrument_menu};

/// De quoi écouter une phrase seule, depuis son module.
pub(crate) struct Listen<'a> {
    /// Son choisi sur le module, par son rang dans
    /// [`ear_patch::PHRASE_SOUNDS`], et si l'écoute tourne en boucle.
    pub program: usize,
    pub looping: bool,
    /// Le texte affiché est celui du patch : il peut être joué.
    pub ready: bool,
    /// Phrase de ce module qu'on écoute en ce moment.
    pub listened: Option<&'a Listened>,
}

/// Ce que demande un geste sur l'aperçu.
pub(crate) enum PreviewAction {
    /// Lancer l'écoute de cette phrase, ou l'arrêter.
    Toggle(String),
    /// Changer d'instrument.
    Program(usize),
    /// Écouter en boucle, ou une seule fois.
    Loop(bool),
}

/// Hauteur de la grille, avant mise à l'échelle.
const HEIGHT: f32 = 64.0;
/// Moins de hauteurs que cela, et la grille en montre autant quand même :
/// deux notes voisines ne remplissent pas tout le cadre.
const LEAST_PITCHES: u8 = 12;
/// Comme [`LEAST_PITCHES`], pour les rangées d'une phrase de percussions.
const LEAST_DRUMS: usize = 4;
/// Au-delà de ce nombre de mesures, la grille ne trace plus les temps.
const BEAT_LINES_UNTIL: u64 = 4;

/// Phrase déroulée, ou ce qui l'en empêche ; `true` : des percussions.
type Unfolded = Arc<Result<(Pattern, bool), ProgramError>>;

/// Déroule le texte `body` d'une phrase ; le résultat est gardé tant que ni
/// ce texte, ni les phrases du morceau, ni la mesure ne changent.
fn unfolded(ui: &Ui, memory: egui::Id, body: &str, form: &Form) -> Unfolded {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    form.phrases.hash(&mut hasher);
    form.bar().to_bits().hash(&mut hasher);
    let key = hasher.finish();
    let kept = ui.data(|d| d.get_temp::<(u64, Unfolded)>(memory));
    if let Some((_, kept)) = kept.filter(|(kept, _)| *kept == key) {
        return kept;
    }
    let fresh = Arc::new(form.phrases.unfold(body, form.bar(), form.harmony.key()));
    ui.data_mut(|d| d.insert_temp(memory, (key, fresh.clone())));
    fresh
}

/// « 1 mesure », « 3 notes ».
fn count(amount: usize, one: &str, several: &str) -> String {
    match amount {
        0 | 1 => format!("{amount} {one}"),
        _ => format!("{amount} {several}"),
    }
}

/// Résumé d'une phrase : sa longueur, ses notes et leur étendue.
pub(crate) fn summary(name: &str, pattern: &Pattern, drums: bool) -> String {
    let bars = count(pattern.cycles as usize, "mesure", "mesures");
    let notes = match drums {
        true => count(pattern.notes.len(), "coup", "coups"),
        false => count(pattern.notes.len(), "note", "notes"),
    };
    let pitches = pattern.notes.iter().map(|note| note.note);
    let range = match (pitches.clone().min(), pitches.max()) {
        (Some(low), Some(high)) if !drums && low != high => {
            format!(" · {}–{}", note_name(low), note_name(high))
        }
        (Some(low), _) if !drums => format!(" · {}", note_name(low)),
        _ => String::new(),
    };
    format!("{name} · {bars} · {notes}{range}")
}

/// Hauteurs des rangées de la grille, de bas en haut, et leur nombre à
/// prévoir dans le cadre.
fn rows(pattern: &Pattern, drums: bool) -> (Vec<u8>, usize) {
    let mut pitches: Vec<u8> = pattern.notes.iter().map(|note| note.note).collect();
    pitches.sort_unstable();
    pitches.dedup();
    if drums {
        let shown = pitches.len().max(LEAST_DRUMS);
        return (pitches, shown);
    }
    let (Some(&low), Some(&high)) = (pitches.first(), pitches.last()) else {
        return (Vec::new(), usize::from(LEAST_PITCHES));
    };
    // Une étendue courte est centrée dans le cadre.
    let missing = LEAST_PITCHES.saturating_sub(high - low + 1);
    let low = low.saturating_sub(missing / 2);
    let high = high.max(low.saturating_add(LEAST_PITCHES - 1).min(127));
    let rows: Vec<u8> = (low..=high).collect();
    let shown = rows.len();
    (rows, shown)
}

/// Aperçu des phrases du texte `draft` d'un module « Phrases », sous son
/// champ : la phrase où se trouve le curseur (`cursor`, en octets), ou celle
/// choisie d'un clic sur son nom. Les phrases qu'elle appelle sont celles du
/// morceau. `quiet` : le texte a déjà une erreur affichée, celle de l'aperçu
/// ferait double emploi. Avec `listen`, un bouton joue la phrase seule, à côté
/// du choix de son instrument ; le geste fait est renvoyé.
#[allow(clippy::too_many_arguments)]
pub(crate) fn phrase_preview(
    ui: &mut Ui,
    memory: egui::Id,
    draft: &str,
    blocks: &[SectionBlock],
    cursor: Option<usize>,
    form: &Form,
    width: f32,
    scale: f32,
    quiet: bool,
    listen: Option<Listen>,
    accent: Color32,
) -> Option<PreviewAction> {
    if blocks.is_empty() {
        return None;
    }
    let chosen_id = memory.with("chosen");
    let mut chosen = ui.data(|d| d.get_temp::<usize>(chosen_id)).unwrap_or(0);
    // La phrase qu'on écrit est celle qu'on voit.
    let written = cursor.and_then(|at| {
        let inside = |block: &&SectionBlock| (block.header.start..=block.body.end).contains(&at);
        blocks.iter().rposition(|block| inside(&block))
    });
    chosen = written.unwrap_or(chosen).min(blocks.len() - 1);
    let small = |text: &str| egui::RichText::new(text).small();
    if blocks.len() > 1 {
        let layout = Layout::left_to_right(Align::Min).with_main_wrap(true);
        ui.allocate_ui_with_layout(vec2(width, 0.0), layout, |ui| {
            ui.spacing_mut().item_spacing = vec2(2.0, 2.0) * scale;
            for (index, block) in blocks.iter().enumerate() {
                let name = block.names.first().map_or("", String::as_str);
                if ui.selectable_label(index == chosen, small(name)).clicked() {
                    chosen = index;
                }
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(chosen_id, chosen));
    let block = &blocks[chosen];
    let name = block.names.first().map_or("", String::as_str);
    let body = draft.get(block.body.clone()).unwrap_or("").trim();
    let unfolded = unfolded(ui, memory.with("unfolded"), body, form);
    let (pattern, drums) = match &*unfolded {
        Ok((pattern, drums)) => (pattern, *drums),
        Err(error) => {
            if !quiet {
                let text = format!("{name} : {}", error.message);
                ui.label(small(&text).color(ui.visuals().warn_fg_color));
            }
            return None;
        }
    };
    let playing = listen.as_ref().and_then(|listen| listen.listened);
    let playing = playing.filter(|listened| listened.name == name);
    // Une autre phrase du module est à l'écoute : celle qu'on vient de
    // choisir prend sa place aussitôt.
    let other = listen.as_ref().is_some_and(|listen| {
        listen.ready
            && listen
                .listened
                .is_some_and(|listened| listened.name != name)
    });
    let mut action = other.then(|| PreviewAction::Toggle(name.to_owned()));
    if let Some(listen) = &listen {
        ui.horizontal_wrapped(|ui| {
            let (label, hint) = match playing {
                Some(_) => ("■", "Arrêter l'écoute."),
                None => ("▶", "Écouter cette phrase seule, sans le reste du patch."),
            };
            let button =
                ui.add_enabled(listen.ready || playing.is_some(), egui::Button::new(label));
            let unready = "Appliquez d'abord le texte (Ctrl+Entrée) ; un module coupé ne joue pas.";
            if button
                .on_hover_text(hint)
                .on_disabled_hover_text(unready)
                .clicked()
            {
                action = Some(PreviewAction::Toggle(name.to_owned()));
            }
            // Une phrase écrite pour le module « Percussions » est jouée par
            // lui : sans boîte à rythmes choisie, par la première.
            let sets = ear_patch::INSTRUMENTS.len();
            let shown = match drums && listen.program < sets {
                true => sets,
                false => listen.program,
            };
            let hint = "Ce qui joue la phrase à l'écoute, sans rien changer au morceau : un \
                        instrument de General MIDI, ou une boîte à rythmes du module \
                        « Percussions ». Une phrase écrite pour ce module (bd sd…) est \
                        toujours jouée par une boîte à rythmes ; une phrase en notes qu'une \
                        batterie joue dans le morceau garde sa batterie.";
            let chosen = instrument_menu(ui, shown, hint, true);
            action = chosen.map(PreviewAction::Program).or(action.take());
            let choices = [
                ("En boucle", "La phrase reprend jusqu'à « ■ »."),
                ("Une fois", "La phrase joue une fois."),
            ];
            let id = ui.id().with(("ear-phrase-loop", name));
            let chosen = usize::from(!listen.looping);
            // Le logo et son sélecteur ne se séparent pas d'une ligne à
            // l'autre.
            ui.end_row();
            let picked = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0 * scale;
                    let side = vec2(56.0, 56.0) * scale;
                    let (slot, _) = ui.allocate_exact_size(side, Sense::hover());
                    crate::band::badge(ui, id, slot, !listen.looping, scale);
                    crate::band::selector(ui, id, &choices, chosen, accent, scale).0
                })
                .inner;
            if let Some(picked) = picked {
                action = Some(PreviewAction::Loop(picked == 0));
            }
            // La batterie du morceau l'emporte sur le son choisi.
            if let Some(AuditionSound::Kit(kit)) = playing.map(|listened| listened.sound)
                && listen.program < sets
            {
                let kit = MIDI_KITS.get(kit).copied().unwrap_or("?");
                ui.label(small(&format!("Batterie : {kit}")).weak())
                    .on_hover_text("Une batterie joue cette phrase dans le morceau.");
            }
        });
    }
    ui.label(small(&summary(name, pattern, drums)).weak());
    // L'écoute en cours : là où elle en est.
    let playhead = playing.and_then(|listened| listened.playhead);
    grid(ui, pattern, drums, width, scale, accent, playhead);
    action
}

/// Les notes de `pattern` sur une grille large de `width`, le temps de
/// gauche à droite et la hauteur de bas en haut ; pour des percussions
/// (`drums`), une rangée par instrument. `playhead` : là où en est l'écoute,
/// en temps.
pub(crate) fn grid(
    ui: &mut Ui,
    pattern: &Pattern,
    drums: bool,
    width: f32,
    scale: f32,
    accent: Color32,
    playhead: Option<f64>,
) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT * scale), Sense::hover());
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    let radius = visuals.widgets.inactive.corner_radius;
    painter.rect_filled(rect, radius, visuals.extreme_bg_color);
    let (rows, shown) = rows(pattern, drums);
    let row_height = rect.height() / shown as f32;
    let length = pattern.length().max(f64::EPSILON);
    let x_of = |beats: f64| rect.left() + (beats / length) as f32 * rect.width();
    let top_of = |row: usize| rect.bottom() - (row + 1) as f32 * row_height;

    // Les do, pour situer les octaves.
    let faint = Stroke::new(scale, Color32::from_gray(42));
    if !drums {
        for (row, _) in rows.iter().enumerate().filter(|(_, note)| *note % 12 == 0) {
            painter.hline(rect.x_range(), top_of(row) + row_height, faint);
        }
    }
    // Les temps d'une phrase courte, puis les mesures.
    if pattern.cycles <= BEAT_LINES_UNTIL {
        let beats = length.ceil() as u64;
        for beat in 1..beats {
            painter.vline(x_of(beat as f64), rect.y_range(), faint);
        }
    }
    let bar_line = Stroke::new(scale, Color32::from_gray(70));
    for bar in 1..pattern.cycles {
        painter.vline(x_of(bar as f64 * pattern.bar), rect.y_range(), bar_line);
    }
    // Le nom des percussions, à gauche de leur rangée.
    let font = FontId::proportional(8.0 * scale);
    if drums && row_height >= 9.0 * scale {
        for (row, note) in rows.iter().enumerate() {
            let Some(drum) = DRUMS.iter().find(|drum| drum.note == *note) else {
                continue;
            };
            let at = pos2(rect.left() + 3.0 * scale, top_of(row) + row_height / 2.0);
            let color = Color32::from_gray(110);
            painter.text(at, Align2::LEFT_CENTER, drum.id, font.clone(), color);
        }
    }
    for note in &pattern.notes {
        let Some(row) = rows.iter().position(|pitch| *pitch == note.note) else {
            continue;
        };
        let left = x_of(note.start);
        // Un coup n'a pas de durée : un trait court, à sa place.
        let right = match drums {
            true => left + 4.0 * scale,
            false => x_of(note.start + note.length) - scale,
        };
        let top = top_of(row);
        let bar = egui::Rect::from_min_max(
            pos2(left, top + (0.5 * scale).min(row_height / 4.0)),
            pos2(right.max(left + 2.0 * scale), top + row_height),
        );
        let fill = Color32::from_gray(38).lerp_to_gamma(accent, 0.3 + 0.7 * note.velocity);
        painter.rect_filled(bar, scale, fill);
    }
    if let Some(beats) = playhead.filter(|beats| *beats < length) {
        let line = Stroke::new(1.5 * scale, Color32::from_gray(230));
        painter.vline(x_of(beats), rect.y_range(), line);
    }
    // Sous le pointeur : la hauteur de la rangée, et le temps.
    if let Some(at) = response.hover_pos() {
        let row = ((rect.bottom() - at.y) / row_height) as usize;
        let beats = f64::from((at.x - rect.left()) / rect.width()) * length;
        let bar = (beats / pattern.bar) as u64 + 1;
        let beat = (beats % pattern.bar) as u64 + 1;
        let pitch = rows.get(row).map(|&note| match drums {
            true => DRUMS
                .iter()
                .find(|drum| drum.note == note)
                .map_or_else(|| note.to_string(), |drum| drum.label.to_owned()),
            false => note_name(note),
        });
        let place = format!("mesure {bar}, temps {beat}");
        let text = pitch.map_or(place.clone(), |pitch| format!("{pitch} · {place}"));
        response.on_hover_text_at_pointer(text);
    }
}
