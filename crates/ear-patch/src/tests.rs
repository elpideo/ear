use super::*;

fn port(node: NodeId, port: &str) -> PortRef {
    PortRef::new(node, port)
}

#[test]
fn default_synth_is_valid() {
    let patch = Patch::default_synth();
    assert_eq!(patch.validate(), Ok(()));
    assert_eq!(patch.nodes().len(), 6);
    assert_eq!(patch.cables().len(), 6);
}

#[test]
fn every_module_has_distinct_port_and_param_ids() {
    for kind in ModuleKind::ALL {
        for (index, param) in kind.params().iter().enumerate() {
            assert_eq!(kind.param_index(param.id), Some(index), "{kind:?}");
            assert!(param.accepts(param.default), "{kind:?}.{}", param.id);
        }
        for (index, input) in kind.inputs().iter().enumerate() {
            assert_eq!(kind.input_index(input.id), Some(index), "{kind:?}");
        }
        for (index, output) in kind.outputs().iter().enumerate() {
            assert_eq!(kind.output_index(output.id), Some(index), "{kind:?}");
        }
    }
}

#[test]
fn ids_are_stable_and_never_reused() {
    let mut patch = Patch::new();
    let a = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let b = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.remove_node(b).unwrap();
    let c = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    assert_ne!(a, b);
    assert_ne!(b, c);
    assert_eq!(patch.remove_node(b), Err(PatchError::UnknownNode(b)));
}

#[test]
fn removing_a_node_removes_its_cables() {
    let mut patch = Patch::default_synth();
    let filter = patch.nodes()[1].id;
    patch.remove_node(filter).unwrap();
    assert_eq!(patch.cables().len(), 4);
    assert_eq!(patch.validate(), Ok(()));
}

#[test]
fn incompatible_ports_are_refused() {
    let mut patch = Patch::new();
    let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    assert_eq!(
        patch.connect(port(env, "out"), port(filter, "in")),
        Err(PatchError::IncompatiblePorts {
            from: SignalKind::Control,
            to: SignalKind::Audio,
        })
    );
    // Contrôle vers contrôle, et audio vers contrôle (modulation audio).
    assert_eq!(
        patch.connect(port(env, "out"), port(filter, "cutoff")),
        Ok(())
    );
    assert_eq!(
        patch.connect(port(osc, "out"), port(filter, "cutoff")),
        Ok(())
    );
}

#[test]
fn unknown_nodes_and_ports_are_refused() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    let ghost = NodeId(99);
    assert_eq!(
        patch.connect(port(ghost, "out"), port(out, "in")),
        Err(PatchError::UnknownNode(ghost))
    );
    assert!(matches!(
        patch.connect(port(osc, "nope"), port(out, "in")),
        Err(PatchError::UnknownOutput { .. })
    ));
    assert!(matches!(
        patch.connect(port(osc, "out"), port(out, "nope")),
        Err(PatchError::UnknownInput { .. })
    ));
    // Une entrée n'est pas une sortie.
    assert!(matches!(
        patch.connect(port(out, "in"), port(osc, "pitch")),
        Err(PatchError::UnknownOutput { .. })
    ));
}

#[test]
fn duplicate_cables_are_refused_but_inputs_can_be_shared() {
    let mut patch = Patch::new();
    let a = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let b = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    assert_eq!(patch.connect(port(a, "out"), port(out, "in")), Ok(()));
    assert_eq!(patch.connect(port(b, "out"), port(out, "in")), Ok(()));
    assert_eq!(
        patch.connect(port(a, "out"), port(out, "in")),
        Err(PatchError::DuplicateCable)
    );
}

#[test]
fn cycles_are_refused() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let f1 = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    let f2 = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    // Boucle sur soi-même.
    assert_eq!(
        patch.connect(port(osc, "out"), port(osc, "pitch")),
        Err(PatchError::Cycle)
    );
    // Boucle à travers deux nœuds.
    patch.connect(port(f1, "out"), port(f2, "in")).unwrap();
    assert_eq!(
        patch.connect(port(f2, "out"), port(f1, "in")),
        Err(PatchError::Cycle)
    );
    assert_eq!(
        patch.connect(port(f2, "out"), port(f1, "cutoff")),
        Err(PatchError::Cycle)
    );
    assert_eq!(patch.validate(), Ok(()));
}

#[test]
fn topological_order_puts_sources_first() {
    let patch = Patch::default_synth();
    let order = patch.topological_order().unwrap();
    assert_eq!(order.len(), patch.nodes().len());
    let rank = |id: NodeId| order.iter().position(|&n| n == id).unwrap();
    for cable in patch.cables() {
        assert!(rank(cable.from.node) < rank(cable.to.node));
    }
}

#[test]
fn params_are_clamped_and_checked() {
    let mut patch = Patch::new();
    let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    assert_eq!(patch.set_param(filter, "cutoff", 1e9), Ok(20_000.0));
    assert_eq!(patch.set_param(filter, "cutoff", f32::NAN), Ok(2_000.0));
    assert_eq!(patch.set_param(osc, "waveform", 2.4), Ok(2.0));
    assert_eq!(patch.node(osc).unwrap().param("waveform"), Some(2.0));
    assert!(matches!(
        patch.set_param(filter, "nope", 1.0),
        Err(PatchError::UnknownParam { .. })
    ));
    assert_eq!(patch.validate(), Ok(()));
}

#[test]
fn json_round_trip_preserves_the_patch() {
    let mut patch = Patch::default_synth();
    let filter = patch.nodes()[1].id;
    patch.set_param(filter, "cutoff", 440.0).unwrap();
    patch.set_position(filter, [12.5, -3.0]).unwrap();
    let removed = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    patch.remove_node(removed).unwrap();

    let json = patch.to_json();
    let restored = Patch::from_json(&json).unwrap();
    assert_eq!(restored, patch);
    assert_eq!(restored.to_json(), json);

    // Les identifiants ne sont pas réutilisés après un aller-retour.
    let mut restored = restored;
    assert!(restored.add_node(ModuleKind::Lfo, [0.0, 0.0]) > removed);
}

#[test]
fn json_carries_the_format_version() {
    let json = Patch::new().to_json();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["version"], FORMAT_VERSION);
}

fn json_with(edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&Patch::default_synth().to_json()).unwrap();
    edit(&mut value);
    value.to_string()
}

