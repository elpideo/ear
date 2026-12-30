use ear_patch::{ModuleKind, PortRef};
use egui_snarl::{InPin, InPinId, OutPin, OutPinId};

use super::*;
use crate::viewer::Viewer;
use egui_snarl::ui::SnarlViewer;

fn editor(patch: &Patch) -> PatchEditor {
    let dir = std::env::temp_dir().join(format!("ear-ui-tests-{}", std::process::id()));
    PatchEditor::new(patch, dir)
}

/// Dessine une image de l'éditeur, sans fenêtre.
fn frame(ctx: &egui::Context, editor: &mut PatchEditor, patch: &mut Patch) -> Vec<Change> {
    let mut changes = Vec::new();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            changes = editor.show(ui, patch);
        });
    });
    changes
}

fn snarl_id(editor: &PatchEditor, node: NodeId) -> SnarlId {
    editor
        .snarl
        .node_ids()
        .find(|&(_, &n)| n == node)
        .map(|(id, _)| id)
        .unwrap()
}

fn out_pin(editor: &PatchEditor, node: NodeId, output: usize) -> OutPin {
    editor.snarl.out_pin(OutPinId {
        node: snarl_id(editor, node),
        output,
    })
}

fn in_pin(editor: &PatchEditor, node: NodeId, input: usize) -> InPin {
    editor.snarl.in_pin(InPinId {
        node: snarl_id(editor, node),
        input,
    })
}

/// Exécute un geste de l'éditeur comme le ferait egui-snarl.
fn act(
    editor: &mut PatchEditor,
    patch: &mut Patch,
    gesture: impl FnOnce(&mut Viewer, &mut Snarl<NodeId>),
) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut removal = None;
    let macros = Vec::new();
    let heard = HashMap::new();
    let clipping = HashSet::new();
    let form = ear_patch::Form::default();
    let mut viewer = Viewer {
        patch,
        changes: &mut changes,
        status: &mut editor.status,
        removal: &mut removal,
        pressed: &mut editor.pressed,
        held_notes: editor.held_notes,
        sounding_notes: editor.sounding_notes,
        form: ("", &form),
        patterns: &mut editor.patterns,
        program_reading: None,
        pattern_positions: &editor.pattern_positions,
        curve_segments: &editor.curve_segments,
        playheads: &editor.playheads,
        driven_params: &editor.driven_params,
        shut: &editor.shut,
        macro_values: editor.macro_values,
        macros: &macros,
        path: &editor.path,
        macro_edit: &mut None,
        inside: !editor.path.is_empty(),
        open: &mut None,
        browse: &mut None,
        modules: &editor.modules,
        node_presets: &editor.node_presets,
        levels: &editor.levels,
        clipping: &clipping,
        scopes: &editor.scopes,
        help: &mut None,
        group_action: &mut None,
        devices: editor.devices.as_ref(),
        recorders: editor.recorders.as_ref(),
        recorder_requests: &mut editor.recorder_requests,
        pick_folder: &mut None,
        jacks: &mut editor.jacks,
        notes: &mut editor.notes,
        selected: &[],
        pin_menu: &mut editor.pin_menu,
        wire_into: &mut None,
        take: None,
        takes: &[],
        heard: &heard,
        key_action: &mut None,
        listen: None,
        listen_request: &mut None,
        proposal_request: &mut None,
        proposal_open: &mut None,
        pictures: &mut editor.pictures,
        links: &editor.links,
        clipboard: &mut None,
        sounds: &crate::sound::Sounds::default(),
        sound_action: &mut None,
        sound_played: None,
        bar_seconds: 2.0,
        audition_available: false,
        ribbons: &HashMap::new(),
        mixers: HashMap::new(),
        panel_slot: None,
        new_panel: &mut None,
        remove_selection: false,
    };
    gesture(&mut viewer, &mut editor.snarl);
    viewer.apply_removal(&mut editor.snarl);
    changes
}

#[test]
fn the_view_mirrors_the_patch() {
    let patch = Patch::default_synth();
    let editor = editor(&patch);
    assert_eq!(editor.snarl.node_ids().count(), patch.nodes().len());
    assert_eq!(editor.snarl.wires().count(), patch.cables().len());
    for node in patch.nodes() {
        let info = editor
            .snarl
            .get_node_info(snarl_id(&editor, node.id))
            .unwrap();
        assert_eq!([info.pos.x, info.pos.y], node.position);
    }
}

#[test]
fn drawing_the_editor_changes_nothing_by_itself() {
    let mut patch = Patch::default_synth();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
    assert!(!editor.history.can_undo());
}

#[test]
fn wiring_goes_through_the_patch_which_can_refuse() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [0.0, 100.0]);
    let filter = patch.add_node(ModuleKind::Filter, [200.0, 0.0]);
    let mut editor = editor(&patch);

    // Connexion valide : oscillateur → entrée du filtre.
    let (from, to) = (out_pin(&editor, osc, 0), in_pin(&editor, filter, 0));
    let changes = act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(changes, [Change::Structure]);
    assert_eq!(patch.cables().len(), 1);
    assert_eq!(editor.snarl.wires().count(), 1);
    assert_eq!(editor.status, None);

    // Connexion invalide : enveloppe (contrôle) → entrée audio du filtre.
    let (from, to) = (out_pin(&editor, env, 0), in_pin(&editor, filter, 0));
    let changes = act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(changes, []);
    assert_eq!(patch.cables().len(), 1);
    assert_eq!(editor.snarl.wires().count(), 1, "aucun câble dessiné");
    assert!(
        editor
            .status
            .as_deref()
            .unwrap()
            .starts_with("Connexion refusée")
    );

    // Boucle : sortie du filtre → hauteur de l'oscillateur qui l'alimente.
    let (from, to) = (out_pin(&editor, filter, 0), in_pin(&editor, osc, 0));
    let changes = act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(changes, []);
    assert_eq!(editor.snarl.wires().count(), 1);

    // Débranchement.
    let (from, to) = (out_pin(&editor, osc, 0), in_pin(&editor, filter, 0));
    let changes = act(&mut editor, &mut patch, |v, s| v.disconnect(&from, &to, s));
    assert_eq!(changes, [Change::Structure]);
    assert!(patch.cables().is_empty());
    assert_eq!(editor.snarl.wires().count(), 0);
    assert_eq!(patch.validate(), Ok(()));
}

#[test]
fn a_right_click_on_a_pin_opens_its_menu_which_can_unplug_it() {
    let mut patch = Patch::default_synth();
    let (vca, env) = (patch.nodes()[2].id, patch.nodes()[4].id);
    let mut editor = editor(&patch);
    let pin = out_pin(&editor, env, 0);
    assert_eq!(pin.remotes.len(), 1);
    // Le clic droit ouvre le menu sans rien débrancher.
    act(&mut editor, &mut patch, |v, s| v.drop_outputs(&pin, s));
    assert_eq!(patch.cables().len(), 6);
    let menu = editor.pin_menu.clone().unwrap();
    assert_eq!((menu.port, menu.input), (PortRef::new(env, "out"), false));

    let changes = editor.unplug_pin(&PortRef::new(env, "out"), false, &mut patch);
    assert_eq!(changes, [Change::Structure]);
    assert_eq!(patch.cables().len(), 5);
    let pin = in_pin(&editor, vca, 0);
    act(&mut editor, &mut patch, |v, s| v.drop_inputs(&pin, s));
    assert!(editor.pin_menu.as_ref().unwrap().input);
    editor.unplug_pin(&PortRef::new(vca, "in"), true, &mut patch);
    assert_eq!(patch.cables().len(), 4);
    assert_eq!(editor.snarl.wires().count(), 4);
}

#[test]
fn a_jack_inside_a_group_can_be_shown_on_the_group() {
    let mut patch = Patch::default_synth();
    let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
    let (osc, filter) = (ids[0], ids[1]);
    let mut editor = editor(&patch);
    // Clic droit sur l'oscillateur, sélectionné avec le filtre : « Grouper ».
    assert_eq!(
        editor.group(&[osc, filter], &mut patch),
        [Change::Structure]
    );
    let group = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::SubPatch)
        .unwrap()
        .id;
    let node = patch.node(group).unwrap();
    // Son connecteur, et la prise qui le coupe.
    assert_eq!((node.input_count(), node.output_count()), (2, 1));
    assert_eq!(node.input(0).unwrap().label, "Oscillateur · Hauteur");

    // Dans le groupe, la fréquence du filtre devient un connecteur.
    editor.open_subpatch(group, &patch);
    let cutoff = PortRef::new(filter, "param:cutoff");
    assert_eq!(
        editor.toggle_connector(&cutoff, true, &mut patch),
        [Change::Structure]
    );
    let node = patch.node(group).unwrap();
    assert_eq!(node.input_count(), 3);
    assert_eq!(node.input(1).unwrap().kind, ear_patch::SignalKind::Control);
    // Dedans, la prise montrée porte un T ; dehors, l'entrée de contrôle
    // est une prise dans le bas du groupe. Les deux se dessinent.
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);
    frame(&ctx, &mut editor, &mut patch);

    // Dehors, on la câble ; la retirer emporte le câble.
    editor.close_to(0, &patch);
    frame(&ctx, &mut editor, &mut patch);
    frame(&ctx, &mut editor, &mut patch);
    assert!(
        editor.jacks.spot(group, 1).is_some(),
        "prise sur le bord bas du groupe"
    );
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    patch
        .connect(PortRef::new(lfo, "out"), PortRef::new(group, "in2"))
        .unwrap();
    editor.open_subpatch(group, &patch);
    editor.toggle_connector(&cutoff, true, &mut patch);
    patch.prune_connectors();
    assert!(patch.cables().iter().all(|c| c.from.node != lfo));
    assert_eq!(patch.validate(), Ok(()));
}

#[test]
fn removing_a_module_removes_it_from_patch_and_view() {
    let mut patch = Patch::default_synth();
    let filter = patch.nodes()[1].id;
    let mut editor = editor(&patch);
    let target = snarl_id(&editor, filter);
    let changes = act(&mut editor, &mut patch, |v, _| *v.removal = Some(target));
    assert_eq!(changes, [Change::Structure]);
    assert!(patch.node(filter).is_none());
    assert_eq!(editor.snarl.node_ids().count(), 5);
    assert_eq!(editor.snarl.wires().count(), patch.cables().len());
}

#[test]
fn a_copied_module_is_pasted_by_the_keyboard_and_can_be_undone() {
    let ctx = egui::Context::default();
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, "c3 e3".to_owned()).unwrap();
    patch.set_param(pattern, "transpose", 5.0).unwrap();
    let mut editor = editor(&patch);
    frame(&ctx, &mut editor, &mut patch);
    let clip = patch.to_clip(&[pattern]).unwrap();
    // Coller : l'événement du système porte le texte du presse-papiers.
    let paste = |ctx: &egui::Context, editor: &mut PatchEditor, patch: &mut Patch, text: &str| {
        let input = egui::RawInput {
            events: vec![egui::Event::Paste(text.to_owned())],
            ..Default::default()
        };
        let mut changes = Vec::new();
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| changes.extend(editor.show(ui, patch)));
        });
        changes
    };
    assert_eq!(
        paste(&ctx, &mut editor, &mut patch, &clip),
        [Change::Structure]
    );
    assert_eq!(patch.nodes().len(), 2);
    let copy = patch.nodes()[1].clone();
    assert_eq!(copy.program(), "c3 e3");
    assert_eq!(copy.param("transpose"), Some(5.0));
    assert_eq!(editor.snarl.nodes().count(), 2);
    // Un autre texte dans le presse-papiers : rien ne se passe.
    assert!(paste(&ctx, &mut editor, &mut patch, "bonjour").is_empty());
    assert_eq!(patch.nodes().len(), 2);
    frame(&ctx, &mut editor, &mut patch);
    editor.undo(&mut patch);
    assert_eq!(patch.nodes().len(), 1);
}

#[test]
fn a_selection_is_copied_and_pasted_with_its_cables_and_stays_selected() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let oscillator = patch.add_node(ModuleKind::Oscillator, [400.0, 0.0]);
    patch
        .connect(PortRef::new(lfo, "out"), PortRef::new(oscillator, "fm"))
        .unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let (none, shift, command) = (Modifiers::NONE, Modifiers::SHIFT, Modifiers::COMMAND);
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..2 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    for node in [lfo, oscillator] {
        let at = seen.frames[&node].min + egui::vec2(4.0, 4.0);
        let down = vec![egui::Event::PointerMoved(at), button(at, true, shift)];
        frame_seen(&ctx, &mut editor, &mut patch, shift, down);
        let up = vec![button(at, false, shift)];
        frame_seen(&ctx, &mut editor, &mut patch, shift, up);
    }
    let copy = vec![egui::Event::Copy];
    frame_seen(&ctx, &mut editor, &mut patch, command, copy);
    assert_eq!(editor.status.as_deref(), Some("2 modules copiés."));

    let paste = vec![egui::Event::Paste(editor.clipboard.clone().unwrap())];
    frame_seen(&ctx, &mut editor, &mut patch, command, paste);
    assert_eq!(patch.nodes().len(), 4);
    assert_eq!(patch.cables().len(), 2);
    assert_eq!(editor.snarl.wires().count(), 2);
    // Les copies sont sélectionnées à la place des originaux.
    let copies: Vec<NodeId> = patch.nodes()[2..].iter().map(|n| n.id).collect();
    let after = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    assert_eq!(after.selected, copies);
    // Le tout s'annule d'un coup.
    editor.undo(&mut patch);
    assert_eq!(patch.nodes().len(), 2);
    assert_eq!(patch.cables().len(), 1);
}

#[test]
fn edits_can_be_undone_and_redone() {
    let mut patch = Patch::default_synth();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    // Un réglage, puis une suppression : deux étapes.
    let filter = patch.nodes()[1].id;
    patch.set_param(filter, "cutoff", 300.0).unwrap();
    frame(&ctx, &mut editor, &mut patch);
    let tuned = patch.clone();
    let target = snarl_id(&editor, filter);
    act(&mut editor, &mut patch, |v, _| *v.removal = Some(target));
    frame(&ctx, &mut editor, &mut patch);
    let removed = patch.clone();

    assert_eq!(editor.undo(&mut patch), [Change::Structure]);
    assert_eq!(patch, tuned);
    assert_eq!(
        editor.snarl.node_ids().count(),
        6,
        "la vue suit l'annulation"
    );
    assert_eq!(editor.snarl.wires().count(), 6);
    editor.undo(&mut patch);
    assert_eq!(patch, original);
    assert_eq!(editor.undo(&mut patch), [], "plus rien à annuler");

    editor.redo(&mut patch);
    editor.redo(&mut patch);
    assert_eq!(patch, removed);
    assert_eq!(editor.redo(&mut patch), []);
    // Redessiner après coup ne crée pas d'étape parasite.
    frame(&ctx, &mut editor, &mut patch);
    editor.undo(&mut patch);
    assert_eq!(patch, tuned);
}

#[test]
fn a_patch_replaced_from_outside_is_picked_up() {
    let mut patch = Patch::default_synth();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    // L'hôte restaure un autre état.
    let mut restored = Patch::new();
    let osc = restored.add_node(ModuleKind::Oscillator, [10.0, 10.0]);
    let out = restored.add_node(ModuleKind::Output, [300.0, 10.0]);
    restored
        .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
        .unwrap();
    patch = restored.clone();
    assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    assert_eq!(patch, restored);
    assert_eq!(editor.snarl.node_ids().count(), 2);
    assert_eq!(editor.snarl.wires().count(), 1);
}

#[test]
fn presets_are_saved_and_loaded_through_the_editor() {
    let mut patch = Patch::default_synth();
    let dir = std::env::temp_dir().join(format!("ear-ui-presets-{}", std::process::id()));
    let mut editor = PatchEditor::new(&patch, &dir);
    editor.save_preset("Départ", &patch).unwrap();

    let saved = patch.clone();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let modified = patch.clone();
    assert_eq!(
        editor.load_preset("Départ", &mut patch).unwrap(),
        [Change::Structure]
    );
    assert_eq!(patch, saved);
    assert_eq!(editor.snarl.node_ids().count(), 6);
    assert!(patch.node(lfo).is_none());

    // Le chargement est annulable : on retrouve le patch modifié.
    editor.undo(&mut patch);
    assert_eq!(patch, modified);
    assert!(editor.load_preset("Inconnu", &mut patch).is_err());
    assert_eq!(patch, modified);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_keyboard_module_exposes_pitch_and_gate_pins() {
    let patch = Patch::default_synth();
    let editor = editor(&patch);
    let keyboard = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Keyboard)
        .unwrap()
        .id;
    assert_eq!(out_pin(&editor, keyboard, 0).remotes.len(), 1, "hauteur");
    assert_eq!(out_pin(&editor, keyboard, 1).remotes.len(), 1, "gate");
}

#[test]
fn a_held_key_is_released_when_the_mouse_button_is_up() {
    let mut patch = Patch::default_synth();
    let keyboard = patch.nodes()[5].id;
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    // Une touche est tenue, mais aucun bouton de souris n'est enfoncé.
    editor.pressed = Some((keyboard, 60));
    assert_eq!(frame(&ctx, &mut editor, &mut patch), [Change::NoteOff(60)]);
    assert_eq!(editor.pressed, None);
    assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
}

#[test]
fn every_module_can_be_drawn() {
    let mut patch = Patch::new();
    for (index, kind) in ModuleKind::ALL.into_iter().enumerate() {
        patch.add_node(kind, [index as f32 * 40.0, index as f32 * 30.0]);
    }
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn factory_presets_load_into_the_editor_and_can_be_undone() {
    let mut patch = Patch::default_synth();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for (name, preset) in ear_patch::factory_presets() {
        assert_eq!(
            editor.load_patch(preset.clone(), &mut patch),
            [Change::Structure],
            "{name}"
        );
        assert_eq!(patch, preset);
        assert_eq!(editor.snarl.node_ids().count(), preset.nodes().len());
        assert_eq!(editor.snarl.wires().count(), preset.cables().len());
        assert_eq!(frame(&ctx, &mut editor, &mut patch), [], "{name}");
        assert_eq!(patch, preset, "dessiner le preset ne le modifie pas");
    }
    while !editor.undo(&mut patch).is_empty() {}
    assert_eq!(patch, original);
}

#[test]
fn modules_can_be_grouped_then_opened_and_edited_inside() {
    let mut patch = Patch::default_synth();
    let (osc, filter) = (patch.nodes()[0].id, patch.nodes()[1].id);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    assert_eq!(
        editor.group(&[osc, filter], &mut patch),
        [Change::Structure]
    );
    let group = patch.nodes().last().unwrap().id;
    assert_eq!(
        editor.snarl.node_ids().count(),
        5,
        "la vue montre le sous-patch"
    );
    assert_eq!(editor.snarl.wires().count(), patch.cables().len());
    frame(&ctx, &mut editor, &mut patch);

    // On entre : la vue montre le contenu ; ses prises reliées dehors
    // sont des connecteurs.
    editor.open_subpatch(group, &patch);
    assert_eq!(editor.path(), [group]);
    assert_eq!(editor.snarl.node_ids().count(), 2);
    assert_eq!(frame(&ctx, &mut editor, &mut patch), []);

    // Un réglage fait à l'intérieur recompile le patch.
    let cutoff = &ModuleKind::Filter.params()[0];
    let changes = act(&mut editor, patch_at(&mut patch, &[group]), |v, _| {
        v.set_param_for_test(filter, 0, cutoff, 300.0)
    });
    assert_eq!(changes, [Change::Structure]);
    let inner = patch.subpatch(&[group]).unwrap();
    assert_eq!(inner.node(filter).unwrap().param("cutoff"), Some(300.0));
    frame(&ctx, &mut editor, &mut patch);

    // Annuler deux fois : le réglage, puis le regroupement. Le sous-patch
    // ouvert n'existe plus, la vue remonte au patch principal.
    editor.undo(&mut patch);
    assert_eq!(editor.path(), [group]);
    editor.undo(&mut patch);
    assert_eq!(editor.path(), []);
    assert_eq!(patch, Patch::default_synth());
    assert_eq!(editor.snarl.node_ids().count(), 6);
}

/// Le niveau affiché par l'éditeur, comme le prend [`PatchEditor::show`].
fn patch_at<'a>(patch: &'a mut Patch, path: &[NodeId]) -> &'a mut Patch {
    patch.subpatch_mut(path).unwrap()
}

#[test]
fn an_impossible_grouping_is_explained() {
    let mut patch = Patch::default_synth();
    let original = patch.clone();
    let (osc, vca) = (patch.nodes()[0].id, patch.nodes()[2].id);
    let mut editor = editor(&patch);
    assert_eq!(editor.group(&[osc, vca], &mut patch), []);
    assert_eq!(patch, original);
    assert!(
        editor
            .status
            .as_deref()
            .unwrap()
            .starts_with("Regroupement impossible")
    );
}

