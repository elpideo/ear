//! « Varier » : une autre version d'un texte déjà écrit, celui d'un module
//! « Motif » ou « Percussions » (une de ses sections, ou tout le texte) ou
//! d'une phrase d'un module « Phrases », d'après trois réglages (voir
//! [`ear_patch::vary`]). Le panneau montre ses notes et son texte, en tire une
//! autre à la demande et la fait entendre seule, sans toucher au morceau. La
//! variation se garde à la place du texte, à sa suite (le texte, puis elle, à
//! tour de rôle) ou, dans un module « Phrases », comme nouvelle phrase.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use ear_patch::{
    Form, Learned, ModuleKind, Param, Pattern, Place, ProgramError, Unvaried, Variation, Voice,
    followed, pattern_sections, proposal_pattern, vary,
};
use egui::{Align, Color32, Layout, RichText, Ui};

use crate::propose::{Action, Heard, kept, likely_voice, setting, target};

/// Largeur du panneau.
const WIDTH: f32 = 300.0;
/// Hauteur que le texte de la variation ne dépasse pas : au-delà, il défile.
const TEXT_HEIGHT: f32 = 110.0;

const ORNAMENTS: Param = setting("ornaments", "Ornements", 0.3);
const RHYTHM: Param = setting("rhythm", "Rythme", 0.3);
const NOTES: Param = setting("notes", "Notes", 0.3);

/// Ce que le panneau d'un module retient, le temps de la session.
#[derive(Clone, Debug)]
struct Settings {
    amount: Variation,
    /// Rang du tirage : chacun donne une autre variation.
    draw: u64,
    /// Rang du texte à varier (voir [`ear_patch::motif_section_at`]).
    rank: usize,
    /// Le texte d'origine est montré et entendu, pour comparer.
    original: bool,
    /// Dernière image où le panneau était ouvert.
    seen: u64,
    /// Ce que jouent les motifs du morceau, appris à l'ouverture.
    learned: Arc<Learned>,
}

/// Le module dont on varie un texte.
pub(crate) struct Host<'a> {
    pub kind: ModuleKind,
    /// De quoi tirer autre chose pour chaque module.
    pub seed: u64,
    /// Nom du module, et instrument de General MIDI branché sur lui : de
    /// quoi le faire entendre quand rien n'est branché.
    pub name: &'a str,
    pub instrument: Option<usize>,
    /// Son texte, tel qu'il est affiché, et le curseur (en octets).
    pub text: &'a str,
    pub cursor: Option<usize>,
    pub form: &'a Form,
    /// Apprend ce que jouent les motifs du morceau.
    pub learn: &'a dyn Fn() -> Learned,
    /// L'hôte sait faire entendre une variation ; `Some(true)` : celle de
    /// ce module est à l'écoute.
    pub listening: Option<bool>,
    /// Où en est cette écoute, en temps.
    pub playhead: Option<f64>,
    pub accent: Color32,
}

/// Le texte à varier, dans celui du module.
struct Source {
    /// Ce qu'il est, pour l'afficher.
    label: String,
    /// Sa place dans le texte du module.
    body: Range<usize>,
    /// La phrase qu'il écrit, dans un module « Phrases ».
    phrase: Option<String>,
    /// Section du morceau qui le joue.
    section: Option<String>,
}

/// Le texte de rang `rank` du module `host`.
fn source(host: &Host, rank: usize) -> Source {
    let sections = pattern_sections(host.text);
    let block = rank.checked_sub(1).and_then(|at| sections.blocks.get(at));
    let body = block.map_or(sections.common.clone(), |block| block.body.clone());
    if host.kind == ModuleKind::Phrases {
        let phrase = block.and_then(|block| block.names.first().cloned());
        let label = phrase.clone().unwrap_or_default();
        return Source {
            label,
            body,
            phrase,
            section: None,
        };
    }
    let (label, section) = target(host.text, rank, host.form);
    Source {
        label,
        body,
        phrase: None,
        section,
    }
}

/// Nom libre pour une variation de la phrase `name` : `theme2`, `theme3`…
/// `taken` : les noms déjà pris.
pub(crate) fn free_name(name: &str, taken: &[&str]) -> String {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = if base.is_empty() { name } else { base };
    let mut rank = 2;
    loop {
        let candidate = format!("{base}{rank}");
        if !taken.contains(&candidate.as_str()) {
            return candidate;
        }
        rank += 1;
    }
}

/// Le texte `text` d'un module « Phrases », avec la phrase `name` de texte
/// `varied` écrite juste après celle dont le texte occupe `body`, mise en
/// page comme elle.
pub(crate) fn added(text: &str, body: Range<usize>, name: &str, varied: &str) -> String {
    let (before, after) = text.split_at(body.end);
    let gap = match before.ends_with('\n') {
        true => "",
        false => "\n",
    };
    format!("{before}{gap}{name}:{varied}{after}")
}

