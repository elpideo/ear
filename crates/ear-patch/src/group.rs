//! Regroupement de modules en sous-patch.

use std::collections::HashMap;

use crate::{Cable, ModuleKind, NodeId, Patch, PatchError, PortRef};

impl Patch {
    /// Regroupe les modules `ids` dans un nouveau groupe, qui prend leur
    /// place. Chaque prise intérieure qu'un câble reliait à l'extérieur
    /// devient un connecteur du groupe, et le câble y est rebranché. Renvoie
    /// l'identifiant du groupe.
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
        let (mut left, mut top) = (f32::MAX, f32::MAX);
        for node in self.nodes.iter().filter(|n| selected(n.id)) {
            left = left.min(node.position[0]);
            top = top.min(node.position[1]);
        }
        outer.nodes.retain(|n| !selected(n.id));
        for node in self.nodes.iter().filter(|n| selected(n.id)) {
            let mut node = node.clone();
            node.position = [
                node.position[0] - left + 120.0,
                node.position[1] - top + 40.0,
            ];
            inner.nodes.push(node);
        }
        for target in &mut outer.macros {
            if target.as_ref().is_some_and(|t| selected(t.outermost())) {
                *target = None;
            }
        }
        let group = outer.add_node(ModuleKind::SubPatch, [left, top]);
        // Le groupe prend la place de ses modules dans leurs panneaux.
        outer.swap_in_panels(ids, &[group]);

        // Les prises du groupe suivent l'ordre de celles qu'elles montrent :
        // module par module, de haut en bas, puis prise par prise. L'ordre
        // où les câbles ont été tirés n'y fait rien.
        let mut crossing: Vec<(&PortRef, bool)> = self
            .cables
            .iter()
            .filter_map(
                |cable| match (selected(cable.from.node), selected(cable.to.node)) {
                    (false, true) => Some((&cable.to, true)),
                    (true, false) => Some((&cable.from, false)),
                    _ => None,
                },
            )
            .collect();
        let place = |&(port, input): &(&PortRef, bool)| {
            let node = self.node(port.node);
            let [x, y] = node.map_or([0.0; 2], |node| node.position);
            let rank = node.and_then(|node| {
                if input {
                    node.input_index(&port.port)
                } else {
                    node.output_index(&port.port)
                }
            });
            (y, x, rank)
        };
        crossing.sort_by(|a, b| {
            let ((ay, ax, a), (by, bx, b)) = (place(a), place(b));
            ay.total_cmp(&by).then(ax.total_cmp(&bx)).then(a.cmp(&b))
        });
        for (port, input) in crossing {
            inner.expose(port.clone(), input)?;
        }

