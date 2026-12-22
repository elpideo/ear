//! Rubans des modules : chaque piste de la frise a sa couleur, et les
//! modules qui en descendent, par le son ou par les contrôles, la portent
//! aussi. Un module où se rejoignent plusieurs pistes, comme un mixeur, et
//! ceux qui ne descendent d'aucune restent à l'encre claire.

use std::collections::HashMap;

use ear_patch::{NodeId, Patch, PortRef, TrackKey};
use egui::Color32;

use crate::theme::{INK, ribbon};

/// Pistes dont descend un module : aucune, celles d'un seul ruban, ou
/// celles de plusieurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Descent {
    None,
    /// Rang du ruban dans la frise.
    One(usize),
    Several,
}

impl Descent {
    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::None, found) | (found, Self::None) => found,
            (Self::One(a), Self::One(b)) if a == b => self,
            _ => Self::Several,
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Self::One(rank) => ribbon(rank),
            Self::None | Self::Several => INK,
        }
    }
}

/// Module ordinaire auquel mène la prise `port` du niveau `level` : un
/// connecteur de groupe est suivi jusqu'au module intérieur qu'il montre.
fn reached(level: &Patch, path: &[NodeId], port: &PortRef, input: bool) -> Option<TrackKey> {
    let node = level.node(port.node)?;
    let mut key = path.to_vec();
    key.push(node.id);
    let Some(inner) = node.inner() else {
        return Some(key);
    };
    let connectors = inner.connectors().iter();
    let connector = connectors
        .filter(|connector| connector.input == input)
        .find(|connector| connector.id == port.port)?;
    reached(inner, &key, &connector.port, input)
}

/// Câbles du niveau `level` et de ses groupes, de module ordinaire à module
/// ordinaire.
fn links(level: &Patch, path: &[NodeId], out: &mut Vec<(TrackKey, TrackKey)>) {
    for cable in level.cables() {
        let from = reached(level, path, &cable.from, false);
        let to = reached(level, path, &cable.to, true);
        if let (Some(from), Some(to)) = (from, to) {
            out.push((from, to));
        }
    }
    for node in level.nodes() {
        if let Some(inner) = node.inner() {
            let mut path = path.to_vec();
            path.push(node.id);
            links(inner, &path, out);
        }
    }
}

/// Pistes dont descend chaque module câblé du patch et de ses groupes.
/// `tracks` donne le rang du ruban de chaque piste : une piste garde le
/// sien, quoi qu'elle reçoive.
pub(crate) fn descents(
    patch: &Patch,
    tracks: &HashMap<TrackKey, usize>,
) -> HashMap<TrackKey, Descent> {
    let mut cables = Vec::new();
    links(patch, &[], &mut cables);
    let mut found: HashMap<TrackKey, Descent> = tracks
        .iter()
        .map(|(key, rank)| (key.clone(), Descent::One(*rank)))
        .collect();
    // Les câbles ne sont pas rangés de l'amont vers l'aval : on repasse
    // tant qu'un module change. Chacun ne peut que monter d'un cran (aucune
    // piste, une, plusieurs), la boucle s'arrête donc.
    loop {
        let mut changed = false;
        for (from, to) in &cables {
            if tracks.contains_key(to) {
                continue;
            }
            let Some(&carried) = found.get(from) else {
                continue;
            };
            let held = found.get(to).copied().unwrap_or(Descent::None);
            let joined = held.join(carried);
            if joined != held {
                found.insert(to.clone(), joined);
                changed = true;
            }
        }
        if !changed {
            return found;
        }
    }
}

