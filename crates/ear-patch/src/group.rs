//! Regroupement de modules en sous-patch.

use crate::{BOUNDARY_PORTS, Cable, ModuleKind, NodeId, Patch, PatchError, PortRef};

/// Attribue un port de frontière à chaque source distincte, dans l'ordre où
/// elles se présentent.
fn port_of(sources: &mut Vec<PortRef>, source: &PortRef) -> Result<usize, PatchError> {
    if let Some(index) = sources.iter().position(|s| s == source) {
        return Ok(index);
    }
    if sources.len() == BOUNDARY_PORTS {
        return Err(PatchError::TooManyPorts);
    }
    sources.push(source.clone());
    Ok(sources.len() - 1)
}

impl Patch {
    /// Regroupe les modules `ids` dans un nouveau sous-patch, qui prend leur
    /// place : les câbles qui traversaient la sélection passent par ses
    /// entrées et ses sorties. Renvoie l'identifiant du sous-patch.
    ///
    /// Le patch reste inchangé en cas d'erreur.
    pub fn group(&mut self, ids: &[NodeId]) -> Result<NodeId, PatchError> {
        if ids.is_empty() {
            return Err(PatchError::EmptySelection);
        }
        for &id in ids {
            self.node(id).ok_or(PatchError::UnknownNode(id))?;
        }
        let selected = |id: NodeId| ids.contains(&id);

        let mut outer = self.clone();
        let mut inner = Patch::new();
        // Les modules gardent leur identifiant : le compteur du contenu
        // repart donc de celui du patch.
        inner.next_id = self.next_id;
        let (mut left, mut top, mut right) = (f32::MAX, f32::MAX, f32::MIN);
        for node in self.nodes.iter().filter(|n| selected(n.id)) {
            left = left.min(node.position[0]);
            top = top.min(node.position[1]);
            right = right.max(node.position[0]);
        }
        outer.nodes.retain(|n| !selected(n.id));
        for node in self.nodes.iter().filter(|n| selected(n.id)) {
            let mut node = node.clone();
            node.position = [
                node.position[0] - left + 260.0,
                node.position[1] - top + 20.0,
            ];
            inner.nodes.push(node);
        }
        for target in &mut outer.macros {
            if target.as_ref().is_some_and(|t| selected(t.outermost())) {
                *target = None;
            }
        }

        let inputs = inner.add_node(ModuleKind::SubInput, [20.0, 20.0]);
        let outputs = inner.add_node(ModuleKind::SubOutput, [right - left + 560.0, 20.0]);
        outer.next_id = inner.next_id;
        let group = outer.add_node(ModuleKind::SubPatch, [left, top]);

        // Ce qui entre : une entrée par source extérieure distincte.
        // Ce qui sort : une sortie par source intérieure distincte.
        let (mut entering, mut leaving) = (Vec::new(), Vec::new());
        outer.cables.clear();
        for cable in &self.cables {
            match (selected(cable.from.node), selected(cable.to.node)) {
                (false, false) => outer.cables.push(cable.clone()),
                (true, true) => inner.cables.push(cable.clone()),
                (false, true) => {
                    let port = port_of(&mut entering, &cable.from)? + 1;
                    let outside = Cable {
                        from: cable.from.clone(),
                        to: PortRef::new(group, &format!("in{port}")),
                    };
                    if !outer.cables.contains(&outside) {
                        outer.cables.push(outside);
                    }
                    inner.cables.push(Cable {
                        from: PortRef::new(inputs, &format!("out{port}")),
                        to: cable.to.clone(),
                    });
                }
                (true, false) => {
                    let port = port_of(&mut leaving, &cable.from)? + 1;
                    let inside = Cable {
                        from: cable.from.clone(),
                        to: PortRef::new(outputs, &format!("in{port}")),
                    };
                    if !inner.cables.contains(&inside) {
                        inner.cables.push(inside);
                    }
                    outer.cables.push(Cable {
                        from: PortRef::new(group, &format!("out{port}")),
                        to: cable.to.clone(),
                    });
                }
            }
        }

        outer
            .nodes
            .iter_mut()
            .find(|n| n.id == group)
            .ok_or(PatchError::UnknownNode(group))?
            .inner = Some(Box::new(inner));
        // Refusé, par exemple, si un module resté dehors se trouvait entre
        // deux modules regroupés : le sous-patch se bouclerait sur lui-même.
        outer.validate()?;
        *self = outer;
        Ok(group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(node: NodeId, port: &str) -> PortRef {
        PortRef::new(node, port)
    }

    #[test]
    fn grouping_moves_modules_inside_and_reroutes_cables() {
        // Clavier → oscillateur → filtre → VCA → sortie, enveloppe → VCA.
        let mut patch = Patch::default_synth();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let (osc, filter, vca, out, env, keyboard) =
            (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]);
        patch.assign_macro(0, filter, "cutoff").unwrap();
        patch.assign_macro(1, vca, "gain").unwrap();

        let group = patch.group(&[osc, filter]).unwrap();
        assert_eq!(patch.validate(), Ok(()));
        // Dehors : clavier, VCA, sortie, enveloppe et le sous-patch.
        let outside: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        assert_eq!(outside, [vca, out, env, keyboard, group]);
        assert!(patch.cables().contains(&Cable {
            from: port(keyboard, "pitch"),
            to: port(group, "in1"),
        }));
        assert!(patch.cables().contains(&Cable {
            from: port(group, "out1"),
            to: port(vca, "in"),
        }));
        assert_eq!(patch.cables().len(), 5);
        // La macro du filtre regroupé est libérée, l'autre est conservée.
        assert_eq!(patch.macros()[0], None);
        assert_eq!(patch.macro_of(vca, "gain"), Some(1));

        // Dedans : oscillateur et filtre, reliés aux frontières.
        let inner = patch.subpatch(&[group]).unwrap();
        let kinds: Vec<ModuleKind> = inner.nodes().iter().map(|n| n.kind).collect();
        assert_eq!(
            kinds,
            [
                ModuleKind::Oscillator,
                ModuleKind::Filter,
                ModuleKind::SubInput,
                ModuleKind::SubOutput
            ]
        );
        let (inputs, outputs) = (inner.nodes()[2].id, inner.nodes()[3].id);
        assert_eq!(
            inner.cables(),
            [
                Cable {
                    from: port(inputs, "out1"),
                    to: port(osc, "pitch"),
                },
                Cable {
                    from: port(osc, "out"),
                    to: port(filter, "in"),
                },
                Cable {
                    from: port(filter, "out"),
                    to: port(outputs, "in1"),
                },
            ]
        );
        // Les identifiants ne se recouvrent ni dedans ni dehors.
        let mut all: Vec<NodeId> = outside
            .iter()
            .chain(inner.nodes().iter().map(|n| &n.id))
            .copied()
            .collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 9);
        assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn one_source_feeding_several_grouped_modules_uses_one_input() {
        let mut patch = Patch::new();
        let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        let a = patch.add_node(ModuleKind::Oscillator, [200.0, 0.0]);
        let b = patch.add_node(ModuleKind::Oscillator, [200.0, 200.0]);
        let out = patch.add_node(ModuleKind::Output, [400.0, 0.0]);
        for osc in [a, b] {
            patch
                .connect(port(keyboard, "pitch"), port(osc, "pitch"))
                .unwrap();
            patch.connect(port(osc, "out"), port(out, "in")).unwrap();
        }
        let group = patch.group(&[a, b]).unwrap();
        let entering: Vec<&Cable> = patch
            .cables()
            .iter()
            .filter(|c| c.to.node == group)
            .collect();
        assert_eq!(entering.len(), 1, "une seule entrée pour la hauteur");
        let leaving = patch
            .cables()
            .iter()
            .filter(|c| c.from.node == group)
            .count();
        assert_eq!(leaving, 2, "une sortie par oscillateur");
    }

    #[test]
    fn impossible_groupings_leave_the_patch_untouched() {
        let mut patch = Patch::default_synth();
        let original = patch.clone();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        assert_eq!(patch.group(&[]), Err(PatchError::EmptySelection));
        assert_eq!(
            patch.group(&[NodeId(99)]),
            Err(PatchError::UnknownNode(NodeId(99)))
        );
        // Oscillateur et VCA sans le filtre qui les relie : le sous-patch se
        // bouclerait sur lui-même.
        assert_eq!(patch.group(&[ids[0], ids[2]]), Err(PatchError::Cycle));
        assert_eq!(patch, original);

        // Plus de quatre sources extérieures distinctes.
        let mut patch = Patch::new();
        let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
        let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
        for input in ["in1", "in2", "in3", "in4"] {
            let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
            patch.connect(port(osc, "out"), port(mixer, input)).unwrap();
        }
        let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
        patch.connect(port(lfo, "out"), port(math, "a")).unwrap();
        let original = patch.clone();
        assert_eq!(patch.group(&[mixer, math]), Err(PatchError::TooManyPorts));
        assert_eq!(patch, original);
    }

    #[test]
    fn subpatches_nest_and_are_reached_by_path() {
        let mut patch = Patch::default_synth();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let first = patch.group(&[ids[0], ids[1]]).unwrap();
        let second = patch.group(&[first, ids[2]]).unwrap();
        assert_eq!(patch.validate(), Ok(()));
        assert!(patch.subpatch(&[second, first]).is_some());
        assert!(patch.subpatch(&[first]).is_none(), "il a été déplacé");
        assert!(
            patch.subpatch(&[second, ids[2]]).is_none(),
            "pas un sous-patch"
        );

        // Modifier le contenu par son chemin.
        let inner = patch.subpatch_mut(&[second, first]).unwrap();
        inner.set_param(ids[1], "cutoff", 500.0).unwrap();
        let read = patch.subpatch(&[second, first]).unwrap();
        assert_eq!(read.node(ids[1]).unwrap().param("cutoff"), Some(500.0));
        assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn a_module_cannot_carry_a_patch_unless_it_is_a_subpatch() {
        let mut patch = Patch::new();
        let sub = patch.add_subpatch(Patch::default_synth(), Some("Voix".into()), [0.0, 0.0]);
        assert_eq!(patch.node(sub).unwrap().label.as_deref(), Some("Voix"));
        assert_eq!(patch.validate(), Ok(()));
        let mut value: serde_json::Value = serde_json::from_str(&patch.to_json()).unwrap();
        value["nodes"][0]["kind"] = "oscillator".into();
        assert!(Patch::from_json(&value.to_string()).is_err());
        // Un sous-patch sans contenu est refusé lui aussi.
        let mut value: serde_json::Value = serde_json::from_str(&patch.to_json()).unwrap();
        value["nodes"][0].as_object_mut().unwrap().remove("inner");
        assert!(Patch::from_json(&value.to_string()).is_err());
    }
}