#[test]
fn newer_or_missing_versions_are_refused() {
    let newer = json_with(|v| v["version"] = (FORMAT_VERSION + 1).into());
    assert_eq!(
        Patch::from_json(&newer),
        Err(PatchError::UnsupportedVersion(FORMAT_VERSION + 1))
    );
    // Même si le reste du document a changé de forme.
    assert_eq!(
        Patch::from_json(r#"{"version": 999, "modules": {}}"#),
        Err(PatchError::UnsupportedVersion(999))
    );
    assert!(matches!(
        Patch::from_json(r#"{"nodes": []}"#),
        Err(PatchError::Format(_))
    ));
    assert!(matches!(
        Patch::from_json("pas du json"),
        Err(PatchError::Format(_))
    ));
}

#[test]
fn invalid_documents_are_refused_on_load() {
    let cycle = json_with(|v| {
        let cables = v["cables"].as_array_mut().unwrap();
        let mut back = cables[0].clone();
        back["from"] = serde_json::json!({"node": 2, "port": "out"});
        back["to"] = serde_json::json!({"node": 2, "port": "cutoff"});
        cables.push(back);
    });
    assert_eq!(Patch::from_json(&cycle), Err(PatchError::Cycle));

    let out_of_range = json_with(|v| v["nodes"][1]["params"]["cutoff"] = 5.0.into());
    assert!(matches!(
        Patch::from_json(&out_of_range),
        Err(PatchError::ParamOutOfRange { .. })
    ));

    let duplicate_id = json_with(|v| v["nodes"][1]["id"] = 1.into());
    assert!(Patch::from_json(&duplicate_id).is_err());

    let id_beyond_counter = json_with(|v| v["next_id"] = 2.into());
    assert!(matches!(
        Patch::from_json(&id_beyond_counter),
        Err(PatchError::InvalidNodeId(_))
    ));

    // Le même contrôle s'applique à toute désérialisation serde.
    assert!(serde_json::from_str::<Patch>(&cycle).is_err());
}

#[test]
fn missing_params_take_their_default() {
    let json = json_with(|v| {
        v["nodes"][1]["params"]
            .as_object_mut()
            .unwrap()
            .remove("resonance");
    });
    let patch = Patch::from_json(&json).unwrap();
    assert_eq!(patch.nodes()[1].param("resonance"), Some(0.2));
}

/// Un patch enregistré avant l'arrivée du module « Clavier ».
const V1_PATCH: &str = r#"{
  "version": 1,
  "next_id": 5,
  "nodes": [
    {"id": 1, "kind": "oscillator", "position": [40.0, 60.0], "params": {"tune": 7.0}},
    {"id": 2, "kind": "vca", "position": [300.0, 60.0], "params": {}},
    {"id": 3, "kind": "envelope", "position": [40.0, 300.0], "params": {}},
    {"id": 4, "kind": "output", "position": [560.0, 60.0], "params": {}}
  ],
  "cables": [
    {"from": {"node": 1, "port": "out"}, "to": {"node": 2, "port": "in"}},
    {"from": {"node": 3, "port": "out"}, "to": {"node": 2, "port": "cv"}},
    {"from": {"node": 2, "port": "out"}, "to": {"node": 4, "port": "in"}}
  ]
}"#;

#[test]
fn piano_rolls_saved_before_version_5_keep_a_single_voice() {
    let saved = |version: u32| {
        format!(
            r#"{{"version":{version},"next_id":2,"cables":[],
            "nodes":[{{"id":1,"kind":"piano_roll","position":[0,0],"params":{{"bars":1}}}}]}}"#
        )
    };
    let old = Patch::from_json(&saved(4)).unwrap();
    assert_eq!(old.node(NodeId(1)).unwrap().param("voices"), Some(0.0));
    // Enregistré de nouveau, il est au format courant et garde sa voix.
    let again = Patch::from_json(&old.to_json()).unwrap();
    assert_eq!(again, old);

    // Un piano roll récent sans réglage de voix prend la valeur par défaut.
    let new = Patch::from_json(&saved(FORMAT_VERSION)).unwrap();
    assert_eq!(new.node(NodeId(1)).unwrap().param("voices"), Some(2.0));
}