#[test]
fn a_subpatch_saved_as_a_module_can_be_inserted_again() {
    let mut patch = Patch::default_synth();
    let (osc, filter) = (patch.nodes()[0].id, patch.nodes()[1].id);
    let dir = std::env::temp_dir().join(format!("ear-ui-modules-{}", std::process::id()));
    let mut editor = PatchEditor::new(&patch, dir.join("Presets"));
    editor.group(&[osc, filter], &mut patch);
    let group = patch.nodes().last().unwrap().id;
    let inner = patch.node(group).unwrap().inner().unwrap().clone();

    editor.modules.save("Voix filtrée", &inner).unwrap();
    assert_eq!(editor.modules.list(), ["Voix filtrée"]);
    assert_eq!(editor.modules.dir(), dir.join("Modules"));
    let copy = patch.add_subpatch(
        editor.modules.load("Voix filtrée").unwrap(),
        None,
        [0.0, 0.0],
    );
    assert_eq!(patch.node(copy).unwrap().inner(), Some(&inner));
    assert_eq!(patch.validate(), Ok(()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn meters_are_drawn_without_touching_the_patch() {
    let mut patch = Patch::default_synth();
    let osc = patch.nodes()[0].id;
    let scope = patch.add_node(ModuleKind::Scope, [900.0, 300.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(scope, "in"))
        .unwrap();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let trace: Vec<f32> = (0..256).map(|i| (i as f32 * 0.2).sin()).collect();
    editor.set_meters(
        HashMap::from([((osc, 0), 0.8)]),
        HashMap::from([(scope, trace)]),
    );
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn cables_brighten_with_the_signal_level() {
    use crate::viewer::wire_color;
    let base = egui::Color32::from_rgb(200, 100, 50);
    let quiet = wire_color(base, 0.0);
    let faint = wire_color(base, 0.01);
    let loud = wire_color(base, 1.0);
    assert_eq!(loud, base);
    assert!(quiet.r() < faint.r() && faint.r() < loud.r());
    assert!(faint.r() > 70, "un signal faible reste visible");
    assert_eq!(wire_color(base, 7.0), base, "un niveau excessif est borné");
}

#[test]
fn a_script_replaces_the_patch_and_can_be_undone() {
    let mut patch = Patch::default_synth();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    let script = "osc = oscillator(waveform=\"Sinus\")\nsortie = output()\nosc -> sortie";
    assert_eq!(
        editor.apply_script(script, &mut patch).unwrap(),
        [Change::Structure]
    );
    assert_eq!(patch.nodes().len(), 2);
    assert_eq!(editor.snarl.node_ids().count(), 2);
    assert_eq!(editor.snarl.wires().count(), 1);

    // Un script fautif ne touche pas au patch.
    let before = patch.clone();
    let error = editor
        .apply_script("osc = theremin()", &mut patch)
        .unwrap_err();
    assert_eq!(error.line, 1);
    assert_eq!(patch, before);

    editor.undo(&mut patch);
    assert_eq!(patch, original);

    // La fenêtre de script s'affiche sans modifier le patch.
    editor.script = Some(ScriptWindow {
        text: ear_patch::to_script(&patch),
        error: Some("exemple".to_owned()),
    });
    assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    assert_eq!(patch, original);
}

/// Simule la fermeture de la boîte de dialogue de choix d'un échantillon.
fn picked(editor: &mut PatchEditor, path: &[NodeId], node: NodeId, file: Option<&str>) {
    let result = Arc::new(OnceLock::new());
    result.set(file.map(PathBuf::from)).unwrap();
    editor.dialog = Some(FileDialog {
        purpose: DialogPurpose::Sample {
            path: path.to_vec(),
            node,
        },
        result,
    });
}

#[test]
fn a_file_picked_in_the_dialog_becomes_the_sample() {
    let mut patch = Patch::new();
    let sampler = patch.add_node(ModuleKind::Sampler, [0.0, 0.0]);
    let mut editor = PatchEditor::new(&patch, std::env::temp_dir().join("ear-pick"));

    // Boîte de dialogue encore ouverte : rien ne change, et elle reste
    // attendue.
    editor.dialog = Some(FileDialog {
        purpose: DialogPurpose::Sample {
            path: Vec::new(),
            node: sampler,
        },
        result: Arc::new(OnceLock::new()),
    });
    assert!(editor.receive_dialog(&mut patch).is_empty());
    assert!(editor.dialog.is_some());

    picked(&mut editor, &[], sampler, Some("/sons/caisse.wav"));
    assert_eq!(editor.receive_dialog(&mut patch), [Change::Structure]);
    assert_eq!(
        patch.node(sampler).unwrap().sample.as_deref(),
        Some("/sons/caisse.wav")
    );
    assert!(editor.dialog.is_none());

    // Choix abandonné : le fichier en place est gardé.
    picked(&mut editor, &[], sampler, None);
    assert!(editor.receive_dialog(&mut patch).is_empty());
    assert!(patch.node(sampler).unwrap().sample.is_some());
    assert!(
        editor.dialog.is_none(),
        "on peut rouvrir la boîte de dialogue"
    );

    // Module supprimé pendant le choix : le fichier est ignoré.
    patch.remove_node(sampler).unwrap();
    picked(&mut editor, &[], sampler, Some("/sons/autre.wav"));
    assert!(editor.receive_dialog(&mut patch).is_empty());
}

#[test]
fn a_file_can_be_picked_for_a_sampler_inside_a_subpatch() {
    let mut patch = Patch::new();
    let sampler = patch.add_node(ModuleKind::Sampler, [0.0, 0.0]);
    let group = patch.group(&[sampler]).unwrap();
    let mut editor = PatchEditor::new(&patch, std::env::temp_dir().join("ear-pick"));
    picked(&mut editor, &[group], sampler, Some("/sons/caisse.wav"));
    assert_eq!(editor.receive_dialog(&mut patch), [Change::Structure]);
    let inner = patch.subpatch(&[group]).unwrap();
    assert_eq!(
        inner.node(sampler).unwrap().sample.as_deref(),
        Some("/sons/caisse.wav")
    );
}

#[test]
fn a_collapsed_module_hides_its_settings_but_keeps_its_pins() {
    let mut patch = Patch::default_synth();
    let filter = patch.nodes()[1].id;
    let mut editor = editor(&patch);
    act(&mut editor, &mut patch, |viewer, _| {
        assert!(viewer.has_body(&filter));
    });
    patch.set_collapsed(filter, true).unwrap();
    act(&mut editor, &mut patch, |viewer, _| {
        assert!(!viewer.has_body(&filter), "réglages masqués");
        // Deux ports, une prise par réglage et celle qui coupe le module.
        assert_eq!(viewer.inputs(&filter), 6, "les broches restent");
    });
    // L'état replié est enregistré avec le patch, et se dessine.
    let read = Patch::from_json(&patch.to_json()).unwrap();
    assert!(read.node(filter).unwrap().collapsed);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);
    // Un module sans réglage n'a rien à replier.
    assert!(!crate::viewer::has_controls(ModuleKind::SubInput));
}

/// Simule le choix d'un fichier pour `purpose`.
fn chosen(editor: &mut PatchEditor, purpose: DialogPurpose, file: &std::path::Path) {
    let result = Arc::new(OnceLock::new());
    result.set(Some(file.to_path_buf())).unwrap();
    editor.dialog = Some(FileDialog { purpose, result });
}

#[test]
fn groups_can_be_exported_imported_and_ungrouped() {
    let mut patch = Patch::default_synth();
    let (osc, filter) = (patch.nodes()[0].id, patch.nodes()[1].id);
    let mut editor = editor(&patch);
    editor.group(&[osc, filter], &mut patch);
    let group = patch.nodes().last().unwrap().id;
    let inner = patch.node(group).unwrap().inner().unwrap().clone();
    let dir = std::env::temp_dir().join(format!("ear-ui-groups-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Voix.eargroup");

    chosen(
        &mut editor,
        DialogPurpose::ExportGroup(Box::new(inner.clone())),
        &file,
    );
    assert!(editor.receive_dialog(&mut patch).is_empty());
    assert!(
        editor
            .status
            .as_deref()
            .unwrap()
            .starts_with("Groupe exporté")
    );

    // Importé dans un groupe ouvert : les groupes s'imbriquent.
    editor.open_subpatch(group, &patch);
    chosen(
        &mut editor,
        DialogPurpose::ImportGroup { path: vec![group] },
        &file,
    );
    assert_eq!(editor.receive_dialog(&mut patch), [Change::Structure]);
    let level = patch.subpatch(&[group]).unwrap();
    let nested = level.nodes().last().unwrap();
    assert_eq!(nested.label.as_deref(), Some("Voix"));
    assert_eq!(nested.inner(), Some(&inner));
    assert_eq!(editor.snarl.node_ids().count(), level.nodes().len());

    // Tab sans sélection remonte ; Tab sur le groupe sélectionné y entre.
    editor.toggle_group(&[], &patch);
    assert_eq!(editor.path(), []);
    editor.toggle_group(&[group], &patch);
    assert_eq!(editor.path(), [group]);
    editor.toggle_group(&[], &patch);

    // Dégrouper remet les modules à plat ; c'est annulable. L'image
    // dessinée avant fait de l'état courant une étape de l'historique.
    frame(&egui::Context::default(), &mut editor, &mut patch);
    let before = patch.clone();
    assert_eq!(editor.ungroup(group, &mut patch), [Change::Structure]);
    assert!(patch.node(group).is_none());
    assert_eq!(editor.snarl.node_ids().count(), patch.nodes().len());
    editor.undo(&mut patch);
    assert_eq!(patch, before);

    // Un fichier qui n'est pas un patch est refusé, le patch reste intact.
    let broken = dir.join("casse.eargroup");
    std::fs::write(&broken, "{").unwrap();
    chosen(
        &mut editor,
        DialogPurpose::ImportGroup { path: Vec::new() },
        &broken,
    );
    assert!(editor.receive_dialog(&mut patch).is_empty());
    assert_eq!(patch, before);
    assert!(
        editor
            .status
            .as_deref()
            .unwrap()
            .starts_with("Import impossible")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_patch_can_be_saved_to_a_file_and_opened_again() {
    let mut patch = Patch::default_synth();
    patch.add_node(ModuleKind::Lfo, [0.0, 400.0]);
    let saved = patch.clone();
    let mut editor = editor(&patch);
    let dir = std::env::temp_dir().join(format!("ear-ui-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Sans extension, le fichier prend celle des projets.
    chosen(
        &mut editor,
        DialogPurpose::SavePatch,
        &dir.join("Mon patch"),
    );
    editor.receive_dialog(&mut patch);
    let file = dir.join("Mon patch.ear");
    assert!(file.is_file());
    // Un projet d'avant, en « .json », s'ouvre toujours.
    let old = dir.join("Ancien.json");
    std::fs::write(&old, saved.to_json()).unwrap();
    let mut reopened = Patch::new();
    let mut editor = super::tests::editor(&reopened);
    chosen(&mut editor, DialogPurpose::OpenPatch, &old);
    editor.receive_dialog(&mut reopened);
    assert_eq!(reopened, saved);

    let mut other = Patch::new();
    let mut editor = super::tests::editor(&other);
    chosen(&mut editor, DialogPurpose::OpenPatch, &file);
    assert_eq!(editor.receive_dialog(&mut other), [Change::Structure]);
    assert_eq!(other, saved);
    editor.undo(&mut other);
    assert_eq!(other, Patch::new(), "ouvrir un patch s'annule");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn devices_are_chosen_in_the_output_and_keyboard_modules() {
    let mut patch = Patch::default_synth();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    // Sans liste (plugin), rien n'est proposé ; avec, les modules se dessinent.
    frame(&ctx, &mut editor, &mut patch);
    editor.set_devices(Devices {
        audio_outputs: vec!["Haut-parleurs".into()],
        audio_inputs: vec!["Micro intégré".into()],
        midi_inputs: vec!["LPK25".into()],
        ..Devices::default()
    });
    frame(&ctx, &mut editor, &mut patch);
    let out = patch.nodes()[3].id;
    patch.set_device(out, Some("Casque".into())).unwrap();
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(patch.node(out).unwrap().device.as_deref(), Some("Casque"));
    let read = Patch::from_json(&patch.to_json()).unwrap();
    assert_eq!(read.node(out).unwrap().device.as_deref(), Some("Casque"));
}

#[test]
fn recorder_buttons_become_requests_for_the_host() {
    let mut patch = Patch::new();
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    // Sans hôte qui enregistre, le module le dit et ne demande rien.
    frame(&ctx, &mut editor, &mut patch);
    assert!(editor.take_recorder_requests().is_empty());

    let key = (Vec::new(), recorder);
    editor.set_recorders(HashMap::from([(
        key.clone(),
        RecorderStatus {
            recording: true,
            seconds: 75.0,
            ..RecorderStatus::default()
        },
    )]));
    frame(&ctx, &mut editor, &mut patch);
    editor
        .recorder_requests
        .push(RecorderRequest::Stop(key.clone()));
    assert_eq!(
        editor.take_recorder_requests(),
        [RecorderRequest::Stop(key)]
    );
    assert!(editor.take_recorder_requests().is_empty());

    // Le dossier choisi dans la boîte de dialogue va dans le module.
    let folder = std::env::temp_dir();
    chosen(
        &mut editor,
        DialogPurpose::RecordFolder {
            path: Vec::new(),
            node: recorder,
        },
        &folder,
    );
    editor.receive_dialog(&mut patch);
    assert_eq!(
        patch.node(recorder).unwrap().folder.as_deref(),
        Some(folder.to_string_lossy().as_ref())
    );
}

/// Hauteur occupée par les modules dans une image : de l'élément le plus
/// haut au plus bas, sans le fond du graphe.
fn modules_height(ctx: &egui::Context, editor: &mut PatchEditor, patch: &mut Patch) -> f32 {
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            editor.show(ui, patch);
        });
    });
    let mut area = egui::Rect::NOTHING;
    for clipped in &output.shapes {
        let rect = clipped.shape.visual_bounding_rect();
        // Le fond du graphe et la barre d'outils ne comptent pas.
        if rect.is_finite() && rect.height() < 5_000.0 && rect.min.y > 1_000.0 {
            area = area.union(rect);
        }
    }
    area.height()
}

#[test]
fn modules_keep_their_size_from_one_frame_to_the_next() {
    let mut patch = Patch::default_synth();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..5 {
        modules_height(&ctx, &mut editor, &mut patch);
    }
    let settled = modules_height(&ctx, &mut editor, &mut patch);
    for _ in 0..30 {
        modules_height(&ctx, &mut editor, &mut patch);
    }
    let later = modules_height(&ctx, &mut editor, &mut patch);
    assert!(settled < 1_000.0, "modules trop hauts : {settled}");
    assert!(
        (later - settled).abs() < 1.0,
        "les modules grandissent : {settled} puis {later}"
    );
}

#[test]
fn cables_unhooked_by_the_view_leave_the_patch_and_can_be_plugged_again() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
        .unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    // ⌘ + glisser depuis l'entrée : egui-snarl décroche le câble lui-même,
    // sans passer par l'éditeur.
    let input = in_pin(&editor, out, 0).id;
    editor.snarl.drop_inputs(input);
    let changes = frame(&ctx, &mut editor, &mut patch);
    assert!(patch.cables().is_empty(), "le patch suit la vue");
    assert!(
        changes.contains(&Change::Structure),
        "le moteur est prévenu"
    );

    // Rebrancher le même câble est accepté.
    let (from, to) = (out_pin(&editor, osc, 0), in_pin(&editor, out, 0));
    act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(patch.cables().len(), 1);
    assert_eq!(editor.status, None);
}

#[test]
fn a_wire_dropped_in_the_void_offers_modules_it_can_plug_into() {
    use crate::viewer::DroppedWire;
    use ear_patch::SignalKind;

    // Un son se branche sur la première entrée de n'importe quel module.
    let audio = DroppedWire::FromOutput(SignalKind::Audio);
    assert_eq!(audio.port_on(ModuleKind::Filter), Some(0));
    assert_eq!(audio.port_on(ModuleKind::Output), Some(0));
    // Un module sans entrée n'est pas proposé.
    assert_eq!(audio.port_on(ModuleKind::Keyboard), None);

    // Un signal de contrôle ne va que sur une entrée de contrôle : la
    // coupure du filtre, pas son entrée audio.
    let control = DroppedWire::FromOutput(SignalKind::Control);
    let cutoff = ModuleKind::Filter
        .inputs()
        .iter()
        .position(|port| port.kind == SignalKind::Control);
    assert_eq!(control.port_on(ModuleKind::Filter), cutoff);

    // Tiré depuis une entrée de contrôle : tout module qui sort un signal.
    let level = DroppedWire::FromInput(SignalKind::Control);
    assert_eq!(level.port_on(ModuleKind::Envelope), Some(0));
    assert_eq!(level.port_on(ModuleKind::Oscillator), Some(0));
    // Une entrée audio n'accepte pas une sortie de contrôle.
    let audio_in = DroppedWire::FromInput(SignalKind::Audio);
    assert_eq!(audio_in.port_on(ModuleKind::Envelope), None);
    assert_eq!(audio_in.port_on(ModuleKind::SurroundRecorder), None);
}

#[test]
fn the_project_remembers_its_file_and_saves_there_again() {
    let mut patch = Patch::default_synth();
    let mut editor = editor(&patch);
    assert_eq!(editor.project_name(), "Sans titre");
    assert!(editor.is_modified(&patch), "jamais enregistré");

    // Sans fichier, « Enregistrer » demande où écrire.
    editor.save(&patch);
    assert!(matches!(
        editor.dialog.as_ref().map(|d| &d.purpose),
        Some(DialogPurpose::SavePatch)
    ));
    editor.dialog = None;

    // Un nom sans extension reçoit « .json ».
    let dir = std::env::temp_dir().join(format!("ear-ui-project-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    chosen(&mut editor, DialogPurpose::SavePatch, &dir.join("Ma pièce"));
    editor.receive_dialog(&mut patch);
    let file = dir.join("Ma pièce.ear");
    assert_eq!(editor.project_file(), Some(file.as_path()));
    assert_eq!(editor.project_name(), "Ma pièce");
    assert!(!editor.is_modified(&patch));

    // Une modification, puis ⌘S : le même fichier est réécrit, sans
    // boîte de dialogue.
    patch.add_node(ModuleKind::Lfo, [0.0, 400.0]);
    assert!(editor.is_modified(&patch));
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::S,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            editor.show(ui, &mut patch);
        });
    });
    assert!(editor.dialog.is_none());
    assert!(!editor.is_modified(&patch));
    let written = Patch::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written, patch);

    // Un nouveau projet n'a plus de fichier : ⌘S n'écrase pas l'ancien.
    editor.new_project(&mut patch);
    assert_eq!(editor.project_file(), None);
    assert_eq!(editor.project_name(), "Sans titre");

    // Rouvrir le fichier le rattache de nouveau.
    chosen(&mut editor, DialogPurpose::OpenPatch, &file);
    editor.receive_dialog(&mut patch);
    assert_eq!(editor.project_file(), Some(file.as_path()));
    assert!(!editor.is_modified(&patch));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Le gain et la vitesse d'un micro étaient l'un sous l'autre : leurs prises,
/// à leur aplomb, se recouvraient, et celle du gain ne se voyait plus.
#[test]
fn the_jacks_of_what_plays_a_sound_stand_apart() {
    for kind in [
        ModuleKind::Microphone,
        ModuleKind::Recorder,
        ModuleKind::Soundtrack,
        ModuleKind::Sound,
    ] {
        let mut patch = Patch::new();
        let node = patch.add_node(kind, [0.0, 0.0]);
        // La prise « Départ » paraît avec le bouton, à la demande.
        patch.set_param(node, "cued", 1.0).unwrap();
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, &mut editor, &mut patch);
        }
        let mut spots: Vec<f32> = kind
            .modulable_params()
            .map(|param| editor.jacks.spot(node, param).expect("prise placée").x)
            .collect();
        spots.sort_by(f32::total_cmp);
        assert!(
            spots.windows(2).all(|w| w[0] + 20.0 < w[1]),
            "{kind:?} : {spots:?}"
        );
    }
}

/// Le module « Son » peut attendre son départ tant qu'il est calé sur le
/// morceau ; joué par des notes, il n'a plus ni départ ni prise « Départ ».
#[test]
fn a_sound_played_by_notes_shows_no_cues() {
    let mut patch = Patch::new();
    let sound = patch.add_node(ModuleKind::Sound, [0.0, 0.0]);
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 500.0]);
    let start = ModuleKind::Sound.param_index("start").unwrap();
    let fine = ModuleKind::Sound.param_index("fine").unwrap();
    patch.set_param(sound, "cued", 1.0).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    assert!(editor.jacks.spot(sound, start).is_some());
    assert!(editor.jacks.spot(sound, fine).is_some());

    patch
        .connect(PortRef::new(keys, "gate"), PortRef::new(sound, "gate"))
        .unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    assert!(editor.jacks.spot(sound, start).is_none());
    assert!(editor.jacks.spot(sound, fine).is_some());
}

#[test]
fn each_setting_has_its_jack_on_the_bottom_border() {
    let mut patch = Patch::new();
    let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    let compressor = patch.add_node(ModuleKind::Compressor, [400.0, 0.0]);
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 400.0]);
    let sequencer = patch.add_node(ModuleKind::Sequencer, [400.0, 400.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }

    // Filtre : trois réglages sur une ligne, une prise sous chacun, sur
    // une même ligne, de gauche à droite, sous les réglages.
    let spots: Vec<_> = (0..3)
        .map(|param| editor.jacks.spot(filter, param).expect("prise placée"))
        .collect();
    assert!(
        spots
            .windows(2)
            .all(|w| w[0].x < w[1].x && w[0].y == w[1].y)
    );
    assert!(spots[0].y > 60.0, "sous les réglages : {spots:?}");

    // Le bord du cadre passe par leur centre.
    let seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    let anchor = editor.jacks.anchor(filter).expect("module dessiné");
    let border = seen.frames[&filter].bottom() - anchor.y;
    assert!(
        (spots[0].y - border).abs() < 1.5,
        "{spots:?}, bord à {border}"
    );

    // Compresseur : cinq réglages, encore sur une seule ligne.
    let spots: Vec<_> = (0..5)
        .map(|param| editor.jacks.spot(compressor, param).expect("prise placée"))
        .collect();
    assert!(
        spots
            .windows(2)
            .all(|w| w[0].x + 40.0 < w[1].x && w[0].y == w[1].y),
        "{spots:?}"
    );

    // Séquenceur : sous chaque pas, la prise de la case puis celle de la
    // note, sans que deux broches se touchent ; avant eux, les réglages
    // généraux.
    let first = ear_patch::SEQUENCER_FIRST_STEP_PARAM;
    let steps = ear_patch::SEQUENCER_STEPS;
    let jack = |param| editor.jacks.spot(sequencer, param).expect("prise placée");
    let mut row: Vec<_> = (0..first).map(jack).collect();
    for step in 0..steps {
        row.extend([jack(first + steps + step), jack(first + step)]);
    }
    assert!(
        row.windows(2)
            .all(|w| w[0].x + crate::PIN_SIZE < w[1].x && w[0].y == w[1].y),
        "{row:?}"
    );

    // Clavier : seul l'octave se module ; les voix et le legato changent
    // la forme du graphe.
    assert!(editor.jacks.spot(keyboard, 0).is_some());
    assert!(editor.jacks.spot(keyboard, 1).is_none());
    assert!(editor.jacks.spot(keyboard, 2).is_none());

    // La place reste la même d'une image à l'autre.
    let before = editor.jacks.spot(filter, 2);
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(editor.jacks.spot(filter, 2), before);
}

#[test]
fn a_cable_plugged_into_a_jack_modulates_the_setting() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let filter = patch.add_node(ModuleKind::Filter, [300.0, 0.0]);
    let mut editor = editor(&patch);
    let jack = ModuleKind::Filter.input_of_param(1).unwrap();
    let changes = act(&mut editor, &mut patch, |viewer, snarl| {
        let from = snarl.out_pin(OutPinId {
            node: snarl.node_ids().find(|(_, n)| **n == lfo).unwrap().0,
            output: 0,
        });
        let to = snarl.in_pin(InPinId {
            node: snarl.node_ids().find(|(_, n)| **n == filter).unwrap().0,
            input: jack,
        });
        viewer.connect(&from, &to, snarl);
    });
    assert_eq!(changes, [Change::Structure]);
    assert_eq!(patch.cables().len(), 1);
    assert_eq!(
        patch.cables()[0].to,
        PortRef::new(filter, "param:resonance")
    );
    // La vue rebâtie depuis le patch retrouve le câble sur la prise.
    assert_eq!(build_snarl(&patch, &[]).wires().count(), 1);
}

