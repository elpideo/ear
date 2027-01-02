//! « Proposer » : un texte tiré pour un module « Motif » ou « Percussions »,
//! d'après quatre réglages (voir [`ear_patch::generate`]). Le panneau montre
//! ses notes et son texte, en tire un autre à la demande et le fait entendre
//! seul, sans toucher au morceau ; « Garder » l'écrit dans le module, à la
//! place du texte de la section choisie.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use ear_patch::{
    Form, ModuleKind, Param, Pattern, Place, ProgramError, Scale, Taste, Voice, generate,
    pattern_sections, proposal_pattern,
};
use egui::{Align, Color32, Layout, RichText, Ui};

/// Largeur du panneau.
const WIDTH: f32 = 300.0;
/// Hauteur que le texte proposé ne dépasse pas : au-delà, il défile.
const TEXT_HEIGHT: f32 = 110.0;

pub(crate) const fn setting(id: &'static str, label: &'static str, default: f32) -> Param {
    Param {
        id,
        label,
        min: 0.0,
        max: 1.0,
        default,
        unit: "",
        scale: Scale::Linear,
        choices: &[],
        integer: false,
        structural: false,
    }
}

const DENSITY: Param = setting("density", "Densité", 0.5);
const RANGE: Param = setting("range", "Ambitus", 0.5);
/// Le même réglage, pour la batterie.
const DRUMS: Param = setting("range", "Instruments", 0.5);
const MOTION: Param = setting("motion", "Mouvement", 0.5);
const SURPRISE: Param = setting("surprise", "Surprise", 0.3);

/// Ce que le panneau d'un module retient, le temps de la session.
#[derive(Clone, Debug, PartialEq)]
struct Settings {
    voice: Voice,
    taste: Taste,
    /// Rang du tirage : chacun donne un autre texte.
    draw: u64,
    /// Rang du texte à remplacer (voir [`ear_patch::motif_section_at`]).
    rank: usize,
    /// Dernière image où le panneau était ouvert.
    seen: u64,
}

/// Texte à faire entendre : ce qu'il joue, et où dans le morceau.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Heard {
    pub text: String,
    pub voice: Voice,
    pub place: Place,
    /// Phrase d'un module « Phrases » dont c'est une autre écriture : le
    /// texte s'écoute alors comme cette phrase.
    pub phrase: Option<String>,
}

/// Ce que demande un geste dans le panneau.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    /// Écrire ce texte dans le module : le sien, la proposition à sa place.
    Keep(String),
    /// Faire entendre la proposition, ou celle qui la remplace.
    Listen(Heard),
    /// Arrêter l'écoute.
    Stop,
}

/// Le module pour lequel on propose.
pub(crate) struct Host<'a> {
    pub kind: ModuleKind,
    /// De quoi tirer autre chose pour chaque module.
    pub seed: u64,
    /// Nom du module, et instrument de General MIDI branché sur lui : de
    /// quoi deviner ce qu'il joue.
    pub name: &'a str,
    pub instrument: Option<usize>,
    /// Son texte, tel qu'il est affiché, et le curseur (en octets).
    pub text: &'a str,
    pub cursor: Option<usize>,
    pub form: &'a Form,
    /// L'hôte sait faire entendre une proposition ; `Some(true)` : celle de
    /// ce module est à l'écoute.
    pub listening: Option<bool>,
    /// Où en est cette écoute, en temps.
    pub playhead: Option<f64>,
    pub accent: Color32,
}

/// Voix qu'un motif joue sans doute, d'après son nom et son instrument.
pub(crate) fn likely_voice(name: &str, instrument: Option<usize>) -> Voice {
    let name = name.to_lowercase();
    let named = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if named(&["bass"]) {
        Voice::Bass
    } else if named(&["accord", "chord", "nappe", "pad"]) {
        Voice::Chords
    } else if named(&["arp"]) {
        Voice::Arpeggio
    } else if named(&[
        "mélodie", "melod", "thème", "theme", "chant", "solo", "lead",
    ]) {
        Voice::Melody
    } else {
        // Les familles de General MIDI : basses, ensembles et nappes.
        match instrument {
            Some(32..=39) => Voice::Bass,
            Some(48..=54 | 88..=95) => Voice::Chords,
            _ => Voice::Melody,
        }
    }
}

