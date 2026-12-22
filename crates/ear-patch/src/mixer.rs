//! Le mixeur ne montre de ses entrées que celles qui servent : deux quand on
//! le pose, puis une de plus à mesure qu'on les branche.

use crate::module::{MIXER_SLOTS, PARAM_PORT_PREFIX};
use crate::{ModuleKind, NodeId, Patch};

/// Ce qu'un mixeur montre de ses entrées.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MixerFace {
    /// Entrées qui ont leur potentiomètre de niveau : les premières.
    pub knobs: usize,
    /// Entrées montrées : les mêmes, et une de plus, sans potentiomètre,
    /// quand toutes sont branchées.
    pub jacks: usize,
}

/// Identifiant de l'entrée de rang `slot`, compté de zéro.
fn input_id(slot: usize) -> String {
    format!("in{}", slot + 1)
}

/// Identifiant du niveau de l'entrée de rang `slot`.
fn level_id(slot: usize) -> String {
    format!("level{}", slot + 1)
}

/// Identifiant de la prise de ce niveau.
fn level_jack(slot: usize) -> String {
    format!("{PARAM_PORT_PREFIX}{}", level_id(slot))
}

/// Rang de l'entrée que désigne `port` : `prefix`, puis son numéro.
fn slot_of(port: &str, prefix: &str) -> Option<usize> {
    let number: usize = port.strip_prefix(prefix)?.parse().ok()?;
    number.checked_sub(1).filter(|slot| *slot < MIXER_SLOTS)
}

/// Rang de l'entrée dont `port` est la prise de niveau.
fn level_slot(port: &str) -> Option<usize> {
    slot_of(port.strip_prefix(PARAM_PORT_PREFIX)?, "level")
}

/// Ce qui arrive sur les entrées d'un mixeur.
struct Feeds {
    /// Du son arrive sur l'entrée.
    sound: [bool; MIXER_SLOTS],
    /// L'entrée sert : du son y arrive, ou son niveau est commandé par un
    /// câble ou par une macro.
    held: [bool; MIXER_SLOTS],
}

impl Feeds {
    /// Rangs des entrées qui servent, dans l'ordre.
    fn held(&self) -> impl Iterator<Item = usize> + '_ {
        (0..MIXER_SLOTS).filter(|&slot| self.held[slot])
    }
}

impl Patch {
    fn mixer_feeds(&self, id: NodeId) -> Feeds {
        let mut feeds = Feeds {
            sound: [false; MIXER_SLOTS],
            held: [false; MIXER_SLOTS],
        };
        for cable in self.cables.iter().filter(|cable| cable.to.node == id) {
            if let Some(slot) = slot_of(&cable.to.port, "in") {
                feeds.sound[slot] = true;
                feeds.held[slot] = true;
            } else if let Some(slot) = level_slot(&cable.to.port) {
                feeds.held[slot] = true;
            }
        }
        let driven = self.macros.iter().flatten();
        for target in driven.filter(|target| target.path.is_empty() && target.node == id) {
            if let Some(slot) = slot_of(&target.param, "level") {
                feeds.held[slot] = true;
            }
        }
        feeds
    }

    /// Ce que le mixeur `id` montre de ses entrées ; `None` pour un autre
    /// module. Il en garde toujours deux, et va jusqu'à la dernière qui
    /// sert.
    pub fn mixer_face(&self, id: NodeId) -> Option<MixerFace> {
        if self.node(id)?.kind != ModuleKind::Mixer {
            return None;
        }
        let feeds = self.mixer_feeds(id);
        let knobs = feeds.held().last().map_or(2, |last| (last + 1).max(2));
        let full = feeds.sound[..knobs].iter().all(|fed| *fed);
        let jacks = (knobs + usize::from(full)).min(MIXER_SLOTS);
        Some(MixerFace { knobs, jacks })
    }

    /// Place du mixeur `id` à l'écran, pour ranger un patch : une
    /// estimation, par excès, qui suit ses entrées. `None` pour un autre
    /// module.
    pub fn mixer_size(&self, id: NodeId) -> Option<[f32; 2]> {
        // Le module sans ses potentiomètres, un potentiomètre, puis la
        // barre de titre et une prise.
        const BODY: f32 = 190.0;
        const KNOB: f32 = 70.0;
        const BAR: f32 = 70.0;
        const JACK: f32 = 18.0;
        let face = self.mixer_face(id)?;
        // Le niveau général s'ajoute à ceux des entrées.
        let width = BODY + KNOB * (face.knobs + 1) as f32;
        let height = BAR + JACK * face.jacks as f32;
        Some([width, height.max(130.0)])
    }