/// Dessine une image de l'éditeur avec ces événements.
fn frame_with(
    ctx: &egui::Context,
    editor: &mut PatchEditor,
    patch: &mut Patch,
    events: Vec<egui::Event>,
) -> Vec<Change> {
    let mut changes = Vec::new();
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            changes = editor.show(ui, patch);
        });
    });
    changes
}

#[test]
fn a_click_on_the_speaker_mutes_the_module_and_another_brings_it_back() {
    let mut patch = Patch::new();
    // Un module sans sortie audio a aussi son haut-parleur.
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 300.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for id in [osc, curve] {
        for _ in 0..3 {
            frame(&ctx, &mut editor, &mut patch);
        }
        let seen = frame_seen(
            &ctx,
            &mut editor,
            &mut patch,
            egui::Modifiers::NONE,
            Vec::new(),
        );
        let place = editor.jacks.speaker(id).expect("haut-parleur");
        let module = seen.frames[&id];
        assert!(module.contains_rect(place), "{place:?} dans {module:?}");
        assert!(module.right() - place.right() < 12.0, "au bord droit");

        let click = |pressed| egui::Event::PointerButton {
            pos: place.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut toggle = |patch: &mut Patch| {
            let moved = egui::Event::PointerMoved(place.center());
            frame_with(&ctx, &mut editor, patch, vec![moved]);
            frame_with(&ctx, &mut editor, patch, vec![click(true)]);
            frame_with(&ctx, &mut editor, patch, vec![click(false)])
        };
        assert_eq!(toggle(&mut patch), [Change::Structure]);
        assert!(patch.node(id).unwrap().muted, "coupé");
        assert_eq!(toggle(&mut patch), [Change::Structure]);
        assert!(!patch.node(id).unwrap().muted, "rétabli");
    }
}

#[test]
fn every_module_has_a_jack_that_mutes_it_below_its_speaker() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let filter = patch.add_node(ModuleKind::Filter, [400.0, 200.0]);
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 500.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [900.0, 200.0]);
    let group = patch.group(&[osc]).unwrap();
    patch.set_collapsed(keyboard, true).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..4 {
        frame(&ctx, &mut editor, &mut patch);
    }
    for id in [lfo, filter, keyboard, group] {
        let rank = patch.node(id).unwrap().mute_input();
        let pin = editor.jacks.pin(id, true, rank).expect("prise");
        let speaker = editor.jacks.speaker(id).unwrap();
        assert!(pin.width() > 0.0, "visible");
        assert!((pin.center().x - speaker.center().x).abs() < 1.0);
        assert!(pin.top() > speaker.bottom(), "{pin:?} {speaker:?}");
    }

    // Un câble tiré du LFO jusqu'à elle s'y branche.
    let rank = patch.node(filter).unwrap().mute_input();
    let from = editor
        .jacks
        .pin(lfo, false, 0)
        .unwrap_or_else(|| panic!("la sortie du LFO a une bulle d'aide, donc une place"));
    let to = editor.jacks.pin(filter, true, rank).unwrap();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let (from, to) = (from.center(), to.center());
    let middle = from + (to - from) * 0.5;
    let mut changes = Vec::new();
    for event in [
        egui::Event::PointerMoved(from),
        button(from, true),
        egui::Event::PointerMoved(middle),
        egui::Event::PointerMoved(to),
        egui::Event::PointerMoved(to),
        button(to, false),
    ] {
        changes.extend(frame_with(&ctx, &mut editor, &mut patch, vec![event]));
    }
    assert_eq!(changes, [Change::Structure]);
    assert_eq!(patch.cables()[0].to, PortRef::new(filter, "mute"));

    // Coupé par son câble, il ne change rien au patch.
    editor.set_shut(HashSet::from([filter]));
    assert!(frame_with(&ctx, &mut editor, &mut patch, Vec::new()).is_empty());
    assert!(!patch.node(filter).unwrap().muted);
}

#[test]
fn the_jack_that_mutes_touches_no_other_jack() {
    for kind in ModuleKind::ALL {
        for collapsed in [false, true] {
            let mut patch = Patch::new();
            let id = patch.add_node(kind, [0.0, 0.0]);
            patch.set_collapsed(id, collapsed).unwrap();
            let mut editor = editor(&patch);
            let ctx = egui::Context::default();
            for _ in 0..4 {
                frame(&ctx, &mut editor, &mut patch);
            }
            let node = patch.node(id).unwrap();
            let mute = node.mute_input();
            let place = editor.jacks.pin(id, true, mute).expect("prise");
            let inputs = (0..node.input_count()).map(|rank| (true, rank));
            let outputs = (0..node.output_count()).map(|rank| (false, rank));
            for (input, rank) in inputs.chain(outputs) {
                if (input, rank) == (true, mute) {
                    continue;
                }
                if let Some(other) = editor.jacks.pin(id, input, rank) {
                    assert!(
                        other.width() <= 0.0 || !other.expand(2.0).intersects(place),
                        "{kind:?} (replié : {collapsed}), {input} {rank} : {other:?} {place:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_module_that_treats_sound_can_be_bypassed() {
    let mut patch = Patch::new();
    let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 300.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    // Sans entrée audio, rien à faire passer tout droit.
    assert!(editor.jacks.bypass(osc).is_none());
    let place = editor.jacks.bypass(filter).expect("bouton");
    let speaker = editor.jacks.speaker(filter).unwrap();
    assert!(place.right() < speaker.left(), "à gauche du haut-parleur");
    let mut click = |patch: &mut Patch| {
        let button = |pressed| egui::Event::PointerButton {
            pos: place.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = egui::Event::PointerMoved(place.center());
        frame_with(&ctx, &mut editor, patch, vec![moved]);
        frame_with(&ctx, &mut editor, patch, vec![button(true)]);
        frame_with(&ctx, &mut editor, patch, vec![button(false)])
    };
    assert_eq!(click(&mut patch), [Change::Structure]);
    let node = patch.node(filter).unwrap();
    assert!(node.bypassed && !node.muted);
    assert_eq!(click(&mut patch), [Change::Structure]);
    assert!(!patch.node(filter).unwrap().bypassed);
}

#[test]
fn looping_is_chosen_in_the_selector_of_the_band() {
    let mut patch = Patch::new();
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    // La prise de « Boucle » est au bord gauche, à côté du sélecteur.
    let jack = editor.jacks.spot(curve, 0).expect("prise de « Boucle »");
    assert!(jack.x < 0.0, "{jack:?}");
    let none = egui::Modifiers::NONE;
    let mut choose = |patch: &mut Patch, label: &str| {
        let seen = frame_seen(&ctx, &mut editor, patch, none, Vec::new());
        let mut texts = seen.texts.iter();
        let (_, pos, _) = texts.find(|(text, ..)| text == label).expect(label);
        let pos = *pos + egui::vec2(4.0, 4.0);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: none,
        };
        frame_with(
            &ctx,
            &mut editor,
            patch,
            vec![egui::Event::PointerMoved(pos)],
        );
        frame_with(&ctx, &mut editor, patch, vec![button(true)]);
        frame_with(&ctx, &mut editor, patch, vec![button(false)]);
        patch.node(curve).unwrap().param("loop").unwrap()
    };
    assert_eq!(choose(&mut patch, "Une fois"), 0.0);
    assert_eq!(choose(&mut patch, "En boucle"), 1.0);
}

#[test]
fn the_selector_stays_in_place_from_one_mode_to_another() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    let none = egui::Modifiers::NONE;
    let mut spot = |patch: &mut Patch, label: &str| {
        let seen = frame_seen(&ctx, &mut editor, patch, none, Vec::new());
        let mut texts = seen.texts.iter();
        texts.find(|(text, ..)| text == label).expect(label).1
    };
    let looping = [
        spot(&mut patch, "À la demande"),
        spot(&mut patch, "En boucle"),
    ];
    patch.set_param(pattern, "cued", 1.0).unwrap();
    for _ in 0..3 {
        spot(&mut patch, "En boucle");
    }
    // Le bouton a pris la place du logo : le sélecteur n'a pas bougé.
    let on_demand = [
        spot(&mut patch, "À la demande"),
        spot(&mut patch, "En boucle"),
    ];
    assert_eq!(on_demand, looping);
}

#[test]
fn the_jacks_of_the_settings_do_not_make_a_module_taller() {
    let mut patch = Patch::new();
    let sequencer = patch.add_node(ModuleKind::Sequencer, [0.0, 0.0]);
    let compressor = patch.add_node(ModuleKind::Compressor, [0.0, 300.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    let none = egui::Modifiers::NONE;
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let height = |id| seen.frames[&id].height();
    // Dix-neuf prises de réglage, contre cinq : une case de plus en hauteur
    // et le bandeau de départ, c'est tout.
    let (tall, short) = (height(sequencer), height(compressor));
    assert!(tall < short + 110.0, "{tall} contre {short}");
}

#[test]
fn drawing_a_tempo_program_changes_nothing_by_itself() {
    let mut patch = Patch::new();
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    patch
        .set_program(tempo, "// intro\n60@20s >40@5s".to_owned())
        .unwrap();
    let original = patch.clone();
    let mut editor = editor(&patch);
    editor.set_program_reading(Some((52.0, 1)));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn drawing_a_playing_pattern_changes_nothing_by_itself() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch
        .set_program(pattern, "c3 [e3,g3] <a3 b3>".to_owned())
        .unwrap();
    let original = patch.clone();
    let mut editor = editor(&patch);
    editor.set_pattern_positions(std::collections::HashMap::from([(pattern, 1.5)]));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn drawing_playing_drums_changes_nothing_by_itself() {
    let mut patch = Patch::new();
    let drums = patch.add_node(ModuleKind::Percussion, [0.0, 0.0]);
    let original = patch.clone();
    let mut editor = editor(&patch);
    editor.set_pattern_positions(std::collections::HashMap::from([(drums, 0.1)]));
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn drawing_an_instrument_changes_nothing_by_itself() {
    let mut patch = Patch::new();
    let id = patch.add_node(ModuleKind::Instrument, [0.0, 0.0]);
    patch.set_param(id, "program", 127.0).unwrap();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn a_renamed_module_and_a_stretched_field_are_drawn_as_they_are() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_label(pattern, Some("Basse".to_owned())).unwrap();
    patch
        .set_program_size(pattern, Some([400.0, 200.0]))
        .unwrap();
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 400.0]);
    patch.set_program_size(tempo, Some([150.0, 40.0])).unwrap();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, original);
}

#[test]
fn a_program_is_laid_out_with_its_comment_lit_segment_and_error() {
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let text = "60@1s // ok\n500";
            let lit = [std::ops::Range { start: 0, end: 5 }];
            let job = crate::viewer::program_job(ui, text, &lit, &[], Some(12..15), 1.0);
            let pieces: Vec<&str> = job
                .sections
                .iter()
                .map(|s| &text[s.byte_range.clone()])
                .collect();
            assert_eq!(pieces, ["60@1s", " ", "// ok\n", "500"]);
            let lit = &job.sections[0].format;
            // Ce qui joue : en rouge.
            assert_eq!(lit.background, crate::theme::LIVE);
            assert_eq!(job.sections[2].format.color, ui.visuals().weak_text_color());
            assert!(job.sections[3].format.underline.width > 0.0);
        });
    });
}

/// Ce qu'une image a laissé voir : la sélection d'egui-snarl et le cadre de
/// chaque module à l'écran, et les textes dessinés, avec leur
/// position et la zone où ils se voient.
struct Seen {
    selected: Vec<NodeId>,
    frames: HashMap<NodeId, egui::Rect>,
    texts: Vec<(String, egui::Pos2, egui::Rect)>,
    /// Rectangles dessinés, et leur couleur.
    rects: Vec<(egui::Rect, egui::Color32)>,
    /// Ce que l'éditeur a changé.
    changes: Vec<Change>,
}

/// Dessine une image de l'éditeur avec ces événements, ces touches de
/// modification étant tenues.
fn frame_seen(
    ctx: &egui::Context,
    editor: &mut PatchEditor,
    patch: &mut Patch,
    modifiers: Modifiers,
    events: Vec<egui::Event>,
) -> Seen {
    let mut seen = Seen {
        selected: Vec::new(),
        frames: HashMap::new(),
        texts: Vec::new(),
        rects: Vec::new(),
        changes: Vec::new(),
    };
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(2400.0, 1600.0),
        )),
        modifiers,
        events,
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            seen.changes = editor.show(ui, patch);
            let view = ui.make_persistent_id(editor.view_id());
            seen.selected = Snarl::<NodeId>::get_selected_nodes(editor.view_id(), ui)
                .into_iter()
                .filter_map(|id| editor.snarl.get_node(id).copied())
                .collect();
            for (id, &node) in editor.snarl.node_ids() {
                let frame = view.with(("snarl-node", id)).with("frame");
                if let Some(response) = ctx.read_response(frame) {
                    seen.frames.insert(node, response.rect);
                }
            }
        });
    });
    for clipped in &output.shapes {
        // Les formes groupées (les panneaux) comptent une à une.
        let mut shapes = vec![&clipped.shape];
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(inner) => shapes.extend(inner.iter().rev()),
                egui::Shape::Rect(rect) => seen.rects.push((rect.rect, rect.fill)),
                egui::Shape::Text(text) => {
                    let said = text.galley.text().to_owned();
                    seen.texts.push((said, text.pos, clipped.clip_rect));
                }
                _ => {}
            }
        }
    }
    seen
}

/// Bouton gauche enfoncé ou relâché à cet endroit.
fn button(pos: egui::Pos2, pressed: bool, modifiers: Modifiers) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

#[test]
fn a_mixer_shows_the_inputs_in_use_under_the_name_of_what_feeds_them() {
    let mut patch = Patch::new();
    let mixer = patch.add_node(ModuleKind::Mixer, [600.0, 0.0]);
    let sources: Vec<NodeId> = ["Vent", "Pluie", "Orage"]
        .iter()
        .zip(0u8..)
        .map(|(name, rank)| {
            let id = patch.add_node(ModuleKind::Noise, [0.0, 300.0 * f32::from(rank)]);
            patch.set_label(id, Some((*name).to_owned())).unwrap();
            id
        })
        .collect();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    // Combien de fois chaque nom est écrit sur le mixeur : sur une prise,
    // et au-dessus d'un potentiomètre.
    let written = |editor: &mut PatchEditor, patch: &mut Patch, names: [&str; 4]| {
        let mut seen = frame_seen(&ctx, editor, patch, Modifiers::NONE, Vec::new());
        for _ in 0..3 {
            seen = frame_seen(&ctx, editor, patch, Modifiers::NONE, Vec::new());
        }
        let frame = seen.frames[&mixer];
        names.map(|name| {
            let texts = seen.texts.iter();
            texts
                .filter(|(text, at, _)| text == name && frame.contains(*at))
                .count()
        })
    };
    let plug = |patch: &mut Patch, source: NodeId, port: &str| {
        patch
            .connect(PortRef::new(source, "out"), PortRef::new(mixer, port))
            .unwrap();
    };
    // Posé : deux entrées, leurs potentiomètres et le niveau général.
    let names = ["Entrée 1", "Entrée 2", "Entrée 3", "Master"];
    assert_eq!(written(&mut editor, &mut patch, names), [2, 2, 0, 1]);
    // Toutes branchées : une entrée de plus, sans potentiomètre.
    plug(&mut patch, sources[0], "in1");
    plug(&mut patch, sources[1], "in2");
    let names = ["Vent", "Pluie", "Entrée 3", "Entrée 4"];
    assert_eq!(written(&mut editor, &mut patch, names), [2, 2, 1, 0]);
    // Branchée, elle prend le sien, et une autre la suit.
    plug(&mut patch, sources[2], "in3");
    let names = ["Vent", "Orage", "Entrée 3", "Entrée 4"];
    assert_eq!(written(&mut editor, &mut patch, names), [2, 2, 0, 1]);

    // Débranchée, la première part avec son potentiomètre : les suivantes
    // prennent sa place.
    let first = PortRef::new(mixer, "in1");
    assert_eq!(
        editor.unplug_pin(&first, true, &mut patch),
        [Change::Structure]
    );
    assert!(editor.tidy_mixers(&mut patch));
    let names = ["Vent", "Pluie", "Orage", "Entrée 3"];
    assert_eq!(written(&mut editor, &mut patch, names), [0, 2, 2, 1]);
    let fed = |patch: &Patch, port: &str| {
        let to = PortRef::new(mixer, port);
        let from = patch.cables().iter().find(|cable| cable.to == to);
        from.map(|cable| cable.from.node)
    };
    assert_eq!(fed(&patch, "in1"), Some(sources[1]));
    assert_eq!(fed(&patch, "in2"), Some(sources[2]));
    // Rien à ranger quand rien n'a été débranché.
    assert!(!editor.tidy_mixers(&mut patch));
}

#[test]
fn a_click_on_another_module_drops_the_selection() {
    let mut patch = Patch::new();
    let nodes: Vec<NodeId> = (0..3u8)
        .map(|i| patch.add_node(ModuleKind::Lfo, [0.0, 400.0 * f32::from(i)]))
        .collect();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    for _ in 0..2 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    }
    // Un clic dans le coin du cadre d'un module, ces touches tenues.
    let mut click = |node: NodeId, modifiers: Modifiers, seen: &Seen| {
        let at = seen.frames[&node].min + egui::vec2(4.0, 4.0);
        let down = vec![egui::Event::PointerMoved(at), button(at, true, modifiers)];
        frame_seen(&ctx, &mut editor, &mut patch, modifiers, down);
        let up = vec![button(at, false, modifiers)];
        frame_seen(&ctx, &mut editor, &mut patch, modifiers, up)
    };
    seen = click(nodes[0], Modifiers::SHIFT, &seen);
    seen = click(nodes[1], Modifiers::SHIFT, &seen);
    assert_eq!(seen.selected, nodes[..2]);
    // Sur un module sélectionné, le clic ne change rien : on peut saisir
    // la sélection pour la déplacer.
    seen = click(nodes[0], Modifiers::NONE, &seen);
    assert_eq!(seen.selected, nodes[..2]);
    // Sur un autre, il la défait : ce module reste seul sélectionné.
    seen = click(nodes[2], Modifiers::NONE, &seen);
    assert_eq!(seen.selected, nodes[2..]);
}

#[test]
fn a_module_clicked_on_its_title_is_copied_by_the_keyboard() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..2 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    // Le titre du module, puis le libellé d'un réglage.
    for said in [ModuleKind::Lfo.label(), "Vitesse"] {
        let frame = seen.frames[&lfo];
        let (_, at, _) = seen
            .texts
            .iter()
            .find(|(text, at, _)| text == said && frame.contains(*at))
            .unwrap();
        let at = *at + egui::vec2(3.0, 5.0);
        // Un clic sur le fond défait la sélection précédente.
        let away = egui::pos2(2300.0, 1500.0);
        let command = Modifiers::COMMAND;
        for (pos, modifiers) in [(away, command), (at, none)] {
            let down = vec![egui::Event::PointerMoved(pos), button(pos, true, modifiers)];
            frame_seen(&ctx, &mut editor, &mut patch, modifiers, down);
            let up = vec![button(pos, false, modifiers)];
            frame_seen(&ctx, &mut editor, &mut patch, modifiers, up);
        }
        editor.status = None;
        let copy = vec![egui::Event::Copy];
        seen = frame_seen(&ctx, &mut editor, &mut patch, command, copy);
        assert_eq!(seen.selected, [lfo], "{said}");
        assert_eq!(editor.status.as_deref(), Some("Module copié."), "{said}");
    }
    // Le titre se renomme toujours d'un double-clic (une seconde plus tard,
    // pour qu'il ne compte pas avec les clics d'avant).
    for _ in 0..60 {
        frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    let frame = seen.frames[&lfo];
    let (_, at, _) = seen
        .texts
        .iter()
        .find(|(text, at, _)| text == ModuleKind::Lfo.label() && frame.contains(*at))
        .unwrap();
    let at = *at + egui::vec2(3.0, 5.0);
    for pressed in [true, false, true, false] {
        let events = vec![egui::Event::PointerMoved(at), button(at, pressed, none)];
        frame_seen(&ctx, &mut editor, &mut patch, none, events);
    }
    frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    assert!(typing(&ctx));
}

#[test]
fn tab_opens_the_group_just_clicked_and_leaves_it() {
    let mut patch = Patch::new();
    let nodes: Vec<NodeId> = (0..2u8)
        .map(|i| patch.add_node(ModuleKind::Lfo, [0.0, 400.0 * f32::from(i)]))
        .collect();
    let mut editor = editor(&patch);
    editor.group(&nodes, &mut patch);
    let group = patch.nodes()[0].id;
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..2 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    // Un clic simple sur le groupe le sélectionne.
    let at = seen.frames[&group].min + egui::vec2(4.0, 4.0);
    let down = vec![egui::Event::PointerMoved(at), button(at, true, none)];
    frame_seen(&ctx, &mut editor, &mut patch, none, down);
    seen = frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![button(at, false, none)],
    );
    assert_eq!(seen.selected, [group]);
    let tab = || {
        vec![egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: none,
        }]
    };
    frame_seen(&ctx, &mut editor, &mut patch, none, tab());
    assert_eq!(editor.path(), [group]);
    frame_seen(&ctx, &mut editor, &mut patch, none, tab());
    assert_eq!(editor.path(), []);
}