#[test]
fn filtered_noise_saved_before_version_13_is_converted() {
    let saved = |version: u32, params: &str| {
        let json = format!(
            r#"{{"version":{version},"next_id":3,
            "macros":[{{"node":1,"param":"resonance"}},{{"node":1,"param":"level"}}],
            "cables":[
                {{"from":{{"node":2,"port":"out"}},"to":{{"node":1,"port":"param:lowpass"}}}},
                {{"from":{{"node":2,"port":"out"}},"to":{{"node":1,"port":"param:level"}}}}],
            "nodes":[{{"id":1,"kind":"filtered_noise","position":[0,0],"params":{{{params}}}}},
                {{"id":2,"kind":"lfo","position":[0,0],"params":{{}}}}]}}"#
        );
        let patch = Patch::from_json(&json).unwrap();
        // Enregistré de nouveau, il n'est pas converti une seconde fois.
        assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
        // Ce qui menait aux réglages disparus est retiré, le reste demeure.
        assert_eq!(patch.cables().len(), 1);
        assert_eq!(patch.macro_of(NodeId(1), "level"), Some(1));
        assert_eq!(patch.macro_of(NodeId(1), "resonance"), None);
        let node = patch.node(NodeId(1)).unwrap();
        for gone in ["resonance", "air", "highpass", "lowpass"] {
            assert_eq!(node.param(gone), None);
        }
        // La seconde bande se tait : le son reste celui d'une bande.
        assert_eq!(node.param("level2"), Some(0.0));
        node.param("width").unwrap()
    };
    let near = |width: f32, wanted: f32| (width - wanted).abs() < 0.05;
    // Jusqu'en version 9, des hertz, pour le do central : 100 % et 200 %.
    let params = r#""highpass":261.62557,"lowpass":523.25113,"resonance":1,"slope":1"#;
    assert!(near(saved(9, params), 41.42));
    // Valeurs par défaut de la version 9 : 200 et 1 000 Hz.
    assert!(near(saved(9, ""), 123.61));
    // En version 10 et 11, déjà des pourcentages.
    let params = r#""highpass":70,"lowpass":140,"resonance":0.9,"slope":0"#;
    assert!(near(saved(10, params), 41.42));
    assert!(near(
        saved(11, r#""highpass":50,"lowpass":200,"air":0.2"#),
        100.0
    ));
    // En version 12, une bande serrée reste serrée.
    assert!(near(saved(12, r#""highpass":99.7,"lowpass":100.3"#), 0.3));
    // Des coupures croisées donnent la bande la plus étroite.
    assert_eq!(saved(11, r#""highpass":150,"lowpass":80"#), 0.2);
}

#[test]
fn version_1_patches_gain_a_keyboard_wired_like_the_implicit_midi() {
    let patch = Patch::from_json(V1_PATCH).unwrap();
    let keyboard = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Keyboard)
        .expect("un clavier a été ajouté");
    assert_eq!(keyboard.id, NodeId(5));
    assert!(patch.cables().contains(&Cable {
        from: port(keyboard.id, "pitch"),
        to: port(NodeId(1), "pitch"),
    }));
    assert!(patch.cables().contains(&Cable {
        from: port(keyboard.id, "gate"),
        to: port(NodeId(3), "gate"),
    }));
    assert_eq!(patch.cables().len(), 5);
    // Le reste est intact, et le patch est désormais au format courant.
    assert_eq!(patch.node(NodeId(1)).unwrap().param("tune"), Some(7.0));
    let saved = patch.to_json();
    assert!(saved.contains(&format!("\"version\": {FORMAT_VERSION}")));
    assert_eq!(Patch::from_json(&saved).unwrap(), patch);
    // Même chemin pour l'état restauré par l'hôte.
    assert_eq!(serde_json::from_str::<Patch>(V1_PATCH).unwrap(), patch);
}

#[test]
fn keyboard_feeds_pitch_and_gate() {
    let mut patch = Patch::new();
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
    assert_eq!(
        patch.connect(port(keyboard, "pitch"), port(osc, "pitch")),
        Ok(())
    );
    assert_eq!(
        patch.connect(port(keyboard, "gate"), port(env, "gate")),
        Ok(())
    );
    assert_eq!(patch.node(keyboard).unwrap().param("octave"), Some(3.0));
}

#[test]
fn macros_point_at_continuous_parameters() {
    let mut patch = Patch::default_synth();
    let (osc, filter) = (patch.nodes()[0].id, patch.nodes()[1].id);
    let keyboard = patch.nodes()[5].id;
    assert_eq!(patch.macros().len(), MACRO_COUNT);
    assert!(patch.macros().iter().all(Option::is_none));

    assert_eq!(patch.assign_macro(0, filter, "cutoff"), Ok(()));
    assert_eq!(patch.macro_of(filter, "cutoff"), Some(0));
    let (node, index, param) = patch.macro_binding(0).unwrap();
    assert_eq!((node.node, index, param.id), (filter, 0, "cutoff"));

    // Ni liste de choix, ni réglage qui change la forme du graphe.
    assert!(patch.assign_macro(1, osc, "waveform").is_err());
    assert!(patch.assign_macro(1, keyboard, "voices").is_err());
    assert!(patch.assign_macro(1, filter, "nope").is_err());
    assert_eq!(
        patch.assign_macro(MACRO_COUNT, filter, "resonance"),
        Err(PatchError::UnknownMacro(MACRO_COUNT))
    );

    // Un paramètre n'a qu'une macro : la réassigner la déplace.
    assert_eq!(patch.assign_macro(3, filter, "cutoff"), Ok(()));
    assert_eq!(patch.macro_of(filter, "cutoff"), Some(3));
    assert_eq!(patch.macros()[0], None);
    assert_eq!(patch.validate(), Ok(()));

    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(restored, patch);

    patch.clear_macro(3);
    assert_eq!(patch.macro_of(filter, "cutoff"), None);
}

#[test]
fn removing_a_module_frees_its_macros() {
    let mut patch = Patch::default_synth();
    let filter = patch.nodes()[1].id;
    patch.assign_macro(2, filter, "resonance").unwrap();
    patch.remove_node(filter).unwrap();
    assert!(patch.macros().iter().all(Option::is_none));
    assert_eq!(patch.validate(), Ok(()));
}

#[test]
fn patches_saved_without_macros_still_load() {
    let json = json_with(|v| {
        v.as_object_mut().unwrap().remove("macros");
    });
    let patch = Patch::from_json(&json).unwrap();
    assert_eq!(patch, Patch::default_synth());

    let dangling =
        json_with(|v| v["macros"][0] = serde_json::json!({"node": 99, "param": "cutoff"}));
    assert!(Patch::from_json(&dangling).is_err());
}

#[test]
fn normalizing_a_parameter_round_trips() {
    for kind in ModuleKind::ALL {
        for param in kind.params() {
            assert_eq!(param.normalize(param.min), 0.0, "{}", param.id);
            assert!((param.normalize(param.max) - 1.0).abs() < 1e-6);
            assert_eq!(param.denormalize(0.0), param.min);
            assert_eq!(param.denormalize(1.0), param.max);
            let back = param.denormalize(param.normalize(param.default));
            let tolerance = (param.max - param.min) * 1e-4;
            assert!((back - param.default).abs() <= tolerance, "{}", param.id);
        }
    }
    // Milieu géométrique de 20 Hz et 20 kHz.
    let cutoff = &ModuleKind::Filter.params()[0];
    assert!((cutoff.denormalize(0.5) - 632.5).abs() < 1.0);
}

#[test]
fn factory_presets_are_valid_and_laid_out() {
    let presets = factory_presets();
    assert!(presets.len() >= 5);
    for (name, patch) in &presets {
        assert_eq!(patch.validate(), Ok(()), "{name}");
        assert!(patch.nodes().iter().any(|n| n.kind.is_output()), "{name}");
        assert_eq!(
            &Patch::from_json(&patch.to_json()).unwrap(),
            patch,
            "{name}"
        );
        // Aucun module n'est posé sur un autre, et le signal va vers la droite.
        for (index, node) in patch.nodes().iter().enumerate() {
            assert!(
                patch.nodes()[..index]
                    .iter()
                    .all(|n| n.position != node.position),
                "{name}"
            );
        }
        for cable in patch.cables() {
            let from = patch.node(cable.from.node).unwrap().position[0];
            let to = patch.node(cable.to.node).unwrap().position[0];
            assert!(from < to, "{name}");
        }
    }
    let mut names: Vec<&str> = presets.iter().map(|(name, _)| *name).collect();
    names.dedup();
    assert_eq!(names.len(), presets.len());
}

#[test]
fn piano_roll_notes_are_sorted_checked_and_saved() {
    let mut patch = Patch::new();
    let roll = patch.add_node(ModuleKind::PianoRoll, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let note = |start, length, note| ClipNote {
        start,
        length,
        note,
        velocity: 1.0,
        controls: [0.0; 3],
    };
    patch
        .set_notes(
            roll,
            vec![note(2.0, 1.0, 64), note(0.0, 0.5, 60), note(1.0, 0.25, 67)],
        )
        .unwrap();
    let starts: Vec<f32> = patch
        .node(roll)
        .unwrap()
        .notes()
        .iter()
        .map(|n| n.start)
        .collect();
    assert_eq!(starts, [0.0, 1.0, 2.0]);
    assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);

    assert_eq!(
        patch.set_notes(osc, vec![note(0.0, 1.0, 60)]),
        Err(PatchError::InvalidNotes(osc))
    );
    for bad in [
        note(-1.0, 1.0, 60),
        note(0.0, 0.0, 60),
        note(f32::NAN, 1.0, 60),
        note(0.0, 1.0, 200),
    ] {
        assert_eq!(
            patch.set_notes(roll, vec![bad]),
            Err(PatchError::InvalidNotes(roll))
        );
    }
    assert_eq!(
        patch.node(roll).unwrap().notes().len(),
        3,
        "le patch est resté intact"
    );
    assert_eq!(
        patch.connect(port(roll, "pitch"), port(osc, "pitch")),
        Ok(())
    );
}

#[test]
fn module_identifiers_match_the_file_format() {
    assert!(
        ModuleKind::ALL
            .iter()
            .all(|kind| ModuleKind::EVERY.contains(kind))
    );
    for (index, kind) in ModuleKind::EVERY.into_iter().enumerate() {
        assert!(
            !ModuleKind::EVERY[..index].contains(&kind),
            "{kind:?} en double"
        );
        assert_eq!(serde_json::to_value(kind).unwrap(), kind.id());
        assert_eq!(ModuleKind::from_id(kind.id()), Some(kind));
    }
    assert_eq!(ModuleKind::from_id("theremin"), None);
}

/// Patch de départ dont le filtre est regroupé dans un sous-patch. Renvoie
/// le patch, le sous-patch et le filtre.
fn patch_with_grouped_filter() -> (Patch, NodeId, NodeId) {
    let mut patch = Patch::default_synth();
    let filter = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Filter)
        .unwrap()
        .id;
    let group = patch.group(&[filter]).unwrap();
    (patch, group, filter)
}

#[test]
fn a_macro_can_drive_a_parameter_inside_a_subpatch() {
    let (mut patch, group, filter) = patch_with_grouped_filter();
    patch
        .assign_macro_at(0, &[group], filter, "cutoff")
        .unwrap();
    assert_eq!(patch.macro_of_at(&[group], filter, "cutoff"), Some(0));
    assert_eq!(
        patch.macro_of(filter, "cutoff"),
        None,
        "pas au niveau principal"
    );
    let (target, index, param) = patch.macro_binding(0).unwrap();
    assert_eq!(
        (target.path.as_slice(), target.node),
        (&[group][..], filter)
    );
    assert_eq!((index, param.id), (0, "cutoff"));
    assert_eq!(patch.macro_node(target).unwrap().kind, ModuleKind::Filter);

    // Le chemin est enregistré avec le patch.
    let again = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(again, patch);

    // Un chemin qui ne mène nulle part est refusé.
    assert!(
        patch
            .assign_macro_at(1, &[filter], filter, "cutoff")
            .is_err()
    );
    assert!(patch.assign_macro_at(1, &[group], group, "cutoff").is_err());
}

#[test]
fn macros_follow_what_happens_to_their_subpatch() {
    // Le module disparaît à l'intérieur du sous-patch : le patch principal
    // ne le voit pas, `prune_macros` libère la macro.
    let (mut patch, group, filter) = patch_with_grouped_filter();
    patch
        .assign_macro_at(0, &[group], filter, "cutoff")
        .unwrap();
    assert!(!patch.prune_macros(), "rien à libérer");
    patch
        .subpatch_mut(&[group])
        .unwrap()
        .remove_node(filter)
        .unwrap();
    assert!(patch.prune_macros());
    assert_eq!(patch.macros()[0], None);
    // Les câbles du groupe branchés sur ses prises partent aussi.
    assert!(patch.prune_connectors());
    assert!(Patch::from_json(&patch.to_json()).is_ok());

    // Le sous-patch entier est supprimé : ses macros partent avec lui.
    let (mut patch, group, filter) = patch_with_grouped_filter();
    patch
        .assign_macro_at(3, &[group], filter, "resonance")
        .unwrap();
    patch.remove_node(group).unwrap();
    assert_eq!(patch.macros()[3], None);
}

#[test]
fn scripts_name_macros_inside_subpatches_by_their_path() {
    let (mut patch, group, filter) = patch_with_grouped_filter();
    patch
        .assign_macro_at(1, &[group], filter, "cutoff")
        .unwrap();
    let script = to_script(&patch);
    assert!(
        script.contains("macro 2 = sub_patch1.filter1.cutoff"),
        "{script}"
    );
    // Relu, le script désigne le même réglage (les identifiants changent).
    let read = from_script(&script).unwrap();
    let (target, _, param) = read.macro_binding(1).unwrap();
    assert_eq!((target.path.len(), param.id), (1, "cutoff"));
    assert_eq!(read.macro_node(target).unwrap().kind, ModuleKind::Filter);
    assert_eq!(to_script(&read), script);

    let error = from_script("f = filter()\nmacro 1 = ailleurs.f.cutoff").unwrap_err();
    assert_eq!(error.line, 2);
    assert!(error.message.contains("ailleurs"), "{error}");
}

#[test]
fn every_setting_but_structural_ones_has_a_jack() {
    for kind in ModuleKind::EVERY {
        let params = kind.params();
        let jacks: Vec<usize> = kind.modulable_params().collect();
        // La dernière entrée coupe le module.
        let mute = kind.inputs().len() + jacks.len();
        assert_eq!(kind.input_count(), mute + 1);
        assert_eq!(kind.mute_input(), mute);
        assert_eq!(kind.input_index(MUTE_PORT), Some(mute));
        assert_eq!(kind.input_id(mute).as_deref(), Some(MUTE_PORT));
        assert_eq!(kind.input_port(mute).unwrap().value, ValueKind::Binary);
        assert_eq!(kind.param_of_input(mute), None);
        for (index, param) in params.iter().enumerate() {
            let input = kind.input_of_param(index);
            assert_eq!(input.is_some(), !param.structural, "{kind:?}.{}", param.id);
            let Some(input) = input else { continue };
            assert_eq!(kind.param_of_input(input), Some(index));
            let id = kind.input_id(input).unwrap();
            assert_eq!(id, format!("param:{}", param.id));
            assert_eq!(kind.input_index(&id), Some(input));
            assert_eq!(kind.input_port(input).unwrap().kind, SignalKind::Control);
        }
        // Les ports ordinaires gardent leur rang.
        for (index, port) in kind.inputs().iter().enumerate() {
            assert_eq!(kind.input_index(port.id), Some(index));
            assert_eq!(kind.param_of_input(index), None);
        }
    }
    assert_eq!(ModuleKind::Filter.input_index("param:voices"), None);
    assert_eq!(ModuleKind::Keyboard.input_index("param:voices"), None);
}

#[test]
fn a_cable_on_a_param_jack_survives_the_file_and_the_script() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let filter = patch.add_node(ModuleKind::Filter, [100.0, 0.0]);
    patch
        .connect(
            PortRef::new(lfo, "out"),
            PortRef::new(filter, "param:resonance"),
        )
        .unwrap();
    let json = patch.to_json();
    assert_eq!(Patch::from_json(&json).unwrap(), patch);

    let script = to_script(&patch);
    assert!(script.contains(".param.resonance"), "{script}");
    let back = from_script(&script).unwrap();
    assert_eq!(back.cables().len(), 1);
    assert_eq!(back.cables()[0].to.port, "param:resonance");
}

#[test]
fn the_first_tempo_module_of_the_main_patch_sets_the_tempo() {
    let mut patch = Patch::new();
    assert_eq!(patch.tempo_module(), None);
    patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let first = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    assert_eq!(patch.tempo_module(), Some(first));
    assert_eq!(patch.node(first).unwrap().param("bpm"), Some(120.0));
    assert!(patch.set_param(first, "bpm", 400.0).is_ok());
    assert_eq!(patch.node(first).unwrap().param("bpm"), Some(300.0));
    assert_eq!(ModuleKind::from_id("tempo"), Some(ModuleKind::Tempo));
}

#[test]
fn a_tempo_program_is_checked_and_saved() {
    let mut patch = Patch::new();
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let program = "60@20s 120@10s >40@5s".to_owned();
    patch.set_program(tempo, program.clone()).unwrap();
    // Un tempo hors plage, une durée nulle ou un autre module : refusés.
    for bad in ["500@1s", "60@0s"] {
        assert!(matches!(
            patch.set_program(tempo, bad.to_owned()),
            Err(PatchError::InvalidProgram(id, _)) if id == tempo
        ));
    }
    assert!(patch.set_program(osc, program.clone()).is_err());
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(restored.node(tempo).unwrap().program(), program);
    assert_eq!(restored.node(tempo).unwrap().segments().len(), 3);
    assert_eq!(restored.node(tempo).unwrap().param("loop"), Some(1.0));
}

#[test]
fn a_pattern_is_checked_saved_and_scripted() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let text = "c3 [e3 g3] // arpège\n<a3 [c4,e4]>".to_owned();
    patch.set_program(pattern, text.clone()).unwrap();
    assert!(matches!(
        patch.set_program(pattern, "c3 h3".to_owned()),
        Err(PatchError::InvalidProgram(id, _)) if id == pattern
    ));
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    let node = restored.node(pattern).unwrap();
    assert_eq!(node.program(), text);
    assert_eq!(node.pattern().cycles, 2);
    assert_eq!(node.pattern().voices(), 2);
    let script = crate::to_script(&patch);
    assert!(script.contains("pattern("), "{script}");
    let back = crate::from_script(&script).unwrap();
    let node = back.nodes().iter().find(|n| n.kind == ModuleKind::Pattern);
    assert_eq!(node.unwrap().program(), text);
}

#[test]
fn a_new_pattern_plays_something_right_away() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let node = patch.node(pattern).unwrap();
    assert_eq!(node.program(), crate::DEFAULT_PATTERN);
    assert!(!node.pattern().notes.is_empty());
    // Les autres modules à programme partent vides : sans programme, le
    // tempo reste celui du réglage.
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    assert_eq!(patch.node(tempo).unwrap().program(), "");
}