/// Couleur de chaque module du niveau `path`. Un groupe de modules prend
/// celle de ce qu'il contient.
pub(crate) fn level_colors(
    patch: &Patch,
    path: &[NodeId],
    found: &HashMap<TrackKey, Descent>,
) -> HashMap<NodeId, Color32> {
    let Some(level) = patch.subpatch(path) else {
        return HashMap::new();
    };
    let color = |node: &ear_patch::Node| {
        let mut key = path.to_vec();
        key.push(node.id);
        let inside = found.iter().filter(|(other, _)| other.starts_with(&key));
        let descent = inside.fold(Descent::None, |all, (_, descent)| all.join(*descent));
        (node.id, descent.color())
    };
    level.nodes().iter().map(color).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ear_patch::ModuleKind;

    fn cable(patch: &mut Patch, from: (NodeId, &str), to: (NodeId, &str)) {
        patch
            .connect(PortRef::new(from.0, from.1), PortRef::new(to.0, to.1))
            .unwrap();
    }

    /// Nom de la prise du réglage `param` du module `id`.
    fn jack_of(patch: &Patch, id: NodeId, param: &str) -> String {
        let kind = patch.node(id).unwrap().kind;
        let rank = kind.params().iter().position(|p| p.id == param).unwrap();
        kind.input_id(kind.input_of_param(rank).unwrap()).unwrap()
    }

    /// Deux pistes, chacune avec son instrument et un LFO sur son filtre,
    /// mêlées dans un mixeur que suit une réverbe.
    fn song() -> (Patch, [NodeId; 8]) {
        let mut patch = Patch::new();
        let lead = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        let piano = patch.add_node(ModuleKind::Instrument, [200.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [400.0, 0.0]);
        let lfo = patch.add_node(ModuleKind::Lfo, [200.0, 150.0]);
        let drums = patch.add_node(ModuleKind::Percussion, [0.0, 300.0]);
        let mixer = patch.add_node(ModuleKind::Mixer, [600.0, 0.0]);
        let reverb = patch.add_node(ModuleKind::Reverb, [800.0, 0.0]);
        let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 600.0]);
        cable(&mut patch, (lead, "pitch"), (piano, "pitch"));
        cable(&mut patch, (lead, "gate"), (piano, "gate"));
        cable(&mut patch, (piano, "out"), (filter, "in"));
        cable(&mut patch, (lfo, "out"), (filter, "cutoff"));
        cable(&mut patch, (filter, "out"), (mixer, "in1"));
        cable(&mut patch, (drums, "out"), (mixer, "in2"));
        cable(&mut patch, (mixer, "out"), (reverb, "in"));
        (
            patch,
            [lead, piano, filter, lfo, drums, mixer, reverb, tempo],
        )
    }

    fn colors(patch: &Patch, tracks: &[(TrackKey, usize)]) -> HashMap<NodeId, Color32> {
        let tracks = tracks.iter().cloned().collect();
        level_colors(patch, &[], &descents(patch, &tracks))
    }

    #[test]
    fn a_module_wears_the_ribbon_of_the_track_it_comes_from() {
        let (patch, [lead, piano, filter, lfo, drums, mixer, reverb, tempo]) = song();
        let found = colors(&patch, &[(vec![lead], 0), (vec![drums], 1)]);
        // La piste, puis ce qu'elle commande et ce qui traite son son.
        for node in [lead, piano, filter] {
            assert_eq!(found[&node], ribbon(0));
        }
        assert_eq!(found[&drums], ribbon(1));
        // Là où les pistes se rejoignent, et après : l'encre claire.
        assert_eq!(found[&mixer], INK);
        assert_eq!(found[&reverb], INK);
        // Ce qui ne descend d'aucune piste, même branché sur l'une d'elles.
        assert_eq!(found[&lfo], INK);
        assert_eq!(found[&tempo], INK);
    }

    #[test]
    fn tracks_of_one_ribbon_keep_it_where_they_meet() {
        let (patch, [lead, .., drums, mixer, reverb, _]) = song();
        // Les deux pistes sont du même groupe de la frise.
        let found = colors(&patch, &[(vec![lead], 2), (vec![drums], 2)]);
        assert_eq!(found[&mixer], ribbon(2));
        assert_eq!(found[&reverb], ribbon(2));
    }

    #[test]
    fn the_ribbon_goes_through_a_group_of_modules() {
        let (mut patch, [lead, piano, filter, _, drums, mixer, ..]) = song();
        let group = patch.group(&[piano, filter]).unwrap();
        let tracks: HashMap<TrackKey, usize> =
            [(vec![lead], 0), (vec![drums], 1)].into_iter().collect();
        let found = descents(&patch, &tracks);
        // Dehors : le groupe porte le ruban de ce qu'il contient.
        let outside = level_colors(&patch, &[], &found);
        assert_eq!(outside[&group], ribbon(0));
        assert_eq!(outside[&mixer], INK);
        // Dedans : ses modules le reçoivent par les prises du groupe.
        let inside = level_colors(&patch, &[group], &found);
        assert_eq!(inside.len(), 2);
        assert!(inside.values().all(|color| *color == ribbon(0)));
    }

    #[test]
    fn a_track_keeps_its_ribbon_whatever_it_receives() {
        let (mut patch, [lead, .., drums, _, _, _]) = song();
        let start = patch.add_node(ModuleKind::Pattern, [0.0, 900.0]);
        let jack = jack_of(&patch, lead, "start");
        cable(&mut patch, (start, "gate"), (lead, &jack));
        let found = colors(
            &patch,
            &[(vec![lead], 0), (vec![drums], 1), (vec![start], 2)],
        );
        assert_eq!(found[&lead], ribbon(0));
        assert_eq!(found[&start], ribbon(2));
    }
}