/// Le texte `text` d'un module, celui de rang `rank` (une section, ou ce qui
/// précède la première) remplacé par `proposal`. Le reste ne bouge pas.
pub(crate) fn kept(text: &str, rank: usize, proposal: &str) -> String {
    let sections = pattern_sections(text);
    let block = rank.checked_sub(1).and_then(|at| sections.blocks.get(at));
    let body = block.map_or(sections.common.clone(), |block| block.body.clone());
    let old = &text[body.clone()];
    // Les blancs qui entouraient l'ancien texte restent : une ligne vide
    // entre deux sections, un texte écrit à la suite de son en-tête.
    let lead = &old[..old.len() - old.trim_start().len()];
    let tail = &old[old.trim_end().len().max(lead.len())..];
    let lead = match block {
        None => "",
        Some(_) if proposal.contains('\n') || lead.contains('\n') => "\n",
        Some(_) => " ",
    };
    let tail = match (tail.is_empty(), body.end == text.len()) {
        (true, false) => "\n",
        _ => tail,
    };
    let (before, after) = (&text[..body.start], &text[body.end..]);
    format!("{before}{lead}{proposal}{tail}{after}")
}

/// Rang, dans `text`, du texte de la section `section` : celui du bloc qui
/// la nomme. Sans section, ce qui précède la première (tout le texte, s'il
/// n'en a pas).
fn section_rank(text: &str, section: Option<&str>) -> Option<usize> {
    let Some(section) = section else {
        return Some(0);
    };
    let named = |block: &ear_patch::SectionBlock| block.names.iter().any(|name| name == section);
    let blocks = pattern_sections(text).blocks;
    blocks.iter().position(named).map(|at| at + 1)
}

/// Dans le texte `text` d'un module « Motif », « Percussions » ou
/// « Phrases », ce que joue la section (ou ce qu'écrit la phrase)
/// `section`, sans sa ligne `nom:` ; sans section, ce qui précède la
/// première. `None` : le texte n'a pas cette section.
pub fn section_text<'a>(text: &'a str, section: Option<&str>) -> Option<&'a str> {
    let rank = section_rank(text, section)?;
    let sections = pattern_sections(text);
    let block = rank.checked_sub(1).and_then(|at| sections.blocks.get(at));
    let body = block.map_or(sections.common.clone(), |block| block.body.clone());
    Some(&text[body])
}

/// Le texte `text` d'un module, `proposal` à la place de ce que joue la
/// section `section` (voir [`section_text`]). Une section que le texte n'a
/// pas encore est ajoutée à la fin, sous son nom. Le reste ne bouge pas.
pub fn section_written(text: &str, section: Option<&str>, proposal: &str) -> String {
    if let Some(rank) = section_rank(text, section) {
        return kept(text, rank, proposal);
    }
    let name = section.unwrap_or_default();
    let before = text.trim_end();
    let gap = if before.is_empty() { "" } else { "\n" };
    let lead = if proposal.contains('\n') { "\n" } else { " " };
    format!("{before}{gap}{name}:{lead}{proposal}")
}

/// Nom du texte de rang `rank`, et section du morceau qui le joue : la
/// première de ses sections que la forme connaît.
pub(crate) fn target(text: &str, rank: usize, form: &Form) -> (String, Option<String>) {
    let sections = pattern_sections(text);
    let block = rank.checked_sub(1).and_then(|at| sections.blocks.get(at));
    let Some(block) = block else {
        let name = match sections.blocks.is_empty() {
            true => "Tout le texte",
            false => "Avant les sections",
        };
        return (name.to_owned(), None);
    };
    let known = |name: &&String| form.parts.iter().any(|part| part.name == **name);
    (
        block.names.join(", "),
        block.names.iter().find(known).cloned(),
    )
}

/// Proposition déroulée, ou ce qui l'en empêche.
type Unfolded = Arc<Result<Pattern, ProgramError>>;

/// Déroule la proposition ; le résultat est gardé tant que ni elle, ni les
/// accords, ni la mesure ne changent.
fn unfolded(ui: &Ui, memory: egui::Id, heard: &Heard, kind: ModuleKind, form: &Form) -> Unfolded {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    heard.text.hash(&mut hasher);
    heard.place.start.to_bits().hash(&mut hasher);
    heard.place.bars.hash(&mut hasher);
    form.harmony.hash(&mut hasher);
    form.bar().to_bits().hash(&mut hasher);
    let key = hasher.finish();
    let kept = ui.data(|d| d.get_temp::<(u64, Unfolded)>(memory));
    if let Some((_, kept)) = kept.filter(|(kept, _)| *kept == key) {
        return kept;
    }
    let fresh = Arc::new(proposal_pattern(kind, &heard.text, form, heard.place));
    ui.data_mut(|d| d.insert_temp(memory, (key, fresh.clone())));
    fresh
}

