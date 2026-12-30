//! Écoute d'une phrase seule : un petit patch à part, qui la joue une fois
//! avec un instrument, sans rien changer au morceau.

use std::collections::BTreeMap;

use crate::form::is_name_char;
use crate::{ModuleKind, NodeId, Patch, Phrases, Place, PortRef, Voice};

/// Ce qui joue la phrase écoutée.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AuditionSound {
    /// Instrument de General MIDI, par son rang dans [`crate::INSTRUMENTS`].
    Instrument(usize),
    /// Batterie de General MIDI, par son rang dans [`crate::MIDI_KITS`] :
    /// celle qui joue déjà la phrase dans le morceau.
    Kit(usize),
    /// Module « Percussions », avec la boîte à rythmes de ce rang dans
    /// [`crate::DRUM_KITS`] : la phrase est écrite avec ses noms (`bd sd`).
    Percussion(usize),
    /// Le fichier d'une « Bande son », écoutée seule.
    File,
}

/// Batterie de General MIDI qui tient lieu de chaque boîte à rythmes du
/// module « Percussions », pour une phrase écrite en notes : ce module ne
/// joue que ses propres noms.
const KIT_OF_SET: [usize; 2] = [4, 3];

/// Patch qui joue une phrase seule.
#[derive(Clone, Debug, PartialEq)]
pub struct Audition {
    /// Les phrases du morceau, un motif qui appelle celle qu'on écoute, ce
    /// qui la joue, et une sortie.
    pub patch: Patch,
    /// Longueur de la phrase, en temps.
    pub length: f64,
    pub sound: AuditionSound,
    /// La phrase reprend sans fin ; sinon, elle est suivie d'un silence.
    pub looping: bool,
}

/// Noms des phrases que `text` appelle (`$nom`).
fn calls(text: &str) -> impl Iterator<Item = &str> {
    text.split('$').skip(1).filter_map(|rest| {
        let length = rest.find(|c| !is_name_char(c)).unwrap_or(rest.len());
        (length > 0).then(|| &rest[..length])
    })
}

/// Batterie de chaque phrase qu'un motif branché sur une « Batterie MIDI »
/// appelle, directement ou par une autre phrase.
fn kits(patch: &Patch, phrases: &Phrases) -> BTreeMap<String, usize> {
    fn seeds(level: &Patch, found: &mut Vec<(String, usize)>) {
        for cable in level.cables().iter().filter(|c| c.from.port == "pitch") {
            let (Some(from), Some(to)) = (level.node(cable.from.node), level.node(cable.to.node))
            else {
                continue;
            };
            if from.kind == ModuleKind::Pattern && to.kind == ModuleKind::DrumKit {
                let kit = to.param("kit").unwrap_or(0.0).max(0.0) as usize;
                found.extend(calls(from.program()).map(|name| (name.to_owned(), kit)));
            }
        }
        for inner in level.nodes().iter().filter_map(|node| node.inner()) {
            seeds(inner, found);
        }
    }
    let mut pending = Vec::new();
    seeds(patch, &mut pending);
    let mut kits = BTreeMap::new();
    while let Some((name, kit)) = pending.pop() {
        if kits.contains_key(&name) {
            continue;
        }
        if let Some(body) = phrases.get(&name) {
            pending.extend(calls(body).map(|called| (called.to_owned(), kit)));
        }
        kits.insert(name, kit);
    }
    kits
}

impl Patch {
    /// Patch qui joue seule la phrase `name` du morceau, en boucle ou une
    /// fois, avec le son de rang `sound` dans [`crate::PHRASE_SOUNDS`] : un
    /// instrument de General MIDI, ou une boîte à rythmes du module
    /// « Percussions ». Une phrase écrite pour ce module (`bd sd`) est
    /// toujours jouée par lui ; une phrase en notes qu'une batterie joue
    /// dans le morceau garde cette batterie, et une boîte à rythmes la joue
    /// par la batterie qui lui ressemble. Le tempo et la mesure sont ceux du
    /// morceau. `None` : le morceau n'a pas cette phrase, ou elle ne se lit
    /// pas.
    pub fn audition(&self, name: &str, sound: usize, looping: bool) -> Option<Audition> {
        self.phrase_audition(&self.phrases(), name, sound, looping)
    }