#[test]
fn the_seed_of_a_pattern_changes_its_draw() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch
        .set_program(pattern, "c3*8? [e3 | g3]".to_owned())
        .unwrap();
    let first = patch.node(pattern).unwrap().pattern();
    assert_eq!(patch.node(pattern).unwrap().pattern(), first);
    patch.set_param(pattern, "seed", 5.0).unwrap();
    assert_ne!(patch.node(pattern).unwrap().pattern(), first);
}

#[test]
fn a_version_8_program_is_read_as_text() {
    let json = json_with(|value| {
        value["version"] = 8.into();
        value["nodes"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": 99, "kind": "tempo", "position": [0.0, 0.0],
                "program": [
                    {"seconds": 20.0, "bpm": 60.0},
                    {"seconds": 5.0, "bpm": 40.0, "ramp": true}
                ]
            }));
        value["next_id"] = 100.into();
    });
    let patch = Patch::from_json(&json).unwrap();
    assert_eq!(patch.node(NodeId(99)).unwrap().program(), "60@20s >40@5s");
}

#[test]
fn any_module_can_be_renamed_saved_and_scripted() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    patch
        .set_label(osc, Some("Basse \"grave\"".to_owned()))
        .unwrap();
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(
        restored.node(osc).unwrap().label.as_deref(),
        Some("Basse \"grave\"")
    );
    let back = crate::from_script(&crate::to_script(&patch)).unwrap();
    let node = back
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Oscillator);
    assert_eq!(node.unwrap().label.as_deref(), Some("Basse \"grave\""));
    // Un nom vide rend celui du type.
    patch.set_label(osc, Some("  ".to_owned())).unwrap();
    assert_eq!(patch.node(osc).unwrap().label, None);
}