fn voice_hint(voice: Voice) -> &'static str {
    match voice {
        Voice::Bass => "Une ligne grave, sur la fondamentale et la quinte de chaque accord.",
        Voice::Chords => "Les accords de la grille, tenus ou plaqués en rythme.",
        Voice::Arpeggio => "Les notes de chaque accord, égrenées une à une.",
        Voice::Melody => "Une mélodie dans la tonalité, qui s'appuie sur les accords.",
        Voice::Drums => "Un rythme de batterie.",
    }
}

/// Les quatre réglages, avec ce que chacun change pour `voice`.
fn settings(voice: Voice) -> [(Param, &'static str); 4] {
    match voice {
        Voice::Drums => [
            (DENSITY, "Peu de coups, ou beaucoup."),
            (
                DRUMS,
                "De la grosse caisse et de la caisse claire seules à la batterie \
                 entière : charleston, percussions, toms, cymbale.",
            ),
            (
                MOTION,
                "Un jeu droit, ou plus délié : notes fantômes, charleston ouverte.",
            ),
            (
                SURPRISE,
                "Contretemps, mesures qui diffèrent d'une fois sur l'autre.",
            ),
        ],
        _ => [
            (
                DENSITY,
                "Peu de notes, ou beaucoup : de quelques-unes par mesure à des doubles \
                 croches.",
            ),
            (
                RANGE,
                "Des notes resserrées, ou étalées sur une plus grande étendue.",
            ),
            (
                MOTION,
                "Des notes tenues et voisines, ou détachées et qui sautent.",
            ),
            (
                SURPRISE,
                "Contretemps, notes inattendues, mesures qui diffèrent, hasard gardé \
                 dans le texte (« ? »).",
            ),
        ],
    }
}

/// Le panneau, dans le menu du bouton « Proposer » du module. `memory` : où
/// il retient ses réglages. Renvoie le geste fait.
pub(crate) fn panel(ui: &mut Ui, memory: egui::Id, host: &Host) -> Option<Action> {
    // Un menu efface le cadre de ses boutons : ceux du panneau gardent
    // l'allure de ceux de l'application.
    ui.set_style(ui.ctx().style());
    ui.set_width(WIDTH);
    let small = |text: &str| RichText::new(text).small();
    let voices = Voice::of(host.kind);
    let now = ui.ctx().cumulative_pass_nr();
    let at_cursor = ear_patch::motif_section_at(host.text, host.cursor.unwrap_or(0));
    let mut state = ui
        .data(|d| d.get_temp::<Settings>(memory))
        .unwrap_or_else(|| Settings {
            voice: match voices.as_slice() {
                [only] => *only,
                _ => likely_voice(host.name, host.instrument),
            },
            taste: Taste::default(),
            draw: 0,
            rank: at_cursor,
            seen: now,
        });
    // Rouvert : la section où se trouve le curseur.
    if state.seen + 1 < now {
        state.rank = at_cursor;
    }
    state.seen = now;
    if !voices.contains(&state.voice) {
        state.voice = voices.first().copied()?;
    }

    if voices.len() > 1 {
        ui.horizontal(|ui| {
            for voice in &voices {
                let chosen = ui.selectable_label(state.voice == *voice, voice.label());
                if chosen.on_hover_text(voice_hint(*voice)).clicked() {
                    state.voice = *voice;
                }
            }
        });
    }
    let sections = pattern_sections(host.text);
    state.rank = state.rank.min(sections.blocks.len());
    if !sections.blocks.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(small("Pour")).on_hover_text(
                "Le texte que la proposition remplacera : celui d'une section, ou ce \
                 qui précède la première.",
            );
            let names = sections.blocks.iter().map(|block| block.names.join(", "));
            let names = std::iter::once("Avant les sections".to_owned()).chain(names);
            for (rank, name) in names.enumerate() {
                if ui
                    .selectable_label(state.rank == rank, small(&name))
                    .clicked()
                {
                    state.rank = rank;
                }
            }
        });
    }

    let taste = &mut state.taste;
    let values = [
        &mut taste.density,
        &mut taste.range,
        &mut taste.motion,
        &mut taste.surprise,
    ];
    ui.add_space(4.0);
    ui.columns(4, |columns| {
        let settings = settings(state.voice);
        for ((column, value), (param, hint)) in columns.iter_mut().zip(values).zip(&settings) {
            column.vertical_centered(|ui| {
                crate::knob::knob(ui, param, value, None, host.accent, 1.0);
                ui.label(small(param.label)).on_hover_text(*hint);
            });
        }
    });
    ui.add_space(4.0);

    let (name, section) = target(host.text, state.rank, host.form);
    let place = Place::of(host.form, section.as_deref());
    let seed = host.seed.wrapping_mul(1_000_003).wrapping_add(state.draw);
    let heard = Heard {
        text: generate(state.voice, state.taste, seed, host.form, place),
        voice: state.voice,
        place,
        phrase: None,
    };
    let listening = host.listening == Some(true);
    let drums = host.kind == ModuleKind::Percussion;
    match &*unfolded(ui, memory.with("unfolded"), &heard, host.kind, host.form) {
        Ok(pattern) => {
            let summary = crate::phrase::summary(&name, pattern, drums);
            ui.label(small(&summary).weak());
            let playhead = host.playhead.filter(|_| listening);
            crate::phrase::grid(ui, pattern, drums, WIDTH, 1.0, host.accent, playhead);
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
    ui.add_space(4.0);

    let mut action = None;
    let mut toggled = false;
    ui.horizontal(|ui| {
        let back = ui.add_enabled(state.draw > 0, egui::Button::new("◀"));
        if back.on_hover_text("Revenir au tirage d'avant.").clicked() {
            state.draw -= 1;
        }
        let again = ui.button("Autre tirage");
        let hint = "Tirer un autre texte, avec les mêmes réglages.";
        if again.on_hover_text(hint).clicked() {
            state.draw += 1;
        }
        if host.listening.is_some() {
            let (label, hint) = match listening {
                true => ("■ Arrêter", "Arrêter l'écoute."),
                false => (
                    "▶ Écouter",
                    "Faire entendre la proposition seule, en boucle, sans rien changer \
                     au morceau : avec l'instrument branché sur le module ou, à défaut, \
                     un instrument de General MIDI. Elle suit les réglages et les tirages.",
                ),
            };
            toggled = ui.button(label).on_hover_text(hint).clicked();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let keep = ui.button("Garder").on_hover_text(
                "Écrire ce texte dans le module, à la place de l'ancien (Annuler le \
                 rend). Il se retouche ensuite comme n'importe quel texte.",
            );
            if keep.clicked() {
                action = Some(Action::Keep(kept(host.text, state.rank, &heard.text)));
                ui.close_menu();
            }
        });
    });

    // L'écoute suit la proposition ; pendant qu'un potentiomètre tourne, elle
    // attend qu'il soit lâché.
    let sent = memory.with("sent");
    let turning = ui.input(|i| i.pointer.any_down());
    let stale = ui.data(|d| d.get_temp::<Heard>(sent)).as_ref() != Some(&heard);
    if action.is_none() {
        action = match (toggled, listening) {
            (true, true) => Some(Action::Stop),
            (true, false) => Some(Action::Listen(heard.clone())),
            (false, true) if stale && !turning => Some(Action::Listen(heard.clone())),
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
    fn a_section_is_read_and_written_by_its_name() {
        let text = "c2 ~\nA, B: c3 e3\nfin:\ng3 ~\n";
        assert_eq!(section_text(text, None), Some("c2 ~\n"));
        assert_eq!(section_text(text, Some("B")), Some(" c3 e3\n"));
        assert_eq!(section_text(text, Some("fin")), Some("\ng3 ~\n"));
        assert_eq!(section_text(text, Some("pont")), None);
        assert_eq!(section_text("c3 e3", None), Some("c3 e3"));
        assert_eq!(
            section_written(text, Some("fin"), "°1 °5"),
            "c2 ~\nA, B: c3 e3\nfin:\n°1 °5\n"
        );
        assert_eq!(
            section_written(text, None, "°1"),
            "°1\nA, B: c3 e3\nfin:\ng3 ~\n"
        );
        // Une section que le texte n'a pas s'ajoute à la fin.
        assert_eq!(
            section_written(text, Some("pont"), "°1 °5"),
            "c2 ~\nA, B: c3 e3\nfin:\ng3 ~\npont: °1 °5"
        );
        assert_eq!(
            section_written("", Some("A"), "<\n°1\n°5\n>"),
            "A:\n<\n°1\n°5\n>"
        );
        assert_eq!(section_written("c3", None, "°1"), "°1");
    }

    #[test]
    fn the_name_and_the_instrument_say_what_a_motif_plays() {
        assert_eq!(likely_voice("Basse", None), Voice::Bass);
        assert_eq!(likely_voice("Bass synth", Some(0)), Voice::Bass);
        assert_eq!(likely_voice("Accords", Some(33)), Voice::Chords);
        assert_eq!(likely_voice("Arpège", None), Voice::Arpeggio);
        assert_eq!(likely_voice("Thème", Some(33)), Voice::Melody);
        // Sans nom parlant : la famille de l'instrument.
        assert_eq!(likely_voice("Motif", Some(33)), Voice::Bass);
        assert_eq!(likely_voice("Motif", Some(48)), Voice::Chords);
        assert_eq!(likely_voice("Motif", Some(89)), Voice::Chords);
        assert_eq!(likely_voice("Motif", Some(73)), Voice::Melody);
        assert_eq!(likely_voice("Motif", None), Voice::Melody);
    }

    #[test]
    fn a_kept_proposal_takes_the_place_of_one_text() {
        // Sans section : tout le texte.
        assert_eq!(kept("c3 e3 g3", 0, "°1 °5"), "°1 °5");
        assert_eq!(kept("", 0, "bd sd,\nhh*8"), "bd sd,\nhh*8");
        // Une section : son texte seul, les autres restent.
        let text = "c2 ~\nA: c3 e3\n\nB:\n  g3 a3\n  b3 c4\n";
        assert_eq!(
            kept(text, 1, "°1 °5"),
            "c2 ~\nA: °1 °5\n\nB:\n  g3 a3\n  b3 c4\n"
        );
        assert_eq!(kept(text, 2, "°1 °5"), "c2 ~\nA: c3 e3\n\nB:\n°1 °5\n");
        assert_eq!(
            kept(text, 0, "°1 °5"),
            "°1 °5\nA: c3 e3\n\nB:\n  g3 a3\n  b3 c4\n"
        );
        // Sur plusieurs lignes, il passe sous son en-tête.
        assert_eq!(
            kept(text, 1, "<\n°1\n°5\n>"),
            "c2 ~\nA:\n<\n°1\n°5\n>\n\nB:\n  g3 a3\n  b3 c4\n"
        );
        // Une section vide, et rien avant la première.
        assert_eq!(kept("A:\nB: c3", 1, "°1"), "A:\n°1\nB: c3");
        assert_eq!(kept("A:", 1, "°1"), "A: °1");
        assert_eq!(kept("A: c3", 0, "°1"), "°1\nA: c3");
        // Un rang qui n'existe plus : ce qui précède la première section.
        assert_eq!(kept("c3", 4, "°1"), "°1");
        // Chaque texte gardé se relit, et ne change que sa section.
        for rank in 0..3 {
            let after = kept(text, rank, "°1 °5");
            ear_patch::parse_pattern(&after, 0).unwrap();
            let (before, after) = (pattern_sections(text), pattern_sections(&after));
            assert_eq!(before.blocks.len(), after.blocks.len());
        }
    }

    #[test]
    fn a_proposal_is_made_for_the_place_of_its_section() {
        let mut patch = ear_patch::Patch::new();
        patch.set_form("intro@2 A@8 B@4".to_owned()).unwrap();
        let form = patch.form();
        let text = "c2\nA, C: c3\npont, B: e3";
        assert_eq!(
            target(text, 1, &form),
            ("A, C".to_owned(), Some("A".to_owned()))
        );
        // La première de ses sections que la forme joue.
        assert_eq!(
            target(text, 2, &form),
            ("pont, B".to_owned(), Some("B".to_owned()))
        );
        assert_eq!(
            target(text, 0, &form),
            ("Avant les sections".to_owned(), None)
        );
        assert_eq!(
            target("c3 e3", 0, &form),
            ("Tout le texte".to_owned(), None)
        );
        assert_eq!(target("x: c3", 1, &form), ("x".to_owned(), None));
    }
}