#[test]
fn grouping_modules_leaves_no_selection_on_the_others() {
    let mut patch = Patch::new();
    // Trois modules à regrouper, puis trois qui restent.
    let grouped: Vec<NodeId> = (0..3u8)
        .map(|i| patch.add_node(ModuleKind::Lfo, [0.0, 400.0 * f32::from(i)]))
        .collect();
    let others: Vec<NodeId> = (0..3u8)
        .map(|i| patch.add_node(ModuleKind::Lfo, [800.0, 400.0 * f32::from(i)]))
        .collect();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let mut seen = Seen {
        selected: Vec::new(),
        frames: HashMap::new(),
        texts: Vec::new(),
        rects: Vec::new(),
        changes: Vec::new(),
    };
    for _ in 0..3 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    // Le coin d'un cadre : ni bouton ni broche, on y saisit le module.
    let grip = |seen: &Seen, node: NodeId| seen.frames[&node].min + egui::vec2(4.0, 4.0);

    // Maj + clic sur chacun des trois premiers.
    for &node in &grouped {
        let at = grip(&seen, node);
        let shift = Modifiers::SHIFT;
        let down = vec![egui::Event::PointerMoved(at), button(at, true, shift)];
        frame_seen(&ctx, &mut editor, &mut patch, shift, down);
        let up = vec![button(at, false, shift)];
        seen = frame_seen(&ctx, &mut editor, &mut patch, shift, up);
    }
    assert_eq!(
        seen.selected, grouped,
        "les trois modules sont sélectionnés"
    );

    // ⌘G : les trois modules partent dans un groupe.
    let key = egui::Event::Key {
        key: Key::G,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    frame_seen(&ctx, &mut editor, &mut patch, Modifiers::COMMAND, vec![key]);
    assert_eq!(patch.nodes().len(), 4, "trois modules et le groupe");
    seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    // Les modules qui ont pris, dans la vue, le rang des modules regroupés
    // n'héritent pas de leur sélection.
    assert!(
        others.iter().all(|node| !seen.selected.contains(node)),
        "sélection après le regroupement : {:?}",
        seen.selected
    );

    // Un module qu'on glisse se déplace donc seul.
    let before: Vec<[f32; 2]> = patch.nodes().iter().map(|n| n.position).collect();
    let from = grip(&seen, others[0]);
    let down = vec![egui::Event::PointerMoved(from), button(from, true, none)];
    frame_seen(&ctx, &mut editor, &mut patch, none, down);
    for step in 1..=4u8 {
        let to = from + egui::vec2(25.0 * f32::from(step), 0.0);
        let moved = vec![egui::Event::PointerMoved(to)];
        frame_seen(&ctx, &mut editor, &mut patch, none, moved);
    }
    let to = from + egui::vec2(100.0, 0.0);
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![button(to, false, none)],
    );
    for (node, before) in patch.nodes().iter().zip(before) {
        if node.id == others[0] {
            assert!(
                node.position[0] > before[0] + 50.0,
                "le module glissé a bougé"
            );
        } else {
            assert_eq!(node.position, before, "les autres modules restent en place");
        }
    }
}

#[test]
fn each_level_keeps_its_own_view() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let mut inner = Patch::new();
    let filter = inner.add_node(ModuleKind::Filter, [6000.0, 5000.0]);
    let group = patch.add_subpatch(inner, Some("Loin".to_owned()), [300.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2400.0, 1600.0));
    let look = |editor: &mut PatchEditor, patch: &mut Patch| {
        let mut seen = None;
        for _ in 0..3 {
            seen = Some(frame_seen(&ctx, editor, patch, Modifiers::NONE, Vec::new()));
        }
        seen.unwrap().frames
    };
    let main = look(&mut editor, &mut patch);
    assert!(screen.intersects(main[&osc]), "{main:?}");

    // Le groupe s'ouvre cadré sur ses modules, si loin soient-ils.
    editor.open_subpatch(group, &patch);
    let inside = look(&mut editor, &mut patch);
    assert!(screen.intersects(inside[&filter]), "{inside:?}");

    // Le patch principal retrouve sa vue.
    editor.close_to(0, &patch);
    let back = look(&mut editor, &mut patch);
    assert_eq!(back[&osc], main[&osc]);
}

#[test]
fn a_keyboard_take_becomes_a_pattern_wired_in_its_place() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [300.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [300.0, 300.0]);
    patch
        .connect(PortRef::new(keys, "pitch"), PortRef::new(osc, "pitch"))
        .unwrap();
    patch
        .connect(PortRef::new(keys, "gate"), PortRef::new(env, "gate"))
        .unwrap();
    let mut editor = editor(&patch);
    editor.start_take(keys);
    let ctx = egui::Context::default();
    // Lecture lancée au temps 0 ; do tenu du temps 1 au temps 2.
    for (beats, held) in [(0.0, 0u128), (1.0, 1 << 60), (2.0, 0), (4.0, 0)] {
        editor.set_playhead(Some(beats));
        editor.set_held_notes(held);
        frame(&ctx, &mut editor, &mut patch);
    }
    editor.stop_take();
    assert_eq!(editor.take_text(keys), Some("[~ c4 ~@2]"));
    assert_eq!(
        editor.pattern_from_take(keys, &mut patch),
        [Change::Structure]
    );
    let pattern = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Pattern)
        .unwrap();
    assert_eq!(pattern.program(), "[~ c4 ~@2]");
    let from: Vec<(NodeId, &str)> = patch
        .cables()
        .iter()
        .map(|c| (c.from.node, c.from.port.as_str()))
        .collect();
    assert_eq!(from, [(pattern.id, "pitch"), (pattern.id, "gate")]);
}

#[test]
fn a_second_note_source_on_a_pitch_input_is_flagged() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 300.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [400.0, 0.0]);
    patch
        .connect(PortRef::new(keys, "pitch"), PortRef::new(osc, "pitch"))
        .unwrap();
    let mut editor = editor(&patch);
    act(&mut editor, &mut patch, |viewer, snarl| {
        let from = snarl.out_pin(OutPinId {
            node: snarl.node_ids().find(|(_, n)| **n == pattern).unwrap().0,
            output: 0,
        });
        let to = snarl.in_pin(InPinId {
            node: snarl.node_ids().find(|(_, n)| **n == osc).unwrap().0,
            input: 0,
        });
        viewer.connect(&from, &to, snarl);
    });
    assert_eq!(patch.cables().len(), 2);
    let status = editor.status.clone().unwrap_or_default();
    assert!(status.contains("s'additionnent"), "{status}");
    // La prise se dessine, entourée, sans erreur.
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);
}

#[test]
fn what_the_transcriber_hears_becomes_a_pattern_wired_in_its_place() {
    let mut patch = Patch::new();
    let mic = patch.add_node(ModuleKind::Microphone, [0.0, 0.0]);
    let ear = patch.add_node(ModuleKind::Transcriber, [0.0, 200.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [300.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [300.0, 300.0]);
    patch
        .connect(PortRef::new(mic, "out"), PortRef::new(ear, "in"))
        .unwrap();
    patch
        .connect(PortRef::new(ear, "pitch"), PortRef::new(osc, "pitch"))
        .unwrap();
    patch
        .connect(PortRef::new(ear, "velocity"), PortRef::new(env, "velocity"))
        .unwrap();
    let mut editor = editor(&patch);
    editor.start_take(ear);
    let ctx = egui::Context::default();
    // Les touches tenues ne comptent pas : seul compte ce qu'il entend, un
    // la du temps 1 au temps 2, puis un mi du temps 2 au temps 3. Il les
    // entend avec le retard de sa tenue et de l'analyse (0,1 s, soit 0,2
    // temps à 120) : la prise les remet à leur place.
    let heard = |note: Option<u8>| {
        note.map(|n| ((Vec::new(), ear), n))
            .into_iter()
            .collect::<HashMap<_, _>>()
    };
    for (beats, note) in [(0.0, None), (1.2, Some(57)), (2.2, Some(64)), (3.2, None)] {
        editor.set_playhead(Some(beats));
        editor.set_held_notes(1 << 60);
        editor.set_heard(heard(note));
        frame(&ctx, &mut editor, &mut patch);
    }
    editor.stop_take();
    assert_eq!(editor.take_text(ear), Some("[~ a3 e4 ~]"));
    editor.pattern_from_take(ear, &mut patch);
    let pattern = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Pattern)
        .unwrap()
        .id;
    // Le motif a repris la hauteur et la vélocité ; le micro reste branché.
    let from: Vec<(NodeId, &str)> = patch
        .cables()
        .iter()
        .map(|c| (c.from.node, c.from.port.as_str()))
        .collect();
    assert!(from.contains(&(pattern, "pitch")));
    assert!(from.contains(&(pattern, "velocity")));
    assert!(from.contains(&(mic, "out")));
    assert!(!from.iter().any(|&(node, _)| node == ear));
}

#[test]
fn a_microphone_replays_its_take_and_forgets_it_to_record_again() {
    let mut patch = Patch::new();
    let mic = patch.add_node(ModuleKind::Microphone, [0.0, 0.0]);
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 300.0]);
    let out = patch.add_node(ModuleKind::Output, [400.0, 0.0]);
    patch.set_param(mic, "offset", 3.0).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let titles = |editor: &mut PatchEditor, patch: &Patch| -> Vec<String> {
        let titles = editor.track_titles(patch);
        titles.into_iter().map(|(_, title, _)| title).collect()
    };
    // Rien d'enregistré : ni l'un ni l'autre n'a de piste.
    frame(&ctx, &mut editor, &mut patch);
    assert!(titles(&mut editor, &patch).is_empty());

    // Une prise finie : le micro la rejoue, en entier, et a sa piste.
    let written = |file: &str| RecorderStatus {
        written: Some(file.to_owned()),
        ..RecorderStatus::default()
    };
    let key = (Vec::new(), mic);
    editor.set_recorders(HashMap::from([(key.clone(), written("/prises/voix.wav"))]));
    let changes = frame(&ctx, &mut editor, &mut patch);
    assert!(changes.contains(&Change::Structure));
    let node = patch.node(mic).unwrap();
    assert_eq!(node.sample.as_deref(), Some("/prises/voix.wav"));
    assert_eq!(node.param("offset"), Some(0.0));
    assert_eq!(titles(&mut editor, &patch), ["voix"]);
    // Oubliée, elle ne revient pas d'elle-même.
    patch.set_sample(mic, None).unwrap();
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(patch.node(mic).unwrap().sample, None);

    // Une nouvelle prise remplace l'ancienne : le temps de la faire, le
    // micro s'entend en direct.
    patch
        .set_sample(mic, Some("/prises/voix.wav".to_owned()))
        .unwrap();
    editor
        .recorder_requests
        .push(RecorderRequest::Start(key.clone()));
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(patch.node(mic).unwrap().sample, None);

    // L'enregistreur rejoue aussi ce qu'il a écrit, mais n'a de piste
    // qu'une fois sa sortie câblée.
    let key = (Vec::new(), recorder);
    editor.set_recorders(HashMap::from([(key, written("/prises/Morceau.wav"))]));
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(
        patch.node(recorder).unwrap().sample.as_deref(),
        Some("/prises/Morceau.wav")
    );
    assert!(titles(&mut editor, &patch).is_empty());
    patch
        .connect(PortRef::new(recorder, "out"), PortRef::new(out, "in"))
        .unwrap();
    editor.rebuild(&patch);
    assert_eq!(titles(&mut editor, &patch), ["Morceau"]);
}

#[test]
fn a_transcriber_with_a_clock_times_its_take_on_it() {
    let mut patch = Patch::new();
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    let ear = patch.add_node(ModuleKind::Transcriber, [0.0, 200.0]);
    patch
        .connect(PortRef::new(tempo, "position"), PortRef::new(ear, "clock"))
        .unwrap();
    let mut editor = editor(&patch);
    editor.start_take(ear);
    let ctx = egui::Context::default();
    // La lecture du patch est ailleurs : seule compte l'horloge, sur
    // laquelle un la est entendu du temps 2 au temps 3.
    for (clock, note) in [(0.0, None), (2.2, Some(57u8)), (3.2, None), (4.0, None)] {
        editor.set_playhead(Some(40.0 + clock / 2.0));
        editor.set_heard_positions(HashMap::from([((Vec::new(), ear), clock)]));
        editor.set_heard(note.map(|n| ((Vec::new(), ear), n)).into_iter().collect());
        frame(&ctx, &mut editor, &mut patch);
    }
    // À l'arrêt, l'horloge ne donne plus de position : la prise attend.
    editor.set_heard_positions(HashMap::new());
    editor.set_heard(HashMap::from([((Vec::new(), ear), 60)]));
    frame(&ctx, &mut editor, &mut patch);
    editor.stop_take();
    assert_eq!(editor.take_text(ear), Some("[~@2 a3 ~]"));
}

#[test]
fn an_instrument_is_named_after_its_sound() {
    let mut patch = Patch::new();
    let instrument = patch.add_node(ModuleKind::Instrument, [0.0, 0.0]);
    patch.set_param(instrument, "program", 40.0).unwrap();
    let mut editor = editor(&patch);
    let mut title = String::new();
    act(&mut editor, &mut patch, |viewer, _| {
        title = viewer.title(&instrument)
    });
    assert_eq!(title, ear_patch::INSTRUMENTS[40]);
    // Un nom donné l'emporte sur celui de l'instrument.
    patch
        .set_label(instrument, Some("Mes cordes".to_owned()))
        .unwrap();
    act(&mut editor, &mut patch, |viewer, _| {
        title = viewer.title(&instrument)
    });
    assert_eq!(title, "Mes cordes");
}

#[test]
fn a_saturated_output_is_remembered_for_a_while() {
    let patch = Patch::default_synth();
    let mut editor = editor(&patch);
    let node = patch.nodes()[0].id;
    let levels = HashMap::from([((node, 0), 1.4), ((node, 1), 0.9)]);
    editor.set_meters(levels, HashMap::new());
    // Le signal redevient sage : la saturation reste notée.
    editor.set_meters(HashMap::from([((node, 0), 0.2)]), HashMap::new());
    let clipped: Vec<_> = editor.clipped.keys().map(|(_, n, o)| (*n, *o)).collect();
    assert_eq!(clipped, [(node, 0)]);
}

/// Glisse sur le fond de `from` à `to`, ces touches étant tenues.
fn drag(
    ctx: &egui::Context,
    editor: &mut PatchEditor,
    patch: &mut Patch,
    modifiers: Modifiers,
    which: egui::PointerButton,
    [from, to]: [egui::Pos2; 2],
) {
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: which,
        pressed,
        modifiers,
    };
    let mut step = |events| frame_seen(ctx, editor, patch, modifiers, events);
    step(vec![egui::Event::PointerMoved(from)]);
    step(vec![press(from, true)]);
    for i in 1..=4u8 {
        let pos = from.lerp(to, f32::from(i) / 4.0);
        step(vec![egui::Event::PointerMoved(pos)]);
    }
    step(vec![press(to, false)]);
    step(Vec::new());
}

#[test]
fn a_ctrl_drag_cuts_the_cables_it_crosses() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let instrument = patch.add_node(ModuleKind::Instrument, [900.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [1500.0, 0.0]);
    for (from, to) in [
        (
            PortRef::new(keys, "pitch"),
            PortRef::new(instrument, "pitch"),
        ),
        (PortRef::new(keys, "gate"), PortRef::new(instrument, "gate")),
        (PortRef::new(instrument, "out"), PortRef::new(out, "in")),
    ] {
        patch.connect(from, to).unwrap();
    }
    let whole = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    for _ in 0..3 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    }
    // Un trait vertical entre le clavier et l'instrument.
    let (left, right) = (seen.frames[&keys], seen.frames[&instrument]);
    let x = (left.right() + right.left()) / 2.0;
    let stroke = [
        egui::pos2(x, right.top() - 20.0),
        egui::pos2(x, right.bottom() + 100.0),
    ];
    let primary = egui::PointerButton::Primary;
    let ctrl = Modifiers::CTRL;

    for which in [primary, egui::PointerButton::Secondary] {
        drag(&ctx, &mut editor, &mut patch, ctrl, which, stroke);
        assert_eq!(
            patch.cables(),
            &whole.cables()[2..],
            "les deux câbles traversés, pas le troisième ({which:?})"
        );
        // La vue n'a pas glissé, et tout revient d'un coup.
        let after = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
        assert_eq!(after.frames[&keys], left);
        editor.undo(&mut patch);
        assert_eq!(patch.cables().len(), 3);
        frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    }

    // Trait à côté des câbles : rien n'est coupé.
    let beside = stroke.map(|pos| pos + egui::vec2(0.0, 500.0));
    drag(&ctx, &mut editor, &mut patch, ctrl, primary, beside);
    assert_eq!(patch.cables().len(), 3);
    // Sans Ctrl, le même geste déplace la vue.
    drag(
        &ctx,
        &mut editor,
        &mut patch,
        Modifiers::NONE,
        primary,
        stroke,
    );
    assert_eq!(patch.cables().len(), 3);
    let after = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    assert_ne!(after.frames[&keys], left);
}

#[test]
fn a_ctrl_drag_cuts_cables_wherever_the_view_stands() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let instrument = patch.add_node(ModuleKind::Instrument, [900.0, 0.0]);
    for port in ["pitch", "gate"] {
        patch
            .connect(PortRef::new(keys, port), PortRef::new(instrument, port))
            .unwrap();
    }
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    for _ in 0..3 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    }
    let (primary, ctrl) = (egui::PointerButton::Primary, Modifiers::CTRL);
    let (left, right) = (seen.frames[&keys], seen.frames[&instrument]);

    // La vue glisse : l'entre-deux des modules vient à l'endroit de l'écran
    // dont les coordonnées sont celles du clavier dans le plan de travail.
    let between = egui::pos2((left.right() + right.left()) / 2.0, right.center().y);
    let grab = between + egui::vec2(0.0, 400.0);
    let slide = egui::pos2(left.width() / 2.0, left.height() / 2.0 + 100.0) - between;
    let still = Modifiers::NONE;
    drag(
        &ctx,
        &mut editor,
        &mut patch,
        still,
        primary,
        [grab, grab + slide],
    );
    let seen = frame_seen(&ctx, &mut editor, &mut patch, still, Vec::new());
    let (left, right) = (seen.frames[&keys], seen.frames[&instrument]);
    assert!(left.right() < 0.0, "le clavier est sorti de l'écran");

    // Le trait y coupe les deux câbles : aucun module ne les cache.
    let x = (left.right() + right.left()) / 2.0;
    let stroke = [
        egui::pos2(x, right.top() - 20.0),
        egui::pos2(x, right.bottom() + 20.0),
    ];
    drag(&ctx, &mut editor, &mut patch, ctrl, primary, stroke);
    assert_eq!(patch.cables(), &[]);
}

#[test]
fn a_dropped_cable_fits_the_ports_of_the_new_module() {
    let wire = crate::viewer::DroppedWire::FromOutput(ear_patch::SignalKind::Control);
    let gate = ModuleKind::Instrument.input_index("gate").unwrap();
    assert!(wire.accepts(ModuleKind::Instrument, gate));
    assert!(
        !wire.accepts(ModuleKind::Output, 0),
        "un contrôle n'est pas un son"
    );
    assert!(!wire.accepts(ModuleKind::Instrument, 9));
}

#[test]
fn a_playing_curve_and_driven_knobs_change_nothing_by_themselves() {
    let mut patch = Patch::new();
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
    let filter = patch.add_node(ModuleKind::Filter, [500.0, 0.0]);
    let steps = patch.add_node(ModuleKind::Sequencer, [0.0, 600.0]);
    let program = "117@4s >800@5s >2000@4s >117@1s";
    patch.set_program(curve, program.to_owned()).unwrap();
    let original = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    // Dans les limites, hors limites, infinie, et sur tous les types de
    // réglage : potentiomètre, liste de choix, pas et case du séquenceur.
    for value in [800.0, -3.0, 50_000.0, f32::INFINITY] {
        let mut driven = HashMap::from([((filter, 0), value), ((curve, 0), value)]);
        for param in 0..ModuleKind::Sequencer.params().len() {
            driven.insert((steps, param), value);
        }
        editor.set_driven_params(driven);
        // Un segment qui n'existe plus ne gêne pas non plus.
        for segment in [2, 40] {
            editor.set_curve_segments(HashMap::from([(curve, segment)]));
            assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
        }
    }
    assert_eq!(patch, original);
}

#[test]
fn a_driven_value_turns_red_only_outside_the_range() {
    let cutoff = &ModuleKind::Filter.params()[0];
    let ctx = egui::Context::default();
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let text = |driven| crate::knob::driven_text(ui, cutoff, driven, "800 Hz".into());
            let red = text(Some(50_000.0));
            assert_eq!(
                red,
                egui::RichText::new("800 Hz").color(ui.visuals().error_fg_color)
            );
            for fine in [None, Some(800.0), Some(20.0), Some(20_000.0)] {
                assert_eq!(text(fine), egui::RichText::new("800 Hz"), "{fine:?}");
            }
            assert_eq!(text(Some(5.0)), red);
            assert_eq!(text(Some(f32::INFINITY)), red);
        });
    });
}

#[test]
fn a_long_pattern_scrolls_in_its_field() {
    let mut patch = Patch::new();
    let text = |lines: usize| vec!["36 // Grosse caisse."; lines].join("\n");
    let long = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(long, text(60)).unwrap();
    let dozen = patch.add_node(ModuleKind::Pattern, [800.0, 0.0]);
    patch.set_program(dozen, text(12)).unwrap();
    let small = patch.add_node(ModuleKind::Pattern, [1600.0, 0.0]);
    patch.set_program(small, text(60)).unwrap();
    patch.set_program_size(small, Some([230.0, 60.0])).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..5 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    // Soixante lignes ne prennent pas plus de place que douze, et un champ
    // étiré garde sa taille, même plus petite que son texte.
    let height = |node: NodeId| seen.frames[&node].height();
    assert!((height(long) - height(dozen)).abs() < 2.0);
    assert!(height(small) < height(dozen) - 50.0);

    // La molette fait défiler le texte, sans déplacer ni agrandir le plan.
    let before = seen.frames[&long];
    let over = before.min + egui::vec2(before.width() / 2.0, 160.0);
    // Le premier des deux champs de soixante lignes, le plus à gauche.
    let top = |seen: &Seen| {
        let fields = seen.texts.iter().filter(|(t, ..)| *t == text(60));
        let left = fields.min_by(|a, b| a.1.x.total_cmp(&b.1.x));
        left.expect("le champ est dessiné").1.y
    };
    let first = top(&seen);
    // Rien ne dépasse du champ : le texte se voit sur douze lignes, plus les
    // marges.
    let row = ctx.style().text_styles[&egui::TextStyle::Monospace].clone();
    let row = ctx.fonts(|f| f.row_height(&row));
    for (text, _, clip) in &seen.texts {
        if text.lines().count() == 60 {
            assert!(clip.height() <= 12.0 * row + 4.5, "{clip} {row}");
        }
    }
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -100.0),
        modifiers: none,
    };
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![egui::Event::PointerMoved(over)],
    );
    frame_seen(&ctx, &mut editor, &mut patch, none, vec![wheel]);
    for _ in 0..30 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    assert_eq!(seen.frames[&long], before);
    assert!((top(&seen) - (first - 100.0)).abs() < 1.0);
}

