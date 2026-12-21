//! Remplacement du graphe et changement de paramètres pendant la lecture.

use ear_engine::{Engine, EngineHandle, SCOPE_POINTS, compile, engine, flat_id_at, meter_layout};
use ear_patch::{ModuleKind, NodeId, Patch, PortRef};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;

/// Clavier → oscillateur sinus → sortie.
fn sine_patch() -> (Patch, NodeId, NodeId) {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    patch.set_param(osc, "waveform", 0.0).unwrap();
    patch
        .connect(PortRef::new(keyboard, "pitch"), PortRef::new(osc, "pitch"))
        .unwrap();
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
        .unwrap();
    (patch, osc, out)
}

fn playing(patch: &Patch) -> (EngineHandle, Engine) {
    let (handle, mut engine) = engine(SR);
    engine.install(compile(patch).unwrap());
    engine.note_on(69);
    (handle, engine)
}

fn run(engine: &mut Engine, blocks: usize) -> Vec<f32> {
    let mut samples = vec![0.0; blocks * BLOCK];
    for block in samples.chunks_mut(BLOCK) {
        engine.process(block);
    }
    samples
}

fn largest_step(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

/// Plus grand écart entre deux échantillons d'un sinus de 440 Hz
/// d'amplitude 0,5 : au-delà, il y a une rupture dans le signal.
const SINE_STEP: f32 = 0.5 * std::f32::consts::TAU * 440.0 / SR;

#[test]
fn swapping_in_the_same_patch_is_inaudible() {
    let (patch, ..) = sine_patch();
    let (_, mut reference) = playing(&patch);
    let expected = run(&mut reference, 20);

    let (mut handle, mut engine) = playing(&patch);
    let mut actual = run(&mut engine, 5);
    handle.set_patch(&patch).unwrap();
    actual.extend(run(&mut engine, 15));

    for (a, b) in actual.iter().zip(&expected) {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }
}

#[test]
fn rewiring_while_playing_does_not_click() {
    let (mut patch, osc, out) = sine_patch();
    let (mut handle, mut engine) = playing(&patch);
    let mut samples = run(&mut engine, 5);

    // Insère un filtre entre l'oscillateur et la sortie.
    let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
    patch.disconnect(&PortRef::new(osc, "out"), &PortRef::new(out, "in"));
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(filter, "in"))
        .unwrap();
    patch
        .connect(PortRef::new(filter, "out"), PortRef::new(out, "in"))
        .unwrap();
    handle.set_patch(&patch).unwrap();
    samples.extend(run(&mut engine, 10));

    // Débranche tout : le son s'éteint en fondu.
    patch.remove_node(filter).unwrap();
    handle.set_patch(&patch).unwrap();
    samples.extend(run(&mut engine, 10));

    assert!(
        largest_step(&samples) < 1.5 * SINE_STEP,
        "{}",
        largest_step(&samples)
    );
    let tail = &samples[samples.len() - BLOCK..];
    assert!(tail.iter().all(|&x| x == 0.0), "le son doit s'être éteint");
    // Sans fondu, la coupure aurait produit un saut bien plus grand.
    assert!(samples.iter().any(|x| x.abs() > 0.4));
}

#[test]
fn consecutive_swaps_all_end_up_applied() {
    let (mut patch, _, out) = sine_patch();
    let (mut handle, mut engine) = playing(&patch);
    run(&mut engine, 2);
    // Trois remplacements d'affilée, sans laisser le temps aux fondus.
    for volume in [0.4, 0.3, 0.0] {
        patch.set_param(out, "volume", volume).unwrap();
        handle.set_patch(&patch).unwrap();
    }
    let samples = run(&mut engine, 40);
    assert!(largest_step(&samples) < 1.5 * SINE_STEP);
    assert!(
        samples[samples.len() - BLOCK..]
            .iter()
            .all(|x| x.abs() < 1e-4)
    );
    // Les anciens graphes reviennent pour être libérés hors du moteur.
    handle.collect_garbage();
}