    /// Comme [`Patch::audition`], la phrase `name` ayant le texte `text` :
    /// ce que donnerait une autre écriture, avant qu'elle soit gardée.
    pub fn audition_as(
        &self,
        name: &str,
        text: &str,
        sound: usize,
        looping: bool,
    ) -> Option<Audition> {
        let phrases = self.phrases().replaced(name, text);
        self.phrase_audition(&phrases, name, sound, looping)
    }

    fn phrase_audition(
        &self,
        phrases: &Phrases,
        name: &str,
        sound: usize,
        looping: bool,
    ) -> Option<Audition> {
        let (pattern, percussion) = phrases
            .unfold(phrases.get(name)?, self.bar(), self.key())
            .ok()?;
        let set = sound.checked_sub(crate::INSTRUMENTS.len());
        let sound = match (kits(self, phrases).get(name), set) {
            _ if percussion => AuditionSound::Percussion(set.unwrap_or(0)),
            (Some(&kit), _) => AuditionSound::Kit(kit),
            (None, Some(set)) => AuditionSound::Kit(KIT_OF_SET.get(set).copied().unwrap_or(0)),
            (None, None) => AuditionSound::Instrument(sound),
        };

        let mut patch = Patch::new();
        patch.set_time_signature(self.time_signature());
        patch.set_key(self.key());
        patch.set_tempo(self.tempo());
        add_phrases(&mut patch, phrases)?;
        // Jouée une fois : une mesure de silence après la phrase, le temps de
        // l'arrêter avant qu'elle reprenne. Trop longue pour cela, elle joue
        // telle quelle.
        let bare = format!("${name}");
        let call = match looping {
            true => bare.clone(),
            false => format!("<${name} ~>"),
        };
        let output = patch.add_node(ModuleKind::Output, [600.0, 0.0]);
        let source = match sound {
            AuditionSound::Percussion(kit) => {
                let drums = patch.add_node(ModuleKind::Percussion, [300.0, 0.0]);
                patch.set_param(drums, "kit", kit as f32).ok()?;
                if patch.set_program(drums, call).is_err() {
                    patch.set_program(drums, bare).ok()?;
                }
                drums
            }
            // Une phrase n'est pas un fichier.
            AuditionSound::File => return None,
            AuditionSound::Kit(_) | AuditionSound::Instrument(_) => {
                let player = patch.add_node(ModuleKind::Pattern, [0.0, 200.0]);
                if patch.set_program(player, call).is_err() {
                    patch.set_program(player, bare).ok()?;
                }
                let voice = match sound {
                    AuditionSound::Kit(kit) => {
                        let voice = patch.add_node(ModuleKind::DrumKit, [300.0, 0.0]);
                        patch.set_param(voice, "kit", kit as f32).ok()?;
                        voice
                    }
                    AuditionSound::Instrument(program) => {
                        let voice = patch.add_node(ModuleKind::Instrument, [300.0, 0.0]);
                        patch.set_param(voice, "program", program as f32).ok()?;
                        voice
                    }
                    AuditionSound::Percussion(_) | AuditionSound::File => return None,
                };
                for port in ["pitch", "gate", "velocity"] {
                    let (from, to) = (PortRef::new(player, port), PortRef::new(voice, port));
                    patch.connect(from, to).ok()?;
                }
                voice
            }
        };
        for port in ["in", "right"] {
            let (from, to) = (PortRef::new(source, "out"), PortRef::new(output, port));
            patch.connect(from, to).ok()?;
        }
        Some(Audition {
            patch,
            length: pattern.length(),
            sound,
            looping,
        })
    }
}

/// Donne au patch d'écoute `patch` les phrases `phrases` du morceau, dans un
/// module « Phrases ».
fn add_phrases(patch: &mut Patch, phrases: &Phrases) -> Option<()> {
    let texts: Vec<String> = phrases
        .names()
        .filter_map(|name| Some(format!("{name}:\n{}\n", phrases.get(name)?)))
        .collect();
    let module = patch.add_node(ModuleKind::Phrases, [0.0, -200.0]);
    patch.set_program(module, texts.concat()).ok()
}