#[test]
fn a_copied_module_is_pasted_with_its_settings_and_without_its_cables() {
    let mut patch = Patch::default_synth();
    let pattern = patch.add_node(ModuleKind::Pattern, [10.0, 20.0]);
    patch.set_program(pattern, "c3 e3".to_owned()).unwrap();
    patch.set_param(pattern, "transpose", 7.0).unwrap();
    patch.set_param(pattern, "cued", 1.0).unwrap();
    patch.set_cues(pattern, "2 4-5").unwrap();
    let clip = patch.to_clip(&[pattern]).unwrap();
    let cables = patch.cables().len();
    let [copy] = patch.paste(&clip, Some([50.0, 60.0]))[..] else {
        panic!("un module posé");
    };
    assert_ne!(copy, pattern);
    let (original, pasted) = (patch.node(pattern).unwrap(), patch.node(copy).unwrap());
    assert_eq!(pasted.position, [50.0, 60.0]);
    assert_eq!(pasted.program(), "c3 e3");
    assert_eq!(pasted.param("transpose"), Some(7.0));
    assert_eq!(pasted.cues(), original.cues());
    assert_eq!(patch.cables().len(), cables);
    assert!(patch.validate().is_ok());
    // Sans position : à côté de l'original.
    let beside = patch.paste(&clip, None)[0];
    assert_eq!(patch.node(beside).unwrap().position, [50.0, 60.0]);
    // Un autre texte, ou un module qui ne se lit pas : rien n'est posé.
    let nodes = patch.nodes().len();
    let broken = r#"{"ear-modules": {"nodes": [{"id": 1, "kind": "rien"}], "cables": []}}"#;
    for text in ["c3 e3", "{}", broken] {
        assert_eq!(patch.paste(text, None), [], "{text}");
    }
    assert_eq!(patch.nodes().len(), nodes);
    assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
}

#[test]
fn modules_copied_together_are_pasted_with_the_cables_between_them() {
    let mut patch = Patch::default_synth();
    let cable = patch.cables()[0].clone();
    let both = [cable.from.node, cable.to.node];
    let between = |patch: &Patch, nodes: &[NodeId]| {
        let of = |port: &PortRef| nodes.iter().position(|&n| n == port.node);
        patch
            .cables()
            .iter()
            .filter_map(|c| {
                let (from, to) = (of(&c.from)?, of(&c.to)?);
                Some((from, c.from.port.clone(), to, c.to.port.clone()))
            })
            .collect::<Vec<_>>()
    };
    // Dans l'ordre du patch, qui est celui des copies.
    let originals: Vec<NodeId> = patch
        .nodes()
        .iter()
        .map(|n| n.id)
        .filter(|id| both.contains(id))
        .collect();
    let wired = between(&patch, &originals);
    assert!(!wired.is_empty());
    let clip = patch.to_clip(&both).unwrap();
    let (nodes, cables) = (patch.nodes().len(), patch.cables().len());
    let copies = patch.paste(&clip, Some([1000.0, 500.0]));
    assert_eq!(patch.nodes().len(), nodes + 2);
    // Les câbles qui les reliaient, et aucun vers le reste.
    assert_eq!(patch.cables().len(), cables + wired.len());
    assert_eq!(between(&patch, &copies), wired);
    // La disposition est gardée, le coin haut gauche à l'endroit donné.
    let place = |patch: &Patch, id: NodeId| patch.node(id).unwrap().position;
    let [a, b] = [place(&patch, originals[0]), place(&patch, originals[1])];
    let [c, d] = [place(&patch, copies[0]), place(&patch, copies[1])];
    assert_eq!([d[0] - c[0], d[1] - c[1]], [b[0] - a[0], b[1] - a[1]]);
    assert_eq!([c[0].min(d[0]), c[1].min(d[1])], [1000.0, 500.0]);
    assert!(patch.validate().is_ok());
    assert_eq!(patch.to_clip(&[]), None);
}