/// Texte déroulé (et si ce sont des percussions), ou ce qui l'en empêche.
type Unfolded = Arc<Result<(Pattern, bool), ProgramError>>;

/// Déroule le texte `heard` ; le résultat est gardé tant que ni lui, ni les
/// accords, ni la mesure, ni les phrases du morceau ne changent.
fn unfolded(ui: &Ui, memory: egui::Id, heard: &Heard, kind: ModuleKind, form: &Form) -> Unfolded {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    heard.text.hash(&mut hasher);
    heard.phrase.hash(&mut hasher);
    heard.place.start.to_bits().hash(&mut hasher);
    heard.place.bars.hash(&mut hasher);
    form.harmony.hash(&mut hasher);
    form.phrases.hash(&mut hasher);
    form.bar().to_bits().hash(&mut hasher);
    let key = hasher.finish();
    let kept = ui.data(|d| d.get_temp::<(u64, Unfolded)>(memory));
    if let Some((_, kept)) = kept.filter(|(kept, _)| *kept == key) {
        return kept;
    }
    let fresh = Arc::new(match &heard.phrase {
        Some(name) => {
            let phrases = form.phrases.replaced(name, &heard.text);
            phrases.unfold(&heard.text, form.bar(), form.harmony.key())
        }
        None => proposal_pattern(kind, &heard.text, form, heard.place)
            .map(|pattern| (pattern, kind == ModuleKind::Percussion)),
    });
    ui.data_mut(|d| d.insert_temp(memory, (key, fresh.clone())));
    fresh
}

/// Les réglages, avec ce que chacun change ; `drums` : pour des percussions.
fn settings(drums: bool) -> Vec<(Param, &'static str)> {
    let rhythm = "Des notes déplacées, tenues, pointées, ou remplacées par un silence ; une \
                  levée sur un silence.";
    match drums {
        true => vec![
            (ORNAMENTS, "Des coups doublés et des notes fantômes."),
            (RHYTHM, rhythm),
        ],
        false => vec![
            (
                ORNAMENTS,
                "Des notes de passage, des broderies et des notes redites, glissées \
                 entre les notes.",
            ),
            (RHYTHM, rhythm),
            (
                NOTES,
                "Des hauteurs retirées de proche en proche, à la manière des motifs du \
                 morceau. La première note reste.",
            ),
        ],
    }
}

/// Ce qui empêche de varier un texte, dit à l'auteur.
fn refusal(error: &Unvaried) -> String {
    match error {
        Unvaried::Empty => "Rien à varier ici : écrivez d'abord quelques notes.".to_owned(),
        Unvaried::Calls => "Ce texte ne fait qu'appeler des phrases : elles se varient dans \
                            leur module « Phrases »."
            .to_owned(),
        Unvaried::Unreadable(error) => format!("Ce texte ne se lit pas : {}", error.message),
    }
}