/// Réglages qu'un module garde pour lui à l'écoute : ceux qui disent quand
/// il joue, et non comment.
const TIMING: [&str; 3] = ["cued", "start", "grain"];

impl Patch {
    /// Patch qui joue seul, en boucle, le texte `text` proposé au module
    /// `node` du niveau `path` (un « Motif » ou des « Percussions »), sans
    /// rien changer au morceau : avec les réglages du module, sur les accords
    /// de `place`, repris depuis le début. Un motif est joué par
    /// l'instrument ou la batterie de General MIDI branché sur sa hauteur ;
    /// à défaut, par celui de `voice`. Les phrases qu'il appelle sont celles
    /// du morceau. `None` : pas de tel module, ou le texte ne se lit pas.
    pub fn proposal_audition(
        &self,
        path: &[NodeId],
        node: NodeId,
        text: &str,
        voice: Voice,
        place: Place,
    ) -> Option<Audition> {
        let level = self.subpatch(path)?;
        let module = level.node(node)?;
        let setting = |of: &crate::Node, id: &str| of.param(id).unwrap_or(0.0).max(0.0) as usize;
        let sound = match module.kind {
            ModuleKind::Percussion => AuditionSound::Percussion(setting(module, "kit")),
            ModuleKind::Pattern => {
                let cables = level.cables().iter();
                let heard = cables
                    .filter(|cable| cable.from.node == node && cable.from.port == "pitch")
                    .filter_map(|cable| level.node(cable.to.node))
                    .find_map(|player| match player.kind {
                        ModuleKind::Instrument => {
                            Some(AuditionSound::Instrument(setting(player, "program")))
                        }
                        ModuleKind::DrumKit => Some(AuditionSound::Kit(setting(player, "kit"))),
                        _ => None,
                    });
                heard.unwrap_or(AuditionSound::Instrument(voice.instrument()))
            }
            _ => return None,
        };

        let form = self.form();
        let mut patch = Patch::new();
        patch.set_time_signature(self.time_signature());
        patch.set_key(self.key());
        patch.set_tempo(self.tempo());
        // Des percussions ne lisent pas la grille : leur boucle est la leur.
        if module.kind == ModuleKind::Pattern {
            let chords = form.harmony.excerpt(place.start, place.bars);
            patch.set_chords(chords).ok()?;
        }
        let phrases = self.phrases();
        if text.contains('$') && !phrases.is_empty() {
            add_phrases(&mut patch, &phrases)?;
        }
        let player = patch.add_node(module.kind, [0.0, 0.0]);
        for param in module.kind.params() {
            if let Some(value) = module
                .param(param.id)
                .filter(|_| !TIMING.contains(&param.id))
            {
                patch.set_param(player, param.id, value).ok()?;
            }
        }
        patch.set_program(player, text.to_owned()).ok()?;
        let source = match sound {
            AuditionSound::Percussion(_) => player,
            AuditionSound::File => return None,
            AuditionSound::Kit(kit) => {
                let drums = patch.add_node(ModuleKind::DrumKit, [300.0, 0.0]);
                patch.set_param(drums, "kit", kit as f32).ok()?;
                drums
            }
            AuditionSound::Instrument(program) => {
                let instrument = patch.add_node(ModuleKind::Instrument, [300.0, 0.0]);
                patch
                    .set_param(instrument, "program", program as f32)
                    .ok()?;
                instrument
            }
        };
        if source != player {
            for port in ["pitch", "gate", "velocity"] {
                let (from, to) = (PortRef::new(player, port), PortRef::new(source, port));
                patch.connect(from, to).ok()?;
            }
        }
        let output = patch.add_node(ModuleKind::Output, [600.0, 0.0]);
        for port in ["in", "right"] {
            let (from, to) = (PortRef::new(source, "out"), PortRef::new(output, port));
            patch.connect(from, to).ok()?;
        }
        // Sa boucle : celle du texte, sur les accords qu'il suit.
        let length = patch.node(player)?.pattern_in(&patch.form()).length();
        Some(Audition {
            patch,
            length,
            sound,
            looping: true,
        })
    }
}