    /// Nom de ce qui est branché sur l'entrée `slot` du mixeur `id` : celui
    /// du module d'où vient le son. `None` pour une entrée libre.
    pub fn mixer_input_name(&self, id: NodeId, slot: usize) -> Option<String> {
        let port = input_id(slot);
        let mut names: Vec<&str> = Vec::new();
        for cable in &self.cables {
            if cable.to.node != id || cable.to.port != port {
                continue;
            }
            if let Some(source) = self.node(cable.from.node)
                && !names.contains(&source.title())
            {
                names.push(source.title());
            }
        }
        (!names.is_empty()).then(|| names.join(" + "))
    }

    /// Range les mixeurs de ce niveau après un débranchement : une entrée
    /// qui ne sert plus disparaît, et les suivantes prennent sa place avec
    /// leurs câbles, leur niveau et leur macro. Renvoie `true` si quelque
    /// chose a bougé.
    ///
    /// Les macros ne suivent que dans le patch principal, qui seul les
    /// connaît.
    pub fn tidy_mixers(&mut self) -> bool {
        let mixers: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|node| node.kind == ModuleKind::Mixer)
            .map(|node| node.id)
            .collect();
        let mut moved = false;
        for id in mixers {
            let held: Vec<usize> = self.mixer_feeds(id).held().collect();
            if held.iter().enumerate().all(|(new, &old)| new == old) {
                continue;
            }
            moved = true;
            // Où va chaque entrée qui sert.
            let place = |slot: usize| held.iter().position(|&old| old == slot);
            for cable in self.cables.iter_mut().filter(|cable| cable.to.node == id) {
                if let Some(new) = slot_of(&cable.to.port, "in").and_then(place) {
                    cable.to.port = input_id(new);
                } else if let Some(new) = level_slot(&cable.to.port).and_then(place) {
                    cable.to.port = level_jack(new);
                }
            }
            let driven = self.macros.iter_mut().flatten();
            for target in driven.filter(|target| target.path.is_empty() && target.node == id) {
                if let Some(new) = slot_of(&target.param, "level").and_then(place) {
                    target.param = level_id(new);
                }
            }
            let Some(node) = self.nodes.iter_mut().find(|node| node.id == id) else {
                continue;
            };
            let levels: Vec<Option<f32>> = held
                .iter()
                .map(|&old| node.params.get(&level_id(old)).copied())
                .collect();
            for (slot, param) in ModuleKind::Mixer.params()[..MIXER_SLOTS].iter().enumerate() {
                // Une entrée libre retrouve son niveau d'origine.
                let level = levels.get(slot).copied().flatten();
                node.params
                    .insert(level_id(slot), level.unwrap_or(param.default));
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MacroTarget, PortRef};

    /// Un mixeur, et des oscillateurs à y brancher.
    fn bench(sources: usize) -> (Patch, NodeId, Vec<NodeId>) {
        let mut patch = Patch::new();
        let mixer = patch.add_node(ModuleKind::Mixer, [400.0, 0.0]);
        let sources = (0..sources)
            .map(|_| patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]))
            .collect();
        (patch, mixer, sources)
    }

    fn plug(patch: &mut Patch, from: NodeId, mixer: NodeId, port: &str) {
        patch
            .connect(PortRef::new(from, "out"), PortRef::new(mixer, port))
            .unwrap();
    }

    fn unplug(patch: &mut Patch, from: NodeId, mixer: NodeId, port: &str) {
        assert!(patch.disconnect(&PortRef::new(from, "out"), &PortRef::new(mixer, port)));
    }

    fn face(patch: &Patch, mixer: NodeId) -> (usize, usize) {
        let face = patch.mixer_face(mixer).unwrap();
        (face.knobs, face.jacks)
    }

    #[test]
    fn a_mixer_grows_as_its_inputs_are_plugged() {
        let (mut patch, mixer, sources) = bench(3);
        // Posé : deux entrées et leurs potentiomètres.
        assert_eq!(face(&patch, mixer), (2, 2));
        plug(&mut patch, sources[0], mixer, "in1");
        assert_eq!(face(&patch, mixer), (2, 2));
        // Toutes branchées : une entrée de plus, sans potentiomètre.
        plug(&mut patch, sources[1], mixer, "in2");
        assert_eq!(face(&patch, mixer), (2, 3));
        // Branchée, elle prend le sien, et une autre la suit.
        plug(&mut patch, sources[2], mixer, "in3");
        assert_eq!(face(&patch, mixer), (3, 4));
        assert_eq!(patch.mixer_face(sources[0]), None, "un autre module");
    }

    #[test]
    fn a_mixer_takes_the_room_of_its_inputs() {
        let (mut patch, mixer, sources) = bench(1);
        let fresh = patch.mixer_size(mixer).unwrap();
        for slot in 0..12 {
            plug(&mut patch, sources[0], mixer, &input_id(slot));
        }
        // Dix potentiomètres de plus en largeur, onze prises en hauteur.
        let grown = patch.mixer_size(mixer).unwrap();
        assert_eq!(grown[0] - fresh[0], 700.0);
        assert!(grown[1] > fresh[1] + 100.0);
        assert_eq!(patch.mixer_size(sources[0]), None, "un autre module");
        // Ranger le patch lui laisse cette place.
        let output = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(mixer, "out"), PortRef::new(output, "in"))
            .unwrap();
        patch.auto_layout();
        let x = |id: NodeId| patch.node(id).unwrap().position[0];
        assert!(x(output) - x(mixer) > grown[0]);
    }

    #[test]
    fn a_mixer_stops_growing_when_it_is_full() {
        let (mut patch, mixer, sources) = bench(1);
        for slot in 0..MIXER_SLOTS {
            plug(&mut patch, sources[0], mixer, &input_id(slot));
        }
        assert_eq!(face(&patch, mixer), (MIXER_SLOTS, MIXER_SLOTS));
    }

    #[test]
    fn an_unplugged_input_leaves_and_the_next_ones_take_its_place() {
        let (mut patch, mixer, sources) = bench(3);
        for (slot, &source) in sources.iter().enumerate() {
            plug(&mut patch, source, mixer, &input_id(slot));
            patch
                .set_param(mixer, &level_id(slot), 0.25 * (slot + 1) as f32)
                .unwrap();
        }
        patch
            .set_label(sources[2], Some("Basse".to_owned()))
            .unwrap();
        unplug(&mut patch, sources[1], mixer, "in2");
        assert!(patch.tidy_mixers());
        // La troisième entrée est devenue la deuxième, avec son niveau.
        assert_eq!(face(&patch, mixer), (2, 3));
        assert_eq!(patch.mixer_input_name(mixer, 1).as_deref(), Some("Basse"));
        assert_eq!(patch.mixer_input_name(mixer, 2), None);
        let node = patch.node(mixer).unwrap();
        assert_eq!(node.param("level1"), Some(0.25));
        assert_eq!(node.param("level2"), Some(0.75));
        assert_eq!(node.param("level3"), Some(1.0));
        assert!(!patch.tidy_mixers(), "plus rien à ranger");
    }

    #[test]
    fn an_input_whose_level_is_driven_stays() {
        let (mut patch, mixer, sources) = bench(3);
        let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 300.0]);
        for (slot, &source) in sources.iter().enumerate() {
            plug(&mut patch, source, mixer, &input_id(slot));
        }
        plug(&mut patch, lfo, mixer, "param:level2");
        unplug(&mut patch, sources[1], mixer, "in2");
        assert!(!patch.tidy_mixers());
        // Elle garde sa place et son potentiomètre ; rien ne s'ajoute tant
        // qu'elle est libre.
        assert_eq!(face(&patch, mixer), (3, 3));
        // Sa commande débranchée, elle part.
        unplug(&mut patch, lfo, mixer, "param:level2");
        assert!(patch.tidy_mixers());
        assert_eq!(face(&patch, mixer), (2, 3));
    }

    #[test]
    fn a_macro_follows_its_level() {
        let (mut patch, mixer, sources) = bench(3);
        for (slot, &source) in sources.iter().enumerate() {
            plug(&mut patch, source, mixer, &input_id(slot));
        }
        patch.assign_macro(0, mixer, "level3").unwrap();
        unplug(&mut patch, sources[0], mixer, "in1");
        assert!(patch.tidy_mixers());
        let target = MacroTarget {
            path: Vec::new(),
            node: mixer,
            param: "level2".to_owned(),
        };
        assert_eq!(patch.macros()[0], Some(target));
    }

    #[test]
    fn an_input_is_named_after_what_feeds_it() {
        let (mut patch, mixer, sources) = bench(2);
        patch
            .set_label(sources[0], Some("Nappe".to_owned()))
            .unwrap();
        plug(&mut patch, sources[0], mixer, "in1");
        plug(&mut patch, sources[1], mixer, "in1");
        assert_eq!(
            patch.mixer_input_name(mixer, 0).as_deref(),
            Some("Nappe + Oscillateur")
        );
        assert_eq!(patch.mixer_input_name(mixer, 1), None);
    }
}
