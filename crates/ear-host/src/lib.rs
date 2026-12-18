//! Liaison entre l'éditeur et le moteur, commune au plugin et à
//! l'application autonome : les modifications faites dans l'éditeur partent
//! vers le moteur, les mesures du moteur reviennent vers l'éditeur.

mod recorder;

use std::collections::{HashMap, HashSet};

use ear_engine::{EngineHandle, MeterLayout, flat_id_at, meter_layout};
use ear_patch::{ModuleKind, NodeId, Patch};
use ear_ui::{Change, PatchEditor};

pub use recorder::{Recorders, default_folder};

/// Répercute sur le moteur les modifications faites dans l'éditeur.
///
/// `resync` passe à `true` quand un envoi échoue (moteur à l'arrêt, file
/// pleine) : le patch entier sera renvoyé à l'appel suivant.
pub fn forward_changes(
    handle: &mut EngineHandle,
    patch: &Patch,
    changes: &[Change],
    resync: &mut bool,
) {
    // Les notes du clavier à l'écran rejoignent celles du clavier MIDI.
    for change in changes {
        let _ = match *change {
            Change::NoteOn(note, velocity) => handle.note_on_with(note, velocity),
            Change::NoteOff(note) => handle.note_off(note),
            Change::AllNotesOff => handle.all_notes_off(),
            Change::Seek(beats) => handle.seek(beats),
            _ => Ok(()),
        };
    }
    if *resync || changes.contains(&Change::Structure) {
        // Le patch compilé contient aussi les réglages : inutile de les
        // envoyer un par un.
        *resync = handle.is_full() || handle.set_patch(patch).is_err();
    } else {
        for change in changes {
            if let Change::Param { node, param, value } = *change
                && handle.set_param(node, param, value).is_err()
            {
                *resync = true;
            }
        }
    }
    handle.collect_garbage();
}

/// Lit les mesures du moteur pour le niveau que l'éditeur affiche : le
/// niveau de chaque sortie, la trace de chaque oscilloscope, la position
/// de chaque motif et de chaque courbe, la valeur des réglages pilotés par un
/// câble et les touches tenues.
pub fn read_meters(handle: &EngineHandle, patch: &Patch, editor: &mut PatchEditor) {
    let (Ok(layout), Some(level)) = (meter_layout(patch), patch.subpatch(editor.path())) else {
        return;
    };
    let meters = handle.meters();
    editor.set_held_notes(meters.notes());
    editor.set_sounding_notes(meters.sounding());
    editor.set_playhead(meters.beats());
    let reading = meters
        .program_segment()
        .map(|segment| (meters.tempo(), segment));
    editor.set_program_reading(reading);
    let mut levels = HashMap::new();
    let mut scopes = HashMap::new();
    let mut patterns = HashMap::new();
    let mut curves = HashMap::new();
    let mut driven = HashMap::new();
    let mut shut = HashSet::new();
    for node in level.nodes() {
        let id = flat_id_at(editor.path(), node.id);
        for output in 0..node.kind.outputs().len() {
            if let Some(slot) = layout.level_slot(id, output) {
                levels.insert((node.id, output), meters.level(slot));
            }
        }
        if layout
            .mute_slot(id)
            .is_some_and(|slot| meters.is_shut(slot))
        {
            shut.insert(node.id);
        }
        if let Some(slot) = layout.scope_slot(id) {
            scopes.insert(node.id, meters.scope(slot));
        }
        if let Some(position) = layout
            .pattern_slot(id)
            .and_then(|slot| meters.pattern_position(slot))
        {
            patterns.insert(node.id, position);
        }
        if let Some(segment) = layout
            .curve_slot(id)
            .and_then(|slot| meters.curve_segment(slot))
        {
            curves.insert(node.id, segment);
        }
        for param in 0..node.kind.params().len() {
            if let Some(value) = layout
                .param_slot(id, param)
                .and_then(|slot| meters.param_value(slot))
            {
                driven.insert((node.id, param), value);
            }
        }
    }
    editor.set_meters(levels, scopes);
    editor.set_pattern_positions(patterns);
    editor.set_curve_segments(curves);
    editor.set_driven_params(driven);
    editor.set_shut(shut);
    let mut heard = HashMap::new();
    collect_heard(handle, &layout, patch, &mut Vec::new(), &mut heard);
    editor.set_heard(heard);
}