#[test]
fn a_recorder_names_its_files() {
    let mut patch = Patch::new();
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
    let name = |patch: &Patch| patch.node(recorder).unwrap().file_name.clone();
    // Ni dossier ni extension dans le nom.
    patch
        .set_file_name(recorder, Some(" ../Mon morceau.WAV ".to_owned()))
        .unwrap();
    assert_eq!(name(&patch).as_deref(), Some("Mon morceau"));
    // Gardé avec le projet, et dans le script.
    assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
    let script = crate::to_script(&patch);
    assert!(script.contains("file=\"Mon morceau\""), "{script}");
    assert_eq!(name(&crate::from_script(&script).unwrap()), name(&patch));
    patch
        .set_file_name(recorder, Some("  ".to_owned()))
        .unwrap();
    assert_eq!(name(&patch), None);
}

#[test]
fn a_song_without_a_form_is_as_long_as_its_longest_source() {
    let mut patch = Patch::new();
    assert_eq!(patch.song_bars(), None);
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, "<c3 e3 g3>".to_owned()).unwrap();
    patch.add_node(ModuleKind::Sequencer, [0.0, 0.0]);
    assert_eq!(patch.song_bars(), Some(3));
    // Une source qui attend son départ compte jusqu'à la fin de son dernier.
    patch.set_param(pattern, "cued", 1.0).unwrap();
    patch.set_cues(pattern, "7").unwrap();
    assert_eq!(patch.song_bars(), Some(9));
    // Une forme donne sa longueur.
    patch.set_form("A@4 B@2".to_owned()).unwrap();
    assert_eq!(patch.song_bars(), Some(6));
    // « Tout » se garde avec la boucle.
    patch.set_playback_loop(crate::PlaybackLoop {
        enabled: true,
        whole: true,
        ..Default::default()
    });
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert!(restored.playback_loop().whole);
}

#[test]
fn the_playback_loop_is_saved_with_the_patch() {
    let mut patch = Patch::new();
    assert_eq!(patch.playback_loop().beats(patch.bar()), None);
    assert!(
        !patch.to_json().contains("playback_loop"),
        "rien d'écrit par défaut"
    );
    patch.set_playback_loop(crate::PlaybackLoop {
        enabled: true,
        start: 5,
        end: 8,
        whole: false,
    });
    // De la mesure 5 à la fin de la mesure 8 : quatre mesures.
    assert_eq!(patch.playback_loop().beats(patch.bar()), Some((16.0, 32.0)));
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(restored.playback_loop(), patch.playback_loop());
    // Des mesures à l'envers ou nulles sont remises dans l'ordre.
    patch.set_playback_loop(crate::PlaybackLoop {
        enabled: true,
        start: 0,
        end: 0,
        whole: false,
    });
    assert_eq!(patch.playback_loop().beats(patch.bar()), Some((0.0, 4.0)));
}

#[test]
fn the_tempo_is_saved_with_the_patch() {
    let mut patch = Patch::new();
    assert_eq!(patch.tempo(), 120.0);
    assert!(!patch.to_json().contains("tempo"), "rien d'écrit à 120");
    patch.set_tempo(87.5);
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(restored.tempo(), 87.5);
    assert_eq!(restored, patch);
    patch.set_tempo(5_000.0);
    assert_eq!(patch.tempo(), crate::TEMPO_RANGE.1);

    // Un module « Tempo » l'emporte, et suit ce qu'on règle.
    let module = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    patch.set_param(module, "bpm", 90.0).unwrap();
    assert_eq!(patch.tempo(), 90.0);
    patch.set_tempo(100.0);
    assert_eq!(patch.node(module).unwrap().param("bpm"), Some(100.0));
    let restored = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(restored.tempo(), 100.0);
}

#[test]
fn two_note_sources_on_one_pitch_input_are_spotted() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 200.0]);
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 400.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [300.0, 0.0]);
    let pitch = PortRef::new(osc, "pitch");
    patch
        .connect(PortRef::new(keys, "pitch"), pitch.clone())
        .unwrap();
    patch
        .connect(PortRef::new(lfo, "out"), pitch.clone())
        .unwrap();
    // Un LFO sur la hauteur, c'est un vibrato : pas une source de notes.
    assert_eq!(patch.pitch_sources(&pitch), [keys]);
    patch
        .connect(PortRef::new(pattern, "pitch"), pitch.clone())
        .unwrap();
    assert_eq!(patch.pitch_sources(&pitch), [keys, pattern]);
    assert!(!patch.plays_pitch(&PortRef::new(keys, "gate")));

    // Un motif dans un groupe, montré par un connecteur, en est une aussi.
    let group = patch.group(&[pattern]).unwrap();
    let out = patch.node(group).unwrap().output(0).unwrap().id;
    assert!(patch.plays_pitch(&PortRef::new(group, &out)));
    assert_eq!(patch.pitch_sources(&pitch).len(), 2);
}

#[test]
fn every_module_of_the_add_menu_has_one_category() {
    let mut listed: Vec<ModuleKind> = crate::ModuleCategory::ALL
        .into_iter()
        .flat_map(crate::ModuleCategory::kinds)
        .collect();
    assert_eq!(listed.len(), ModuleKind::ALL.len());
    listed.sort_by_key(|kind| kind.id());
    listed.dedup();
    assert_eq!(listed.len(), ModuleKind::ALL.len());
    assert_eq!(
        ModuleKind::Microphone.category(),
        Some(crate::ModuleCategory::Input)
    );
    assert_eq!(ModuleKind::SubPatch.category(), None);
}

#[test]
fn instruments_follow_the_one_chosen_on_the_midi_keyboard() {
    let mut patch = Patch::new();
    let input = patch.add_node(ModuleKind::MidiInput, [0.0, 0.0]);
    let linked = patch.add_node(ModuleKind::Instrument, [300.0, 0.0]);
    let alone = patch.add_node(ModuleKind::Instrument, [300.0, 300.0]);
    patch
        .connect(PortRef::new(input, "gate"), PortRef::new(linked, "gate"))
        .unwrap();
    let program = |patch: &Patch, id| patch.node(id).unwrap().param("program");
    assert!(patch.follow_program(0, 40));
    assert_eq!(program(&patch, linked), Some(40.0));
    assert_eq!(program(&patch, alone), Some(0.0), "pas branché");
    assert!(!patch.follow_program(0, 40), "déjà choisi");
    assert!(!patch.follow_program(9, 1), "canal de la batterie");

    // Un seul canal écouté, puis plus du tout.
    patch.set_param(input, "channel", 2.0).unwrap();
    assert!(!patch.follow_program(0, 1));
    assert!(patch.follow_program(1, 1));
    patch.set_param(input, "follow", 0.0).unwrap();
    assert!(!patch.follow_program(1, 2));

    // Dans un groupe aussi.
    patch.set_param(input, "follow", 1.0).unwrap();
    let mut outer = Patch::new();
    outer.add_subpatch(patch, None, [0.0, 0.0]);
    assert!(outer.follow_program(1, 3));
}

#[test]
fn midi_modules_are_written_in_scripts() {
    let patch = from_script(
        r#"
        entree = midi_input(device="Piano", channel=2)
        sortie = midi_output(device="Piano", program=40)
        entree.gate -> sortie.gate
        "#,
    )
    .unwrap();
    let again = from_script(&to_script(&patch)).unwrap();
    for patch in [patch, again] {
        assert_eq!(patch.nodes()[0].device.as_deref(), Some("Piano"));
        assert_eq!(patch.nodes()[1].device.as_deref(), Some("Piano"));
        assert_eq!(patch.cables().len(), 1);
    }
}