/// Le panneau, dans le menu du bouton « Varier » du module. `memory` : où il
/// retient ses réglages. Renvoie le geste fait.
pub(crate) fn panel(ui: &mut Ui, memory: egui::Id, host: &Host) -> Option<Action> {
    // Un menu efface le cadre de ses boutons : ceux du panneau gardent
    // l'allure de ceux de l'application.
    ui.set_style(ui.ctx().style());
    ui.set_width(WIDTH);
    let small = |text: &str| RichText::new(text).small();
    let phrases = host.kind == ModuleKind::Phrases;
    let now = ui.ctx().cumulative_pass_nr();
    let at_cursor = ear_patch::motif_section_at(host.text, host.cursor.unwrap_or(0));
    let kept_state = ui.data(|d| d.get_temp::<Settings>(memory));
    let reopened = kept_state.as_ref().is_none_or(|kept| kept.seen + 1 < now);
    let mut state = kept_state.unwrap_or_else(|| Settings {
        amount: Variation::default(),
        draw: 0,
        rank: at_cursor,
        original: false,
        seen: now,
        learned: Arc::new(Learned::default()),
    });
    // Rouvert : le texte où se trouve le curseur, et le morceau tel qu'il
    // est devenu.
    if reopened {
        state.rank = at_cursor;
        state.original = false;
        state.learned = Arc::new((host.learn)());
    }
    state.seen = now;

    let sections = pattern_sections(host.text);
    // Un module « Phrases » n'a de texte que dans ses phrases ; un motif peut
    // n'avoir rien d'écrit avant sa première section.
    let bare = phrases || host.text[sections.common.clone()].trim().is_empty();
    let lowest = usize::from(bare).min(sections.blocks.len());
    state.rank = state.rank.clamp(lowest, sections.blocks.len());
    if sections.blocks.len() > lowest {
        ui.horizontal_wrapped(|ui| {
            ui.label(small("De")).on_hover_text(match phrases {
                true => "La phrase à varier.",
                false => "Le texte à varier : celui d'une section, ou ce qui précède la première.",
            });
            let names = sections.blocks.iter().map(|block| block.names.join(", "));
            let names = std::iter::once("Avant les sections".to_owned()).chain(names);
            for (rank, name) in names.enumerate().skip(lowest) {
                if ui
                    .selectable_label(state.rank == rank, small(&name))
                    .clicked()
                {
                    state.rank = rank;
                }
            }
        });
    }

    let source = source(host, state.rank);
    let original = &host.text[source.body.clone()];
    let place = Place::of(host.form, source.section.as_deref());
    let key = host.form.harmony.key();
    let voice = match host.kind {
        ModuleKind::Percussion => Voice::Drums,
        _ => likely_voice(host.name, host.instrument),
    };
    let heard_as = |text: &str| Heard {
        text: text.trim().to_owned(),
        voice,
        place,
        phrase: source.phrase.clone(),
    };
    // Des percussions : le module le dit ; une phrase, la façon dont elle se
    // lit.
    let written = unfolded(
        ui,
        memory.with("original"),
        &heard_as(original),
        host.kind,
        host.form,
    );
    let drums = match host.kind {
        ModuleKind::Percussion => true,
        ModuleKind::Phrases => written.as_ref().as_ref().is_ok_and(|(_, drums)| *drums),
        _ => false,
    };

    let settings = settings(drums);
    let amount = &mut state.amount;
    let values = [&mut amount.ornaments, &mut amount.rhythm, &mut amount.notes];
    ui.add_space(4.0);
    ui.columns(settings.len(), |columns| {
        for ((column, value), (param, hint)) in columns.iter_mut().zip(values).zip(&settings) {
            column.vertical_centered(|ui| {
                crate::knob::knob(ui, param, value, None, host.accent, 1.0);
                ui.label(small(param.label)).on_hover_text(*hint);
            });
        }
    });
    ui.add_space(4.0);

    let seed = host
        .seed
        .wrapping_mul(1_000_003)
        .wrapping_add(state.rank as u64)
        .wrapping_mul(1_000_003)
        .wrapping_add(state.draw);
    let varied = vary(original, drums, state.amount, seed, key, &state.learned);
    let listening = host.listening == Some(true);
    // Ce qui est montré et entendu : la variation, ou le texte d'origine.
    let shown = match (&varied, state.original) {
        (Ok(varied), false) => Some(heard_as(varied)),
        (Ok(_), true) => Some(heard_as(original)),
        (Err(_), _) => None,
    };
    match (&shown, &varied) {
        (Some(heard), _) => {
            match &*unfolded(ui, memory.with("unfolded"), heard, host.kind, host.form) {
                Ok((pattern, drums)) => {
                    let name = match state.original {
                        true => format!("{} (origine)", source.label),
                        false => source.label.clone(),
                    };
                    let summary = crate::phrase::summary(&name, pattern, *drums);
                    ui.label(small(&summary).weak());
                    let playhead = host.playhead.filter(|_| listening);
                    crate::phrase::grid(ui, pattern, *drums, WIDTH, 1.0, host.accent, playhead);
                }
                Err(error) => {
                    ui.label(small(&error.message).color(ui.visuals().warn_fg_color));
                }
            }
            egui::ScrollArea::vertical()
                .id_salt(memory.with("text"))
                .max_height(TEXT_HEIGHT)
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    // Un menu étire ses lignes sur sa largeur : pas ce texte.
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.label(RichText::new(&heard.text).monospace());
                    });
                });
        }
        (None, Err(error)) => {
            ui.label(small(&refusal(error)).color(ui.visuals().warn_fg_color));
        }
        (None, Ok(_)) => {}
    }
    ui.add_space(4.0);

    let mut action = None;
    let mut toggled = false;
    let ready = varied.is_ok();
    ui.horizontal(|ui| {
        let back = ui.add_enabled(state.draw > 0, egui::Button::new("◀"));
        if back.on_hover_text("Revenir au tirage d'avant.").clicked() {
            state.draw -= 1;
            state.original = false;
        }
        let again = ui.add_enabled(ready, egui::Button::new("Autre tirage"));
        let hint = "Tirer une autre variation, avec les mêmes réglages.";
        if again.on_hover_text(hint).clicked() {
            state.draw += 1;
            state.original = false;
        }
        if host.listening.is_some() {
            let (label, hint) = match listening {
                true => ("■ Arrêter", "Arrêter l'écoute."),
                false => (
                    "▶ Écouter",
                    "Faire entendre la variation seule, en boucle, sans rien changer au \
                     morceau. Elle suit les réglages et les tirages.",
                ),
            };
            let listen = ui.add_enabled(ready || listening, egui::Button::new(label));
            toggled = listen.on_hover_text(hint).clicked();
        }
        let compare = ui.add_enabled(ready, egui::SelectableLabel::new(state.original, "Origine"));
        let hint = "Voir et entendre le texte d'origine, pour le comparer à sa variation.";
        if compare.on_hover_text(hint).clicked() {
            state.original = !state.original;
        }
    });
    if let Ok(varied) = &varied {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let replace = ui.button("Remplacer").on_hover_text(
                    "Écrire la variation à la place du texte (Annuler le rend). Elle se \
                     retouche ensuite comme n'importe quel texte.",
                );
                if replace.clicked() {
                    let (before, after) = (
                        &host.text[..source.body.start],
                        &host.text[source.body.end..],
                    );
                    action = Some(Action::Keep(format!("{before}{varied}{after}")));
                    ui.close_menu();
                }
                match &source.phrase {
                    Some(name) => {
                        let here = sections.blocks.iter().flat_map(|block| &block.names);
                        let taken: Vec<&str> = here
                            .map(String::as_str)
                            .chain(host.form.phrases.names())
                            .collect();
                        let fresh = free_name(name, &taken);
                        let add = ui.button("Nouvelle phrase").on_hover_text(format!(
                            "Écrire la variation à la suite, sous le nom « {fresh} » : la \
                             phrase « {name} » reste, et un motif appelle l'autre par \
                             ${fresh}."
                        ));
                        if add.clicked() {
                            let text = added(host.text, source.body.clone(), &fresh, varied);
                            action = Some(Action::Keep(text));
                            ui.close_menu();
                        }
                    }
                    None => {
                        let both = followed(original, varied, drums, key);
                        let follow = ui
                            .add_enabled(both.is_some(), egui::Button::new("À la suite"))
                            .on_hover_text(
                                "Garder le texte et sa variation : ils jouent à tour de \
                                 rôle, le texte d'abord (Annuler le rend).",
                            );
                        if let (true, Some(both)) = (follow.clicked(), both) {
                            action = Some(Action::Keep(kept(host.text, state.rank, &both)));
                            ui.close_menu();
                        }
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(small("Garder").weak());
                });
            });
        });
    }

    // L'écoute suit ce qui est montré ; pendant qu'un potentiomètre tourne,
    // elle attend qu'il soit lâché.
    let sent = memory.with("sent");
    let turning = ui.input(|i| i.pointer.any_down());
    let stale = ui.data(|d| d.get_temp::<Heard>(sent)) != shown;
    if action.is_none() {
        action = match (toggled, listening, &shown) {
            (true, true, _) | (false, true, None) => Some(Action::Stop),
            (true, false, Some(heard)) => Some(Action::Listen(heard.clone())),
            (false, true, Some(heard)) if stale && !turning => Some(Action::Listen(heard.clone())),
            _ => None,
        };
    }
    if let Some(Action::Listen(heard)) = &action {
        ui.data_mut(|d| d.insert_temp(sent, heard.clone()));
    }
    ui.data_mut(|d| d.insert_temp(memory, state));
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_phrase_takes_a_free_name() {
        assert_eq!(free_name("theme", &["theme"]), "theme2");
        assert_eq!(free_name("theme", &["theme", "theme2", "theme3"]), "theme4");
        // La variation d'une variation prend le rang suivant.
        assert_eq!(free_name("theme2", &["theme", "theme2"]), "theme3");
        assert_eq!(free_name("7", &["7"]), "72");
    }

    #[test]
    fn a_new_phrase_is_written_after_its_model_and_laid_out_like_it() {
        let place = |text: &str, name: &str| {
            let sections = pattern_sections(text);
            let named = |block: &&ear_patch::SectionBlock| block.names[0] == name;
            sections.blocks.iter().find(named).unwrap().body.clone()
        };
        // La dernière phrase, sans fin de ligne.
        let text = "theme: c4 e4";
        let body = place(text, "theme");
        assert_eq!(
            added(text, body, "theme2", " c4 [e4 f4]"),
            "theme: c4 e4\ntheme2: c4 [e4 f4]"
        );
        // Entre deux phrases, séparées par une ligne vide.
        let text = "theme:\n  c4 e4\n\nbasse: c2 ~\n";
        let body = place(text, "theme");
        let varied = "\n  c4 [e4 f4]\n\n";
        let after = added(text, body, "theme2", varied);
        assert_eq!(
            after,
            "theme:\n  c4 e4\n\ntheme2:\n  c4 [e4 f4]\n\nbasse: c2 ~\n"
        );
        ear_patch::read_phrases(&after).unwrap();
        assert_eq!(
            ear_patch::phrase_names(&after),
            ["theme", "theme2", "basse"]
        );
    }
}