        outer.cables.clear();
        for cable in &self.cables {
            let cable = match (selected(cable.from.node), selected(cable.to.node)) {
                (false, false) => cable.clone(),
                (true, true) => {
                    inner.cables.push(cable.clone());
                    continue;
                }
                (false, true) => Cable {
                    from: cable.from.clone(),
                    to: PortRef::new(group, &inner.expose(cable.to.clone(), true)?),
                },
                (true, false) => Cable {
                    from: PortRef::new(group, &inner.expose(cable.from.clone(), false)?),
                    to: cable.to.clone(),
                },
            };
            if !outer.cables.contains(&cable) {
                outer.cables.push(cable);
            }
        }
        // Une prise intérieure que le patch montrait sur son propre groupe
        // le reste, à travers le nouveau groupe.
        for connector in &mut outer.connectors {
            if selected(connector.port.node) {
                let id = inner.expose(connector.port.clone(), connector.input)?;
                connector.port = PortRef::new(group, &id);
            }
        }
        outer
            .nodes
            .iter_mut()
            .find(|n| n.id == group)
            .ok_or(PatchError::UnknownNode(group))?
            .inner = Some(Box::new(inner));
        // Refusé, par exemple, si un module resté dehors se trouvait entre
        // deux modules regroupés : le groupe se bouclerait sur lui-même.
        outer.validate()?;
        *self = outer;
        Ok(group)
    }

    /// Remet à plat le groupe `id` : ses modules prennent sa place, et les
    /// câbles branchés sur ses connecteurs rejoignent les prises qu'ils
    /// montraient. Renvoie les identifiants des modules remis à plat : ils
    /// sont renumérotés, pour ne heurter aucun module du patch.
    ///
    /// Le patch reste inchangé en cas d'erreur.
    pub fn ungroup(&mut self, id: NodeId) -> Result<Vec<NodeId>, PatchError> {
        let node = self.node(id).ok_or(PatchError::UnknownNode(id))?;
        let inner = node.inner().ok_or(PatchError::InvalidSubPatch(id))?;
        let origin = node.position;
        let mut outer = self.clone();
        outer.nodes.retain(|n| n.id != id);
        outer
            .cables
            .retain(|c| c.from.node != id && c.to.node != id);

        // Les modules gardent leur disposition, posée là où était le groupe.
        let moved: Vec<_> = inner
            .nodes
            .iter()
            .filter(|n| !n.kind.is_boundary())
            .collect();
        let left = moved.iter().map(|n| n.position[0]).fold(f32::MAX, f32::min);
        let top = moved.iter().map(|n| n.position[1]).fold(f32::MAX, f32::min);
        let mut renamed = HashMap::new();
        for node in &moved {
            let mut node = (*node).clone();
            let new = NodeId(outer.next_id);
            outer.next_id += 1;
            renamed.insert(node.id, new);
            node.id = new;
            node.position = [
                origin[0] + node.position[0] - left,
                origin[1] + node.position[1] - top,
            ];
            outer.nodes.push(node);
        }
        let rename = |port: &PortRef| {
            renamed
                .get(&port.node)
                .map(|&node| PortRef::new(node, &port.port))
        };

        let mut cables: Vec<Cable> = inner
            .cables
            .iter()
            .filter_map(|cable| {
                Some(Cable {
                    from: rename(&cable.from)?,
                    to: rename(&cable.to)?,
                })
            })
            .collect();
        // Un câble branché sur un connecteur rejoint la prise montrée.
        for cable in &self.cables {
            let exposed = |end: &PortRef, input: bool| {
                inner
                    .connectors
                    .iter()
                    .find(|c| c.input == input && c.id == end.port)
                    .and_then(|c| rename(&c.port))
            };
            let cable = match (cable.from.node == id, cable.to.node == id) {
                (false, true) => exposed(&cable.to, true).map(|to| Cable {
                    from: cable.from.clone(),
                    to,
                }),
                (true, false) => exposed(&cable.from, false).map(|from| Cable {
                    from,
                    to: cable.to.clone(),
                }),
                _ => None,
            };
            cables.extend(cable);
        }
        for cable in cables {
            if !outer.cables.contains(&cable) {
                outer.cables.push(cable);
            }
        }
        // Un connecteur du patch qui montrait un port du groupe montre
        // maintenant la prise intérieure correspondante.
        for connector in &mut outer.connectors {
            if connector.port.node != id {
                continue;
            }
            let inside = inner
                .connectors
                .iter()
                .find(|c| c.input == connector.input && c.id == connector.port.port)
                .and_then(|c| rename(&c.port));
            if let Some(port) = inside {
                connector.port = port;
            }
        }
        outer.connectors.retain(|c| c.port.node != id);

        // Les macros qui visaient l'intérieur du groupe le suivent.
        for slot in &mut outer.macros {
            let Some(target) = slot.as_mut() else {
                continue;
            };
            if target.path.first() != Some(&id) {
                continue;
            }
            target.path.remove(0);
            let first = target.path.first_mut().unwrap_or(&mut target.node);
            match renamed.get(first) {
                Some(&new) => *first = new,
                None => *slot = None,
            }
        }

        let mut ids: Vec<NodeId> = renamed.into_values().collect();
        ids.sort();
        // Ses modules prennent sa place dans ses panneaux.
        outer.swap_in_panels(&[id], &ids);
        outer.validate()?;
        *self = outer;
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Connector, SignalKind};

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
        // Le connecteur, et la prise qui coupe le groupe.
        assert_eq!(patch.node(group).unwrap().input_count(), 2);
        assert_eq!(patch.node(group).unwrap().output_count(), 1);
        assert!(patch.cables().contains(&Cable {
            from: port(group, "out1"),
            to: port(vca, "in"),
        }));
        assert_eq!(patch.cables().len(), 5);
        // La macro du filtre regroupé est libérée, l'autre est conservée.
        assert_eq!(patch.macros()[0], None);
        assert_eq!(patch.macro_of(vca, "gain"), Some(1));

        // Dedans : oscillateur et filtre ; leurs prises reliées à
        // l'extérieur deviennent les connecteurs du groupe.
        let inner = patch.subpatch(&[group]).unwrap();
        let kinds: Vec<ModuleKind> = inner.nodes().iter().map(|n| n.kind).collect();
        assert_eq!(kinds, [ModuleKind::Oscillator, ModuleKind::Filter]);
        assert_eq!(
            inner.cables(),
            [Cable {
                from: port(osc, "out"),
                to: port(filter, "in"),
            }]
        );
        assert_eq!(
            inner.connectors(),
            [
                Connector {
                    id: "in1".into(),
                    port: port(osc, "pitch"),
                    input: true,
                },
                Connector {
                    id: "out1".into(),
                    port: port(filter, "out"),
                    input: false,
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
        assert_eq!(all.len(), 7);
        assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn each_grouped_jack_reached_by_a_cable_gets_its_own_connector() {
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
        assert_eq!(entering.len(), 2, "une entrée par oscillateur");
        assert!(entering.iter().all(|c| c.from == port(keyboard, "pitch")));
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
    }

    #[test]
    fn a_group_has_as_many_connectors_as_crossing_jacks() {
        let mut patch = Patch::new();
        let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
        let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
        for input in ["in1", "in2", "in3", "in4"] {
            let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
            patch.connect(port(osc, "out"), port(mixer, input)).unwrap();
        }
        let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
        patch.connect(port(lfo, "out"), port(math, "a")).unwrap();
        patch
            .connect(port(lfo, "out"), port(mixer, "param:level1"))
            .unwrap();
        let group = patch.group(&[mixer, math]).unwrap();
        let node = patch.node(group).unwrap();
        assert_eq!(node.input_count(), 7);
        // Le type et le nom de chaque port viennent de la prise montrée.
        let jack = node.input(5).unwrap();
        assert_eq!(jack.kind, SignalKind::Control);
        assert_eq!(jack.label, "Mixeur · Niveau 1");
        assert_eq!(node.input(0).unwrap().kind, SignalKind::Audio);
    }

    #[test]
    fn a_hidden_connector_takes_its_cables_with_it() {
        let mut patch = Patch::default_synth();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let (osc, filter) = (ids[0], ids[1]);
        let group = patch.group(&[osc, filter]).unwrap();
        let before = patch.cables().len();

        // Une prise de plus : rien n'y est encore branché dehors.
        let inner = patch.subpatch_mut(&[group]).unwrap();
        let id = inner.expose(port(filter, "param:cutoff"), true).unwrap();
        assert_eq!(id, "in2");
        assert_eq!(inner.expose(port(filter, "param:cutoff"), true), Ok(id));
        assert!(inner.expose(port(filter, "nothing"), true).is_err());
        assert!(!patch.prune_connectors());

        // Retirer un connecteur, ou le module qu'il montre, débranche le
        // groupe au prochain ménage.
        let inner = patch.subpatch_mut(&[group]).unwrap();
        assert!(inner.unexpose(&port(osc, "pitch"), true));
        assert!(patch.prune_connectors());
        assert_eq!(patch.cables().len(), before - 1);
        patch
            .subpatch_mut(&[group])
            .unwrap()
            .remove_node(filter)
            .unwrap();
        assert!(patch.prune_connectors());
        assert_eq!(patch.cables().len(), before - 2);
        assert_eq!(patch.node(group).unwrap().input_count(), 1);
        assert_eq!(patch.validate(), Ok(()));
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

    /// Ensemble des câbles, pour comparer sans tenir compte de l'ordre.
    fn wiring(patch: &Patch) -> Vec<(ModuleKind, String, ModuleKind, String)> {
        let kind = |id| patch.node(id).unwrap().kind;
        let mut wiring: Vec<_> = patch
            .cables()
            .iter()
            .map(|c| {
                (
                    kind(c.from.node),
                    c.from.port.clone(),
                    kind(c.to.node),
                    c.to.port.clone(),
                )
            })
            .collect();
        wiring.sort_by_key(|w| format!("{w:?}"));
        wiring
    }

    #[test]
    fn ungrouping_restores_the_modules_and_their_cables() {
        let original = Patch::default_synth();
        let mut patch = original.clone();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let (osc, filter) = (ids[0], ids[1]);
        patch.assign_macro(0, filter, "cutoff").unwrap();
        let group = patch.group(&[osc, filter]).unwrap();
        patch
            .assign_macro_at(2, &[group], filter, "resonance")
            .unwrap();

        let restored = patch.ungroup(group).unwrap();
        assert_eq!(restored.len(), 2);
        assert_eq!(patch.validate(), Ok(()));
        assert!(patch.node(group).is_none());
        assert_eq!(patch.nodes().len(), original.nodes().len());
        assert_eq!(wiring(&patch), wiring(&original));
        // La macro posée dans le groupe vise maintenant le filtre remis à plat.
        let (target, _, param) = patch.macro_binding(2).unwrap();
        assert!(target.path.is_empty());
        assert_eq!(param.id, "resonance");
        assert_eq!(patch.node(target.node).unwrap().kind, ModuleKind::Filter);
    }

    #[test]
    fn ungrouping_a_nested_group_keeps_the_inner_group() {
        let mut patch = Patch::default_synth();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let first = patch.group(&[ids[0], ids[1]]).unwrap();
        let second = patch.group(&[first, ids[2]]).unwrap();
        patch
            .assign_macro_at(0, &[second, first], ids[1], "cutoff")
            .unwrap();
        patch.ungroup(second).unwrap();
        assert_eq!(patch.validate(), Ok(()));
        let inner_group = patch
            .nodes()
            .iter()
            .find(|n| n.kind == ModuleKind::SubPatch)
            .unwrap()
            .id;
        let (target, _, _) = patch.macro_binding(0).unwrap();
        assert_eq!(target.path, [inner_group]);
        assert_eq!(target.node, ids[1]);
    }

    /// Patch à l'ancienne : un groupe dont les modules « Entrées » et
    /// « Sorties » font passer l'entrée 1 dans un VCA et directement vers la
    /// sortie 1, et le VCA vers la sortie 2. Ses identifiants recouvrent
    /// ceux du patch.
    fn old_group() -> (Patch, NodeId) {
        let mut patch = Patch::default_synth();
        let mut inner = Patch::new();
        let input = inner.add_node(ModuleKind::SubInput, [0.0, 0.0]);
        let vca = inner.add_node(ModuleKind::Vca, [200.0, 0.0]);
        let output = inner.add_node(ModuleKind::SubOutput, [400.0, 0.0]);
        inner.connect(port(input, "out1"), port(vca, "in")).unwrap();
        inner
            .connect(port(input, "out1"), port(output, "in1"))
            .unwrap();
        inner
            .connect(port(vca, "out"), port(output, "in2"))
            .unwrap();
        let group = patch.add_node(ModuleKind::SubPatch, [0.0, 600.0]);
        patch.node_mut(group).unwrap().inner = Some(Box::new(inner));
        let osc = patch.nodes()[0].id;
        let out = patch.nodes()[3].id;
        for (from, to) in [
            (port(osc, "out"), port(group, "in1")),
            (port(group, "out1"), port(out, "right")),
            (port(group, "out2"), port(out, "right")),
        ] {
            patch.cables.push(Cable { from, to });
        }
        (patch, group)
    }

    #[test]
    fn an_old_group_gets_connectors_when_it_is_read() {
        let (old, group) = old_group();
        let patch = Patch::from_json(&old.to_json()).unwrap();
        let (osc, out) = (patch.nodes()[0].id, patch.nodes()[3].id);
        let inner = patch.subpatch(&[group]).unwrap();
        assert!(inner.nodes().iter().all(|n| !n.kind.is_boundary()));
        let vca = inner.nodes()[0].id;
        assert_eq!(
            inner.connectors(),
            [
                Connector {
                    id: "in1".into(),
                    port: port(vca, "in"),
                    input: true,
                },
                Connector {
                    id: "out2".into(),
                    port: port(vca, "out"),
                    input: false,
                },
            ]
        );
        for cable in [
            (port(osc, "out"), port(group, "in1")),
            (port(group, "out2"), port(out, "right")),
            // L'entrée passait tout droit vers la sortie 1.
            (port(osc, "out"), port(out, "right")),
        ] {
            let cable = Cable {
                from: cable.0,
                to: cable.1,
            };
            assert!(patch.cables().contains(&cable), "{cable:?}");
        }
    }

    #[test]
    fn an_imported_group_whose_ids_clash_can_be_ungrouped() {
        let (old, group) = old_group();
        let mut patch = Patch::from_json(&old.to_json()).unwrap();
        let osc = patch.nodes()[0].id;
        let out = patch.nodes()[3].id;

        patch.ungroup(group).unwrap();
        assert_eq!(patch.validate(), Ok(()));
        assert!(patch.cables().contains(&Cable {
            from: port(osc, "out"),
            to: port(out, "right"),
        }));
        let vca = patch.nodes().last().unwrap();
        assert_eq!(vca.kind, ModuleKind::Vca);
        assert_eq!(vca.position, [0.0, 600.0]);
        assert!(patch.cables().contains(&Cable {
            from: port(osc, "out"),
            to: port(vca.id, "in"),
        }));
        assert!(patch.cables().contains(&Cable {
            from: port(vca.id, "out"),
            to: port(out, "right"),
        }));
        assert_eq!(
            patch.ungroup(osc),
            Err(PatchError::InvalidSubPatch(osc)),
            "pas un groupe"
        );
    }

    #[test]
    fn grouping_inside_a_group_keeps_its_connectors() {
        let mut patch = Patch::default_synth();
        let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
        let outer = patch.group(&[ids[0], ids[1], ids[2]]).unwrap();
        let inner = patch.subpatch_mut(&[outer]).unwrap();
        let before: Vec<String> = inner.connectors().iter().map(|c| c.id.clone()).collect();
        let nested = inner.group(&[ids[0], ids[1]]).unwrap();
        assert_eq!(inner.validate(), Ok(()));
        // Le connecteur de la hauteur passe maintenant par le groupe
        // imbriqué.
        let after: Vec<String> = inner.connectors().iter().map(|c| c.id.clone()).collect();
        assert_eq!(before, after);
        assert!(inner.connectors().iter().any(|c| c.port.node == nested));
        assert_eq!(patch.validate(), Ok(()));

        let inner = patch.subpatch_mut(&[outer]).unwrap();
        inner.ungroup(nested).unwrap();
        assert!(inner.connectors().iter().all(|c| c.port.node != nested));
        assert_eq!(patch.validate(), Ok(()));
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