#[test]
fn a_new_program_field_stays_inside_its_module() {
    let kinds = ModuleKind::ALL.iter().filter(|kind| kind.has_program());
    for &kind in kinds {
        // Tel qu'il vient d'être créé, vide, puis étiré.
        for (program, size) in [(None, None), (Some(""), None), (None, Some([300.0, 200.0]))] {
            let mut patch = Patch::new();
            let node = patch.add_node(kind, [0.0, 0.0]);
            if let Some(program) = program {
                patch.set_program(node, program.to_owned()).unwrap();
            }
            patch.set_program_size(node, size).unwrap();
            let mut editor = editor(&patch);
            let ctx = egui::Context::default();
            let none = Modifiers::NONE;
            for _ in 0..5 {
                frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
            }
            let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
            let frame = seen.frames[&node];
            let dark = ctx.style().visuals.extreme_bg_color;
            // Le champ : le plus grand fond sombre posé sur le module.
            let field = seen
                .rects
                .iter()
                .filter(|(rect, fill)| *fill == dark && frame.contains(rect.min))
                .map(|(rect, _)| *rect)
                .max_by(|a, b| a.area().total_cmp(&b.area()))
                .expect("le champ est dessiné");
            assert!(frame.contains_rect(field), "{kind:?} {frame} {field}");
            let height = size.map_or(45.0, |[_, h]| h);
            assert!(
                (field.height() - height).abs() < 20.0,
                "{kind:?} {size:?} {field}"
            );
        }
    }
}

#[test]
fn the_keyboard_names_the_notes_played_beside_its_keys() {
    let mut patch = Patch::new();
    let keys = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    // Une octave plus haut.
    patch.set_param(keys, "octave", 4.0).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let mask = |notes: &[u8]| notes.iter().fold(0u128, |all, note| all | 1 << note);
    let mut draw_heard = |held: &[u8], heard: &[u8]| {
        editor.set_held_notes(mask(held));
        editor.set_sounding_notes(mask(heard));
        for _ in 0..4 {
            frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
        }
        let seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
        let frame = seen.frames[&keys];
        let texts: Vec<String> = seen.texts.into_iter().map(|(text, ..)| text).collect();
        (frame, texts)
    };
    // Une seule voix : trois touches tenues, une seule note entendue et
    // écrite.
    let (_, texts) = draw_heard(&[60, 64, 67], &[67]);
    assert!(texts.iter().any(|text| text == "Sol"), "{texts:?}");
    assert!(
        !texts.iter().any(|text| text == "Do" || text == "Mi"),
        "{texts:?}"
    );
    let mut draw = |held: &[u8]| draw_heard(held, held);
    let (silent, texts) = draw(&[]);
    assert!(!texts.iter().any(|text| text == "Do"));
    // L'accord, de l'aigu au grave, dans les deux notations.
    let (chord, texts) = draw(&[60, 64, 67]);
    let names = ["G5", "Sol", "E5", "Mi", "C5", "Do"];
    assert!(texts.windows(6).any(|w| w == names), "{texts:?}");
    assert_eq!(silent, chord, "le module garde sa taille");
    // Trop de notes pour la colonne : la dernière ligne compte les autres.
    let (many, texts) = draw(&[48, 50, 52, 53, 55, 57, 59]);
    assert!(texts.iter().any(|text| text == "+ 3"), "{texts:?}");
    assert_eq!(silent, many);
}

#[test]
fn a_separate_toolbar_leaves_the_editor_and_its_buttons_still_undo() {
    let mut patch = Patch::new();
    let mut editor = editor(&patch);
    editor.set_separate_toolbar(true);
    let ctx = egui::Context::default();
    let seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    let texts: Vec<&str> = seen.texts.iter().map(|(text, ..)| text.as_str()).collect();
    assert!(
        !texts.contains(&"Fichier") && !texts.contains(&"⮪"),
        "{texts:?}"
    );
    assert!(texts.contains(&"Patch principal"));
    // Un module ajouté, puis retiré par le bouton d'annulation.
    patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    frame(&ctx, &mut editor, &mut patch);
    frame(&ctx, &mut editor, &mut patch);
    let mut drawn = Vec::new();
    let mut undone = Vec::new();
    for click in [None, Some(true), Some(false)] {
        let mut input = egui::RawInput::default();
        if let (Some(pressed), Some(&(_, at))) = (click, drawn.first()) {
            let at: egui::Pos2 = at;
            input.events.push(egui::Event::PointerMoved(at));
            input.events.push(button(at, pressed, Modifiers::NONE));
        }
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| undone.extend(editor.edit_buttons(ui, &mut patch)));
            });
        });
        drawn = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "⮪" => {
                    Some(((), text.pos + text.galley.size() / 2.0))
                }
                _ => None,
            })
            .collect();
    }
    assert!(undone.contains(&Change::Structure), "{undone:?}");
    assert!(patch.nodes().is_empty());
}

/// Petit fichier MIDI : sur une seule piste, deux notes de piano électrique,
/// puis une grosse caisse sur le canal des percussions.
fn midi_file() -> Vec<u8> {
    let track: &[u8] = &[
        0, 0xFF, 0x03, 5, b'P', b'i', b'a', b'n', b'o', // nom de la piste
        0, 0xC0, 4, // piano électrique
        0, 0x90, 60, 100, 0x83, 0x60, 0x80, 60, 0, // do, un temps
        0, 0x90, 64, 50, 0x83, 0x60, 0x80, 64, 0, // mi, un temps
        0, 0x99, 36, 127, 0x83, 0x60, 0x89, 36, 0, // grosse caisse
        0, 0xFF, 0x2F, 0,
    ];
    let mut bytes = b"MThd\0\0\0\x06\0\x01\0\x01\x01\xE0MTrk".to_vec();
    bytes.extend((track.len() as u32).to_be_bytes());
    bytes.extend(track);
    bytes
}

#[test]
fn a_midi_file_becomes_a_new_project_that_undo_gives_back() {
    let folder = std::env::temp_dir().join(format!("ear-ui-midi-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Chanson.mid");
    std::fs::write(&file, midi_file()).unwrap();
    let mut patch = Patch::default_synth();
    let before = patch.clone();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);

    assert_eq!(editor.import_midi(&file, &mut patch), [Change::Structure]);
    let status = editor.status.clone().unwrap();
    assert!(
        status.contains("« Chanson » importé : 2 pistes, 1 mesures"),
        "{status}"
    );
    assert_eq!(editor.project_name(), "Sans titre");
    let programs: Vec<(&str, Option<&str>)> = patch
        .nodes()
        .iter()
        .filter(|node| node.kind == ModuleKind::Pattern)
        .map(|node| (node.program(), node.label.as_deref()))
        .collect();
    assert_eq!(
        programs,
        [
            ("[c4:v0.8 e4:v0.4 ~@2]", Some(ear_patch::INSTRUMENTS[4])),
            ("[~@2 36 ~]", Some("Batterie"))
        ]
    );
    // Le projet importé se dessine sans rien changer.
    let imported = patch.clone();
    for _ in 0..3 {
        assert_eq!(frame(&ctx, &mut editor, &mut patch), []);
    }
    assert_eq!(patch, imported);
    editor.undo(&mut patch);
    assert_eq!(patch, before);

    // Un fichier qui n'est pas du MIDI : un message, et rien ne change.
    std::fs::write(&file, b"pas du MIDI").unwrap();
    assert_eq!(editor.import_midi(&file, &mut patch), []);
    assert!(
        editor
            .status
            .as_deref()
            .unwrap()
            .starts_with("Import impossible")
    );
    assert_eq!(patch, before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_long_pattern_follows_the_note_being_played() {
    // Quarante mesures, une par ligne : le champ en montre douze.
    let lines: Vec<String> = (0..40).map(|bar| format!("[c3 e3] // {bar}")).collect();
    let text = format!("<\n{}\n>", lines.join("\n"));
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, text.clone()).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    frame(&ctx, &mut editor, &mut patch);
    let row = ctx.style().text_styles[&egui::TextStyle::Monospace].clone();
    let row = ctx.fonts(|f| f.row_height(&row));
    // Haut du texte : il remonte quand le champ défile.
    let top = |editor: &mut PatchEditor, patch: &mut Patch, events: Vec<egui::Event>| {
        let mut seen = frame_seen(&ctx, editor, patch, none, events);
        for _ in 0..4 {
            seen = frame_seen(&ctx, editor, patch, none, Vec::new());
        }
        let field = seen.texts.iter().find(|(shown, ..)| *shown == text);
        let field = field.expect("le champ est dessiné");
        (field.1.y, (seen.frames[&pattern], field.2.height()))
    };
    let play = |editor: &mut PatchEditor, bar: f64| {
        editor.set_pattern_positions(std::collections::HashMap::from([(pattern, bar * 4.0)]));
    };
    let (start, (frame, view)) = top(&mut editor, &mut patch, Vec::new());
    // Les premières mesures se voient : rien ne bouge.
    play(&mut editor, 3.0);
    assert_eq!(top(&mut editor, &mut patch, Vec::new()).0, start);
    // La mesure 30 est plus bas que le champ : il défile jusqu'à la montrer,
    // avec une ligne d'avance.
    play(&mut editor, 30.0);
    let (far, _) = top(&mut editor, &mut patch, Vec::new());
    // La mesure 30 est sur la ligne 31 du texte, qui commence par « < » ; une
    // ligne de texte a une hauteur entière.
    let (scrolled, line) = (start - far, row.floor());
    assert!(scrolled > 12.0 * line, "{scrolled}");
    assert!(31.0 * line >= scrolled, "{scrolled} {line}");
    assert!(
        33.0 * line <= scrolled + view + 1.0,
        "{scrolled} {view} {line}"
    );
    // Entre deux lignes, la molette reste libre : le texte ne revient pas.
    let over = frame.min + egui::vec2(frame.width() / 2.0, 160.0);
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 5.0 * row),
        modifiers: none,
    };
    top(
        &mut editor,
        &mut patch,
        vec![egui::Event::PointerMoved(over)],
    );
    top(&mut editor, &mut patch, vec![wheel]);
    // La molette est lissée : le texte met quelques images à se poser.
    for _ in 0..6 {
        top(&mut editor, &mut patch, Vec::new());
    }
    let (wheeled, _) = top(&mut editor, &mut patch, Vec::new());
    assert!((wheeled - far - 5.0 * row).abs() < 1.0, "{wheeled} {far}");
    // Retour au début de la boucle : le champ remonte.
    play(&mut editor, 0.0);
    assert_eq!(top(&mut editor, &mut patch, Vec::new()).0, start);
    // À l'arrêt, le texte reste où il est.
    play(&mut editor, 30.0);
    let (far, _) = top(&mut editor, &mut patch, Vec::new());
    editor.set_pattern_positions(std::collections::HashMap::new());
    assert_eq!(top(&mut editor, &mut patch, Vec::new()).0, far);
}

#[test]
fn a_pattern_lights_its_sections_and_warns_of_those_the_form_ignores() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let text = "A: c3 e3\nZ: g3";
    patch.set_program(pattern, text.to_owned()).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let texts = |editor: &mut PatchEditor, patch: &mut Patch| -> Vec<String> {
        frame_seen(&ctx, editor, patch, none, Vec::new());
        let seen = frame_seen(&ctx, editor, patch, none, Vec::new());
        seen.texts.into_iter().map(|(text, ..)| text).collect()
    };
    // Des sections, mais pas encore de forme.
    let seen = texts(&mut editor, &mut patch);
    assert!(
        seen.iter()
            .any(|t| t == "Sections : écrivez la forme dans la frise"),
        "{seen:?}"
    );
    // Une forme qui ne joue pas Z.
    patch.set_form("A@2 B".to_owned()).unwrap();
    let seen = texts(&mut editor, &mut patch);
    assert!(
        seen.iter().any(|t| t == "« Z » n'est pas dans la forme"),
        "{seen:?}"
    );
    patch.set_form("A@2 Z".to_owned()).unwrap();
    let seen = texts(&mut editor, &mut patch);
    assert!(!seen.iter().any(|t| t.contains("forme")), "{seen:?}");

    // La note jouée s'allume dans sa section : à la troisième mesure, Z.
    let lit = |editor: &mut PatchEditor, beats: f64| {
        editor.set_pattern_positions(HashMap::from([(pattern, beats)]));
        let form = patch.form();
        let unfolded = editor
            .patterns
            .get(patch.node(pattern).unwrap(), patch.form_text(), &form);
        unfolded.pattern.playing(beats)
    };
    let span = |word: &str| {
        let at = text.find(word).unwrap();
        at..at + word.len()
    };
    assert_eq!(lit(&mut editor, 2.5), [span("e3")]);
    assert_eq!(lit(&mut editor, 9.0), [span("g3")]);
    // Un script appliqué garde la forme du morceau.
    let script = ear_patch::to_script(&patch);
    editor.apply_script(&script, &mut patch).unwrap();
    assert_eq!(patch.form_text(), "A@2 Z");
}

#[test]
fn a_new_project_offers_the_presets() {
    let ctx = egui::Context::default();
    let mut patch = Patch::new();
    let mut editor = editor(&patch);
    let draw = |editor: &mut PatchEditor, patch: &mut Patch, events| {
        frame_seen(&ctx, editor, patch, Modifiers::NONE, events)
    };
    let place = |seen: &Seen, wanted: &str| {
        let mut texts = seen.texts.iter();
        texts
            .find(|(text, ..)| text == wanted)
            .map(|(_, at, _)| *at + egui::vec2(4.0, 4.0))
    };
    assert!(place(&draw(&mut editor, &mut patch, Vec::new()), "Mélodie").is_none());
    editor.new_project(&mut patch);
    assert!(patch.nodes().is_empty(), "plus de scène de départ");
    draw(&mut editor, &mut patch, Vec::new());
    let seen = draw(&mut editor, &mut patch, Vec::new());
    assert!(place(&seen, "Projet vide").is_some());
    // Un clic sur un preset le charge et ferme la fenêtre.
    let at = place(&seen, "Mélodie").expect("les presets sont proposés");
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(&mut editor, &mut patch, vec![egui::Event::PointerMoved(at)]);
    draw(&mut editor, &mut patch, vec![button(true)]);
    draw(&mut editor, &mut patch, vec![button(false)]);
    assert!(
        patch
            .nodes()
            .iter()
            .any(|n| n.kind == ModuleKind::PianoRoll)
    );
    assert_eq!(editor.project_file(), None);
    let seen = draw(&mut editor, &mut patch, Vec::new());
    assert!(place(&seen, "Projet vide").is_none());
}

#[test]
fn the_modules_of_a_preset_do_not_cover_each_other() {
    let mut presets = ear_patch::factory_presets();
    presets.push(("Synthé de départ", Patch::default_synth()));
    for (name, mut patch) in presets {
        let mut editor = editor(&patch);
        let ctx = egui::Context::default();
        let mut seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
        for _ in 0..4 {
            seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
        }
        let frames: Vec<(&NodeId, &egui::Rect)> = seen.frames.iter().collect();
        assert_eq!(frames.len(), patch.nodes().len(), "{name}");
        for (index, (a, rect)) in frames.iter().enumerate() {
            for (b, other) in &frames[..index] {
                assert!(
                    !rect.intersects(**other),
                    "{name} : {a:?} {rect:?} couvre {b:?} {other:?}"
                );
            }
        }
    }
}

/// Fichier MIDI d'une seule piste, à 480 tics par temps, fait d'événements
/// (temps, octets).
fn midi_track(mut events: Vec<(f64, Vec<u8>)>) -> Vec<u8> {
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut data = Vec::new();
    let mut at = 0u32;
    for (beats, bytes) in events {
        let tick = (beats * 480.0).round() as u32;
        // Écart en longueur variable : sept bits par octet.
        let delta = tick - at;
        let mut groups = vec![(delta & 0x7F) as u8];
        let mut rest = delta >> 7;
        while rest > 0 {
            groups.insert(0, (rest & 0x7F) as u8 | 0x80);
            rest >>= 7;
        }
        data.extend(groups);
        data.extend(bytes);
        at = tick;
    }
    data.extend([0, 0xFF, 0x2F, 0]);
    let mut file = b"MThd".to_vec();
    file.extend(6u32.to_be_bytes());
    file.extend([0, 0, 0, 1, 1, 0xE0]);
    file.extend(b"MTrk");
    file.extend((data.len() as u32).to_be_bytes());
    file.extend(data);
    file
}

#[test]
fn the_modules_of_an_imported_midi_file_do_not_cover_each_other() {
    // Trois canaux qui demandent tout ce que l'import sait poser : volume,
    // pitch bend et panoramique écrits sur les notes, panoramiques, envois et
    // réverbération, programme de tempo.
    let mut events = vec![
        (0.0, vec![0xFF, 0x51, 3, 0x07, 0xA1, 0x20]),
        (4.0, vec![0xFF, 0x51, 3, 0x06, 0x1A, 0x80]),
    ];
    for channel in 0..3u8 {
        events.push((0.0, vec![0xB0 | channel, 10, 20 + 40 * channel]));
        events.push((0.0, vec![0xB0 | channel, 91, 127 - 50 * channel]));
        events.push((0.0, vec![0x90 | channel, 60 + channel, 100]));
        events.push((8.0, vec![0x80 | channel, 60 + channel, 0]));
        for step in 0..8u8 {
            let at = 1.0 + f64::from(step) * 0.5;
            events.push((at, vec![0xB0 | channel, 11, 127 - step * 10]));
            events.push((at, vec![0xB0 | channel, 10, 20 + step * 10]));
            events.push((at, vec![0xE0 | channel, 0, 64 + step * 4]));
        }
    }
    let import = ear_patch::patch_from_midi(&midi_track(events)).unwrap();
    let mut patch = Patch::new();
    let mut editor = editor(&patch);
    editor.load_patch(import.patch, &mut patch);
    let kinds = |kind: ModuleKind| patch.nodes().iter().filter(|n| n.kind == kind).count();
    assert_eq!(
        (
            kinds(ModuleKind::Curve),
            kinds(ModuleKind::Pan),
            kinds(ModuleKind::Vca)
        ),
        (0, 3, 6)
    );
    assert_eq!(
        (kinds(ModuleKind::Reverb), kinds(ModuleKind::Tempo)),
        (1, 1)
    );
    // Les VCA des parties, ceux que les instruments alimentent, portent le
    // plus long nom que l'import leur donne.
    let fed_by_instrument = |id: NodeId| {
        let mut cables = patch.cables().iter().filter(|cable| cable.to.node == id);
        cables.any(|cable| patch.node(cable.from.node).unwrap().kind == ModuleKind::Instrument)
    };
    let vcas = patch.nodes().iter().filter(|n| n.kind == ModuleKind::Vca);
    let faders: Vec<NodeId> = vcas
        .map(|node| node.id)
        .filter(|&id| fed_by_instrument(id))
        .collect();
    assert_eq!(faders.len(), 3);
    for id in faders {
        patch.set_label(id, Some("W".repeat(20))).unwrap();
    }
    let ctx = egui::Context::default();
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    for _ in 0..4 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    }
    let frames: Vec<(&NodeId, &egui::Rect)> = seen.frames.iter().collect();
    assert_eq!(frames.len(), patch.nodes().len());
    let kind = |id: &NodeId| patch.node(*id).unwrap().kind;
    for (index, (a, rect)) in frames.iter().enumerate() {
        for (b, other) in &frames[..index] {
            assert!(
                !rect.intersects(**other),
                "{:?} {rect:?} couvre {:?} {other:?}",
                kind(a),
                kind(b)
            );
        }
    }
}

#[test]
fn a_loaded_project_is_brought_into_view() {
    // La vue est restée sur des modules posés très loin.
    let mut patch = Patch::new();
    patch.add_node(ModuleKind::Oscillator, [9_000.0, 7_000.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    let presets = ear_patch::factory_presets();
    let (_, song) = presets
        .into_iter()
        .find(|(name, _)| *name == "Morceau")
        .unwrap();
    editor.load_patch(song, &mut patch);
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    for _ in 0..4 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, Modifiers::NONE, Vec::new());
    }
    // Tous les modules du morceau tiennent dans la fenêtre.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2400.0, 1600.0));
    assert_eq!(seen.frames.len(), patch.nodes().len());
    for (id, rect) in &seen.frames {
        assert!(screen.contains_rect(*rect), "{id:?} {rect:?}");
    }
}

#[test]
fn the_target_button_brings_the_project_back_into_view() {
    let presets = ear_patch::factory_presets();
    let (_, mut patch) = presets
        .into_iter()
        .find(|(name, _)| *name == "Morceau")
        .unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    for _ in 0..3 {
        frame(&ctx, &mut editor, &mut patch);
    }
    // La vue est tirée très loin : plus aucun module dans la fenêtre.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(2400.0, 1600.0));
    let (from, to) = (egui::pos2(2300.0, 1500.0), egui::pos2(-6000.0, -5000.0));
    let events = vec![egui::Event::PointerMoved(from)];
    frame_seen(&ctx, &mut editor, &mut patch, none, events);
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![button(from, true, none)],
    );
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![egui::Event::PointerMoved(to)],
    );
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![button(to, false, none)],
    );
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    assert!(seen.frames.values().all(|rect| !screen.intersects(*rect)));
    // Un clic sur la cible, en haut à gauche du plan de travail.
    let target = seen.texts.iter().find(|(text, ..)| text == "⌖").unwrap().1 + egui::vec2(4.0, 4.0);
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![egui::Event::PointerMoved(target)],
    );
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![button(target, true, none)],
    );
    frame_seen(
        &ctx,
        &mut editor,
        &mut patch,
        none,
        vec![button(target, false, none)],
    );
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..3 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    assert_eq!(seen.frames.len(), patch.nodes().len());
    for (id, rect) in &seen.frames {
        assert!(screen.contains_rect(*rect), "{id:?} {rect:?}");
    }
    // Rien n'a bougé dans le projet.
    assert_eq!(patch.nodes()[0].position, [1000.0, 0.0]);
}