impl Patch {
    /// Patch qui joue la note `note` seule, au piano, le temps d'une
    /// mesure : de quoi entendre la hauteur sur laquelle on cale un son.
    pub fn note_audition(&self, note: u8) -> Option<Audition> {
        let mut patch = Patch::new();
        patch.set_time_signature(self.time_signature());
        patch.set_key(self.key());
        patch.set_tempo(self.tempo());
        let player = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        let name = crate::pattern::note_name(note);
        patch.set_program(player, format!("<{name} ~>")).ok()?;
        let piano = patch.add_node(ModuleKind::Instrument, [300.0, 0.0]);
        let output = patch.add_node(ModuleKind::Output, [600.0, 0.0]);
        for port in ["pitch", "gate", "velocity"] {
            let (from, to) = (PortRef::new(player, port), PortRef::new(piano, port));
            patch.connect(from, to).ok()?;
        }
        for port in ["in", "right"] {
            let (from, to) = (PortRef::new(piano, "out"), PortRef::new(output, port));
            patch.connect(from, to).ok()?;
        }
        Some(Audition {
            length: self.bar(),
            patch,
            sound: AuditionSound::Instrument(0),
            looping: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> (Patch, crate::NodeId) {
        let mut patch = Patch::new();
        patch.set_tempo(90.0);
        let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
        let text = "theme: <[c4 e4] [g4 c5]>\nrefrain: $theme $theme+12\n\
                    caisse: 36 ~ 38 ~\nbreak: $caisse\nrythme: bd sd";
        patch.set_program(phrases, text.to_owned()).unwrap();
        (patch, phrases)
    }

    #[test]
    fn a_phrase_is_played_alone_by_the_chosen_instrument() {
        let (patch, _) = song();
        let audition = patch.audition("theme", 40, false).unwrap();
        assert_eq!(audition.sound, AuditionSound::Instrument(40));
        // Deux mesures de quatre temps, au tempo du morceau.
        assert_eq!(audition.length, 8.0);
        assert_eq!(audition.patch.tempo(), 90.0);
        let kinds: Vec<ModuleKind> = audition.patch.nodes().iter().map(|n| n.kind).collect();
        assert!(kinds.contains(&ModuleKind::Instrument) && kinds.contains(&ModuleKind::Output));
        let player = audition.patch.nodes().iter();
        let player = player.clone().find(|n| n.kind == ModuleKind::Pattern);
        let played = player.unwrap().pattern_in(&audition.patch.form());
        let notes: Vec<u8> = played.notes.iter().map(|n| n.note).collect();
        assert_eq!(notes, [60, 64, 67, 72]);
        // Les phrases qu'elle appelle viennent avec elle.
        let refrain = patch.audition("refrain", 0, false).unwrap();
        let player = refrain.patch.nodes().iter();
        let player = player.clone().find(|n| n.kind == ModuleKind::Pattern);
        let played = player.unwrap().pattern_in(&refrain.patch.form());
        assert_eq!(played.notes.len(), 8);
        assert!(patch.audition("absente", 0, false).is_none());
        // Une fois : suivie d'une mesure de silence. En boucle : telle quelle.
        let text = |audition: &Audition| {
            let player = audition.patch.nodes().iter();
            let player = player.clone().find(|n| n.kind == ModuleKind::Pattern);
            player.unwrap().program().to_owned()
        };
        assert_eq!(text(&audition), "<$theme ~>");
        let looped = patch.audition("theme", 40, true).unwrap();
        assert_eq!((text(&looped).as_str(), looped.looping), ("$theme", true));
    }

    #[test]
    fn a_proposal_is_played_alone_on_the_chords_of_its_place() {
        let mut patch = Patch::new();
        patch.set_tempo(96.0);
        patch.set_key("Am".parse().unwrap());
        patch.set_form("intro@2 A@4".to_owned()).unwrap();
        patch.set_chords("Am\nA: F G".to_owned()).unwrap();
        let bass = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        let written = patch.node(bass).unwrap().program().to_owned();
        patch.set_param(bass, "transpose", 12.0).unwrap();
        patch.set_param(bass, "cued", 1.0).unwrap();
        let place = Place::of(&patch.form(), Some("A"));
        assert_eq!((place.start, place.bars), (8.0, 4));

        // Rien de branché : l'instrument de la voix, et les réglages du
        // module, sauf celui qui lui ferait attendre un départ.
        let heard = patch.proposal_audition(&[], bass, "°1-12", Voice::Bass, place);
        let heard = heard.unwrap();
        assert_eq!(heard.sound, AuditionSound::Instrument(33));
        assert_eq!((heard.length, heard.looping), (16.0, true));
        assert_eq!(heard.patch.tempo(), 96.0);
        assert_eq!(heard.patch.chords_text(), "F G F G");
        let player = heard.patch.nodes().iter();
        let player = player.clone().find(|n| n.kind == ModuleKind::Pattern);
        let player = player.unwrap();
        assert_eq!(player.param("transpose"), Some(12.0));
        assert_eq!(player.param("cued"), Some(0.0));
        // La fondamentale de chaque accord de la section, depuis le début.
        let played = player.pattern_in(&heard.patch.form());
        let notes: Vec<u8> = played.notes.iter().map(|n| n.note).collect();
        assert_eq!(notes, [41, 43, 41, 43]);
        // Le morceau n'a pas changé.
        assert_eq!(patch.node(bass).unwrap().program(), written);

        // L'instrument branché sur le motif le joue ; une batterie aussi.
        let piano = patch.add_node(ModuleKind::Instrument, [300.0, 0.0]);
        patch.set_param(piano, "program", 24.0).unwrap();
        let (from, to) = (PortRef::new(bass, "pitch"), PortRef::new(piano, "pitch"));
        patch.connect(from.clone(), to.clone()).unwrap();
        let heard = patch.proposal_audition(&[], bass, "°", Voice::Chords, place);
        assert_eq!(heard.unwrap().sound, AuditionSound::Instrument(24));
        patch.disconnect(&from, &to);
        let kit = patch.add_node(ModuleKind::DrumKit, [300.0, 200.0]);
        patch.set_param(kit, "kit", 2.0).unwrap();
        patch.connect(from, PortRef::new(kit, "pitch")).unwrap();
        let heard = patch.proposal_audition(&[], bass, "36 38", Voice::Melody, place);
        assert_eq!(heard.unwrap().sound, AuditionSound::Kit(2));

        // Des percussions : leur module, avec sa boîte à rythmes.
        let drums = patch.add_node(ModuleKind::Percussion, [0.0, 400.0]);
        patch.set_param(drums, "kit", 1.0).unwrap();
        let heard = patch.proposal_audition(&[], drums, "bd sd", Voice::Drums, place);
        let heard = heard.unwrap();
        assert_eq!(heard.sound, AuditionSound::Percussion(1));
        let player = heard.patch.nodes().iter();
        let player = player.clone().find(|n| n.kind == ModuleKind::Percussion);
        assert_eq!(player.unwrap().param("kit"), Some(1.0));
        assert_eq!((heard.length, heard.patch.chords_text()), (4.0, ""));
        // Un texte illisible, ou un module qui ne joue pas de motif : rien.
        assert!(
            patch
                .proposal_audition(&[], bass, "[c3", Voice::Bass, place)
                .is_none()
        );
        assert!(
            patch
                .proposal_audition(&[], piano, "c3", Voice::Bass, place)
                .is_none()
        );
    }

    #[test]
    fn a_proposal_and_a_rewritten_phrase_are_heard_with_the_phrases_of_the_song() {
        let (mut patch, _) = song();
        let motif = patch.add_node(ModuleKind::Pattern, [0.0, 600.0]);
        let place = Place::of(&patch.form(), None);
        // Un texte qui appelle une phrase du morceau la joue.
        let heard = patch.proposal_audition(&[], motif, "$theme c5", Voice::Melody, place);
        let heard = heard.unwrap();
        let player = heard.patch.nodes().iter();
        let player = player.clone().find(|n| n.kind == ModuleKind::Pattern);
        let played = player.unwrap().pattern_in(&heard.patch.form());
        let theme = patch.phrases().get("theme").unwrap().to_owned();
        let own = crate::parse_pattern(&theme, 0).unwrap().notes.len();
        // Ses deux mesures, chacune suivie du do écrit à côté d'elle.
        assert_eq!(played.notes.len(), own + 2);

        // Une phrase récrite s'écoute sans être gardée : l'instrument et la
        // boucle sont ceux de son écoute ordinaire.
        let before = patch.audition("theme", 0, true).unwrap();
        let after = patch
            .audition_as("theme", "c4 d4 e4 f4 g4", 0, true)
            .unwrap();
        assert_eq!(after.sound, before.sound);
        let module = after.patch.nodes().iter();
        let module = module.clone().find(|n| n.kind == ModuleKind::Phrases);
        assert!(module.unwrap().program().contains("c4 d4 e4 f4 g4"));
        assert_eq!(patch.phrases().get("theme"), Some(theme.as_str()));
        assert!(patch.audition_as("theme", "[c4", 0, true).is_none());
    }

    #[test]
    fn a_phrases_module_saved_without_an_instrument_still_loads() {
        let (patch, phrases) = song();
        let mut saved: serde_json::Value = serde_json::from_str(&patch.to_json()).unwrap();
        let text = saved.to_string();
        assert!(text.contains("\"program\""), "{text}");
        // Le réglage retiré, comme dans un projet d'avant.
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    // Le texte du module porte le même nom : il reste.
                    if let Some(params) = map.get_mut("params").and_then(|p| p.as_object_mut()) {
                        params.remove("program");
                    }
                    map.values_mut().for_each(strip);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut saved);
        let loaded = Patch::from_json(&saved.to_string()).unwrap();
        assert_eq!(loaded.node(phrases).unwrap().param("program"), Some(0.0));
        assert_eq!(loaded, patch);
    }

    #[test]
    fn drums_are_played_by_what_plays_them_in_the_song() {
        let (mut patch, _) = song();
        // Écrite avec les noms des percussions : le module « Percussions ».
        let rhythm = patch.audition("rythme", 40, false).unwrap();
        assert_eq!(rhythm.sound, AuditionSound::Percussion(0));
        // La boîte à rythmes choisie, la seconde, la joue ; et des notes,
        // la batterie qui lui ressemble.
        let chosen = patch.audition("rythme", 129, false).unwrap();
        assert_eq!(chosen.sound, AuditionSound::Percussion(1));
        let drums = chosen.patch.nodes().iter();
        let drums = drums.clone().find(|n| n.kind == ModuleKind::Percussion);
        assert_eq!(drums.unwrap().param("kit"), Some(1.0));
        let numbers = patch.audition("caisse", 128, false).unwrap();
        assert_eq!(numbers.sound, AuditionSound::Kit(4));
        // Sans batterie dans le morceau, des numéros sont des notes.
        let notes = patch.audition("caisse", 40, false).unwrap();
        assert_eq!(notes.sound, AuditionSound::Instrument(40));
        // Appelée, même par une autre phrase, par un motif que joue une
        // batterie : cette batterie.
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 200.0]);
        let kit = patch.add_node(ModuleKind::DrumKit, [300.0, 200.0]);
        patch.set_program(pattern, "$break*2".to_owned()).unwrap();
        patch.set_param(kit, "kit", 2.0).unwrap();
        let (from, to) = (PortRef::new(pattern, "pitch"), PortRef::new(kit, "pitch"));
        patch.connect(from, to).unwrap();
        for name in ["break", "caisse"] {
            assert_eq!(
                patch.audition(name, 40, false).unwrap().sound,
                AuditionSound::Kit(2)
            );
        }
        assert_eq!(
            patch.audition("theme", 40, false).unwrap().sound,
            AuditionSound::Instrument(40)
        );
    }
}
