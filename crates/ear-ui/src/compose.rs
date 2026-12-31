//! « Composer » : les pistes d'un morceau entier, écrites d'un coup d'après
//! sa forme, sa grille et un style (voir [`ear_patch::compose`]). Le panneau,
//! ouvert depuis la frise, montre les pistes et les sections où chacune
//! joue, en tire d'autres à la demande et fait entendre le tout à part,
//! sans toucher au morceau. Gardées, les pistes s'ajoutent au patch : des
//! modules ordinaires, qu'on retouche ensuite un à un.

use ear_patch::{Composed, Param, Patch, Plan, Style, Voice, compose, parse_form};
use egui::{Align, Color32, Layout, RichText, Sense, Ui, pos2, vec2};

use crate::propose::setting;
use crate::theme::{LINE, OFF};

/// Largeur du panneau.
const WIDTH: f32 = 380.0;
/// Largeur des noms de pistes, à gauche de leurs sections.
const NAMES: f32 = 118.0;
/// Hauteur d'une piste dans l'aperçu.
const ROW: f32 = 16.0;
/// Hauteur que la grille du style ne dépasse pas : au-delà, elle défile.
const CHORDS_HEIGHT: f32 = 76.0;

const DENSITY: Param = setting("density", "Densité", 0.5);
const SURPRISE: Param = setting("surprise", "Surprise", 0.5);

/// Ce que demande un geste dans le panneau.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    /// Écrire ces pistes dans le morceau.
    Keep(Plan),
    /// Les faire entendre, ou celles qui les remplacent.
    Listen(Plan),
    /// Arrêter l'écoute.
    Stop,
}

/// Le morceau pour lequel on compose.
pub(crate) struct Host<'a> {
    pub song: &'a Patch,
    /// L'hôte sait faire entendre une composition ; `Some(true)` : elle est
    /// à l'écoute.
    pub listening: Option<bool>,
    /// Où en est cette écoute, en temps.
    pub playhead: Option<f64>,
    pub accent: Color32,
}

/// Ce que le panneau retient, le temps de la session.
#[derive(Clone, Debug)]
struct Settings {
    plan: Plan,
    /// Rang du tirage : chacun donne un autre morceau.
    draw: u64,
}

/// Graine du tirage de rang `draw`.
fn seed(draw: u64) -> u64 {
    draw.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(17)
}

/// Durée de `beats` temps au tempo `tempo` : « 1:36 ».
fn clock(beats: f64, tempo: f32) -> String {
    let seconds = (beats * 60.0 / f64::from(tempo.max(1.0))).round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Ce qui sera écrit, en une phrase : « 5 pistes · 48 mesures · 1:36 ».
pub(crate) fn summary(composed: &Composed, song: &Patch) -> String {
    let tracks = match composed.tracks.len() {
        0 => "aucune piste".to_owned(),
        1 => "une piste".to_owned(),
        count => format!("{count} pistes"),
    };
    let form = composed
        .form
        .as_deref()
        .and_then(|form| parse_form(form).ok())
        .unwrap_or_else(|| song.form());
    let beats = form.bars() as f64 * song.bar();
    format!(
        "{tracks} · {} mesures · {}",
        form.bars(),
        clock(beats, song.tempo())
    )
}

/// L'aperçu : une ligne par piste, et sous chaque passage de la forme, une
/// barre là où la piste joue.
fn preview(ui: &mut Ui, composed: &Composed, host: &Host) {
    let form = composed
        .form
        .as_deref()
        .and_then(|form| parse_form(form).ok())
        .unwrap_or_else(|| host.song.form());
    let bars = form.bars().max(1) as f32;
    let height = ROW * (composed.tracks.len() + 1) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover());
    let painter = ui.painter_at(rect);
    let lanes = rect.left() + NAMES;
    let x_of = |bar: f32| lanes + (rect.right() - lanes) * bar / bars;
    let font = egui::FontId::proportional(10.5);
    let ink = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();

    // Les passages de la forme, sous leur nom.
    for part in &form.parts {
        let (from, to) = (
            x_of(part.start as f32),
            x_of((part.start + part.bars) as f32),
        );
        painter.line_segment(
            [pos2(from, rect.top()), pos2(from, rect.bottom())],
            (1.0, LINE),
        );
        let clip = egui::Rect::from_min_max(pos2(from, rect.top()), pos2(to, rect.top() + ROW));
        painter.with_clip_rect(clip).text(
            pos2(from + 3.0, rect.top() + ROW / 2.0),
            egui::Align2::LEFT_CENTER,
            &part.name,
            font.clone(),
            weak,
        );
    }
    for (row, track) in composed.tracks.iter().enumerate() {
        let top = rect.top() + ROW * (row + 1) as f32;
        let line = egui::Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), top + ROW));
        let clip = egui::Rect::from_min_max(line.min, pos2(lanes - 4.0, line.bottom()));
        painter.with_clip_rect(clip).text(
            pos2(rect.left(), top + ROW / 2.0),
            egui::Align2::LEFT_CENTER,
            &track.title,
            font.clone(),
            ink,
        );
        for part in &form.parts {
            let rank = composed.sections.iter().position(|s| s.0 == part.name);
            let plays = rank.is_some_and(|rank| track.plays[rank]);
            let bar = egui::Rect::from_min_max(
                pos2(x_of(part.start as f32) + 1.0, top + 3.0),
                pos2(x_of((part.start + part.bars) as f32) - 1.0, top + ROW - 3.0),
            );
            // Sa couleur : celle de son ruban, comme dans la frise.
            let fill = match plays {
                true => crate::theme::ribbon(row),
                false => OFF.gamma_multiply(0.25),
            };
            painter.rect_filled(bar, 2.0, fill);
        }
        // Ce que la piste jouera, sous la souris.
        let hover = ui.interact(line, ui.id().with(("compose-track", row)), Sense::hover());
        hover.on_hover_ui(|ui| {
            ui.label(RichText::new(format!("{} · {}", track.title, track.sound_name())).strong());
            ui.label(RichText::new(&track.text).monospace().size(10.5));
        });
    }
    // La position de l'écoute.
    let beats = form.bars() as f64 * host.song.bar();
    if let Some(at) = host.playhead.filter(|at| *at < beats && beats > 0.0) {
        let x = x_of((at / host.song.bar()) as f32);
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            (1.5, crate::theme::LIVE),
        );
    }
}

