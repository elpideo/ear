//! Liaison entre l'éditeur et le moteur, commune au plugin et à
//! l'application autonome : les modifications faites dans l'éditeur partent
//! vers le moteur, les mesures du moteur reviennent vers l'éditeur.

mod encode;
mod recorder;

use std::collections::{HashMap, HashSet};

use ear_engine::{EngineHandle, MeterLayout, flat_id_at, meter_layout};
use ear_patch::{Links, ModuleKind, NodeId, Patch};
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
            Change::Sound { node, note } => handle.sound_note(node, note),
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

/// Écoute d'une phrase seule : un second moteur, mêlé à la sortie, joue le
/// petit patch que l'éditeur prépare (voir [`PatchEditor::audition`]) sans
/// toucher à celui du morceau, ni à sa lecture.
pub struct Auditioner {
    handle: EngineHandle,
    /// Numéro de l'écoute en cours.
    run: Option<u64>,
    /// Position lue au lancement de l'écoute, celle de la précédente : tant
    /// que le moteur n'est pas revenu en deçà, il n'a pas encore relancé.
    stale: Option<f64>,
}

impl Auditioner {
    /// `handle` : la télécommande du moteur qui joue l'écoute.
    pub fn new(mut handle: EngineHandle) -> Self {
        // Une phrase est courte : ses premières notes ne doivent pas
        // attendre leurs échantillons.
        handle.wait_for_instruments();
        Self {
            handle,
            run: None,
            stale: None,
        }
    }

    /// Dit d'où partent les liens de fichiers des patchs à écouter.
    pub fn set_links(&mut self, links: &Links) {
        self.handle.set_links(links);
    }

    /// Suit ce que demande l'éditeur : lance l'écoute, la met à jour quand
    /// la phrase ou l'instrument change, l'arrête ; et lui donne sa
    /// position.
    pub fn follow(&mut self, editor: &mut PatchEditor, changes: &[Change]) {
        let Some((patch, run)) = editor.audition() else {
            if self.run.take().is_some() {
                let _ = self.handle.set_playback(false, 120.0);
            }
            self.handle.collect_garbage();
            return;
        };
        let fresh = self.run != Some(run);
        if fresh || changes.contains(&Change::Audition) {
            let tempo = f64::from(patch.tempo());
            let mut sent = self.handle.set_patch(patch).is_ok();
            if fresh {
                self.stale = self.handle.meters().beats();
                sent &= self.handle.seek(0.0).is_ok();
            }
            sent &= self.handle.set_playback(true, tempo).is_ok();
            if !sent {
                // Moteur à l'arrêt, ou file pleine : pas d'écoute.
                let _ = self.handle.set_playback(false, tempo);
                self.run = None;
                editor.stop_audition();
                return;
            }
            self.run = Some(run);
        }
        let beats = self.handle.meters().beats();
        // Encore la position de l'écoute d'avant : celle-ci n'est pas partie.
        if self
            .stale
            .is_some_and(|stale| beats.is_some_and(|beats| beats >= stale))
        {
            editor.set_audition_playhead(None);
        } else {
            self.stale = None;
            editor.set_audition_playhead(beats);
        }
        self.handle.collect_garbage();
    }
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
    let mut playheads = HashMap::new();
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
        if let Some(slot) = layout.playhead_slot(id) {
            playheads.insert(node.id, meters.playhead(slot));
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
    editor.set_playheads(playheads);
    editor.set_driven_params(driven);
    editor.set_shut(shut);
    let mut heard = HashMap::new();
    let mut clocks = HashMap::new();
    collect_heard(
        handle,
        &layout,
        patch,
        &mut Vec::new(),
        &mut heard,
        &mut clocks,
    );
    editor.set_heard(heard);
    editor.set_heard_positions(clocks);
}

/// Note entendue par chaque transcripteur de `level` et de ses groupes,
/// atteint par `path`, et position de son horloge s'il en a une.
fn collect_heard(
    handle: &EngineHandle,
    layout: &MeterLayout,
    level: &Patch,
    path: &mut Vec<NodeId>,
    heard: &mut HashMap<(Vec<NodeId>, NodeId), u8>,
    clocks: &mut HashMap<(Vec<NodeId>, NodeId), f64>,
) {
    for node in level.nodes() {
        if node.kind == ModuleKind::Transcriber
            && let Some(position) = layout
                .heard_slot(flat_id_at(path, node.id))
                .and_then(|slot| handle.meters().heard_position(slot))
        {
            clocks.insert((path.clone(), node.id), position);
        }
        if node.kind == ModuleKind::Transcriber
            && let Some(note) = layout
                .heard_slot(flat_id_at(path, node.id))
                .and_then(|slot| handle.meters().heard(slot))
        {
            heard.insert((path.clone(), node.id), note);
        }
        if let Some(inner) = node.inner() {
            path.push(node.id);
            collect_heard(handle, layout, inner, path, heard, clocks);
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
    fn a_phrase_is_played_alone_by_its_own_engine() {
        let mut patch = Patch::new();
        let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 0.0]);
        patch
            .set_program(phrases, "theme: c4 e4 g4 c5".to_owned())
            .unwrap();
        patch.set_param(phrases, "loop", 0.0).unwrap();
        let mut editor = PatchEditor::new(&patch, std::env::temp_dir().join("ear-test-presets"));
        let (handle, mut engine) = engine(48_000.0);
        let mut audition = Auditioner::new(handle);
        let run = |engine: &mut ear_engine::Engine, seconds: f32| {
            let mut out = vec![0.0; (48_000.0 * seconds) as usize];
            engine.process(&mut out);
            out.iter().fold(0.0f32, |peak, x| peak.max(x.abs()))
        };
        audition.follow(&mut editor, &[]);
        assert_eq!(run(&mut engine, 0.5), 0.0);

        // Quatre temps à 120 à la minute : deux secondes de notes.
        editor.toggle_audition(phrases, "theme".to_owned(), &patch);
        audition.follow(&mut editor, &[Change::Audition]);
        assert!(run(&mut engine, 1.0) > 0.01, "la phrase s'entend");
        audition.follow(&mut editor, &[]);
        assert!(editor.audition().is_some());
        // Arrivée une demi-mesure après sa fin, l'éditeur l'arrête. Lui seul
        // le décide, en se dessinant : ici, on le fait à sa place.
        run(&mut engine, 2.2);
        audition.follow(&mut editor, &[]);
        editor.toggle_audition(phrases, "theme".to_owned(), &patch);
        assert!(editor.audition().is_none());
        audition.follow(&mut editor, &[Change::Audition]);
        run(&mut engine, 3.0);
        assert!(run(&mut engine, 0.5) < 1e-3, "plus rien ne joue");
        // Relancée, elle repart du début.
        editor.toggle_audition(phrases, "theme".to_owned(), &patch);
        audition.follow(&mut editor, &[Change::Audition]);
        assert!(run(&mut engine, 1.0) > 0.01);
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