/// Note entendue par chaque transcripteur de `level` et de ses groupes,
/// atteint par `path`.
fn collect_heard(
    handle: &EngineHandle,
    layout: &MeterLayout,
    level: &Patch,
    path: &mut Vec<NodeId>,
    heard: &mut HashMap<(Vec<NodeId>, NodeId), u8>,
) {
    for node in level.nodes() {
        if node.kind == ModuleKind::Transcriber
            && let Some(note) = layout
                .heard_slot(flat_id_at(path, node.id))
                .and_then(|slot| handle.meters().heard(slot))
        {
            heard.insert((path.clone(), node.id), note);
        }
        if let Some(inner) = node.inner() {
            path.push(node.id);
            collect_heard(handle, layout, inner, path, heard);
            path.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use ear_engine::{compile, engine};
    use ear_patch::{ModuleKind, PortRef};

    use super::*;

    #[test]
    fn editor_changes_reach_the_engine_even_after_a_full_queue() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
            .unwrap();
        let (mut handle, mut engine) = engine(48_000.0);
        engine.note_on(60);
        let mut block = [0.0f32; 512];
        let mut resync = false;

        // Le moteur est à l'arrêt : la file se remplit de réglages.
        let tweak = Change::Param {
            node: out,
            param: 0,
            value: 0.5,
        };
        for _ in 0..2_000 {
            forward_changes(&mut handle, &patch, &[tweak], &mut resync);
        }
        assert!(resync, "des messages ont été perdus");
        forward_changes(&mut handle, &patch, &[Change::Structure], &mut resync);
        assert!(resync, "le patch n'a pas pu partir non plus");

        // Le moteur redémarre et vide sa file ; l'image suivante renvoie le
        // patch entier, sans nouvelle modification.
        engine.process(&mut block);
        assert!(block.iter().all(|&x| x == 0.0), "aucun graphe encore");
        forward_changes(&mut handle, &patch, &[], &mut resync);
        assert!(!resync);
        engine.process(&mut block);
        engine.process(&mut block);
        assert!(block.iter().any(|&x| x != 0.0));
    }

    #[test]
    fn on_screen_keys_play_through_the_engine() {
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&Patch::default_synth()).unwrap());
        let mut block = [0.0f32; 512];
        let mut resync = false;
        engine.process(&mut block);
        assert!(block.iter().all(|&x| x == 0.0), "silence au repos");

        let patch = Patch::default_synth();
        forward_changes(&mut handle, &patch, &[Change::NoteOn(60, 1.0)], &mut resync);
        engine.process(&mut block);
        assert!(block.iter().any(|&x| x != 0.0), "la touche sonne");

        forward_changes(&mut handle, &patch, &[Change::NoteOff(60)], &mut resync);
        for _ in 0..200 {
            engine.process(&mut block);
        }
        assert!(block.iter().all(|&x| x == 0.0), "la note s'éteint");
        assert!(!resync);
    }

    #[test]
    fn the_editor_receives_the_meters_of_the_level_it_shows() {
        let mut patch = Patch::default_synth();
        let osc = patch.nodes()[0].id;
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        let mut block = [0.0f32; 512];
        engine.process(&mut block);
        let dir = std::env::temp_dir().join("ear-host-meters");
        let mut editor = PatchEditor::new(&patch, dir);
        // Rien ne plante quand le patch et le graphe du moteur diffèrent.
        let group = patch.group(&[osc]).unwrap();
        read_meters(&handle, &patch, &mut editor);

        engine.install(compile(&patch).unwrap());
        engine.process(&mut block);
        editor.open_subpatch(group, &patch);
        read_meters(&handle, &patch, &mut editor);
    }
}