#[test]
fn note_ports_come_in_the_same_order_everywhere() {
    let order = ["pitch", "gate", "velocity"];
    for kind in ModuleKind::EVERY {
        for ports in [kind.inputs(), kind.outputs()] {
            let ranks: Vec<usize> = ports
                .iter()
                .filter_map(|port| order.iter().position(|&id| id == port.id))
                .collect();
            assert!(ranks.is_sorted(), "{}", kind.label());
        }
    }
}

#[test]
fn group_ports_follow_the_modules_not_the_order_of_the_cables() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let low = patch.add_node(ModuleKind::Instrument, [300.0, 400.0]);
    let high = patch.add_node(ModuleKind::Instrument, [300.0, 0.0]);
    // Câbles tirés dans le désordre.
    for (node, port) in [
        (low, "gate"),
        (high, "gate"),
        (low, "pitch"),
        (high, "pitch"),
    ] {
        patch
            .connect(PortRef::new(keys, port), PortRef::new(node, port))
            .unwrap();
    }
    let group = patch.group(&[low, high]).unwrap();
    let shown: Vec<PortRef> = patch
        .node(group)
        .and_then(Node::inner)
        .unwrap()
        .connectors()
        .iter()
        .map(|c| c.port.clone())
        .collect();
    assert_eq!(
        shown,
        [
            PortRef::new(high, "pitch"),
            PortRef::new(high, "gate"),
            PortRef::new(low, "pitch"),
            PortRef::new(low, "gate"),
        ]
    );
    assert_eq!(patch.cables().len(), 4);
}

#[test]
fn the_muted_outputs_of_older_patches_mute_their_module() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let mut raw: serde_json::Value = serde_json::from_str(&patch.to_json()).unwrap();
    assert_eq!(raw["nodes"][0].get("muted"), None, "rien à écrire");
    raw["version"] = 13.into();
    raw["nodes"][0]["muted"] = serde_json::json!(["out"]);
    let read = Patch::from_json(&raw.to_string()).unwrap();
    assert!(read.node(osc).unwrap().muted);
    let again = Patch::from_json(&read.to_json()).unwrap();
    assert!(again.node(osc).unwrap().muted);
}

#[test]
fn each_port_tells_what_kind_of_value_goes_through_it() {
    let input = |kind: ModuleKind, id: &str| {
        let index = kind.input_index(id).unwrap();
        kind.input_port(index).unwrap().value
    };
    let sequencer = ModuleKind::Sequencer;
    assert_eq!(input(sequencer, "param:gate"), ValueKind::Continuous);
    assert_eq!(input(sequencer, "param:rate"), ValueKind::Discrete);
    assert_eq!(input(sequencer, "param:pitch1"), ValueKind::Discrete);
    assert_eq!(input(sequencer, "param:on1"), ValueKind::Binary);
    assert_eq!(input(ModuleKind::Envelope, "gate"), ValueKind::Binary);
    assert_eq!(input(ModuleKind::Curve, "trigger"), ValueKind::Pulse);
    // Une sortie « Gate » a la même forme partout.
    for port in ModuleKind::ALL.iter().flat_map(|kind| kind.outputs()) {
        assert_eq!(port.id == "gate", port.value == ValueKind::Binary);
    }
}

#[test]
fn the_sound_goes_straight_through_a_bypassed_module() {
    let routes = |kind| {
        let mut patch = Patch::new();
        let id = patch.add_node(kind, [0.0, 0.0]);
        patch.node(id).unwrap().bypass_routes()
    };
    assert_eq!(routes(ModuleKind::Filter), [(0, 0)]);
    assert_eq!(
        routes(ModuleKind::Compressor),
        [(0, 0)],
        "sans la détection"
    );
    assert_eq!(routes(ModuleKind::Reverb), [(0, 0), (0, 1)]);
    assert_eq!(routes(ModuleKind::SurroundPan), [(0, 0), (0, 1)]);
    let mixed: Vec<(usize, usize)> = (0..crate::MIXER_SLOTS).map(|input| (input, 0)).collect();
    assert_eq!(routes(ModuleKind::Mixer), mixed);
    for kind in [
        ModuleKind::Oscillator,
        ModuleKind::Output,
        ModuleKind::Transcriber,
        ModuleKind::Curve,
    ] {
        assert_eq!(routes(kind), [], "{kind:?}");
    }

    let mut patch = Patch::new();
    let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
    patch.set_bypassed(vca, true).unwrap();
    let read = Patch::from_json(&patch.to_json()).unwrap();
    assert!(read.node(vca).unwrap().bypassed);
}

#[test]
fn the_form_is_checked_saved_and_unfolds_the_patterns() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch
        .set_program(pattern, "A: c3 e3\nB: g3".to_owned())
        .unwrap();
    assert!(patch.form().is_empty());
    assert_eq!(patch.node(pattern).unwrap().pattern().cycles, 1);
    // Une forme illisible est refusée, et l'ancienne reste.
    patch.set_form("A@2 B".to_owned()).unwrap();
    let error = patch.set_form("A@2 [B]".to_owned()).unwrap_err();
    assert_eq!(error.span, 4..5);
    assert_eq!(patch.form_text(), "A@2 B");
    let form = patch.form();
    assert_eq!(form.bars(), 6);
    let node = patch.node(pattern).unwrap();
    assert_eq!(node.pattern_in(&form).cycles, 6);
    assert_eq!(node.played_notes_in(&form).len(), 8);
    // Elle s'écrit dans le fichier ; un patch sans forme n'en parle pas.
    let json = patch.to_json();
    assert!(json.contains("\"form\": \"A@2 B\""));
    assert_eq!(Patch::from_json(&json).unwrap(), patch);
    patch.set_form(String::new()).unwrap();
    assert!(!patch.to_json().contains("form"));
    // Une forme illisible dans un fichier ne fait pas perdre le patch.
    let broken = json.replace("A@2 B", "A@@");
    assert!(Patch::from_json(&broken).unwrap().form().is_empty());
}

#[test]
fn the_song_preset_fills_every_section_of_its_form() {
    let presets = factory_presets();
    let (_, song) = presets.iter().find(|(name, _)| *name == "Morceau").unwrap();
    let form = song.form();
    assert_eq!(form.bars(), 22);
    assert!(song.tempo_module().is_some());
    let names = form.names();
    let mut tracks = 0;
    for node in song.nodes() {
        let text = node.program();
        if !matches!(node.kind, ModuleKind::Pattern | ModuleKind::Percussion) {
            continue;
        }
        tracks += 1;
        // Aucune section écrite n'est étrangère à la forme.
        let sections = crate::pattern_sections(text);
        assert!(!sections.blocks.is_empty(), "{:?}", node.label);
        for block in &sections.blocks {
            for name in &block.names {
                assert!(names.contains(&name.as_str()), "{name}");
            }
        }
        // Le module joue jusqu'à la dernière mesure du morceau.
        let pattern = node.pattern_in(&form);
        assert_eq!(pattern.cycles, 22, "{:?}", node.label);
        let last = pattern
            .notes
            .iter()
            .map(|note| note.start)
            .fold(0.0, f64::max);
        assert!(last >= 84.0, "{:?} {last}", node.label);
    }
    assert_eq!(tracks, 4);
}