#[test]
fn parameters_change_without_recompiling() {
    let (patch, osc, out) = sine_patch();
    let (mut handle, mut engine) = playing(&patch);
    let before = run(&mut engine, 10);
    let crossings = |s: &[f32]| s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();

    let tune = ModuleKind::Oscillator.param_index("tune").unwrap();
    handle.set_param(osc, tune, 12.0).unwrap();
    run(&mut engine, 10);
    let octave_up = run(&mut engine, 10);
    assert!(crossings(&octave_up) > crossings(&before) * 2 - 3);

    let volume = ModuleKind::Output.param_index("volume").unwrap();
    handle.set_param(out, volume, 0.0).unwrap();
    let fading = run(&mut engine, 20);
    assert!(largest_step(&fading) < 3.0 * SINE_STEP);
    assert!(
        fading[fading.len() - BLOCK..]
            .iter()
            .all(|x| x.abs() < 1e-4)
    );
}

#[test]
fn last_note_has_priority_and_releasing_it_returns_to_the_previous_one() {
    let (patch, ..) = sine_patch();
    let (_, mut engine) = playing(&patch);
    let crossings = |engine: &mut Engine| {
        run(engine, 4);
        let s = run(engine, 188);
        s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32
    };
    let a4 = crossings(&mut engine);
    engine.note_on(81);
    let a5 = crossings(&mut engine);
    engine.note_off(81);
    let back = crossings(&mut engine);
    assert!((a5 / a4 - 2.0).abs() < 0.02);
    assert!((back / a4 - 1.0).abs() < 0.02);
}

#[test]
fn notes_sent_through_the_handle_play_like_midi_notes() {
    let (patch, ..) = sine_patch();
    let (mut handle, mut engine) = engine(SR);
    engine.install(compile(&patch).unwrap());
    let crossings = |s: &[f32]| s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;

    // Au repos, l'oscillateur joue le do central.
    let middle_c = crossings(&run(&mut engine, 188));
    handle.note_on(72).unwrap();
    let c5 = crossings(&run(&mut engine, 188));
    assert!((c5 / middle_c - 2.0).abs() < 0.02);

    // Une note du clavier MIDI prend la main, puis la rend en étant relâchée.
    engine.note_on(84);
    let c6 = crossings(&run(&mut engine, 188));
    assert!((c6 / middle_c - 4.0).abs() < 0.02);
    engine.note_off(84);
    let back = crossings(&run(&mut engine, 188));
    assert!((back / c5 - 1.0).abs() < 0.02);
    handle.note_off(72).unwrap();
    run(&mut engine, 1);
}

#[test]
fn midi_does_nothing_without_a_keyboard_module() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
        .unwrap();
    let (_, mut silent_keys) = engine(SR);
    silent_keys.install(compile(&patch).unwrap());
    let (_, mut played) = engine(SR);
    played.install(compile(&patch).unwrap());
    played.note_on(96);
    assert_eq!(run(&mut silent_keys, 8), run(&mut played, 8));
}

#[test]
fn a_macro_drives_its_parameter_and_survives_a_graph_swap() {
    let (mut patch, _, out) = sine_patch();
    patch.assign_macro(2, out, "volume").unwrap();
    let (mut handle, mut engine) = playing(&patch);
    let loud = run(&mut engine, 10);
    assert!(loud.iter().any(|x| x.abs() > 0.4));

    // L'hôte ferme la macro : le volume tombe à zéro, sans recompiler.
    engine.set_macro(2, 0.0);
    let closing = run(&mut engine, 20);
    assert!(largest_step(&closing) < 3.0 * SINE_STEP);
    assert!(
        closing[closing.len() - BLOCK..]
            .iter()
            .all(|x| x.abs() < 1e-4)
    );

    // Une macro libre ne règle rien.
    engine.set_macro(5, 1.0);
    // Le patch est recompilé (son volume y vaut toujours 0,5) : la position
    // de la macro continue de s'appliquer.
    handle.set_patch(&patch).unwrap();
    let after = run(&mut engine, 20);
    assert!(after.iter().all(|x| x.abs() < 1e-4));

    engine.set_macro(2, 1.0);
    let open = run(&mut engine, 20);
    assert!(open.iter().any(|x| x.abs() > 0.9), "volume au maximum");
}