#[test]
fn a_meter_shows_the_level_it_is_given() {
    let mut patch = Patch::new();
    let meter = patch.add_node(ModuleKind::Meter, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let texts = |editor: &mut PatchEditor, patch: &mut Patch| -> Vec<String> {
        frame_seen(&ctx, editor, patch, Modifiers::NONE, Vec::new());
        let seen = frame_seen(&ctx, editor, patch, Modifiers::NONE, Vec::new());
        seen.texts.into_iter().map(|(text, ..)| text).collect()
    };
    // Sans son : le silence, et l'échelle.
    let seen = texts(&mut editor, &mut patch);
    assert!(seen.iter().any(|t| t == "−∞ dB"), "{seen:?}");
    assert!(seen.iter().any(|t| t == "-12"), "{seen:?}");
    // À mi-niveau : −6 dB, et la crête retenue.
    editor.set_meters(HashMap::from([((meter, 0), 0.5)]), HashMap::new());
    let seen = texts(&mut editor, &mut patch);
    assert!(seen.iter().any(|t| t == "−6.0 dB"), "{seen:?}");
    assert!(seen.iter().any(|t| t == "crête −6.0 dB"), "{seen:?}");
}

#[test]
fn a_phrases_module_is_written_once_and_called_by_patterns() {
    let mut patch = Patch::new();
    let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
    let pattern = patch.add_node(ModuleKind::Pattern, [600.0, 0.0]);
    patch
        .set_program(pattern, "c3 $theme+12".to_owned())
        .unwrap();
    let mut first = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let texts = |editor: &mut PatchEditor, patch: &mut Patch| -> Vec<String> {
        frame_seen(&ctx, editor, patch, none, Vec::new());
        let seen = frame_seen(&ctx, editor, patch, none, Vec::new());
        seen.texts.into_iter().map(|(text, ..)| text).collect()
    };
    // Le module se dessine, avec son champ ; le motif dit ce qui manque.
    let seen = texts(&mut first, &mut patch);
    assert!(seen.iter().any(|t| t == "Phrases"), "{seen:?}");
    assert!(
        seen.iter().any(|t| t == "phrase « theme » inconnue"),
        "{seen:?}"
    );
    // La phrase écrite, plus rien à signaler.
    patch
        .set_program(phrases, "theme: c4 e4".to_owned())
        .unwrap();
    let seen = texts(&mut first, &mut patch);
    assert!(!seen.iter().any(|t| t.contains("inconnue")), "{seen:?}");
    // Le même nom dans un second module : la première phrase reste.
    let second = patch.add_node(ModuleKind::Phrases, [0.0, 400.0]);
    patch
        .set_program(second, "theme: a4\nautre: c2".to_owned())
        .unwrap();
    let mut both = editor(&patch);
    let seen = texts(&mut both, &mut patch);
    let warning = "« theme » est déjà dans un autre module Phrases";
    assert_eq!(seen.iter().filter(|t| *t == warning).count(), 2, "{seen:?}");
}

#[test]
fn a_phrases_module_shows_the_notes_of_a_phrase() {
    let mut patch = Patch::new();
    let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
    let text = "theme: <[c4 e4] [g4 c5]>\nhaut: $theme+12 $absente";
    patch.set_program(phrases, text.to_owned()).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let texts = |seen: &Seen| -> Vec<String> { seen.texts.iter().map(|t| t.0.clone()).collect() };
    // Les notes dessinées dans le module, à pleine vélocité : à l'encre
    // claire, le module ne descendant d'aucune piste.
    let notes = |seen: &Seen| {
        let frame = seen.frames[&phrases];
        let drawn = seen.rects.iter();
        drawn
            .filter(|(rect, fill)| *fill == crate::theme::INK && frame.contains_rect(*rect))
            .count()
    };
    // La première phrase : sa longueur, ses notes, leur étendue.
    let summary = "theme · 2 mesures · 4 notes · c4–c5";
    assert!(
        texts(&seen).iter().any(|t| t == summary),
        "{:?}",
        texts(&seen)
    );
    assert_eq!(notes(&seen), 4);
    // Un clic sur le nom d'une autre phrase la montre : ici, ce qui lui
    // manque.
    let (_, at, _) = seen.texts.iter().find(|t| t.0 == "haut").unwrap();
    let at = *at + egui::vec2(2.0, 2.0);
    let click = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: none,
    };
    let moved = vec![egui::Event::PointerMoved(at)];
    frame_seen(&ctx, &mut editor, &mut patch, none, moved);
    frame_seen(&ctx, &mut editor, &mut patch, none, vec![click(true)]);
    frame_seen(&ctx, &mut editor, &mut patch, none, vec![click(false)]);
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let missing = "haut : phrase « absente » inconnue";
    assert!(
        texts(&seen).iter().any(|t| t == missing),
        "{:?}",
        texts(&seen)
    );
    assert_eq!(notes(&seen), 0);
}

#[test]
fn a_phrase_is_listened_to_alone_until_its_end() {
    let ctx = egui::Context::default();
    let mut patch = Patch::new();
    let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
    patch
        .set_program(phrases, "theme: c4 e4 g4 c5\nrythme: bd sd".to_owned())
        .unwrap();
    let mut editor = editor(&patch);
    // Sans hôte pour la jouer, puis avec : rien ne change au patch.
    assert!(frame(&ctx, &mut editor, &mut patch).is_empty());
    editor.set_audition_available(true);
    assert!(frame(&ctx, &mut editor, &mut patch).is_empty());
    assert!(editor.audition().is_none());

    // En boucle, comme un module neuf, l'écoute ne s'arrête pas d'elle-même.
    editor.toggle_audition(phrases, "theme".to_owned(), &patch);
    editor.set_audition_playhead(Some(100.0));
    assert!(frame(&ctx, &mut editor, &mut patch).is_empty());
    assert!(editor.audition().is_some());
    editor.toggle_audition(phrases, "theme".to_owned(), &patch);
    editor.set_audition_playhead(None);
    patch.set_param(phrases, "loop", 0.0).unwrap();
    editor.rebuild(&patch);

    editor.toggle_audition(phrases, "theme".to_owned(), &patch);
    let (played, run) = editor.audition().unwrap();
    let instrument = |patch: &Patch| {
        let mut nodes = patch.nodes().iter();
        let node = nodes.find(|node| node.kind == ModuleKind::Instrument);
        node.and_then(|node| node.param("program"))
    };
    assert_eq!(instrument(played), Some(0.0));
    assert!(frame(&ctx, &mut editor, &mut patch).is_empty());
    // L'instrument choisi sur le module change celui de l'écoute, qui ne
    // repart pas du début.
    patch.set_param(phrases, "program", 40.0).unwrap();
    assert!(editor.refresh_audition(&patch));
    assert!(!editor.refresh_audition(&patch));
    let (played, again) = editor.audition().unwrap();
    assert_eq!((instrument(played), again), (Some(40.0), run));
    // Une mesure de quatre temps : l'écoute tient jusqu'à sa fin, et une
    // demi-mesure de plus.
    editor.set_audition_playhead(Some(5.9));
    assert!(frame(&ctx, &mut editor, &mut patch).is_empty());
    editor.set_audition_playhead(Some(6.0));
    assert_eq!(frame(&ctx, &mut editor, &mut patch), [Change::Audition]);
    assert!(editor.audition().is_none());

    // Une autre phrase : une autre écoute. La même : elle s'arrête.
    editor.toggle_audition(phrases, "rythme".to_owned(), &patch);
    let (played, next) = editor.audition().unwrap();
    assert!(next != run && instrument(played).is_none());
    editor.toggle_audition(phrases, "rythme".to_owned(), &patch);
    assert!(editor.audition().is_none());
    // Une phrase qui n'existe pas : rien à jouer, et on le dit.
    editor.toggle_audition(phrases, "absente".to_owned(), &patch);
    assert!(editor.audition().is_none() && editor.status.is_some());
    // On écoute une phrase et on en choisit une autre (ici la première, celle
    // que le module montre) : elle prend sa place aussitôt.
    editor.toggle_audition(phrases, "rythme".to_owned(), &patch);
    assert_eq!(frame(&ctx, &mut editor, &mut patch), [Change::Audition]);
    let name = |editor: &PatchEditor| editor.listening.as_ref().map(|l| l.name.clone());
    assert_eq!(name(&editor).as_deref(), Some("theme"));
    assert!(frame(&ctx, &mut editor, &mut patch).is_empty());
}

#[test]
fn a_proposal_is_listened_to_then_kept_from_its_panel() {
    let ctx = egui::Context::default();
    let mut patch = Patch::new();
    patch.set_key("Am".parse().unwrap());
    patch.set_chords("Am F C G".to_owned()).unwrap();
    let motif = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_label(motif, Some("Basse".to_owned())).unwrap();
    let written = patch.node(motif).unwrap().program().to_owned();
    let mut editor = editor(&patch);
    editor.set_audition_available(true);
    let texts = |seen: &Seen| -> Vec<String> { seen.texts.iter().map(|t| t.0.clone()).collect() };
    let at = |seen: &Seen, text: &str| {
        let found = seen.texts.iter().find(|t| t.0 == text);
        let (_, at, _) = found.unwrap_or_else(|| panic!("{text} : {:?}", texts(seen)));
        *at + egui::vec2(3.0, 3.0)
    };
    let seen = settle(&ctx, &mut editor, &mut patch);
    assert!(!texts(&seen).iter().any(|t| t == "Autre tirage"));

    // Le bouton du module ouvre le panneau : les voix, les réglages, de
    // quoi tirer autre chose, écouter et garder.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Proposer"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let shown = [
        "Accords",
        "Arpège",
        "Mélodie",
        "Densité",
        "Ambitus",
        "Mouvement",
        "Surprise",
        "Autre tirage",
        "▶ Écouter",
        "Garder",
    ];
    for text in shown {
        assert!(texts(&seen).iter().any(|t| t == text), "{text}");
    }
    // Rien n'a changé dans le morceau, et rien ne joue encore.
    assert_eq!(patch.node(motif).unwrap().program(), written);
    assert!(editor.audition().is_none());

    // L'écoute : le texte proposé, seul, par la basse que dit le nom du
    // module ; elle dure tant que le panneau reste ouvert.
    click(&ctx, &mut editor, &mut patch, at(&seen, "▶ Écouter"));
    let heard = |editor: &PatchEditor| {
        let (played, run) = editor.audition().expect("une écoute");
        let mut nodes = played.nodes().iter();
        let player = nodes.find(|node| node.kind == ModuleKind::Pattern).unwrap();
        let mut nodes = played.nodes().iter();
        let instrument = nodes
            .find(|node| node.kind == ModuleKind::Instrument)
            .unwrap();
        (
            player.program().to_owned(),
            instrument.param("program"),
            run,
        )
    };
    let seen = settle(&ctx, &mut editor, &mut patch);
    let (first, instrument, run) = heard(&editor);
    assert_eq!(instrument, Some(33.0));
    assert!(first.contains('°'), "{first}");
    assert!(texts(&seen).iter().any(|t| t == "■ Arrêter"));
    assert_eq!(patch.node(motif).unwrap().program(), written);

    // Un autre tirage : un autre texte, dans la même écoute.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Autre tirage"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let (second, _, again) = heard(&editor);
    assert_eq!(again, run);
    assert_ne!(second, first);
    // Une autre voix aussi.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Arpège"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let (third, _, again) = heard(&editor);
    assert_eq!(again, run);
    assert_ne!(third, second);

    // Gardé : le texte du module, le panneau fermé et l'écoute arrêtée.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Garder"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    assert_eq!(patch.node(motif).unwrap().program(), third);
    assert!(editor.audition().is_none());
    assert!(!texts(&seen).iter().any(|t| t == "Autre tirage"));

    // Sans panneau ouvert, une proposition ne s'écoute pas.
    let place = ear_patch::Place::of(&patch.form(), None);
    let proposal = crate::propose::Heard {
        text: "°1-12".to_owned(),
        voice: ear_patch::Voice::Bass,
        place,
        phrase: None,
    };
    editor.hear_proposal(motif, Some(proposal), &patch);
    assert!(editor.audition().is_some());
    assert_eq!(frame(&ctx, &mut editor, &mut patch), [Change::Audition]);
    assert!(editor.audition().is_none());
    // Un texte qui ne se lit pas : rien à jouer, et on le dit.
    let broken = crate::propose::Heard {
        text: "[c3".to_owned(),
        voice: ear_patch::Voice::Bass,
        place,
        phrase: None,
    };
    editor.hear_proposal(motif, Some(broken), &patch);
    assert!(editor.audition().is_none() && editor.status.is_some());
}