#[test]
fn the_time_signature_sets_the_length_of_bars_everywhere() {
    let mut patch = Patch::new();
    assert_eq!(patch.time_signature().to_string(), "4/4");
    // Sans chiffrage écrit, le fichier ne le mentionne pas.
    assert!(!patch.to_json().contains("signature"));
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, "c4 e4 g4".to_owned()).unwrap();
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
    patch.set_program(curve, "0 1@2m >0@3t".to_owned()).unwrap();
    patch.set_time_signature("3/4".parse().unwrap());
    assert_eq!(patch.bar(), 3.0);
    // Un cycle de motif dure une mesure : trois temps, une note par temps.
    let form = patch.form();
    let played = patch.node(pattern).unwrap().pattern_in(&form);
    assert_eq!(played.length(), 3.0);
    let starts: Vec<f64> = played.notes.iter().map(|note| note.start).collect();
    assert_eq!(starts, [0.0, 1.0, 2.0]);
    // Les durées en mesures d'un programme suivent.
    let lengths: Vec<f32> = patch
        .node(curve)
        .unwrap()
        .segments_in(patch.bar())
        .iter()
        .map(|segment| segment.length)
        .collect();
    assert_eq!(lengths, [3.0, 6.0, 3.0]);
    // La boucle et la forme comptent en mesures du chiffrage.
    patch.set_playback_loop(PlaybackLoop {
        enabled: true,
        start: 2,
        end: 3,
        whole: false,
    });
    assert_eq!(patch.playback_loop().beats(patch.bar()), Some((3.0, 9.0)));
    patch.set_form("A@2 B@4".to_owned()).unwrap();
    let form = patch.form();
    assert_eq!((form.bar(), form.beats()), (3.0, 18.0));
    assert_eq!(form.span(&form.parts[1]), (6.0, 18.0));
    // Le chiffrage est gardé avec le patch.
    let read = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(read.time_signature().to_string(), "3/4");
    assert_eq!(read, patch);
    // Un chiffrage qui n'existe pas est laissé de côté, à l'écriture comme
    // à la lecture.
    patch.set_time_signature(TimeSignature { count: 0, unit: 3 });
    assert_eq!(patch.time_signature().to_string(), "3/4");
    let odd = patch.to_json().replace("\"unit\": 4", "\"unit\": 5");
    assert_ne!(odd, patch.to_json());
    assert_eq!(
        Patch::from_json(&odd).unwrap().time_signature().to_string(),
        "4/4"
    );
    // Le 7/8 : trois temps et demi.
    patch.set_time_signature("7/8".parse().unwrap());
    let played = patch.node(pattern).unwrap().pattern_in(&patch.form());
    assert_eq!(played.bar, 3.5);
}

#[test]
fn the_phrases_of_a_module_are_played_by_the_patterns_that_call_them() {
    let mut patch = Patch::new();
    let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 200.0]);
    // Un module sans prise ni réglage, qui garde un texte.
    assert!(ModuleKind::Phrases.has_program() && !ModuleKind::Phrases.plays_pattern());
    assert!(ModuleKind::Phrases.inputs().is_empty() && ModuleKind::Phrases.outputs().is_empty());
    assert_eq!(patch.node(phrases).unwrap().program(), "");
    // L'appel se lit avant que la phrase existe : il reste muet.
    patch
        .set_program(pattern, "c3 $theme+12".to_owned())
        .unwrap();
    let played = |patch: &Patch| -> Vec<u8> {
        let pattern = patch.node(pattern).unwrap().pattern_in(&patch.form());
        pattern.notes.iter().map(|n| n.note).collect()
    };
    assert_eq!(played(&patch), [48]);
    patch
        .set_program(phrases, "theme: c4 e4".to_owned())
        .unwrap();
    assert_eq!(played(&patch), [48, 72, 76]);
    assert_eq!(patch.phrases().names().collect::<Vec<_>>(), ["theme"]);
    // Un texte illisible est refusé.
    assert!(patch.set_program(phrases, "c4 e4".to_owned()).is_err());
    assert!(
        patch
            .set_program(phrases, "theme: c4 [e4".to_owned())
            .is_err()
    );
    assert_eq!(played(&patch), [48, 72, 76]);
    // Les phrases d'un groupe valent pour tout le morceau, après celles du
    // patch principal.
    let group = patch.add_node(ModuleKind::SubPatch, [0.0, 400.0]);
    let inner = patch.subpatch_mut(&[group]).unwrap();
    let nested = inner.add_node(ModuleKind::Phrases, [0.0, 0.0]);
    inner
        .set_program(nested, "theme: a4\nbasse: c2".to_owned())
        .unwrap();
    let names: Vec<String> = patch.phrases().names().map(str::to_owned).collect();
    assert_eq!(names, ["basse", "theme"]);
    assert_eq!(patch.phrases().get("theme"), Some("c4 e4"));
    // Un module coupé ne donne plus ses phrases : celles du groupe restent.
    patch.set_muted(phrases, true).unwrap();
    assert_eq!(patch.phrases().get("theme"), Some("a4"));
    assert_eq!(played(&patch), [48, 81]);
    patch.set_muted(phrases, false).unwrap();
    // Le projet s'écrit et se relit, phrases comprises.
    let read = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(read, patch);
    assert_eq!(played(&read), [48, 72, 76]);
    assert_eq!(
        &from_script(&to_script(&patch)).unwrap().phrases(),
        &patch.phrases()
    );
}

#[test]
fn annotations_keep_their_content_and_size_in_files_scripts_and_copies() {
    let mut patch = Patch::new();
    let text = patch.add_node(ModuleKind::Text, [0.0, 0.0]);
    let image = patch.add_node(ModuleKind::Image, [400.0, 0.0]);
    patch
        .set_comment(text, "Le \"refrain\" :\nplus fort".to_owned())
        .unwrap();
    patch
        .set_image(image, Some("/images/plan de scène.png".to_owned()))
        .unwrap();
    patch.set_program_size(image, Some([640.0, 360.5])).unwrap();
    assert!(ModuleKind::Text.inputs().is_empty() && ModuleKind::Text.outputs().is_empty());
    assert!(ModuleKind::Image.inputs().is_empty() && ModuleKind::Image.outputs().is_empty());

    assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);
    let script = to_script(&patch);
    let read = from_script(&script).unwrap();
    assert_eq!(to_script(&read), script);
    assert_eq!(read.nodes()[0].comment(), "Le \"refrain\" :\nplus fort");
    assert_eq!(
        read.nodes()[1].image.as_deref(),
        Some("/images/plan de scène.png")
    );
    assert_eq!(read.nodes()[1].program_size, Some([640.0, 360.5]));

    let clip = patch.to_clip(&[text, image]).unwrap();
    let pasted = patch.paste(&clip, None);
    assert_eq!(pasted.len(), 2);
    assert_eq!(
        patch.node(pasted[0]).unwrap().comment(),
        "Le \"refrain\" :\nplus fort"
    );
    assert_eq!(
        patch.node(pasted[1]).unwrap().program_size,
        Some([640.0, 360.5])
    );
}