#[test]
fn grouping_while_playing_does_not_click() {
    let (mut patch, osc, _) = sine_patch();
    let (mut handle, mut engine) = playing(&patch);
    let mut samples = run(&mut engine, 5);
    // L'oscillateur change d'identifiant à plat en entrant dans le
    // sous-patch : il repart de zéro, et le fondu masque la transition.
    patch.group(&[osc]).unwrap();
    handle.set_patch(&patch).unwrap();
    samples.extend(run(&mut engine, 10));
    assert!(
        largest_step(&samples) < 2.0 * SINE_STEP,
        "{}",
        largest_step(&samples)
    );
    assert!(
        samples[samples.len() - BLOCK..]
            .iter()
            .any(|x| x.abs() > 0.4)
    );
}

#[test]
fn levels_and_scope_traces_reach_the_interface() {
    let mut patch = Patch::default_synth();
    let ids: Vec<NodeId> = patch.nodes().iter().map(|n| n.id).collect();
    let (osc, vca, env) = (ids[0], ids[2], ids[4]);
    let scope = patch.add_node(ModuleKind::Scope, [0.0, 0.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(scope, "in"))
        .unwrap();
    let layout = meter_layout(&patch).unwrap();
    let (handle, mut engine) = engine(SR);
    engine.install(compile(&patch).unwrap());
    let level = |node: NodeId| {
        let slot = layout.level_slot(node.0, 0).unwrap();
        handle.meters().level(slot)
    };

    // Au repos : l'oscillateur tourne, mais l'enveloppe ferme le VCA.
    run(&mut engine, 4);
    assert!(level(osc) > 0.8, "{}", level(osc));
    assert_eq!(level(env), 0.0);
    assert_eq!(level(vca), 0.0);

    engine.note_on(60);
    run(&mut engine, 40);
    assert!(level(env) > 0.6);
    assert!(level(vca) > 0.1);

    // Le niveau retombe peu à peu après la relâche.
    engine.note_off(60);
    run(&mut engine, 400);
    assert!(level(vca) < 1e-3, "{}", level(vca));

    // L'oscilloscope a reçu la dent de scie de l'oscillateur.
    let trace = handle.meters().scope(layout.scope_slot(scope.0).unwrap());
    assert_eq!(trace.len(), SCOPE_POINTS);
    assert!(trace.iter().any(|&x| x > 0.5) && trace.iter().any(|&x| x < -0.5));
}

#[test]
fn modules_inside_a_subpatch_are_measured_under_their_path() {
    let mut patch = Patch::default_synth();
    let osc = patch.nodes()[0].id;
    let group = patch.group(&[osc]).unwrap();
    let layout = meter_layout(&patch).unwrap();
    assert_eq!(
        layout.level_slot(osc.0, 0),
        None,
        "plus au niveau principal"
    );
    let slot = layout.level_slot(flat_id_at(&[group], osc), 0).unwrap();

    let (handle, mut engine) = engine(SR);
    engine.install(compile(&patch).unwrap());
    run(&mut engine, 4);
    assert!(handle.meters().level(slot) > 0.8);
}

#[test]
fn a_macro_drives_a_parameter_inside_a_subpatch() {
    let (mut patch, _, out) = sine_patch();
    let group = patch.group(&[out]).unwrap();
    patch.assign_macro_at(0, &[group], out, "volume").unwrap();
    let (_handle, mut engine) = playing(&patch);
    assert!(run(&mut engine, 10).iter().any(|x| x.abs() > 0.4));

    engine.set_macro(0, 0.0);
    let closed = run(&mut engine, 20);
    assert!(
        closed[closed.len() - BLOCK..]
            .iter()
            .all(|x| x.abs() < 1e-4)
    );
}

#[test]
fn muting_a_pattern_while_it_plays_leaves_no_note_held() {
    let presets = ear_patch::factory_presets();
    let (_, song) = presets
        .into_iter()
        .find(|(name, _)| *name == "Morceau")
        .unwrap();
    let sources: Vec<NodeId> = song
        .nodes()
        .iter()
        .filter(|n| matches!(n.kind, ModuleKind::Pattern | ModuleKind::Percussion))
        .map(|n| n.id)
        .collect();
    let with = |playing: &[usize]| {
        let mut patch = song.clone();
        for (index, &id) in sources.iter().enumerate() {
            patch.set_muted(id, !playing.contains(&index)).unwrap();
        }
        patch
    };
    // Des pistes coupées et remises pendant la lecture, comme par les
    // boutons « S » de la frise, puis toutes coupées : six secondes plus
    // tard, plus rien ne sonne.
    let all = [0, 1, 2, 3];
    let steps: [&[&[usize]]; 6] = [
        &[&all, &[]],
        &[&all, &[0], &[]],
        &[&all, &[0], &all, &[]],
        &[&all, &[1], &all, &[]],
        &[&all, &[2], &[]],
        &[&all, &[3], &all, &[]],
    ];
    for sequence in steps {
        for start in [1_000, 1_777] {
            let (mut handle, mut engine) = engine(SR);
            engine.install(compile(&song).unwrap());
            handle.set_playback(true, 100.0).unwrap();
            run(&mut engine, start);
            for playing in sequence {
                handle.set_patch(&with(playing)).unwrap();
                run(&mut engine, 150);
            }
            let rest = run(&mut engine, 6 * SR as usize / BLOCK);
            let peak = rest[rest.len() - 48_000..]
                .iter()
                .fold(0.0_f32, |m, x| m.max(x.abs()));
            assert!(
                peak < 1e-3,
                "{sequence:?} au bloc {start} : il reste {peak}"
            );
        }
    }
}

#[test]
fn a_meter_reads_the_level_of_what_goes_through_it_and_changes_nothing() {
    // Un sinus à mi-niveau, mesuré sans que le vu-mètre mène à une sortie.
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
    let meter = patch.add_node(ModuleKind::Meter, [0.0, 0.0]);
    patch.set_param(osc, "waveform", 0.0).unwrap();
    patch.set_param(vca, "gain", 0.5).unwrap();
    let wire = |patch: &mut Patch, from: NodeId, to: NodeId| {
        patch
            .connect(PortRef::new(from, "out"), PortRef::new(to, "in"))
            .unwrap();
    };
    wire(&mut patch, osc, vca);
    wire(&mut patch, vca, meter);
    let layout = meter_layout(&patch).unwrap();
    let slot = layout.level_slot(meter.0, 0).unwrap();
    let (handle, mut engine) = engine(SR);
    engine.install(compile(&patch).unwrap());
    run(&mut engine, 20);
    let level = handle.meters().level(slot);
    assert!((level - 0.5).abs() < 0.02, "{level}");

    // Intercalé avant la sortie, il laisse le son tel quel.
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    let mut direct = patch.clone();
    wire(&mut patch, meter, out);
    wire(&mut direct, vca, out);
    let play = |patch: &Patch| {
        let (_, mut engine) = ear_engine::engine(SR);
        engine.install(compile(patch).unwrap());
        run(&mut engine, 20)
    };
    let (through, expected) = (play(&patch), play(&direct));
    assert!(expected.iter().any(|x| x.abs() > 0.1));
    assert_eq!(through, expected);
}

#[test]
fn a_soundtrack_released_from_the_box_plays_to_the_end_of_its_bar() {
    // Dix secondes d'un son constant.
    let path = std::env::temp_dir().join(format!("ear-swap-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..10 * SR as usize {
        writer.write_sample(0.5f32).unwrap();
    }
    writer.finalize().unwrap();
    let mut patch = Patch::new();
    let track = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .set_sample(track, Some(path.display().to_string()))
        .unwrap();
    patch
        .connect(PortRef::new(track, "out"), PortRef::new(out, "in"))
        .unwrap();
    // Lancée depuis la « Box » : elle joue dès la première mesure (deux
    // secondes à 120).
    patch.launch_track(&[track], true);
    let (mut handle, mut engine) = engine(SR);
    engine.install(compile(&patch).unwrap());
    handle.set_playback(true, 120.0).unwrap();
    let second = SR as usize / BLOCK;
    let mut heard = run(&mut engine, 5 * second / 2);
    // Le bouton éteint au milieu de la deuxième mesure : le patch est
    // recompilé, le son va au bout de la mesure, puis se tait.
    patch.launch_track(&[track], false);
    handle.set_patch(&patch).unwrap();
    heard.extend(run(&mut engine, 3 * second));
    let _ = std::fs::remove_file(&path);
    let at = |seconds: f32| heard[(seconds * SR) as usize].abs();
    assert!(at(1.0) > 0.4, "{}", at(1.0));
    assert!(at(2.6) > 0.4, "coupé dès le clic : {}", at(2.6));
    assert!(
        at(3.8) > 0.4,
        "coupé avant la fin de la mesure : {}",
        at(3.8)
    );
    assert!(at(4.3) < 1e-3, "encore là après la mesure : {}", at(4.3));
}

#[test]
fn percussions_are_heard_through_a_sleeping_chain() {
    // Un synthé joué au clavier et des percussions dans le même mixeur :
    // sans note, la chaîne du clavier dort, mixeur compris.
    let mut patch = Patch::new();
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let envelope = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
    let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
    let drums = patch.add_node(ModuleKind::Percussion, [0.0, 0.0]);
    let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch.set_program(drums, "bd*4".to_owned()).unwrap();
    for (from, to) in [
        (PortRef::new(keyboard, "pitch"), PortRef::new(osc, "pitch")),
        (
            PortRef::new(keyboard, "gate"),
            PortRef::new(envelope, "gate"),
        ),
        (PortRef::new(osc, "out"), PortRef::new(vca, "in")),
        (PortRef::new(envelope, "out"), PortRef::new(vca, "cv")),
        (PortRef::new(vca, "out"), PortRef::new(mixer, "in1")),
        (PortRef::new(drums, "out"), PortRef::new(mixer, "in2")),
        (PortRef::new(mixer, "out"), PortRef::new(out, "in")),
    ] {
        patch.connect(from, to).unwrap();
    }
    let (mut handle, mut engine) = engine(SR);
    engine.install(compile(&patch).unwrap());
    let second = SR as usize / BLOCK;
    let peak = |heard: &[f32], from: f32, to: f32| {
        heard[(from * SR) as usize..(to * SR) as usize]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()))
    };
    // À l'arrêt, rien ; la lecture lancée, les percussions s'entendent sans
    // qu'une note ait réveillé le mixeur.
    let mut heard = run(&mut engine, second);
    handle.set_playback(true, 120.0).unwrap();
    heard.extend(run(&mut engine, second));
    assert_eq!(peak(&heard, 0.0, 0.9), 0.0);
    assert!(peak(&heard, 1.0, 1.9) > 0.1, "{}", peak(&heard, 1.0, 1.9));

    // Elles attendent leur départ : la lecture commence en silence, et la
    // chaîne s'endort.
    patch.set_param(drums, "cued", 1.0).unwrap();
    let (mut handle, mut engine) = ear_engine::engine(SR);
    engine.install(compile(&patch).unwrap());
    handle.set_playback(true, 120.0).unwrap();
    let mut heard = run(&mut engine, 3 * second);
    // Leur bouton de la « Box » allumé au milieu de la deuxième mesure
    // (deux secondes à 120) : elles partent à la troisième, et reprennent.
    patch.launch_track(&[drums], true);
    handle.set_patch(&patch).unwrap();
    heard.extend(run(&mut engine, 5 * second));
    // Éteint dans la cinquième : elles vont au bout de la mesure.
    patch.launch_track(&[drums], false);
    handle.set_patch(&patch).unwrap();
    heard.extend(run(&mut engine, 4 * second));
    assert_eq!(peak(&heard, 0.0, 3.9), 0.0, "rien avant la mesure suivante");
    assert!(peak(&heard, 4.0, 6.0) > 0.1, "lancées à la mesure suivante");
    assert!(peak(&heard, 6.0, 7.9) > 0.1, "elles reprennent");
    assert!(peak(&heard, 10.5, 11.9) < 1e-3, "puis se taisent");
}