/// Le panneau, dans le menu du bouton « Composer » de la frise. `memory` :
/// où il retient ses réglages. Renvoie le geste fait.
pub(crate) fn panel(ui: &mut Ui, memory: egui::Id, host: &Host) -> Option<Action> {
    // Un menu efface le cadre de ses boutons : ceux du panneau gardent
    // l'allure de ceux de l'application.
    ui.set_style(ui.ctx().style());
    ui.set_width(WIDTH);
    let small = |text: &str| RichText::new(text).small();
    let mut state = ui
        .data(|d| d.get_temp::<Settings>(memory))
        .unwrap_or_else(|| Settings {
            plan: Plan::new(Style::Pop),
            draw: 0,
        });

    ui.horizontal_wrapped(|ui| {
        ui.label(small("Style"))
            .on_hover_text("L'ensemble qui joue le morceau, et sa façon de jouer.");
        for style in Style::ALL {
            let chosen = state.plan.style == style;
            let label = ui.selectable_label(chosen, small(style.label()));
            if label.on_hover_text(style.hint()).clicked() {
                state.plan.style = style;
            }
        }
    });
    let voices = state.plan.style.voices();
    ui.horizontal_wrapped(|ui| {
        ui.label(small("Pistes")).on_hover_text(
            "Les pistes à écrire. Décochez celles que le morceau a déjà : une mélodie \
             écrite à la main garde ainsi la sienne.",
        );
        for (rank, voice) in Voice::ALL.into_iter().enumerate() {
            if voices.contains(&voice) {
                ui.checkbox(&mut state.plan.voices[rank], small(voice.label()));
            }
        }
    });
    ui.add_space(4.0);
    let settings = [
        (
            DENSITY,
            &mut state.plan.density,
            "Le nombre de notes de toutes les pistes ; au milieu, celui du style.",
        ),
        (
            SURPRISE,
            &mut state.plan.surprise,
            "Contretemps, notes inattendues, mesures qui diffèrent ; au milieu, ce que \
             fait le style.",
        ),
    ];
    ui.columns(settings.len(), |columns| {
        for (column, (param, value, hint)) in columns.iter_mut().zip(settings) {
            column.vertical_centered(|ui| {
                crate::knob::knob(ui, &param, value, None, host.accent, 1.0);
                ui.label(small(param.label)).on_hover_text(hint);
            });
        }
    });
    ui.add_space(4.0);

    state.plan.seed = seed(state.draw);
    let composed = compose(host.song, &state.plan);
    let ready = !composed.tracks.is_empty();
    let listening = host.listening == Some(true);

    // Ce que le style apporte à un morceau qui ne l'a pas.
    let brought = |ui: &mut Ui, name: &str, text: &str, hint: &str| {
        ui.horizontal_top(|ui| {
            ui.label(small(name)).on_hover_text(hint);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.label(RichText::new(text).monospace().size(10.5));
            });
        });
    };
    if let Some(form) = &composed.form {
        brought(
            ui,
            "Forme",
            form,
            "Le morceau n'a pas de forme : « Garder » lui donne celle du style. Elle se \
             récrit ensuite dans la frise.",
        );
    }
    if let Some(chords) = &composed.chords {
        let hint = format!(
            "Le morceau n'a pas de grille : « Garder » lui donne celle du style, écrite en \
             degrés. Elle suit la tonalité du morceau ({}).",
            host.song.key().name().to_lowercase()
        );
        egui::ScrollArea::vertical()
            .id_salt(memory.with("chords"))
            .max_height(CHORDS_HEIGHT)
            .show(ui, |ui| {
                ui.set_width(WIDTH);
                brought(ui, "Grille", chords, &hint);
            });
    }
    if composed.form.is_some() || composed.chords.is_some() {
        ui.add_space(4.0);
    }

    match ready {
        true => {
            preview(ui, &composed, host);
            ui.label(small(&summary(&composed, host.song)).weak());
        }
        false => {
            let nothing = "Aucune piste à écrire : cochez-en au moins une.";
            ui.label(small(nothing).color(ui.visuals().warn_fg_color));
        }
    }
    ui.add_space(4.0);

    let mut action = None;
    let mut toggled = false;
    ui.horizontal(|ui| {
        let back = ui.add_enabled(state.draw > 0, egui::Button::new("◀"));
        if back.on_hover_text("Revenir au tirage d'avant.").clicked() {
            state.draw -= 1;
        }
        let again = ui.add_enabled(ready, egui::Button::new("Autre tirage"));
        let hint = "Tirer d'autres pistes, avec le même style et les mêmes réglages.";
        if again.on_hover_text(hint).clicked() {
            state.draw += 1;
        }
        if host.listening.is_some() {
            let (label, hint) = match listening {
                true => ("■ Arrêter", "Arrêter l'écoute."),
                false => (
                    "▶ Écouter",
                    "Faire entendre ces pistes seules, du début à la fin, sans rien changer \
                     au morceau. L'écoute suit les réglages et les tirages.",
                ),
            };
            let listen = ui.add_enabled(ready || listening, egui::Button::new(label));
            toggled = listen.on_hover_text(hint).clicked();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let keep = ui.add_enabled(ready, egui::Button::new("Garder"));
            let hint = "Écrire ces pistes dans le morceau, sous ses modules : un « Motif » et \
                        son « Instrument » par piste, des « Percussions » pour la batterie, \
                        un mixeur et un vu-mètre vers la sortie (Annuler les retire). Chaque \
                        piste se retouche ensuite comme n'importe quel module.";
            if keep.on_hover_text(hint).clicked() {
                action = Some(Action::Keep(state.plan));
                ui.close_menu();
            }
        });
    });

    // L'écoute suit ce qui est montré ; pendant qu'un potentiomètre tourne,
    // elle attend qu'il soit lâché.
    state.plan.seed = seed(state.draw);
    let shown = ready.then_some(state.plan);
    let sent = memory.with("sent");
    let turning = ui.input(|i| i.pointer.any_down());
    let stale = ui.data(|d| d.get_temp::<Plan>(sent)) != shown;
    if action.is_none() {
        action = match (toggled, listening, shown) {
            (true, true, _) | (false, true, None) => Some(Action::Stop),
            (true, false, Some(plan)) => Some(Action::Listen(plan)),
            (false, true, Some(plan)) if stale && !turning => Some(Action::Listen(plan)),
            _ => None,
        };
    }
    if let Some(Action::Listen(plan)) = &action {
        ui.data_mut(|d| d.insert_temp(sent, *plan));
    }
    ui.data_mut(|d| d.insert_temp(memory, state));
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_the_tracks_and_the_length_of_the_song() {
        // Un morceau vide : la forme du style, 40 mesures à 120.
        let mut song = Patch::new();
        song.set_tempo(120.0);
        let composed = compose(&song, &Plan::new(Style::Ballad));
        assert_eq!(summary(&composed, &song), "5 pistes · 40 mesures · 1:20");
        // Sa propre forme, en 3/4.
        song.set_form("A@8 B@8".to_owned()).unwrap();
        song.set_time_signature("3/4".parse().unwrap());
        let mut plan = Plan::new(Style::Ballad);
        plan.voices = [true, false, false, false, false];
        let composed = compose(&song, &plan);
        assert_eq!(summary(&composed, &song), "une piste · 16 mesures · 0:24");
    }
}
