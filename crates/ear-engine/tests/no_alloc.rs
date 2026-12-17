//! Le thread audio ne doit jamais allouer ni libérer de mémoire.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use ear_engine::{MidiMessage, compile, engine};
use ear_patch::{ModuleKind, Patch};

/// Allocateur qui compte les opérations faites par un thread sous surveillance.
struct Counting;

static OPERATIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
}

fn count() {
    if WATCHED.try_with(Cell::get).unwrap_or(false) {
        OPERATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count();
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn audio_thread_never_allocates() {
    let mut patch = Patch::default_synth();
    let (mut handle, mut engine) = engine(48_000.0);
    engine.install(compile(&patch).unwrap());

    // Tout ce que fait l'interface est préparé avant : deux remplacements de
    // graphe et des changements de paramètres attendent dans la file.
    // Polyphonie : quatre voix.
    let keyboard = patch.nodes()[5].id;
    patch.set_param(keyboard, "voices", 2.0).unwrap();
    let filter = patch.nodes()[1].id;
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    patch
        .connect(
            ear_patch::PortRef::new(lfo, "out"),
            ear_patch::PortRef::new(filter, "cutoff"),
        )
        .unwrap();
    // Les effets à mémoire recopient leur état lors du remplacement.
    let vca = patch.nodes()[2].id;
    let out = patch.nodes()[3].id;
    let mut previous = vca;
    for kind in [
        ModuleKind::Distortion,
        ModuleKind::Delay,
        ModuleKind::Reverb,
        ModuleKind::Mixer,
        ModuleKind::Math,
        ModuleKind::Phaser,
        ModuleKind::Compressor,
        ModuleKind::Chorus,
        ModuleKind::Pan,
    ] {
        let node = patch.add_node(kind, [0.0, 0.0]);
        let input = kind.inputs()[0].id;
        patch
            .connect(
                ear_patch::PortRef::new(previous, "out"),
                ear_patch::PortRef::new(node, input),
            )
            .unwrap();
        previous = node;
    }
    // Un enregistreur capte la fin de la chaîne.
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
    for (port, input) in [("out", "in"), ("right", "right")] {
        patch
            .connect(
                ear_patch::PortRef::new(previous, port),
                ear_patch::PortRef::new(recorder, input),
            )
            .unwrap();
    }
    // Le dernier module de la chaîne est stéréo.
    patch
        .connect(
            ear_patch::PortRef::new(previous, "right"),
            ear_patch::PortRef::new(out, "right"),
        )
        .unwrap();
    for kind in [
        ModuleKind::Noise,
        ModuleKind::Wavetable,
        ModuleKind::Harmonics,
        ModuleKind::FilteredNoise,
        ModuleKind::Percussion,
    ] {
        let source = patch.add_node(kind, [0.0, 0.0]);
        patch
            .connect(
                ear_patch::PortRef::new(source, "out"),
                ear_patch::PortRef::new(out, "in"),
            )
            .unwrap();
    }
    // Un instrument joué par le clavier, sons déjà chargés : le premier
    // remplacement les demande, et le cache les garde.
    let instrument = patch.add_node(ModuleKind::Instrument, [0.0, 0.0]);
    patch.set_param(instrument, "program", 12.0).unwrap();
    for (source, port, node, input) in [
        (keyboard, "gate", instrument, "gate"),
        (keyboard, "pitch", instrument, "pitch"),
        (instrument, "out", out, "in"),
    ] {
        patch
            .connect(
                ear_patch::PortRef::new(source, port),
                ear_patch::PortRef::new(node, input),
            )
            .unwrap();
    }
    // Une batterie, sur la seule hauteur du clavier.
    let drums = patch.add_node(ModuleKind::DrumKit, [0.0, 0.0]);
    for (source, port, node, input) in [
        (keyboard, "pitch", drums, "pitch"),
        (drums, "out", out, "in"),
    ] {
        patch
            .connect(
                ear_patch::PortRef::new(source, port),
                ear_patch::PortRef::new(node, input),
            )
            .unwrap();
    }
    // Une entrée MIDI, renvoyée vers une sortie MIDI.
    let midi_in = patch.add_node(ModuleKind::MidiInput, [0.0, 0.0]);
    let midi_out = patch.add_node(ModuleKind::MidiOutput, [0.0, 0.0]);
    for port in ["pitch", "gate", "velocity"] {
        patch
            .connect(
                ear_patch::PortRef::new(midi_in, port),
                ear_patch::PortRef::new(midi_out, port),
            )
            .unwrap();
    }
    // Le 5.1, en plus de la sortie stéréo.
    let surround_pan = patch.add_node(ModuleKind::SurroundPan, [0.0, 0.0]);
    let surround_out = patch.add_node(ModuleKind::SurroundOutput, [0.0, 0.0]);
    let surround_recorder = patch.add_node(ModuleKind::SurroundRecorder, [0.0, 0.0]);
    patch
        .connect(
            ear_patch::PortRef::new(instrument, "out"),
            ear_patch::PortRef::new(surround_pan, "in"),
        )
        .unwrap();
    let outputs = ModuleKind::SurroundPan.outputs().iter();
    for (output, input) in outputs.zip(ModuleKind::SurroundOutput.inputs()) {
        for target in [surround_out, surround_recorder] {
            patch
                .connect(
                    ear_patch::PortRef::new(surround_pan, output.id),
                    ear_patch::PortRef::new(target, input.id),
                )
                .unwrap();
        }
    }
    handle.set_patch(&patch).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    handle.set_patch(&patch).unwrap();
    handle.set_param(filter, 0, 500.0).unwrap();
    patch.remove_node(filter).unwrap();
    handle.set_patch(&patch).unwrap();
    // Une courbe coupée un moment, qui rattrape ensuite son retard.
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
    patch
        .set_program(curve, "0..1@1s >0@1t".to_owned())
        .unwrap();
    patch
        .connect(
            ear_patch::PortRef::new(curve, "out"),
            ear_patch::PortRef::new(vca, "param:gain"),
        )
        .unwrap();
    handle.set_playback(true, 120.0).unwrap();
    for muted in [false, true, false] {
        patch.set_muted(vca, muted).unwrap();
        handle.set_patch(&patch).unwrap();
    }
    handle.set_param(lfo, 1, 5.0).unwrap();
    let mut buffer = vec![0.0f32; 512];
    let mut right = vec![0.0f32; 512];
    let mut surround: [Vec<f32>; 6] = std::array::from_fn(|_| vec![0.0; 512]);

    // Vérifie que le compteur fonctionne.
    WATCHED.set(true);
    drop(Box::new(1u8));
    WATCHED.set(false);
    assert_eq!(OPERATIONS.swap(0, Ordering::Relaxed), 2);

    WATCHED.set(true);
    engine.note_on(60);
    for block in 0..200 {
        if block == 50 {
            engine.note_on(64);
            engine.midi(MidiMessage::NoteOn {
                channel: 0,
                note: 67,
                velocity: 0.5,
            });
            engine.midi(MidiMessage::Bend {
                channel: 0,
                value: 1.0,
            });
        }
        if block == 100 {
            engine.midi(MidiMessage::NoteOff {
                channel: 0,
                note: 67,
            });
            engine.note_off(64);
            engine.note_off(60);
        }
        engine.process(&mut buffer);
    }
    engine.note_on(72);
    engine.all_notes_off();
    engine.process_stereo(&mut buffer, &mut right);
    engine.process_surround(surround.each_mut().map(|channel| &mut channel[..]));
    // Un LFO coupe et rétablit chaque module en direct.
    WATCHED.set(false);
    let switch = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    patch.set_param(switch, "rate", 20.0).unwrap();
    let targets: Vec<_> = patch.nodes().iter().map(|node| node.id).collect();
    for target in targets.into_iter().filter(|&id| id != switch) {
        patch
            .connect(
                ear_patch::PortRef::new(switch, "out"),
                ear_patch::PortRef::new(target, "mute"),
            )
            .unwrap();
    }
    handle.set_patch(&patch).unwrap();
    WATCHED.set(true);
    engine.note_on(60);
    for _ in 0..200 {
        engine.process(&mut buffer);
    }
    engine.reset();
    engine.set_sample_rate(44_100.0);
    engine.process(&mut buffer);
    WATCHED.set(false);

    assert_eq!(OPERATIONS.load(Ordering::Relaxed), 0);
    assert!(handle.meters().midi_head() > 0, "la sortie MIDI a joué");
    // Les deux graphes remplacés ont été rendus, pas libérés par le moteur.
    WATCHED.set(true);
    handle.collect_garbage();
    WATCHED.set(false);
    assert!(OPERATIONS.load(Ordering::Relaxed) >= 2);
}