#[test]
fn a_variation_is_listened_to_then_kept_after_its_text() {
    let ctx = egui::Context::default();
    let mut patch = Patch::new();
    let motif = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let written = "c3 e3 g3 e3 d3 f3 a3 f3";
    patch.set_program(motif, written.to_owned()).unwrap();
    let mut editor = editor(&patch);
    editor.set_audition_available(true);
    let texts = |seen: &Seen| -> Vec<String> { seen.texts.iter().map(|t| t.0.clone()).collect() };
    let at = |seen: &Seen, text: &str| {
        let found = seen.texts.iter().find(|t| t.0 == text);
        let (_, at, _) = found.unwrap_or_else(|| panic!("{text} : {:?}", texts(seen)));
        *at + egui::vec2(3.0, 3.0)
    };
    let seen = settle(&ctx, &mut editor, &mut patch);

    // Le bouton du module ouvre le panneau : les réglages, de quoi tirer
    // autre chose, écouter, comparer et garder.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Varier"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let shown = [
        "Ornements",
        "Rythme",
        "Notes",
        "Autre tirage",
        "▶ Écouter",
        "Origine",
        "À la suite",
        "Remplacer",
    ];
    for text in shown {
        assert!(texts(&seen).iter().any(|t| t == text), "{text}");
    }
    assert_eq!(patch.node(motif).unwrap().program(), written);
    assert!(editor.audition().is_none());

    // L'écoute : la variation seule, qui se lit et n'est pas le texte.
    click(&ctx, &mut editor, &mut patch, at(&seen, "▶ Écouter"));
    let heard = |editor: &PatchEditor| {
        let (played, run) = editor.audition().expect("une écoute");
        let mut nodes = played.nodes().iter();
        let player = nodes.find(|node| node.kind == ModuleKind::Pattern).unwrap();
        (player.program().to_owned(), run)
    };
    let seen = settle(&ctx, &mut editor, &mut patch);
    let (first, run) = heard(&editor);
    assert_ne!(first, written);
    ear_patch::parse_pattern(&first, 0).unwrap();
    assert!(texts(&seen).iter().any(|t| t == &first), "{first}");
    assert_eq!(patch.node(motif).unwrap().program(), written);

    // « Origine » : le texte lui-même, dans la même écoute ; un autre
    // tirage ramène à une variation, qui n'est pas la première.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Origine"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    assert_eq!(heard(&editor), (written.to_owned(), run));
    click(&ctx, &mut editor, &mut patch, at(&seen, "Autre tirage"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let (second, again) = heard(&editor);
    assert_eq!(again, run);
    assert!(second != first && second != written, "{second}");

    // Gardée à la suite : le texte puis sa variation, à tour de rôle ; le
    // panneau est fermé et l'écoute arrêtée.
    click(&ctx, &mut editor, &mut patch, at(&seen, "À la suite"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let kept = patch.node(motif).unwrap().program().to_owned();
    assert_eq!(kept, format!("<[{written}] [{second}]>"));
    assert!(editor.audition().is_none());
    assert!(!texts(&seen).iter().any(|t| t == "Autre tirage"));

    // Rouvert, « Remplacer » écrit la variation à la place du tout.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Varier"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    click(&ctx, &mut editor, &mut patch, at(&seen, "Remplacer"));
    settle(&ctx, &mut editor, &mut patch);
    let replaced = patch.node(motif).unwrap().program().to_owned();
    assert_ne!(replaced, kept);
    assert_eq!(ear_patch::parse_pattern(&replaced, 0).unwrap().cycles, 2);
}

#[test]
fn a_variation_is_offered_for_each_written_text_of_a_motif() {
    let texts = |seen: &Seen| -> Vec<String> { seen.texts.iter().map(|t| t.0.clone()).collect() };
    let at = |seen: &Seen, text: &str| {
        let found = seen.texts.iter().find(|t| t.0 == text);
        let (_, at, _) = found.unwrap_or_else(|| panic!("{text} : {:?}", texts(seen)));
        *at + egui::vec2(3.0, 3.0)
    };
    // Rien d'écrit avant la première section : seules les sections.
    for (written, before) in [("A: c3 e3\nB: g3 a3", false), ("c2 ~\nA: c3 e3", true)] {
        let ctx = egui::Context::default();
        let mut patch = Patch::new();
        let motif = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        patch.set_program(motif, written.to_owned()).unwrap();
        let mut editor = editor(&patch);
        let seen = settle(&ctx, &mut editor, &mut patch);
        click(&ctx, &mut editor, &mut patch, at(&seen, "Varier"));
        let seen = settle(&ctx, &mut editor, &mut patch);
        let offered = texts(&seen).iter().any(|t| t == "Avant les sections");
        assert_eq!(offered, before, "{written}");
        assert!(texts(&seen).iter().any(|t| t == "Remplacer"), "{written}");
        // Sans écoute possible (dans un plugin), pas de bouton pour elle.
        assert!(!texts(&seen).iter().any(|t| t == "▶ Écouter"));
    }
}

#[test]
fn a_phrase_is_varied_into_a_new_phrase() {
    let ctx = egui::Context::default();
    let mut patch = Patch::new();
    let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
    let written = "theme: c4 e4 g4 e4 d4 f4 a4 f4\nrythme: bd sd bd [sd sd]";
    patch.set_program(phrases, written.to_owned()).unwrap();
    let mut editor = editor(&patch);
    editor.set_audition_available(true);
    let texts = |seen: &Seen| -> Vec<String> { seen.texts.iter().map(|t| t.0.clone()).collect() };
    let at = |seen: &Seen, text: &str| {
        let found = seen.texts.iter().rev().find(|t| t.0 == text);
        let (_, at, _) = found.unwrap_or_else(|| panic!("{text} : {:?}", texts(seen)));
        *at + egui::vec2(3.0, 3.0)
    };
    let seen = settle(&ctx, &mut editor, &mut patch);
    click(&ctx, &mut editor, &mut patch, at(&seen, "Varier"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    // La première phrase, faute de curseur : des notes, donc trois réglages
    // (le module a déjà son bouton « Notes »).
    for text in ["Ornements", "Rythme", "Nouvelle phrase", "Remplacer"] {
        assert!(texts(&seen).iter().any(|t| t == text), "{text}");
    }
    let notes = |seen: &Seen| texts(seen).iter().filter(|t| *t == "Notes").count();
    assert_eq!(notes(&seen), 2);
    assert!(!texts(&seen).iter().any(|t| t == "À la suite"));

    // Elle s'écoute comme la phrase : le morceau garde l'ancienne.
    click(&ctx, &mut editor, &mut patch, at(&seen, "▶ Écouter"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let (played, _) = editor.audition().expect("une écoute");
    let heard = played.phrases().get("theme").unwrap().to_owned();
    assert_ne!(heard, "c4 e4 g4 e4 d4 f4 a4 f4");
    assert_eq!(patch.node(phrases).unwrap().program(), written);

    // Gardée comme nouvelle phrase, à la suite de son modèle.
    click(&ctx, &mut editor, &mut patch, at(&seen, "Nouvelle phrase"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let kept = patch.node(phrases).unwrap().program().to_owned();
    assert_eq!(
        ear_patch::phrase_names(&kept),
        ["theme", "theme2", "rythme"]
    );
    assert_eq!(patch.phrases().get("theme2"), Some(heard.as_str()));
    assert_eq!(
        patch.phrases().get("theme"),
        Some("c4 e4 g4 e4 d4 f4 a4 f4")
    );
    assert!(editor.audition().is_none());

    // Des percussions : pas de réglage « Notes ».
    click(&ctx, &mut editor, &mut patch, at(&seen, "Varier"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    click(&ctx, &mut editor, &mut patch, at(&seen, "rythme"));
    let seen = settle(&ctx, &mut editor, &mut patch);
    assert!(texts(&seen).iter().any(|t| t == "Ornements"));
    assert_eq!(notes(&seen), 1);
}

/// Patch d'une bande son de dix secondes, à 120 à la noire : vingt temps.
fn soundtrack_patch() -> (Patch, NodeId, PatchEditor) {
    let mut patch = Patch::new();
    patch.set_tempo(120.0);
    let track = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
    patch
        .set_sample(track, Some("/sons/ambiance.ogg".to_owned()))
        .unwrap();
    let mut editor = editor(&patch);
    let silence = vec![0.25; 10 * 8000];
    editor.sounds.insert(
        "/sons/ambiance.ogg",
        ear_sound::Sound {
            left: silence.clone(),
            right: silence,
            rate: 8000.0,
        },
    );
    (patch, track, editor)
}

#[test]
fn a_soundtrack_takes_the_length_of_its_file_once_read() {
    let (mut patch, track, mut editor) = soundtrack_patch();
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(patch.node(track).unwrap().param("length"), Some(10.0));
    // Une durée choisie est gardée.
    patch.set_param(track, "length", 4.0).unwrap();
    frame(&ctx, &mut editor, &mut patch);
    assert_eq!(patch.node(track).unwrap().param("length"), Some(4.0));
}

#[test]
fn a_soundtrack_is_listened_to_alone_as_the_song_will_play_it() {
    let (mut patch, track, mut editor) = soundtrack_patch();
    editor.set_audition_available(true);
    patch.set_param(track, "offset", 2.0).unwrap();
    patch.set_param(track, "length", 4.0).unwrap();
    patch.set_param(track, "fade_in", 1.0).unwrap();
    assert!(editor.audition().is_none());
    editor.toggle_sound(&[], track, &patch);
    let (played, run) = editor.audition().expect("la bande est écoutée");
    // Seule, vers une sortie : la partie réglée, sans silence devant.
    assert_eq!(played.nodes().len(), 2);
    let alone = &played.nodes()[0];
    assert_eq!(alone.sample.as_deref(), Some("/sons/ambiance.ogg"));
    assert_eq!(alone.param("offset"), Some(2.0));
    assert_eq!(alone.param("length"), Some(4.0));
    assert_eq!(alone.param("fade_in"), Some(1.0));
    assert_eq!(played.cables().len(), 2);
    // Quatre secondes à 120 : huit temps, puis l'écoute s'arrête d'elle-même.
    let ctx = egui::Context::default();
    editor.set_audition_playhead(Some(7.0));
    frame(&ctx, &mut editor, &mut patch);
    assert!(editor.audition().is_some());
    editor.set_audition_playhead(Some(8.5));
    let changes = frame(&ctx, &mut editor, &mut patch);
    assert!(editor.audition().is_none());
    assert!(changes.contains(&Change::Audition));
    // Depuis un instant du fichier, pour la fenêtre d'édition : sans fondu,
    // jusqu'au bout ; et une autre écoute à chaque fois.
    let from = sound::SoundPlay::From(3.0);
    assert!(editor.play_sound(&[], track, from, &patch));
    let (played, other) = editor.audition().unwrap();
    assert_ne!(run, other);
    assert_eq!(played.nodes()[0].param("offset"), Some(3.0));
    assert_eq!(played.nodes()[0].param("length"), Some(7.0));
    assert_eq!(played.nodes()[0].param("fade_in"), Some(0.0));
    assert_eq!(editor.sound_played(&[], track), Some(from));
    // Sans fichier lu, rien à écouter.
    let empty = patch.add_node(ModuleKind::Soundtrack, [0.0, 300.0]);
    assert!(!editor.play_sound(&[], empty, sound::SoundPlay::Result, &patch));
}

#[test]
fn the_soundtrack_window_places_the_start_and_the_end_under_the_playhead() {
    let (mut patch, track, mut editor) = soundtrack_patch();
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);
    editor.edit_sound(track, &patch);
    let none = Modifiers::NONE;
    let click = |ctx: &egui::Context, editor: &mut PatchEditor, patch: &mut Patch, label: &str| {
        for _ in 0..2 {
            frame_seen(ctx, editor, patch, none, Vec::new());
        }
        let seen = frame_seen(ctx, editor, patch, none, Vec::new());
        let found = seen.texts.iter().find(|(text, ..)| text == label);
        let at = found.expect("le bouton est dessiné").1 + egui::vec2(4.0, 4.0);
        frame_seen(
            ctx,
            editor,
            patch,
            none,
            vec![egui::Event::PointerMoved(at)],
        );
        frame_seen(ctx, editor, patch, none, vec![button(at, true, none)]);
        frame_seen(ctx, editor, patch, none, vec![button(at, false, none)]);
    };
    // La tête de lecture à la troisième seconde : le début s'y pose, la fin
    // reste à la dixième.
    editor.sound_window.as_mut().unwrap().set_center(3.0);
    click(&ctx, &mut editor, &mut patch, "Placer le début");
    let node = patch.node(track).unwrap().clone();
    assert_eq!(node.param("offset"), Some(3.0));
    assert_eq!(node.param("length"), Some(7.0));
    // À la huitième : la fin s'y pose.
    editor.sound_window.as_mut().unwrap().set_center(8.0);
    click(&ctx, &mut editor, &mut patch, "Placer la fin");
    assert_eq!(patch.node(track).unwrap().param("length"), Some(5.0));
    // Avant le fichier : un silence précède le son, d'une mesure au plus.
    editor.sound_window.as_mut().unwrap().set_center(-9.0);
    click(&ctx, &mut editor, &mut patch, "Placer le début");
    let node = patch.node(track).unwrap().clone();
    assert_eq!(node.param("offset"), Some(-2.0));
    assert_eq!(node.param("length"), Some(8.0));
}

#[test]
fn the_workspace_never_paints_over_a_panel_beside_it() {
    // Un panneau à droite qui ne laisse que 400 points au plan de travail :
    // moins que ce que demande la barre d'outils.
    let mut patch = Patch::default_synth();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let mut widest = 0.0f32;
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::SidePanel::right("ear-test-side")
                .exact_width(1200.0)
                .show(ctx, |_| {});
            egui::CentralPanel::default().show(ctx, |ui| {
                editor.show(ui, &mut patch);
            });
        });
        let central = output.shapes.iter().filter(|shape| {
            let bounds = shape.shape.visual_bounding_rect();
            bounds.is_positive() && shape.clip_rect.left() < 380.0
        });
        widest = central.fold(0.0, |widest, shape| {
            let seen = shape
                .shape
                .visual_bounding_rect()
                .intersect(shape.clip_rect);
            widest.max(seen.right())
        });
    }
    assert!(widest > 100.0 && widest <= 401.0, "{widest}");
}

#[test]
fn the_module_documentation_tells_what_a_script_writes_as_text() {
    let soundtrack = describe_modules(Some("soundtrack"));
    assert!(soundtrack.contains("- sample : "), "{soundtrack}");
    assert!(soundtrack.contains("- cues : "), "{soundtrack}");
    let pattern = describe_modules(Some("pattern"));
    assert!(pattern.contains("- program : ") && pattern.contains("- cues : "));
    assert!(!pattern.contains("- sample : "));
    assert!(describe_modules(Some("recorder")).contains("- folder : "));
    assert!(!describe_modules(Some("filter")).contains("- cues : "));
}

/// Dessine quelques images sans rien toucher : les places se posent.
fn settle(ctx: &egui::Context, editor: &mut PatchEditor, patch: &mut Patch) -> Seen {
    for _ in 0..3 {
        frame_seen(ctx, editor, patch, Modifiers::NONE, Vec::new());
    }
    frame_seen(ctx, editor, patch, Modifiers::NONE, Vec::new())
}

/// Tire un câble de `from` à `to`, une image par événement.
fn pull_wire(
    ctx: &egui::Context,
    editor: &mut PatchEditor,
    patch: &mut Patch,
    from: egui::Pos2,
    to: egui::Pos2,
) -> Seen {
    let none = Modifiers::NONE;
    let middle = from + (to - from) * 0.5;
    for event in [
        egui::Event::PointerMoved(from),
        button(from, true, none),
        egui::Event::PointerMoved(middle),
        egui::Event::PointerMoved(to),
        egui::Event::PointerMoved(to),
        button(to, false, none),
    ] {
        frame_seen(ctx, editor, patch, none, vec![event]);
    }
    frame_seen(ctx, editor, patch, none, Vec::new())
}

/// Clic gauche à cet endroit.
fn click(ctx: &egui::Context, editor: &mut PatchEditor, patch: &mut Patch, at: egui::Pos2) {
    let none = Modifiers::NONE;
    for event in [
        egui::Event::PointerMoved(at),
        button(at, true, none),
        button(at, false, none),
    ] {
        frame_seen(ctx, editor, patch, none, vec![event]);
    }
}

/// Haut du cadre d'un module, loin de ses prises.
fn top_of(seen: &Seen, node: NodeId) -> egui::Pos2 {
    let frame = seen.frames[&node];
    egui::pos2(frame.center().x, frame.top() + 6.0)
}

#[test]
fn a_wire_dropped_on_a_group_goes_in_and_plugs_into_the_jack_clicked() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let filter = patch.add_node(ModuleKind::Filter, [600.0, 0.0]);
    let vca = patch.add_node(ModuleKind::Vca, [600.0, 500.0]);
    let mut editor = editor(&patch);
    // Deux groupes l'un dans l'autre, sans aucun câble : ni l'un ni l'autre
    // n'a de prise.
    editor.group(&[filter], &mut patch);
    let nested = patch.nodes().last().unwrap().id;
    editor.group(&[nested, vca], &mut patch);
    let group = patch.nodes().last().unwrap().id;
    assert_eq!(patch.node(group).unwrap().output_count(), 0);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;

    // Le câble du LFO, lâché sur le groupe, l'ouvre.
    let seen = settle(&ctx, &mut editor, &mut patch);
    let out = editor.jacks.pin(lfo, false, 0).unwrap().center();
    pull_wire(&ctx, &mut editor, &mut patch, out, top_of(&seen, group));
    assert_eq!(editor.path(), [group]);
    assert!(patch.cables().is_empty());

    // Échap : le câble est abandonné, et l'on ressort.
    let escape = egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: none,
    };
    frame_seen(&ctx, &mut editor, &mut patch, none, vec![escape]);
    assert_eq!(editor.path(), []);
    assert!(patch.cables().is_empty());

    // De nouveau ; un clic sur le fond l'abandonne aussi.
    let seen = settle(&ctx, &mut editor, &mut patch);
    let out = editor.jacks.pin(lfo, false, 0).unwrap().center();
    pull_wire(&ctx, &mut editor, &mut patch, out, top_of(&seen, group));
    let seen = settle(&ctx, &mut editor, &mut patch);
    let below = seen.frames.values().map(|f| f.bottom()).fold(0.0, f32::max);
    click(
        &ctx,
        &mut editor,
        &mut patch,
        egui::pos2(seen.frames[&vca].center().x, below + 80.0),
    );
    assert_eq!(editor.path(), []);

    // De nouveau ; un clic sur le groupe du dedans y entre, et un clic sur
    // la prise de la fréquence du filtre y branche le câble.
    let seen = settle(&ctx, &mut editor, &mut patch);
    let out = editor.jacks.pin(lfo, false, 0).unwrap().center();
    pull_wire(&ctx, &mut editor, &mut patch, out, top_of(&seen, group));
    let seen = settle(&ctx, &mut editor, &mut patch);
    click(&ctx, &mut editor, &mut patch, top_of(&seen, nested));
    assert_eq!(editor.path(), [group, nested]);
    settle(&ctx, &mut editor, &mut patch);
    let rank = ModuleKind::Filter.input_index("param:cutoff").unwrap();
    let cutoff = editor.jacks.pin(filter, true, rank).unwrap().center();
    click(&ctx, &mut editor, &mut patch, cutoff);
    assert_eq!(editor.path(), []);
    assert_eq!(
        patch.cables(),
        [ear_patch::Cable {
            from: PortRef::new(lfo, "out"),
            to: PortRef::new(group, "in1"),
        }]
    );
    // Chaque groupe traversé montre la prise.
    let inner = patch.subpatch(&[group]).unwrap();
    assert_eq!(inner.connectors()[0].port, PortRef::new(nested, "in1"));
    let innermost = patch.subpatch(&[group, nested]).unwrap();
    assert_eq!(
        innermost.connectors()[0].port,
        PortRef::new(filter, "param:cutoff")
    );
    assert_eq!(patch.validate(), Ok(()));
    // Une seule étape à défaire.
    settle(&ctx, &mut editor, &mut patch);
    editor.undo(&mut patch);
    assert!(patch.cables().is_empty());
    assert!(patch.subpatch(&[group]).unwrap().connectors().is_empty());
}

#[test]
fn a_wire_dropped_in_the_void_of_a_group_can_become_its_connector() {
    let mut patch = Patch::new();
    let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    let mut editor = editor(&patch);
    editor.group(&[filter], &mut patch);
    let group = patch.nodes()[0].id;
    editor.open_subpatch(group, &patch);
    let ctx = egui::Context::default();
    let seen = settle(&ctx, &mut editor, &mut patch);
    let out = editor.jacks.pin(filter, false, 0).unwrap().center();
    let void = egui::pos2(out.x + 300.0, seen.frames[&filter].bottom() + 120.0);
    let seen = pull_wire(&ctx, &mut editor, &mut patch, out, void);
    // Le menu propose d'abord le connecteur, puis les modules.
    let line = |text: &str| {
        let found = seen.texts.iter().find(|(shown, ..)| shown == text);
        found
            .unwrap_or_else(|| panic!("« {text} » absent du menu"))
            .1
    };
    let connector = line("Connecteur groupe");
    assert!(connector.y < line("Brancher sur un nouveau module").y);
    click(
        &ctx,
        &mut editor,
        &mut patch,
        connector + egui::vec2(6.0, 6.0),
    );
    let node = patch.node(group).unwrap();
    assert_eq!(node.output_count(), 1);
    assert_eq!(node.output(0).unwrap().label, "Filtre · Sortie");
    assert!(patch.cables().is_empty());
}

#[test]
fn a_panel_frames_its_modules_behind_them_and_follows_them() {
    let mut patch = Patch::new();
    let a = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let b = patch.add_node(ModuleKind::Lfo, [500.0, 300.0]);
    let apart = patch.add_node(ModuleKind::Lfo, [1200.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let seen = settle(&ctx, &mut editor, &mut patch);

    // Clic droit sur A, sélectionné avec B : « Nouveau panneau ».
    let secondary = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: none,
    };
    let shift = Modifiers::SHIFT;
    for node in [a, b] {
        let at = top_of(&seen, node);
        for event in [
            egui::Event::PointerMoved(at),
            button(at, true, shift),
            button(at, false, shift),
        ] {
            frame_seen(&ctx, &mut editor, &mut patch, shift, vec![event]);
        }
    }
    let at = top_of(&seen, a);
    for event in [
        egui::Event::PointerMoved(at),
        secondary(at, true),
        secondary(at, false),
    ] {
        frame_seen(&ctx, &mut editor, &mut patch, none, vec![event]);
    }
    let menu = settle(&ctx, &mut editor, &mut patch);
    let line = |seen: &Seen, text: &str| {
        let found = seen.texts.iter().find(|(shown, ..)| shown == text);
        found.map(|(_, at, _)| *at + egui::vec2(6.0, 6.0))
    };
    assert!(line(&menu, "Sortir des panneaux").is_none());
    click(
        &ctx,
        &mut editor,
        &mut patch,
        line(&menu, "Nouveau panneau").unwrap(),
    );
    // Une fenêtre demande son nom ; Entrée le crée.
    assert!(patch.panels().is_empty());
    settle(&ctx, &mut editor, &mut patch);
    let typed = vec![egui::Event::Text("Voix".to_owned())];
    frame_seen(&ctx, &mut editor, &mut patch, none, typed);
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: none,
    };
    frame_seen(&ctx, &mut editor, &mut patch, none, vec![enter]);
    assert_eq!(patch.panels().len(), 1);
    assert_eq!(patch.panels()[0].nodes, [a, b]);
    assert_eq!(patch.panels()[0].name, "Voix");

    // Son cadre entoure A et B, pas le troisième, et porte son nom sur le
    // bord haut, à gauche.
    let frame_of = |seen: &Seen| {
        let mut rects = seen.rects.iter();
        let found = rects.find(|(_, fill)| *fill == crate::theme::PANEL_FILL);
        found.expect("un panneau est dessiné").0
    };
    let seen = settle(&ctx, &mut editor, &mut patch);
    let panel = frame_of(&seen);
    assert!(panel.contains_rect(seen.frames[&a]) && panel.contains_rect(seen.frames[&b]));
    assert!(!panel.intersects(seen.frames[&apart]));
    let names: Vec<egui::Pos2> = seen
        .texts
        .iter()
        .filter(|(text, ..)| text == "Voix")
        .map(|(_, at, _)| *at)
        .collect();
    let label = names.iter().find(|at| at.y < panel.top());
    assert!(label.expect("le nom sur le bord haut").x < panel.center().x);
    // Et en grand sur le fond : les deux tiers de la largeur, au milieu.
    let mark = names.iter().find(|at| at.y > panel.top());
    let mark = mark.expect("le nom sur le fond");
    assert!((mark.x - (panel.left() + panel.width() / 6.0)).abs() < 1.0);
    assert!(mark.y < panel.center().y);

    // B s'éloigne : le panneau s'étire dans la même image.
    patch.set_position(b, [500.0, 700.0]).unwrap();
    let seen = settle(&ctx, &mut editor, &mut patch);
    let stretched = frame_of(&seen);
    assert!(stretched.height() > panel.height() + 100.0);
    assert!(stretched.contains_rect(seen.frames[&b]));

    // Dans deux panneaux, puis sorti des deux d'un coup : les panneaux
    // vidés disparaissent sous le menu encore ouvert.
    patch.leave_panels(&[b]);
    patch.add_panel(&[a]);
    assert_eq!(patch.panels().len(), 2);
    let at = top_of(&seen, a);
    for event in [
        egui::Event::PointerMoved(at),
        button(at, true, none),
        button(at, false, none),
        secondary(at, true),
        secondary(at, false),
    ] {
        frame_seen(&ctx, &mut editor, &mut patch, none, vec![event]);
    }
    let menu = settle(&ctx, &mut editor, &mut patch);
    click(
        &ctx,
        &mut editor,
        &mut patch,
        line(&menu, "Sortir des panneaux").unwrap(),
    );
    assert!(patch.panels().is_empty());
    settle(&ctx, &mut editor, &mut patch);
}

#[test]
fn typing_in_the_menu_of_a_dropped_wire_narrows_the_modules() {
    let mut patch = Patch::new();
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let seen = settle(&ctx, &mut editor, &mut patch);
    let out = editor.jacks.pin(lfo, false, 0).unwrap().center();
    let void = egui::pos2(out.x + 300.0, seen.frames[&lfo].bottom() + 120.0);
    pull_wire(&ctx, &mut editor, &mut patch, out, void);
    let shown = |seen: &Seen, text: &str| seen.texts.iter().any(|(shown, ..)| shown == text);
    let key = |key| {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: none,
        }]
    };
    // La liste entière : les familles.
    let menu = settle(&ctx, &mut editor, &mut patch);
    let family = ear_patch::ModuleCategory::Processing.label();
    assert!(shown(&menu, family) && !shown(&menu, "Filtre"));

    // « fil » : les modules de ce nom, sans souci des accents ni de la casse.
    let typed = vec![egui::Event::Text("FIL".to_owned())];
    frame_seen(&ctx, &mut editor, &mut patch, none, typed);
    let menu = settle(&ctx, &mut editor, &mut patch);
    assert!(shown(&menu, "Filtre") && !shown(&menu, family));
    assert!(!shown(&menu, "VCA"));

    // Échap revient à la liste entière, sans fermer le menu.
    frame_seen(&ctx, &mut editor, &mut patch, none, key(egui::Key::Escape));
    let menu = settle(&ctx, &mut editor, &mut patch);
    assert!(shown(&menu, family) && !shown(&menu, "Filtre"));

    // De nouveau, puis Entrée : le premier module trouvé est posé et câblé.
    let typed = vec![egui::Event::Text("filtre".to_owned())];
    frame_seen(&ctx, &mut editor, &mut patch, none, typed);
    settle(&ctx, &mut editor, &mut patch);
    frame_seen(&ctx, &mut editor, &mut patch, none, key(egui::Key::Enter));
    let added = patch.nodes().iter().find(|n| n.id != lfo);
    let added = added.expect("un module est posé");
    assert!(
        crate::viewer::folded(added.kind.label()).contains("filtre"),
        "{}",
        added.kind.label()
    );
    assert_eq!(patch.cables()[0].from, PortRef::new(lfo, "out"));
    assert_eq!(patch.cables()[0].to.node, added.id);

    // Un autre câble : la recherche est repartie de rien, et un seul Échap
    // ferme le menu.
    let seen = settle(&ctx, &mut editor, &mut patch);
    let out = editor.jacks.pin(lfo, false, 0).unwrap().center();
    let void = egui::pos2(out.x + 300.0, seen.frames[&lfo].bottom() + 300.0);
    pull_wire(&ctx, &mut editor, &mut patch, out, void);
    let menu = settle(&ctx, &mut editor, &mut patch);
    assert!(shown(&menu, family));
    frame_seen(&ctx, &mut editor, &mut patch, none, key(egui::Key::Escape));
    let menu = settle(&ctx, &mut editor, &mut patch);
    assert!(!shown(&menu, family));
}

#[test]
fn the_pitch_of_a_module_that_plays_notes_takes_gate_and_velocity_along() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 300.0]);
    let instrument = patch.add_node(ModuleKind::Instrument, [400.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [400.0, 300.0]);
    let mut editor = editor(&patch);
    let pitch = |kind: ModuleKind| kind.input_index("pitch").unwrap();

    // Motif → instrument, par la hauteur : les trois câbles d'un coup.
    let from = out_pin(&editor, pattern, 0);
    let to = in_pin(&editor, instrument, pitch(ModuleKind::Instrument));
    let changes = act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(changes, [Change::Structure]);
    let plugged: Vec<(&str, &str)> = patch
        .cables()
        .iter()
        .map(|c| (c.from.port.as_str(), c.to.port.as_str()))
        .collect();
    assert_eq!(
        plugged,
        [
            ("pitch", "pitch"),
            ("gate", "gate"),
            ("velocity", "velocity")
        ]
    );
    assert_eq!(editor.snarl.wires().count(), 3);
    // Une seule étape à défaire.
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, &mut patch);
    editor.undo(&mut patch);
    assert!(patch.cables().is_empty());

    // Vers un oscillateur, qui n'a que la hauteur : un seul câble.
    let to = in_pin(&editor, osc, pitch(ModuleKind::Oscillator));
    act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(patch.cables().len(), 1);

    // Un clavier les emmène aussi.
    let from = out_pin(&editor, keyboard, 0);
    let to = in_pin(&editor, instrument, pitch(ModuleKind::Instrument));
    act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(patch.cables().len(), 4);
    editor.unplug_pin(&PortRef::new(keyboard, "pitch"), false, &mut patch);
    editor.unplug_pin(&PortRef::new(keyboard, "gate"), false, &mut patch);
    editor.unplug_pin(&PortRef::new(keyboard, "velocity"), false, &mut patch);
    assert_eq!(patch.cables().len(), 1);
    // Le gate d'un motif, tiré seul, ne branche que lui.
    let gate = ModuleKind::Pattern.output_index("gate").unwrap();
    let from = out_pin(&editor, pattern, gate);
    let to = in_pin(
        &editor,
        instrument,
        ModuleKind::Instrument.input_index("gate").unwrap(),
    );
    act(&mut editor, &mut patch, |v, s| v.connect(&from, &to, s));
    assert_eq!(patch.cables().len(), 2);
}

#[test]
fn deleting_from_the_menu_takes_the_whole_selection() {
    let mut patch = Patch::new();
    let nodes: Vec<NodeId> = (0..4u8)
        .map(|i| patch.add_node(ModuleKind::Lfo, [400.0 * f32::from(i), 0.0]))
        .collect();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let shift = Modifiers::SHIFT;
    let seen = settle(&ctx, &mut editor, &mut patch);
    // Trois modules sélectionnés, clic droit sur l'un d'eux.
    for &node in &nodes[..3] {
        let at = top_of(&seen, node);
        for event in [
            egui::Event::PointerMoved(at),
            button(at, true, shift),
            button(at, false, shift),
        ] {
            frame_seen(&ctx, &mut editor, &mut patch, shift, vec![event]);
        }
    }
    let secondary = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: none,
    };
    let right_click = |editor: &mut PatchEditor, patch: &mut Patch, at| {
        for event in [
            egui::Event::PointerMoved(at),
            secondary(at, true),
            secondary(at, false),
        ] {
            frame_seen(&ctx, editor, patch, none, vec![event]);
        }
        settle(&ctx, editor, patch)
    };
    let line = |seen: &Seen, text: &str| {
        let found = seen.texts.iter().find(|(shown, ..)| shown == text);
        found.map(|(_, at, _)| *at + egui::vec2(6.0, 6.0))
    };
    let menu = right_click(&mut editor, &mut patch, top_of(&seen, nodes[1]));
    let delete = line(&menu, "Supprimer (3 modules)").expect("le menu les compte");
    click(&ctx, &mut editor, &mut patch, delete);
    let left: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
    assert_eq!(left, [nodes[3]]);
    assert_eq!(editor.snarl.node_ids().count(), 1);

    // D'un seul geste : une seule étape à défaire.
    settle(&ctx, &mut editor, &mut patch);
    editor.undo(&mut patch);
    assert_eq!(patch.nodes().len(), 4);

    // Sur un module hors de la sélection, lui seul part.
    let seen = settle(&ctx, &mut editor, &mut patch);
    let at = top_of(&seen, nodes[0]);
    for event in [
        egui::Event::PointerMoved(at),
        button(at, true, none),
        button(at, false, none),
    ] {
        frame_seen(&ctx, &mut editor, &mut patch, none, vec![event]);
    }
    let menu = right_click(&mut editor, &mut patch, top_of(&seen, nodes[3]));
    click(
        &ctx,
        &mut editor,
        &mut patch,
        line(&menu, "Supprimer").unwrap(),
    );
    let left: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
    assert_eq!(left, nodes[..3]);
}

#[test]
fn the_notes_of_a_motif_are_dragged_in_an_editor_opened_from_its_text() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, "c3 e3".to_owned()).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    for _ in 0..5 {
        frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let frame = seen.frames[&pattern];
    let dark = ctx.style().visuals.extreme_bg_color;
    let field = seen
        .rects
        .iter()
        .filter(|(rect, fill)| *fill == dark && frame.contains(rect.min))
        .map(|(rect, _)| *rect)
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("le champ est dessiné");
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: none,
    };
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: none,
    };
    let mut step = |patch: &mut Patch, event| {
        frame_seen(&ctx, &mut editor, patch, none, vec![event]);
    };
    // Un clic dans le texte, puis Tab : les notes, dans leur fenêtre.
    let inside = field.left_top() + egui::vec2(12.0, 8.0);
    step(&mut patch, egui::Event::PointerMoved(inside));
    step(&mut patch, button(inside, true));
    step(&mut patch, button(inside, false));
    assert!(typing(&ctx), "le texte a le clavier");
    step(&mut patch, key(Key::Tab));
    step(&mut patch, egui::Event::PointerMoved(inside));
    step(&mut patch, egui::Event::PointerMoved(inside));
    assert!(crate::motif::has_keyboard(&ctx), "l'éditeur a le clavier");
    assert!(!typing(&ctx));
    let grid = ctx
        .memory(|memory| memory.focused())
        .and_then(|id| ctx.read_response(id))
        .expect("la grille est dessinée")
        .rect;
    // Quatre temps en largeur, toutes les notes MIDI en hauteur.
    let (beat, cell) = (grid.width() / 4.0, grid.height() / 128.0);
    let at = |beat_at: f32, note: u8| {
        let y = grid.top() + (127.5 - f32::from(note)) * cell;
        egui::pos2(grid.left() + beat_at * beat, y)
    };
    let mut drag = |patch: &mut Patch, from: egui::Pos2, by: egui::Vec2| {
        step(patch, egui::Event::PointerMoved(from));
        step(patch, button(from, true));
        for part in 1..=4 {
            step(
                patch,
                egui::Event::PointerMoved(from + by * (part as f32 / 4.0)),
            );
        }
        step(patch, button(from + by, false));
        step(patch, egui::Event::PointerMoved(from + by));
    };
    // Vers le haut : la hauteur, deux demi-tons plus haut.
    drag(&mut patch, at(0.5, 48), egui::vec2(0.0, -2.0 * cell));
    assert_eq!(patch.node(pattern).unwrap().program(), "d3 e3");
    // Vers la gauche : la durée, la moitié de son pas ; rien d'autre ne
    // bouge.
    drag(&mut patch, at(3.0, 52), egui::vec2(-beat, 0.0));
    assert_eq!(patch.node(pattern).unwrap().program(), "d3 e3:d0.5");
    // Ailleurs que sur une note, rien ne s'écrit.
    drag(&mut patch, at(1.0, 55), egui::vec2(0.0, -3.0 * cell));
    assert_eq!(patch.node(pattern).unwrap().program(), "d3 e3:d0.5");
    // Tab rend le clavier au texte, resté visible ; la fenêtre reste là.
    step(&mut patch, key(Key::Tab));
    step(&mut patch, egui::Event::PointerMoved(inside));
    step(&mut patch, egui::Event::PointerMoved(inside));
    assert!(!crate::motif::has_keyboard(&ctx));
    assert!(typing(&ctx), "le texte a repris le clavier");
    assert_eq!(patch.node(pattern).unwrap().program(), "d3 e3:d0.5");
    // Tab de nouveau : le clavier retourne aux notes ; Échap les ferme.
    step(&mut patch, key(Key::Tab));
    step(&mut patch, egui::Event::PointerMoved(inside));
    step(&mut patch, egui::Event::PointerMoved(inside));
    assert!(crate::motif::has_keyboard(&ctx));
    step(&mut patch, key(Key::Escape));
    step(&mut patch, egui::Event::PointerMoved(inside));
    step(&mut patch, egui::Event::PointerMoved(inside));
    assert!(typing(&ctx), "fermée, la fenêtre rend le clavier au texte");
    step(&mut patch, egui::Event::PointerMoved(inside));
    assert!(!crate::motif::has_keyboard(&ctx));
}

#[test]
fn several_notes_share_the_bottom_third_zoom_and_close_from_the_last_touched() {
    let mut patch = Patch::new();
    let first = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let second = patch.add_node(ModuleKind::Pattern, [800.0, 0.0]);
    patch.set_program(first, "c3 e3".to_owned()).unwrap();
    patch.set_program(second, "g3 <a3 b3>".to_owned()).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    for _ in 0..5 {
        frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let dark = ctx.style().visuals.extreme_bg_color;
    let inside = |node: NodeId| {
        let frame = seen.frames[&node];
        let field = seen
            .rects
            .iter()
            .filter(|(rect, fill)| *fill == dark && frame.contains(rect.min))
            .filter(|(rect, _)| rect.width() > 100.0 && rect.height() > 20.0)
            .map(|(rect, _)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .expect("le champ est dessiné");
        field.left_top() + egui::vec2(12.0, 8.0)
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: none,
    };
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: none,
    };
    let mut step = |patch: &mut Patch, modifiers, event| {
        frame_seen(&ctx, &mut editor, patch, modifiers, vec![event])
    };
    let grid = || {
        let focused = ctx.memory(|memory| memory.focused());
        focused.and_then(|id| ctx.read_response(id)).unwrap().rect
    };
    let zone = crate::dock::zone(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(2400.0, 1600.0),
    ));
    assert!(zone.height() < 1600.0 / 3.0, "le tiers bas de l'écran");
    let mut open = |patch: &mut Patch, at: egui::Pos2| {
        step(patch, none, egui::Event::PointerMoved(at));
        step(patch, none, button(at, true));
        step(patch, none, button(at, false));
        step(patch, none, key(Key::Tab));
        for _ in 0..3 {
            step(patch, none, egui::Event::PointerMoved(at));
        }
        assert!(crate::motif::has_keyboard(&ctx), "les notes ont le clavier");
    };
    open(&mut patch, inside(first));
    let alone = grid();
    open(&mut patch, inside(second));
    let right = grid();
    // La seconde colonne est à droite de la première, sans la recouvrir.
    assert!(right.left() > zone.center().x, "{right:?}");
    assert!(alone.left() < zone.center().x, "{alone:?}");
    // Le zoom : pincer étire le temps, avec ⌥ les hauteurs.
    let over = egui::pos2(right.left() + 100.0, zone.center().y);
    step(&mut patch, none, egui::Event::PointerMoved(over));
    step(&mut patch, none, egui::Event::Zoom(2.0));
    step(&mut patch, none, egui::Event::PointerMoved(over));
    let stretched = grid();
    assert!(stretched.width() > right.width() * 1.5, "{stretched:?}");
    assert!((stretched.height() - right.height()).abs() < 1.0);
    step(&mut patch, Modifiers::ALT, egui::Event::Zoom(2.0));
    step(&mut patch, none, egui::Event::PointerMoved(over));
    let taller = grid();
    assert!(taller.height() > stretched.height() * 1.5, "{taller:?}");
    assert!((taller.width() - stretched.width()).abs() < 1.0);
    // Un script rejoué (ear_set_patch) laisse les notes ouvertes.
    let script = ear_patch::to_script(&patch);
    editor.apply_script(&script, &mut patch).unwrap();
    let mut step = |patch: &mut Patch, modifiers, event| {
        frame_seen(&ctx, &mut editor, patch, modifiers, vec![event])
    };
    step(&mut patch, none, egui::Event::PointerMoved(over));
    step(&mut patch, none, egui::Event::PointerMoved(over));
    assert!(
        (grid().width() - taller.width()).abs() < 1.0,
        "restées ouvertes"
    );
    // La première touchée en dernier : Échap la ferme, puis l'autre.
    let there = egui::pos2(zone.left() + 200.0, zone.center().y);
    step(&mut patch, none, egui::Event::PointerMoved(there));
    step(&mut patch, none, button(there, true));
    step(&mut patch, none, button(there, false));
    step(&mut patch, none, key(Key::Escape));
    for _ in 0..3 {
        step(&mut patch, none, egui::Event::PointerMoved(there));
    }
    assert!(
        crate::motif::has_keyboard(&ctx),
        "l'autre reprend le clavier"
    );
    // Seule, elle occupe toute la largeur.
    assert!(grid().left() < zone.center().x);
    step(&mut patch, none, key(Key::Escape));
    for _ in 0..3 {
        step(&mut patch, none, egui::Event::PointerMoved(there));
    }
    assert!(!crate::motif::has_keyboard(&ctx), "plus de notes ouvertes");
}

#[test]
fn the_notes_of_a_phrase_are_dragged_from_a_motif_and_from_their_module() {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let phrases = patch.add_node(ModuleKind::Phrases, [600.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [1100.0, 0.0]);
    patch
        .set_program(pattern, "c3 $theme+12".to_owned())
        .unwrap();
    patch
        .set_program(phrases, "theme: c4 e4".to_owned())
        .unwrap();
    patch
        .connect(PortRef::new(pattern, "pitch"), PortRef::new(osc, "pitch"))
        .unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    for _ in 0..5 {
        frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    let seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    let dark = ctx.style().visuals.extreme_bg_color;
    // Un point dans le champ de texte de chaque module : le plus haut de
    // ses fonds sombres, l'aperçu d'une phrase étant dessous.
    let inside = |node: NodeId| {
        let frame = seen.frames[&node];
        let field = seen
            .rects
            .iter()
            .filter(|(rect, fill)| *fill == dark && frame.contains(rect.min))
            .filter(|(rect, _)| rect.width() > 100.0 && rect.height() > 20.0)
            .map(|(rect, _)| *rect)
            .min_by(|a, b| a.top().total_cmp(&b.top()))
            .expect("le champ est dessiné");
        field.left_top() + egui::vec2(12.0, 8.0)
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: none,
    };
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: none,
    };
    let mut step =
        |patch: &mut Patch, event| frame_seen(&ctx, &mut editor, patch, none, vec![event]).changes;
    // Ouvre la fenêtre des notes du module dont le champ est à `at`, et
    // rend sa grille.
    let open = |step: &mut dyn FnMut(&mut Patch, egui::Event) -> Vec<Change>,
                patch: &mut Patch,
                at: egui::Pos2| {
        step(patch, egui::Event::PointerMoved(at));
        step(patch, button(at, true));
        step(patch, button(at, false));
        step(patch, key(Key::Tab));
        step(patch, egui::Event::PointerMoved(at));
        step(patch, egui::Event::PointerMoved(at));
        assert!(crate::motif::has_keyboard(&ctx), "la fenêtre a le clavier");
        let focused = ctx.memory(|memory| memory.focused());
        focused.and_then(|id| ctx.read_response(id)).unwrap().rect
    };
    // Glisse de `from`, de `by`, et rend tout ce que l'éditeur a changé.
    let drag = |step: &mut dyn FnMut(&mut Patch, egui::Event) -> Vec<Change>,
                patch: &mut Patch,
                from: egui::Pos2,
                by: egui::Vec2| {
        let mut changes = step(patch, egui::Event::PointerMoved(from));
        changes.extend(step(patch, button(from, true)));
        for part in 1..=4 {
            let at = from + by * (part as f32 / 4.0);
            changes.extend(step(patch, egui::Event::PointerMoved(at)));
        }
        changes.extend(step(patch, button(from + by, false)));
        changes.extend(step(patch, egui::Event::PointerMoved(from + by)));
        changes
    };
    let at = |grid: egui::Rect, beat: f32, note: u8| {
        let cell = grid.height() / 128.0;
        let y = grid.top() + (127.5 - f32::from(note)) * cell;
        egui::pos2(grid.left() + beat * grid.width() / 4.0, y)
    };
    let program = |patch: &Patch, node| patch.node(node).unwrap().program().to_owned();

    // Dans le motif, la phrase joue une octave plus haut. Glisser sa
    // première note de deux demi-tons la réécrit dans le module « Phrases »,
    // sans la transposition, et le motif la fait entendre.
    let grid = open(&mut step, &mut patch, inside(pattern));
    let cell = grid.height() / 128.0;
    let up = egui::vec2(0.0, -2.0 * cell);
    let changes = drag(&mut step, &mut patch, at(grid, 2.5, 72), up);
    assert_eq!(program(&patch, phrases), "theme: d4 e4");
    assert_eq!(program(&patch, pattern), "c3 $theme+12");
    let heard = Change::Sound {
        node: pattern,
        note: 74,
    };
    assert!(changes.contains(&heard), "{changes:?}");
    // Sa durée s'y écrit aussi : la moitié de son pas, d'un temps.
    let beat = grid.width() / 4.0;
    let shorter = egui::vec2(-beat / 2.0, 0.0);
    drag(&mut step, &mut patch, at(grid, 3.5, 76), shorter);
    assert_eq!(program(&patch, phrases), "theme: d4 e4:d0.5");
    step(&mut patch, key(Key::Escape));

    // Depuis le module « Phrases », la phrase se montre seule. Une note
    // déplacée s'entend par le motif câblé qui l'appelle, comme il la joue.
    let grid = open(&mut step, &mut patch, inside(phrases));
    let down = egui::vec2(0.0, cell);
    let changes = drag(&mut step, &mut patch, at(grid, 1.0, 62), down);
    assert_eq!(program(&patch, phrases), "theme: c#4 e4:d0.5");
    let heard = Change::Sound {
        node: pattern,
        note: 73,
    };
    assert!(changes.contains(&heard), "{changes:?}");
}

/// Clic, puis glisser de `from` à `to`, et relâche.
fn slide(
    ctx: &egui::Context,
    editor: &mut PatchEditor,
    patch: &mut Patch,
    from: egui::Pos2,
    to: egui::Pos2,
) -> Seen {
    let none = Modifiers::NONE;
    let down = vec![egui::Event::PointerMoved(from), button(from, true, none)];
    frame_seen(ctx, editor, patch, none, down);
    let half = from + (to - from) * 0.5;
    frame_seen(
        ctx,
        editor,
        patch,
        none,
        vec![egui::Event::PointerMoved(half)],
    );
    frame_seen(
        ctx,
        editor,
        patch,
        none,
        vec![egui::Event::PointerMoved(to)],
    );
    frame_seen(ctx, editor, patch, none, vec![button(to, false, none)]);
    // Le temps que ce clic ne compte pas avec le suivant.
    for _ in 0..60 {
        frame_seen(ctx, editor, patch, none, Vec::new());
    }
    frame_seen(ctx, editor, patch, none, Vec::new())
}

#[test]
fn an_image_stretches_without_distortion_and_stays_behind_everything() {
    let file = std::env::temp_dir().join(format!("ear-ui-image-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(200, 100, image::Rgba([200, 40, 40, 255]))
        .save(&file)
        .unwrap();
    let mut patch = Patch::new();
    // Le module posé d'abord, l'image ensuite et par-dessus : elle passe
    // pourtant dessous.
    let lfo = patch.add_node(ModuleKind::Lfo, [300.0, 200.0]);
    let image = patch.add_node(ModuleKind::Image, [0.0, 0.0]);
    patch
        .set_image(image, Some(file.to_string_lossy().into_owned()))
        .unwrap();
    patch.set_program_size(image, Some([800.0, 400.0])).unwrap();
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..3 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    assert_eq!(
        patch.node(image).unwrap().program_size,
        Some([800.0, 400.0])
    );
    // Ce qu'on saisit de l'image : sa barre seule, pas son dessin.
    let bar = seen.frames[&image];
    let module = seen.frames[&lfo];
    assert!(bar.height() < 60.0, "{bar:?}");
    assert!(bar.contains_rect(egui::Rect::from_min_size(bar.min, egui::vec2(100.0, 20.0))));

    // Glisser le dessin de l'image la laisse en place : c'est le fond.
    let body = bar.left_bottom() + egui::vec2(60.0, 60.0);
    assert!(!module.contains(body));
    let before = patch.node(image).unwrap().position;
    seen = slide(
        &ctx,
        &mut editor,
        &mut patch,
        body,
        body + egui::vec2(40.0, 30.0),
    );
    assert_eq!(patch.node(image).unwrap().position, before);
    assert!(
        seen.frames[&image].min.distance(bar.min) > 20.0,
        "la vue a suivi"
    );

    // Le module posé sur l'image reçoit ses clics.
    let module = seen.frames[&lfo];
    let grabbed = module.center_top() + egui::vec2(0.0, 6.0);
    let before = patch.node(lfo).unwrap().position;
    seen = slide(
        &ctx,
        &mut editor,
        &mut patch,
        grabbed,
        grabbed + egui::vec2(30.0, 0.0),
    );
    assert!(patch.node(lfo).unwrap().position[0] > before[0]);
    assert_eq!(seen.selected, [lfo]);

    // Par sa barre, l'image se déplace.
    let bar = seen.frames[&image];
    let held = bar.left_top() + egui::vec2(bar.width() * 0.75, 4.0);
    let before = patch.node(image).unwrap().position;
    seen = slide(
        &ctx,
        &mut editor,
        &mut patch,
        held,
        held + egui::vec2(0.0, 30.0),
    );
    assert!(patch.node(image).unwrap().position[1] > before[1]);
    assert_eq!(seen.selected, [image]);

    // Un clic droit sur son dessin ouvre le menu du fond, pour y poser un
    // module, et non le sien.
    let over = editor.jacks.pictures[&image].left_bottom() + egui::vec2(60.0, -60.0);
    for pressed in [true, false] {
        let event = egui::Event::PointerButton {
            pos: over,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: none,
        };
        let events = vec![egui::Event::PointerMoved(over), event];
        frame_seen(&ctx, &mut editor, &mut patch, none, events);
    }
    let menu = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    assert!(
        menu.texts
            .iter()
            .any(|(said, ..)| said == "Ajouter un module")
    );
    // Un clic à côté le referme.
    let away = egui::pos2(2300.0, 1500.0);
    for pressed in [true, false] {
        let events = vec![egui::Event::PointerMoved(away), button(away, pressed, none)];
        frame_seen(&ctx, &mut editor, &mut patch, none, events);
    }
    for _ in 0..60 {
        frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }

    // Sa poignée l'étire, dans ses proportions.
    let shown = editor.jacks.pictures[&image];
    assert!(
        (shown.width() / shown.height() - 2.0).abs() < 0.01,
        "{shown:?}"
    );
    let grip = shown.max - egui::vec2(4.0, 4.0);
    slide(
        &ctx,
        &mut editor,
        &mut patch,
        grip,
        grip + egui::vec2(200.0, 0.0),
    );
    let [width, height] = patch.node(image).unwrap().program_size.unwrap();
    assert!(width > 900.0, "{width}");
    assert!((height - width / 2.0).abs() < 0.01, "{width} x {height}");
    let _ = std::fs::remove_file(file);
}

#[test]
fn annotations_have_no_jack_and_their_text_is_typed_on_the_module() {
    let mut patch = Patch::new();
    let text = patch.add_node(ModuleKind::Text, [0.0, 0.0]);
    let mut editor = editor(&patch);
    let ctx = egui::Context::default();
    let none = Modifiers::NONE;
    let mut seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    for _ in 0..3 {
        seen = frame_seen(&ctx, &mut editor, &mut patch, none, Vec::new());
    }
    assert!(editor.jacks.speaker(text).is_none());
    let (_, at, _) = seen
        .texts
        .iter()
        .find(|(said, ..)| said == "Commentaire…")
        .unwrap();
    let at = *at + egui::vec2(4.0, 4.0);
    for pressed in [true, false] {
        let events = vec![egui::Event::PointerMoved(at), button(at, pressed, none)];
        frame_seen(&ctx, &mut editor, &mut patch, none, events);
    }
    let typed = vec![egui::Event::Text("Partie A".to_owned())];
    frame_seen(&ctx, &mut editor, &mut patch, none, typed);
    assert_eq!(patch.node(text).unwrap().comment(), "Partie A");
}

/// « Version autonome » : les fichiers rejoignent le dossier du patch, les
/// liens deviennent relatifs, et « Annuler » continue de les trouver.
#[test]
fn an_autonomous_version_moves_the_editor_beside_its_files() {
    let root = std::env::temp_dir().join(format!("ear-autonome-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("boucles")).unwrap();
    let sound = root.join("boucles/pluie.wav");
    std::fs::write(&sound, "son").unwrap();
    let link = sound.to_string_lossy().into_owned();

    let mut patch = Patch::new();
    let node = patch.add_node(ModuleKind::Sampler, [0.0, 0.0]);
    patch.set_sample(node, Some(link.clone())).unwrap();
    let mut editor = PatchEditor::new(&patch, root.join("Presets"));
    let original = root.join("morceau.ear");
    editor.write_project(original.clone(), &patch);
    let saved = std::fs::read_to_string(&original).unwrap();

    let changes = editor.make_autonomous(&root.join("envoi"), &mut patch);
    assert_eq!(changes, [Change::Structure]);
    let folder = root.join("envoi");
    assert_eq!(
        editor.project_file(),
        Some(folder.join("envoi.ear").as_path())
    );
    assert_eq!(editor.links().project.as_deref(), Some(folder.as_path()));
    assert_eq!(
        patch.node(node).unwrap().sample.as_deref(),
        Some("sounds/pluie.wav")
    );
    assert!(!editor.is_modified(&patch));
    assert!(folder.join("sounds/pluie.wav").is_file());
    // Rien d'autre ne change.
    assert_eq!(std::fs::read_to_string(&original).unwrap(), saved);

    // Enregistré sous un autre nom, il reste autonome.
    let changes = editor.save_as(root.join("autre.ear"), &mut patch);
    assert_eq!(changes, [Change::Structure]);
    assert!(root.join("autre/sounds/pluie.wav").is_file());
    assert_eq!(
        patch.node(node).unwrap().sample.as_deref(),
        Some("sounds/pluie.wav")
    );

    // Un nouveau projet n'a plus de dossier : ce qu'on annule reste trouvé.
    editor.new_project(&mut patch);
    assert_eq!(editor.links().project, None);
    let before = editor.history.undo().unwrap().clone();
    let link = before.node(node).unwrap().sample.clone().unwrap();
    assert!(editor.links().resolve(&link).is_file(), "{link}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_archive_name_keeps_its_other_dots() {
    let named = |name: &str| crate::zip_name(name.into()).to_string_lossy().into_owned();
    assert_eq!(named("morceau v1.2"), "morceau v1.2.zip");
    assert_eq!(named("morceau.ZIP"), "morceau.ZIP");
}
