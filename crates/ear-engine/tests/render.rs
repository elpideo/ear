//! Rendu hors ligne : déterminisme et contenu du patch de référence.

use ear_engine::{
    NoteEvent, Transport, compile, engine, render, render_recorder, render_song, render_to_wav,
    render_with,
};
use ear_patch::{ModuleKind, Patch, Plan, PortRef, Style, compose};

const SR: u32 = 48_000;

fn reference_events() -> Vec<NoteEvent> {
    vec![
        NoteEvent::on(0.1, 57),
        NoteEvent::off(0.5, 57),
        NoteEvent::on(0.6, 64),
        NoteEvent::off(1.0, 64),
    ]
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |m, x| m.max(x.abs()))
}

fn seconds(samples: &[f32], from: f64, to: f64) -> &[f32] {
    &samples[(from * f64::from(SR)) as usize..(to * f64::from(SR)) as usize]
}

#[test]
fn reference_patch_renders_identically_every_time() {
    let patch = Patch::default_synth();
    let first = render(&patch, SR, 2.0, &reference_events()).unwrap();
    let second = render(&patch, SR, 2.0, &reference_events()).unwrap();
    assert_eq!(first.len(), 2 * SR as usize);
    // Comparaison bit à bit.
    assert!(
        first
            .iter()
            .zip(&second)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

#[test]
fn reference_patch_sounds_only_while_notes_ring() {
    let samples = render(&Patch::default_synth(), SR, 2.0, &reference_events()).unwrap();
    assert!(samples.iter().all(|x| x.is_finite()));
    assert_eq!(
        peak(seconds(&samples, 0.0, 0.1)),
        0.0,
        "silence avant la note"
    );
    assert!(peak(seconds(&samples, 0.15, 0.5)) > 0.1, "première note");
    assert!(peak(seconds(&samples, 0.65, 1.0)) > 0.1, "seconde note");
    assert!(peak(&samples) <= 1.0, "pas de saturation");
    assert_eq!(
        peak(seconds(&samples, 1.9, 2.0)),
        0.0,
        "silence après la relâche"
    );
}

#[test]
fn a_patch_without_output_is_silent() {
    let mut patch = Patch::new();
    patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let samples = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();
    assert_eq!(peak(&samples), 0.0);
}

#[test]
fn several_cables_on_one_input_are_summed() {
    let mut patch = Patch::new();
    let a = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch
        .connect(PortRef::new(a, "out"), PortRef::new(out, "in"))
        .unwrap();
    let single = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();

    let b = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    patch
        .connect(PortRef::new(b, "out"), PortRef::new(out, "in"))
        .unwrap();
    let double = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();
    for (one, two) in single.iter().zip(&double) {
        assert!((two - 2.0 * one).abs() < 1e-6);
    }
}

#[test]
fn a_mixer_sums_as_many_inputs_as_it_is_given() {
    // Un oscillateur seul, puis le même sur douze entrées d'un mixeur, à
    // demi-niveau sur la dernière.
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 0.05).unwrap();
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
        .unwrap();
    let single = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();
    assert!(patch.disconnect(&PortRef::new(osc, "out"), &PortRef::new(out, "in")));
    for input in 1..=12 {
        let port = format!("in{input}");
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(mixer, &port))
            .unwrap();
    }
    patch.set_param(mixer, "level12", 0.5).unwrap();
    patch
        .connect(PortRef::new(mixer, "out"), PortRef::new(out, "in"))
        .unwrap();
    let mixed = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();
    assert!(peak(&single) > 0.001);
    for (one, twelve) in single.iter().zip(&mixed) {
        assert!((twelve - 11.5 * one).abs() < 1e-4, "{one} {twelve}");
    }
}

#[test]
fn wav_file_holds_the_rendered_samples() {
    let patch = Patch::default_synth();
    let events = reference_events();
    let path = std::env::temp_dir().join(format!("ear-render-{}.wav", std::process::id()));
    render_to_wav(&path, &patch, SR, 1.0, &events).unwrap();

    let mut reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().sample_rate, SR);
    assert_eq!(reader.spec().channels, 1);
    let read: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(read, render(&patch, SR, 1.0, &events).unwrap());
}

fn chord_patch(voices: f32) -> Patch {
    let mut patch = Patch::default_synth();
    let keyboard = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Keyboard)
        .unwrap()
        .id;
    patch.set_param(keyboard, "voices", voices).unwrap();
    patch
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn a_polyphonic_patch_plays_chords() {
    let single = [NoteEvent::on(0.0, 57)];
    let chord = [
        NoteEvent::on(0.0, 57),
        NoteEvent::on(0.0, 61),
        NoteEvent::on(0.0, 64),
    ];
    let poly = chord_patch(2.0);
    let one = render(&poly, SR, 0.5, &single).unwrap();
    let three = render(&poly, SR, 0.5, &chord).unwrap();
    // Trois voix : nettement plus d'énergie qu'une seule note.
    let (one, three) = (rms(seconds(&one, 0.2, 0.5)), rms(seconds(&three, 0.2, 0.5)));
    assert!(three > 1.5 * one, "{one} -> {three}");

    // En monophonie, seule la dernière note de l'accord sonne.
    let mono = chord_patch(0.0);
    let last = render(&mono, SR, 0.5, &[NoteEvent::on(0.0, 64)]).unwrap();
    let mono_chord = render(&mono, SR, 0.5, &chord).unwrap();
    let (last, mono_chord) = (
        rms(seconds(&last, 0.2, 0.5)),
        rms(seconds(&mono_chord, 0.2, 0.5)),
    );
    assert!(
        (mono_chord / last - 1.0).abs() < 0.05,
        "{last} -> {mono_chord}"
    );
}

#[test]
fn one_voice_of_a_polyphonic_patch_sounds_like_the_monophonic_patch() {
    let events = reference_events();
    let mono = render(&chord_patch(0.0), SR, 2.0, &events).unwrap();
    let poly = render(&chord_patch(3.0), SR, 2.0, &events).unwrap();
    assert!(peak(&mono) > 0.1);
    assert!(
        peak(seconds(&poly, 1.95, 2.0)) < 1e-4,
        "les voix s'éteignent"
    );
    // Les notes ne se recouvrent pas, mais chacune prend une voix neuve :
    // la première note est identique, à l'arrondi de la somme des voix près.
    for (a, b) in seconds(&mono, 0.0, 0.5)
        .iter()
        .zip(seconds(&poly, 0.0, 0.5))
    {
        assert!((a - b).abs() < 1e-5, "{a} != {b}");
    }
}

/// Un patch qui passe par tous les modules.
fn everything_patch(sample: &str) -> Patch {
    let mut patch = Patch::new();
    let mut add = |kind| patch.add_node(kind, [0.0, 0.0]);
    let keyboard = add(ModuleKind::Keyboard);
    let osc = add(ModuleKind::Oscillator);
    let noise = add(ModuleKind::Noise);
    let sampler = add(ModuleKind::Sampler);
    let mixer = add(ModuleKind::Mixer);
    let filter = add(ModuleKind::Filter);
    let lfo = add(ModuleKind::Lfo);
    let math = add(ModuleKind::Math);
    let env = add(ModuleKind::Envelope);
    let vca = add(ModuleKind::Vca);
    let distortion = add(ModuleKind::Distortion);
    let delay = add(ModuleKind::Delay);
    let reverb = add(ModuleKind::Reverb);
    let out = add(ModuleKind::Output);
    for (from, from_port, to, to_port) in [
        (keyboard, "pitch", osc, "pitch"),
        (keyboard, "gate", env, "gate"),
        (keyboard, "gate", sampler, "gate"),
        (keyboard, "pitch", sampler, "pitch"),
        (osc, "out", mixer, "in1"),
        (noise, "out", mixer, "in2"),
        (sampler, "out", mixer, "in3"),
        (mixer, "out", filter, "in"),
        (lfo, "out", math, "a"),
        (env, "out", math, "b"),
        (math, "out", filter, "cutoff"),
        (filter, "out", vca, "in"),
        (env, "out", vca, "cv"),
        (vca, "out", distortion, "in"),
        (distortion, "out", delay, "in"),
        (delay, "out", reverb, "in"),
        (reverb, "out", out, "in"),
    ] {
        patch
            .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
            .unwrap();
    }
    patch.set_param(keyboard, "voices", 2.0).unwrap();
    patch.set_param(noise, "level", 0.1).unwrap();
    patch.set_param(out, "volume", 0.2).unwrap();
    patch.set_sample(sampler, Some(sample.to_owned())).unwrap();
    patch
}

#[test]
fn a_patch_using_every_module_renders_deterministically() {
    let sample = std::env::temp_dir().join(format!("ear-kick-{}.wav", std::process::id()));
    let click: Vec<f32> = (0..2_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
    ear_engine::write_wav(&sample, &click, SR).unwrap();
    let patch = everything_patch(sample.to_str().unwrap());
    assert_eq!(patch.validate(), Ok(()));
    assert_eq!(Patch::from_json(&patch.to_json()).unwrap(), patch);

    let events = [
        NoteEvent::on(0.05, 48),
        NoteEvent::on(0.05, 55),
        NoteEvent::off(0.4, 48),
        NoteEvent::off(0.4, 55),
    ];
    let first = render(&patch, SR, 1.5, &events).unwrap();
    let second = render(&patch, SR, 1.5, &events).unwrap();
    std::fs::remove_file(&sample).unwrap();
    assert!(first.iter().all(|x| x.is_finite()));
    assert!(
        first
            .iter()
            .zip(&second)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert!(peak(seconds(&first, 0.1, 0.4)) > 0.02);
    assert!(peak(&first) <= 1.0);
    // Les échos et la réverbe prolongent le son après la relâche.
    assert!(peak(seconds(&first, 1.2, 1.5)) > 1e-5);

    // Sans le fichier, l'échantillonneur est muet mais le patch joue.
    let without = render(&patch, SR, 0.3, &events).unwrap();
    assert!(peak(&without) > 0.02);
}

#[test]
fn a_sequencer_plays_the_patch_in_time_without_any_key() {
    let mut patch = Patch::default_synth();
    let (osc, env) = (patch.nodes()[0].id, patch.nodes()[4].id);
    let keyboard = patch.nodes()[5].id;
    patch.remove_node(keyboard).unwrap();
    let sequencer = patch.add_node(ModuleKind::Sequencer, [0.0, 0.0]);
    patch
        .connect(PortRef::new(sequencer, "pitch"), PortRef::new(osc, "pitch"))
        .unwrap();
    patch
        .connect(PortRef::new(sequencer, "gate"), PortRef::new(env, "gate"))
        .unwrap();
    // Noires à 120 : un pas toutes les 0,5 s ; le deuxième pas est muet.
    patch.set_param(sequencer, "rate", 0.0).unwrap();
    patch.set_param(sequencer, "on2", 0.0).unwrap();
    patch.set_param(env, "release", 0.02).unwrap();

    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let samples = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert!(peak(seconds(&samples, 0.05, 0.25)) > 0.1, "premier pas");
    assert!(
        peak(seconds(&samples, 0.6, 1.0)) < 1e-3,
        "deuxième pas muet"
    );
    assert!(peak(seconds(&samples, 1.05, 1.25)) > 0.1, "troisième pas");

    // Hôte à l'arrêt : silence.
    assert_eq!(peak(&render(&patch, SR, 1.0, &[]).unwrap()), 0.0);
}

#[test]
fn every_factory_preset_makes_sound_and_falls_silent() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    for (name, patch) in ear_patch::factory_presets() {
        let has_sequencer = patch
            .nodes()
            .iter()
            .any(|n| matches!(n.kind, ModuleKind::Sequencer | ModuleKind::PianoRoll));
        let events = [
            NoteEvent::on(0.0, 60),
            NoteEvent::on(0.0, 67),
            NoteEvent::off(2.5, 60),
            NoteEvent::off(2.5, 67),
        ];
        let samples = render_with(&patch, SR, 3.0, &events, playing).unwrap();
        assert!(samples.iter().all(|x| x.is_finite()), "{name}");
        let loudest = peak(seconds(&samples, 0.0, 2.5));
        assert!(loudest > 0.02, "{name} est trop faible : {loudest}");
        assert!(loudest <= 1.0, "{name} sature : {loudest}");

        // Hôte à l'arrêt et touches relâchées : le son finit par s'éteindre.
        if !has_sequencer {
            let tail = render(&patch, SR, 14.0, &events[..]).unwrap();
            assert!(
                peak(seconds(&tail, 13.5, 14.0)) < 1e-3,
                "{name} ne s'éteint pas"
            );
        }
    }
}

#[test]
fn grouping_modules_into_a_subpatch_does_not_change_the_sound() {
    let events = reference_events();
    let flat = Patch::default_synth();
    let expected = render(&flat, SR, 2.0, &events).unwrap();
    let ids: Vec<_> = flat.nodes().iter().map(|n| n.id).collect();

    // Oscillateur et filtre dans un sous-patch.
    let mut grouped = flat.clone();
    let first = grouped.group(&[ids[0], ids[1]]).unwrap();
    assert_eq!(render(&grouped, SR, 2.0, &events).unwrap(), expected);

    // Puis ce sous-patch, le VCA et l'enveloppe dans un second : le signal
    // traverse deux frontières dans chaque sens.
    grouped.group(&[first, ids[2], ids[4]]).unwrap();
    assert_eq!(render(&grouped, SR, 2.0, &events).unwrap(), expected);

    // Un clavier placé dans un sous-patch reçoit aussi les notes, et la
    // polyphonie réglée à l'intérieur vaut pour tout le patch.
    let mut inside = flat.clone();
    inside.set_param(ids[5], "voices", 2.0).unwrap();
    let chord = [NoteEvent::on(0.0, 57), NoteEvent::on(0.0, 64)];
    let expected = render(&inside, SR, 0.5, &chord).unwrap();
    inside.group(&[ids[5], ids[0]]).unwrap();
    assert_eq!(render(&inside, SR, 0.5, &chord).unwrap(), expected);
}

#[test]
fn an_empty_or_unconnected_subpatch_is_silent_and_harmless() {
    let mut patch = Patch::default_synth();
    let out = patch.nodes()[3].id;
    patch.add_node(ModuleKind::SubPatch, [0.0, 0.0]);
    // Un groupe dont la sortie montre un VCA que rien n'alimente.
    let mut inner = Patch::new();
    let vca = inner.add_node(ModuleKind::Vca, [0.0, 0.0]);
    let port = inner.expose(PortRef::new(vca, "out"), false).unwrap();
    let sub = patch.add_subpatch(inner, None, [0.0, 200.0]);
    patch
        .connect(PortRef::new(sub, &port), PortRef::new(out, "in"))
        .unwrap();
    let events = reference_events();
    let expected = render(&Patch::default_synth(), SR, 1.0, &events).unwrap();
    assert_eq!(render(&patch, SR, 1.0, &events).unwrap(), expected);
}

#[test]
fn a_muted_group_output_lets_no_sound_through() {
    let mut patch = Patch::default_synth();
    let ids: Vec<_> = patch.nodes().iter().map(|n| n.id).collect();
    let group = patch.group(&[ids[0], ids[1]]).unwrap();
    let events = reference_events();
    assert!(peak(&render(&patch, SR, 1.0, &events).unwrap()) > 0.01);
    patch.set_muted(group, true).unwrap();
    assert_eq!(peak(&render(&patch, SR, 1.0, &events).unwrap()), 0.0);
}

#[test]
fn a_patch_written_as_a_script_sounds_the_same() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let events = [NoteEvent::on(0.0, 60), NoteEvent::off(0.5, 60)];
    for (name, patch) in ear_patch::factory_presets() {
        let script = ear_patch::to_script(&patch);
        let (mut read, names) = ear_patch::from_script_named(&script).unwrap();
        // Ni la forme du morceau ni les groupes de pistes ne sont dans le
        // script.
        read.set_form(patch.form_text().to_owned()).unwrap();
        read.adopt_tracks(&patch, &names);
        let expected = render_with(&patch, SR, 1.0, &events, playing).unwrap();
        let actual = render_with(&read, SR, 1.0, &events, playing).unwrap();
        assert!(expected == actual, "{name}");
    }

    // Avec un sous-patch, les identifiants changent mais pas le son.
    let mut grouped = Patch::default_synth();
    let ids: Vec<_> = grouped.nodes().iter().map(|n| n.id).collect();
    grouped.group(&[ids[0], ids[1]]).unwrap();
    let read = ear_patch::from_script(&ear_patch::to_script(&grouped)).unwrap();
    assert_eq!(
        render(&read, SR, 1.0, &events).unwrap(),
        render(&grouped, SR, 1.0, &events).unwrap()
    );
}

/// Oscillateur → `module` → sortie, avec les câbles `cables` (sortie du
/// module, entrée de la sortie générale).
fn stereo_patch(module: ModuleKind, cables: &[(&str, &str)]) -> (Patch, ear_patch::NodeId) {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let node = patch.add_node(module, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(node, "in"))
        .unwrap();
    for &(from, to) in cables {
        patch
            .connect(PortRef::new(node, from), PortRef::new(out, to))
            .unwrap();
    }
    (patch, node)
}

fn stereo(patch: &Patch) -> [Vec<f32>; 2] {
    ear_engine::render_stereo(patch, SR, 0.5, &[], Transport::default()).unwrap()
}

#[test]
fn a_mono_patch_is_identical_on_both_channels() {
    let events = reference_events();
    let [left, right] = ear_engine::render_stereo(
        &Patch::default_synth(),
        SR,
        1.0,
        &events,
        Transport::default(),
    )
    .unwrap();
    assert!(peak(&left) > 0.1);
    assert_eq!(left, right);
    // Le rendu mono est alors ce même signal.
    assert_eq!(
        render(&Patch::default_synth(), SR, 1.0, &events).unwrap(),
        left
    );
}

#[test]
fn pan_places_the_signal_between_left_and_right() {
    let cables = [("out", "in"), ("right", "right")];
    let (mut patch, pan) = stereo_patch(ModuleKind::Pan, &cables);

    let [left, right] = stereo(&patch);
    assert!((peak(&left) - peak(&right)).abs() < 1e-6, "centré");
    let centre = peak(&left);

    patch.set_param(pan, "pan", -1.0).unwrap();
    let [left, right] = stereo(&patch);
    assert!(peak(&left) > centre, "à gauche, la gauche monte");
    assert!(peak(&right) < 1e-4, "à gauche, la droite se tait");

    patch.set_param(pan, "pan", 1.0).unwrap();
    let [left, right] = stereo(&patch);
    assert!(peak(&left) < 1e-4);
    assert!(peak(&right) > centre);
}

#[test]
fn the_pan_of_a_note_places_the_sound_where_it_says() {
    // La sortie « Panoramique » du Motif s'ajoute au bouton : au centre, une
    // note à droite met tout à droite.
    let cables = [("out", "in"), ("right", "right")];
    let (mut patch, pan) = stereo_patch(ModuleKind::Pan, &cables);
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, "c4:pan1".to_owned()).unwrap();
    patch
        .connect(PortRef::new(pattern, "pan"), PortRef::new(pan, "pan"))
        .unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let [left, right] = ear_engine::render_stereo(&patch, SR, 1.0, &[], playing).unwrap();
    assert!(peak(seconds(&left, 0.5, 1.0)) < 1e-3, "la gauche se tait");
    assert!(peak(seconds(&right, 0.5, 1.0)) > 0.1);
}

/// Oscillateur → panoramique 5.1 → sortie 5.1.
fn surround_patch(angle: f32) -> (Patch, ear_patch::NodeId) {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let pan = patch.add_node(ModuleKind::SurroundPan, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::SurroundOutput, [0.0, 0.0]);
    patch.set_param(pan, "angle", angle).unwrap();
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(pan, "in"))
        .unwrap();
    let outputs = ModuleKind::SurroundPan.outputs().iter();
    for (output, input) in outputs.zip(ModuleKind::SurroundOutput.inputs()) {
        assert_eq!(output.label, input.label);
        patch
            .connect(PortRef::new(pan, output.id), PortRef::new(out, input.id))
            .unwrap();
    }
    (patch, pan)
}

/// Niveau crête de chacun des six canaux.
fn surround_peaks(patch: &Patch) -> [f32; 6] {
    ear_engine::render_surround(patch, SR, 0.5, &[], Transport::default())
        .unwrap()
        .map(|channel| peak(&channel))
}

#[test]
fn the_surround_pan_reaches_each_speaker() {
    for (angle, speaker) in [(-30.0, 0), (30.0, 1), (0.0, 2), (-110.0, 4), (110.0, 5)] {
        let peaks = surround_peaks(&surround_patch(angle).0);
        for (channel, level) in peaks.into_iter().enumerate() {
            if channel == speaker {
                assert!(level > 0.3, "{angle}° : {peaks:?}");
            } else {
                assert!(level < 1e-3, "{angle}° : {peaks:?}");
            }
        }
    }
}

#[test]
fn the_lfe_channel_only_carries_lows() {
    let level = |tune: f32| {
        let (mut patch, pan) = surround_patch(0.0);
        let osc = patch.nodes()[0].id;
        patch.set_param(osc, "waveform", 0.0).unwrap();
        patch.set_param(osc, "tune", tune).unwrap();
        patch.set_param(pan, "lfe", 1.0).unwrap();
        let out = ear_engine::render_surround(&patch, SR, 1.0, &[], Transport::default()).unwrap();
        // Une fois le filtre établi.
        let settled = out[3].len() / 2;
        peak(&out[3][settled..]) / peak(&out[2][settled..])
    };
    // 33 Hz passe en entier, 262 Hz perd plus de 24 dB, 2 kHz disparaît.
    assert!((level(-36.0) - 1.0).abs() < 0.02, "{}", level(-36.0));
    assert!(level(0.0) < 0.06, "{}", level(0.0));
    assert!(level(36.0) < 1e-3, "{}", level(36.0));
}

#[test]
fn a_saw_lfo_turns_the_sound_around_the_listener() {
    let (mut patch, pan) = surround_patch(0.0);
    let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
    patch.set_param(lfo, "waveform", 1.0).unwrap();
    patch.set_param(lfo, "rate", 2.0).unwrap();
    patch
        .connect(PortRef::new(lfo, "out"), PortRef::new(pan, "angle"))
        .unwrap();
    // Un tour en une demi-seconde : chaque haut-parleur a son moment.
    let peaks = surround_peaks(&patch);
    for speaker in [0, 1, 2, 4, 5] {
        assert!(peaks[speaker] > 0.3, "{peaks:?}");
    }
}

#[test]
fn a_surround_patch_is_folded_down_to_stereo() {
    // Devant : au centre de la stéréo. À gauche ou derrière à gauche : à
    // gauche seulement.
    let [left, right] = stereo(&surround_patch(0.0).0);
    assert!(peak(&left) > 0.2);
    assert_eq!(left, right);
    for angle in [-30.0, -110.0] {
        let [left, right] = stereo(&surround_patch(angle).0);
        assert!(peak(&left) > 0.2 && peak(&right) < 1e-3, "{angle}°");
    }
}

#[test]
fn a_stereo_patch_only_uses_the_front_speakers() {
    let cables = [("out", "in"), ("right", "right")];
    let (mut patch, pan) = stereo_patch(ModuleKind::Pan, &cables);
    patch.set_param(pan, "pan", 0.4).unwrap();
    let channels = ear_engine::render_surround(&patch, SR, 0.5, &[], Transport::default()).unwrap();
    let [left, right] = stereo(&patch);
    assert_eq!(channels[0], left);
    assert_eq!(channels[1], right);
    for channel in &channels[2..] {
        assert_eq!(peak(channel), 0.0);
    }
}

#[test]
fn only_the_right_input_of_the_output_can_differ_from_the_left() {
    // Seule la sortie droite du panoramique est câblée, sur l'entrée droite.
    let (mut patch, pan) = stereo_patch(ModuleKind::Pan, &[("right", "right")]);
    patch.set_param(pan, "pan", 1.0).unwrap();
    let [left, right] = stereo(&patch);
    assert_eq!(peak(&left), 0.0);
    assert!(peak(&right) > 0.1);
}

#[test]
fn reverb_tails_differ_between_channels() {
    let cables = [("out", "in"), ("right", "right")];
    let (mut patch, reverb) = stereo_patch(ModuleKind::Reverb, &cables);
    patch.set_param(reverb, "mix", 1.0).unwrap();
    let [left, right] = stereo(&patch);
    assert!(peak(&left) > 0.01 && peak(&right) > 0.01);
    assert!(left != right, "les deux canaux sont décorrélés");
    assert!(left.iter().chain(&right).all(|x| x.is_finite()));

    // Câblée par sa seule sortie gauche, la réverbe reste mono.
    let (patch, _) = stereo_patch(ModuleKind::Reverb, &[("out", "in")]);
    let [left, right] = stereo(&patch);
    assert_eq!(left, right);
}

/// Source de notes → oscillateur sinus → VCA piloté par une enveloppe →
/// sortie. Renvoie le patch et la source.
fn played_by(source: ModuleKind) -> (Patch, ear_patch::NodeId) {
    let mut patch = Patch::new();
    let source = patch.add_node(source, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
    let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(osc, "waveform", 0.0).unwrap();
    patch.set_param(env, "sustain", 1.0).unwrap();
    for (from, from_port, to, to_port) in [
        (source, "pitch", osc, "pitch"),
        (source, "gate", env, "gate"),
        (osc, "out", vca, "in"),
        (env, "out", vca, "cv"),
        (vca, "out", out, "in"),
    ] {
        patch
            .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
            .unwrap();
    }
    (patch, source)
}

/// Niveau efficace d'une seconde de lecture, une fois l'attaque passée.
fn played_level(patch: &Patch) -> f32 {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let samples = render_with(patch, SR, 1.0, &[], playing).unwrap();
    let held = seconds(&samples, 0.5, 1.0);
    (held.iter().map(|x| x * x).sum::<f32>() / held.len() as f32).sqrt()
}

#[test]
fn a_piano_roll_plays_chords_without_any_keyboard() {
    let (mut patch, roll) = played_by(ModuleKind::PianoRoll);
    let note = |note| ear_patch::ClipNote {
        start: 0.0,
        length: 4.0,
        note,
        velocity: 1.0,
        controls: [0.0; 3],
    };
    patch
        .set_notes(roll, vec![note(60), note(64), note(67)])
        .unwrap();

    // Quatre voix (valeur par défaut) : les trois notes sonnent ensemble.
    let chord = played_level(&patch);
    // Une voix : une seule note. Trois sinus de fréquences différentes
    // portent trois fois sa puissance.
    patch.set_param(roll, "voices", 0.0).unwrap();
    let single = played_level(&patch);
    assert!(single > 0.1);
    assert!(
        (chord / single - 3f32.sqrt()).abs() < 0.1,
        "{chord} / {single}"
    );
}

#[test]
fn a_sequencer_chord_plays_several_notes_per_step() {
    let (mut patch, sequencer) = played_by(ModuleKind::Sequencer);
    // Noires liées : le pas tient toute la mesure d'analyse.
    patch.set_param(sequencer, "rate", 0.0).unwrap();
    patch.set_param(sequencer, "gate", 1.0).unwrap();
    let single = played_level(&patch);
    assert!(single > 0.1);
    // Accord majeur : trois notes.
    patch.set_param(sequencer, "chord", 3.0).unwrap();
    let chord = played_level(&patch);
    assert!(
        (chord / single - 3f32.sqrt()).abs() < 0.15,
        "{chord} / {single}"
    );
}

#[test]
fn a_mono_keyboard_stays_mono_next_to_a_polyphonic_piano_roll() {
    // Le clavier (une voix) et le piano roll (quatre voix) pilotent chacun
    // leur oscillateur : jouer deux touches ne fait sonner que la dernière.
    let (mut patch, _roll) = played_by(ModuleKind::PianoRoll);
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
    let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
    let out = patch
        .nodes()
        .iter()
        .find(|n| n.kind == ModuleKind::Output)
        .unwrap()
        .id;
    patch.set_param(osc, "waveform", 0.0).unwrap();
    patch.set_param(env, "sustain", 1.0).unwrap();
    for (from, from_port, to, to_port) in [
        (keyboard, "pitch", osc, "pitch"),
        (keyboard, "gate", env, "gate"),
        (osc, "out", vca, "in"),
        (env, "out", vca, "cv"),
        (vca, "out", out, "in"),
    ] {
        patch
            .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
            .unwrap();
    }
    let level = |events: &[NoteEvent]| {
        let samples = render(&patch, SR, 1.0, events).unwrap();
        let held = seconds(&samples, 0.5, 1.0);
        (held.iter().map(|x| x * x).sum::<f32>() / held.len() as f32).sqrt()
    };
    let one = level(&[NoteEvent::on(0.0, 60)]);
    let two = level(&[NoteEvent::on(0.0, 60), NoteEvent::on(0.01, 67)]);
    assert!(one > 0.1);
    assert!((two / one - 1.0).abs() < 0.05, "{two} / {one}");
}

#[test]
fn a_recorder_receives_what_is_plugged_into_it() {
    // Séquenceur → oscillateur → panoramique à droite → enregistreur ; la
    // sortie générale ne reçoit rien.
    let mut patch = Patch::new();
    let sequencer = patch.add_node(ModuleKind::Sequencer, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let pan = patch.add_node(ModuleKind::Pan, [0.0, 0.0]);
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
    patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(pan, "pan", 1.0).unwrap();
    for (from, from_port, to, to_port) in [
        (sequencer, "pitch", osc, "pitch"),
        (osc, "out", pan, "in"),
        (pan, "out", recorder, "in"),
        (pan, "right", recorder, "right"),
    ] {
        patch
            .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
            .unwrap();
    }
    let channels = render_recorder(&patch, &[], recorder, 48_000, 0.5, None, 120.0).unwrap();
    let [left, right] = &channels[..] else {
        panic!("deux canaux attendus");
    };
    assert_eq!((left.len(), right.len()), (24_000, 24_000));
    assert!(peak(left) < 1e-3, "tout est à droite");
    assert!(peak(right) > 0.1);
    // Le rendu est déterministe, et la sortie générale reste muette.
    let again = render_recorder(&patch, &[], recorder, 48_000, 0.5, None, 120.0).unwrap();
    assert_eq!(again, channels);
    assert!(peak(&render(&patch, 48_000, 0.5, &[]).unwrap()) == 0.0);
    // Avec la fin du morceau, le rendu va jusqu'à elle : une mesure de
    // quatre temps à 120, deux secondes. L'oscillateur ne s'éteint pas : la
    // suite est gardée, mais pas sans fin.
    let song = render_recorder(&patch, &[], recorder, 48_000, 0.5, Some(4.0), 120.0).unwrap();
    assert!(song[1].len() >= 2 * 48_000 && song[1].len() < 11 * 48_000);
    assert_eq!(song[1][..24_000], right[..]);
    // Un module qui n'est pas un enregistreur est refusé.
    assert!(render_recorder(&patch, &[], osc, 48_000, 0.5, None, 120.0).is_err());
}

#[test]
fn a_recorder_inside_a_group_is_reached_by_its_path() {
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(recorder, "in"))
        .unwrap();
    let group = patch.group(&[osc, recorder]).unwrap();
    let channels = render_recorder(&patch, &[group], recorder, 48_000, 0.1, None, 120.0).unwrap();
    assert!(peak(&channels[0]) > 0.1);
    assert_eq!(
        channels[0], channels[1],
        "sans câble à droite, la gauche des deux côtés"
    );
    // Le moteur temps réel publie le même signal.
    let (handle, mut engine) = engine(48_000.0);
    engine.install(compile(&patch).unwrap());
    engine.process(&mut [0.0; 480]);
    assert_eq!(handle.meters().record_head(0), 480);
}

#[test]
fn a_cable_on_a_param_jack_moves_the_setting() {
    // Oscillateur vers la sortie, volume à zéro : silence.
    let mut patch = Patch::new();
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch
        .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
        .unwrap();
    patch.set_param(out, "volume", 0.0).unwrap();
    let silent = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();
    assert_eq!(peak(&silent), 0.0);

    // Un signal constant de 1 (module « Maths » sans entrée, décalage à 1)
    // sur la prise du volume le pousse au maximum.
    let constant = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    patch.set_param(constant, "offset", 1.0).unwrap();
    patch
        .connect(
            PortRef::new(constant, "out"),
            PortRef::new(out, "param:volume"),
        )
        .unwrap();
    let modulated = render(&patch, SR, 0.1, &[NoteEvent::on(0.0, 60)]).unwrap();
    assert!(peak(&modulated[2_400..]) > 0.5, "{}", peak(&modulated));
}

/// Nombre de fronts montants d'un signal.
fn rising_edges(samples: &[f32]) -> usize {
    samples
        .windows(2)
        .filter(|w| w[0] < 0.5 && w[1] >= 0.5)
        .count()
}

#[test]
fn the_tempo_module_sets_the_pace_of_the_patch() {
    // Les temps du module « Tempo », rendus audibles par un module « Maths ».
    let mut patch = Patch::new();
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .connect(PortRef::new(tempo, "beat"), PortRef::new(math, "a"))
        .unwrap();
    patch
        .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
        .unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };

    // Au tempo du module (120 par défaut), quatre temps en deux secondes.
    let beats = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert_eq!(rising_edges(&beats) + 1, 4, "le premier temps part ouvert");

    // À 240, le module double la cadence, quel que soit le tempo de l'hôte.
    patch.set_param(tempo, "bpm", 240.0).unwrap();
    let faster = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert_eq!(rising_edges(&faster) + 1, 8);

    // Lecture arrêtée : pas de temps.
    let stopped = render_with(&patch, SR, 1.0, &[], Transport::default()).unwrap();
    assert_eq!(peak(&stopped), 0.0);
}

/// Fronts du gate d'un séquenceur rendus pendant deux secondes ; le second
/// module « Tempo », à 60 bpm, le cadence si `clocked`.
fn sequencer_steps(clocked: bool) -> usize {
    let mut patch = Patch::new();
    patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    let slow = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    patch.set_param(slow, "bpm", 60.0).unwrap();
    let sequencer = patch.add_node(ModuleKind::Sequencer, [0.0, 0.0]);
    let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    if clocked {
        patch
            .connect(
                PortRef::new(slow, "position"),
                PortRef::new(sequencer, "clock"),
            )
            .unwrap();
    }
    patch
        .connect(PortRef::new(sequencer, "gate"), PortRef::new(math, "a"))
        .unwrap();
    patch
        .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
        .unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let gate = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    rising_edges(&gate) + 1
}

#[test]
fn a_second_tempo_module_is_a_clock_of_its_own() {
    // Au tempo du patch (120) : quatre doubles croches par temps, quatre
    // temps en deux secondes.
    assert_eq!(sequencer_steps(false), 16);
    // Branché sur la position du second module (60) : deux fois moins.
    assert_eq!(sequencer_steps(true), 8);
}

#[test]
fn a_curve_plugged_into_a_setting_gives_its_value() {
    // Une courbe à 240 sur la prise du tempo : le module bat à 240, et non
    // à 120 décalé.
    let mut patch = Patch::new();
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
    patch.set_program(curve, "240@1m".to_owned()).unwrap();
    let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .connect(PortRef::new(curve, "out"), PortRef::new(tempo, "param:bpm"))
        .unwrap();
    patch
        .connect(PortRef::new(tempo, "beat"), PortRef::new(math, "a"))
        .unwrap();
    patch
        .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
        .unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let beats = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert_eq!(rising_edges(&beats) + 1, 8);
}

#[test]
fn a_curve_follows_playback_or_its_trigger() {
    // Une rampe de 0 à 1 en une seconde, rendue audible.
    let mut patch = Patch::new();
    let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
    patch.set_program(curve, "0..1@1s 1@1s".to_owned()).unwrap();
    patch.set_param(curve, "loop", 0.0).unwrap();
    let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .connect(PortRef::new(curve, "out"), PortRef::new(math, "a"))
        .unwrap();
    patch
        .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
        .unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let ramp = render_with(&patch, SR, 1.5, &[], playing).unwrap();
    let at = |t: f32| ramp[(t * SR as f32) as usize];
    assert!(at(0.0).abs() < 0.01 && (at(0.5) / at(1.2) - 0.5).abs() < 0.05);
    // Arrêtée, la courbe reste à sa première valeur.
    let stopped = render_with(&patch, SR, 0.5, &[], Transport::default()).unwrap();
    assert_eq!(peak(&stopped), 0.0);
    // Déclenchée par les temps du tempo (120 : toutes les demi-secondes),
    // elle repart du début à chacun.
    let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
    patch
        .connect(PortRef::new(tempo, "beat"), PortRef::new(curve, "trigger"))
        .unwrap();
    let triggered = render_with(&patch, SR, 1.5, &[], playing).unwrap();
    let at = |t: f32| triggered[(t * SR as f32) as usize];
    assert!(at(0.45) > at(0.55), "relancée au deuxième temps");
}

/// Patch où la sortie `output` d'un module « Motif » est rendue audible.
fn pattern_patch(text: &str, output: &str) -> (Patch, ear_patch::NodeId) {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    patch.set_program(pattern, text.to_owned()).unwrap();
    let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .connect(PortRef::new(pattern, output), PortRef::new(math, "a"))
        .unwrap();
    patch
        .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
        .unwrap();
    (patch, pattern)
}

#[test]
fn a_pattern_plays_its_notes_cycle_after_cycle() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // À 120 bpm, un cycle (une mesure) dure deux secondes : quatre pas
    // d'une demi-seconde.
    let (mut patch, pattern) = pattern_patch("c4 ~ e4 <g4 c5>", "pitch");
    let pitch = render_with(&patch, SR, 4.0, &[], playing).unwrap();
    let at = |t: f64| pitch[(t * f64::from(SR)) as usize];
    assert!(at(0.25).abs() < 1e-6);
    assert!((at(1.25) - 4.0 / 12.0).abs() < 1e-6);
    assert!((at(1.75) - 7.0 / 12.0).abs() < 1e-6, "premier cycle : sol");
    assert!((at(3.75) - 1.0).abs() < 1e-6, "second cycle : do aigu");
    patch.set_param(pattern, "transpose", 12.0).unwrap();
    let pitch = render_with(&patch, SR, 1.0, &[], playing).unwrap();
    assert!(
        (pitch[SR as usize / 4] - 1.0).abs() < 1e-6,
        "transposé d'une octave"
    );

    let (patch, _) = pattern_patch("c4 ~ e4 <g4 c5>", "gate");
    let gate = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert_eq!(peak(seconds(&gate, 0.05, 0.45)), 1.0);
    assert_eq!(peak(seconds(&gate, 0.55, 0.95)), 0.0, "le silence");
    // Arrêté, le motif se tait.
    let stopped = render_with(&patch, SR, 1.0, &[], Transport::default()).unwrap();
    assert_eq!(peak(&stopped), 0.0);
}

#[test]
fn a_pattern_chord_takes_one_voice_per_note() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // La sortie reçoit la somme des voix : trois gates ouverts ensemble.
    let (patch, _) = pattern_patch("[c4,e4,g4] c4", "gate");
    let gate = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert_eq!(peak(seconds(&gate, 0.1, 0.9)), 3.0);
    assert_eq!(peak(seconds(&gate, 1.1, 1.9)), 1.0);
}

#[test]
fn a_pattern_gives_each_note_its_velocity_and_duration() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // Deux pas d'une seconde.
    let (patch, _) = pattern_patch("c4:v0.5 e4:d0.5", "velocity");
    let velocity = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    let at = |t: f64| velocity[(t * f64::from(SR)) as usize];
    assert!((at(0.5) - 0.5).abs() < 1e-6);
    assert!((at(1.25) - 1.0).abs() < 1e-6);
    // Après sa note, la vélocité reste celle de la dernière jouée.
    assert!((at(1.75) - 1.0).abs() < 1e-6);

    let (patch, _) = pattern_patch("c4:v0.5 e4:d0.5", "gate");
    let gate = render_with(&patch, SR, 2.0, &[], playing).unwrap();
    assert_eq!(peak(seconds(&gate, 1.05, 1.45)), 1.0);
    assert_eq!(
        peak(seconds(&gate, 1.55, 1.95)),
        0.0,
        "la note s'arrête à mi-pas"
    );
}

#[test]
fn a_pattern_gives_its_free_controls_to_its_own_outputs() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // Deux pas d'une seconde ; chaque réglage sort par sa prise.
    let text = "c4:x0.5:y-1 e4:z0.25:d0.5";
    for (port, first, second) in [("x", 0.5, 0.0), ("y", -1.0, 0.0), ("z", 0.0, 0.25)] {
        let (patch, _) = pattern_patch(text, port);
        let out = render_with(&patch, SR, 2.0, &[], playing).unwrap();
        let at = |t: f64| out[(t * f64::from(SR)) as usize];
        assert!((at(0.5) - first).abs() < 1e-6, "{port} : {}", at(0.5));
        assert!((at(1.25) - second).abs() < 1e-6, "{port} : {}", at(1.25));
        // Tenu pendant le silence qui suit la note.
        assert!((at(1.75) - second).abs() < 1e-6, "{port} : {}", at(1.75));
    }
}

#[test]
fn an_envelope_peaks_at_the_velocity_of_its_note() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let envelope_peak = |text: &str, wired: bool| {
        let mut patch = Patch::new();
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        patch.set_program(pattern, text.to_owned()).unwrap();
        let envelope = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
        patch.set_param(envelope, "attack", 0.01).unwrap();
        patch.set_param(envelope, "sustain", 1.0).unwrap();
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_param(out, "volume", 1.0).unwrap();
        patch
            .connect(
                PortRef::new(pattern, "gate"),
                PortRef::new(envelope, "gate"),
            )
            .unwrap();
        if wired {
            patch
                .connect(
                    PortRef::new(pattern, "velocity"),
                    PortRef::new(envelope, "velocity"),
                )
                .unwrap();
        }
        let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
        patch
            .connect(PortRef::new(envelope, "out"), PortRef::new(math, "a"))
            .unwrap();
        patch
            .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
            .unwrap();
        let level = render_with(&patch, SR, 2.0, &[], playing).unwrap();
        (
            peak(seconds(&level, 0.2, 0.9)),
            peak(seconds(&level, 1.2, 1.9)),
        )
    };
    let (soft, loud) = envelope_peak("c4:v0.25 c4", true);
    assert!((soft - 0.25).abs() < 0.01, "{soft}");
    assert!((loud - 1.0).abs() < 0.01, "{loud}");
    // Sans câble, rien ne change.
    let (soft, _) = envelope_peak("c4:v0.25 c4", false);
    assert!((soft - 1.0).abs() < 0.01, "{soft}");
}

/// Partie mono de [`mono_next_to_chords`] : un piano roll d'une voix joue un
/// la tenu, par un VCA, sur `port` de `target`.
fn mono_part(patch: &mut Patch, target: ear_patch::NodeId, port: &str) {
    let note = ear_patch::ClipNote {
        start: 0.0,
        length: 4.0,
        note: 69,
        velocity: 1.0,
        controls: [0.0; 3],
    };
    let roll = patch.add_node(ModuleKind::PianoRoll, [0.0, 0.0]);
    let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
    let env = patch.add_node(ModuleKind::Envelope, [0.0, 0.0]);
    let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
    patch.set_notes(roll, vec![note]).unwrap();
    patch.set_param(roll, "voices", 0.0).unwrap();
    patch.set_param(osc, "waveform", 0.0).unwrap();
    patch.set_param(env, "sustain", 1.0).unwrap();
    for (from, from_port, to, to_port) in [
        (roll, "pitch", osc, "pitch"),
        (roll, "gate", env, "gate"),
        (osc, "out", vca, "in"),
        (env, "out", vca, "cv"),
        (vca, "out", target, port),
    ] {
        patch
            .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
            .unwrap();
    }
}

/// Un accord muet (piano roll à quatre voix → oscillateur → VCA à gain nul)
/// branché sur `chord_port` d'un mixeur, à côté d'une partie mono sur son
/// entrée 2 : le mixeur devient polyphonique. Sans `chord_port`, l'accord
/// est retiré et le patch reste monophonique.
fn mono_next_to_chords(chord_port: Option<&str>) -> Patch {
    let mut patch = Patch::new();
    let mut chord_vca = None;
    if chord_port.is_some() {
        let roll;
        (patch, roll) = played_by(ModuleKind::PianoRoll);
        let note = |note| ear_patch::ClipNote {
            start: 0.0,
            length: 4.0,
            note,
            velocity: 1.0,
            controls: [0.0; 3],
        };
        patch
            .set_notes(roll, vec![note(60), note(64), note(67)])
            .unwrap();
        let find = |kind| patch.nodes().iter().find(|n| n.kind == kind).unwrap().id;
        let (vca, out) = (find(ModuleKind::Vca), find(ModuleKind::Output));
        patch.remove_node(out).unwrap();
        patch.set_param(vca, "gain", 0.0).unwrap();
        chord_vca = Some(vca);
    }
    let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch
        .connect(PortRef::new(mixer, "out"), PortRef::new(out, "in"))
        .unwrap();
    if let (Some(vca), Some(port)) = (chord_vca, chord_port) {
        patch
            .connect(PortRef::new(vca, "out"), PortRef::new(mixer, port))
            .unwrap();
    }
    mono_part(&mut patch, mixer, "in2");
    patch
}

#[test]
fn a_mono_part_mixed_with_chords_keeps_its_level() {
    let alone = played_level(&mono_next_to_chords(None));
    assert!(alone > 0.1);
    // L'accord sur une autre entrée du mixeur, puis sur la même entrée.
    for port in ["in1", "in2"] {
        let mixed = played_level(&mono_next_to_chords(Some(port)));
        let db = 20.0 * (mixed / alone).log10();
        assert!(db.abs() < 1.0, "{port} : {db} dB");
    }
}

#[test]
fn a_pattern_follows_the_time_signature_of_the_song() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // En 3/4 à 120 bpm, un cycle dure trois temps : une seconde et demie,
    // trois pas d'une demi-seconde. En 4/4, les mêmes pas durent deux
    // tiers de seconde.
    let (mut patch, _) = pattern_patch("c4 e4 g4", "pitch");
    patch.set_time_signature("3/4".parse().unwrap());
    let pitch = render_with(&patch, SR, 3.0, &[], playing).unwrap();
    let at = |t: f64| pitch[(t * f64::from(SR)) as usize];
    assert!(at(0.25).abs() < 1e-6);
    assert!((at(0.75) - 4.0 / 12.0).abs() < 1e-6);
    assert!((at(1.25) - 7.0 / 12.0).abs() < 1e-6);
    assert!(at(1.75).abs() < 1e-6, "second cycle au quatrième temps");
    // Un piano roll d'une mesure boucle de même tous les trois temps.
    let mut patch = Patch::new();
    let roll = patch.add_node(ModuleKind::PianoRoll, [0.0, 0.0]);
    let note = |start: f32, note: u8| ear_patch::ClipNote {
        start,
        length: 1.0,
        note,
        velocity: 1.0,
        controls: [0.0; 3],
    };
    patch
        .set_notes(roll, vec![note(0.0, 60), note(2.0, 72)])
        .unwrap();
    let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .connect(PortRef::new(roll, "pitch"), PortRef::new(math, "a"))
        .unwrap();
    patch
        .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
        .unwrap();
    patch.set_time_signature("3/4".parse().unwrap());
    let pitch = render_with(&patch, SR, 3.0, &[], playing).unwrap();
    let at = |t: f64| pitch[(t * f64::from(SR)) as usize];
    assert!((at(1.25) - 1.0).abs() < 1e-6, "troisième temps : do aigu");
    assert!(
        at(1.75).abs() < 1e-6,
        "la boucle reprend au quatrième temps"
    );
}

#[test]
fn a_pattern_plays_the_phrases_it_calls() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // Deux pas d'une seconde : un do, puis la phrase une octave plus haut,
    // deux notes d'une demi-seconde.
    let (mut patch, _) = pattern_patch("c4 $theme+12", "pitch");
    let phrases = patch.add_node(ModuleKind::Phrases, [0.0, 300.0]);
    let render = |patch: &Patch| render_with(patch, SR, 2.0, &[], playing).unwrap();
    let at = |pitch: &[f32], t: f64| pitch[(t * f64::from(SR)) as usize];
    // La phrase n'existe pas encore : elle reste muette, le do joue.
    let silent = render(&patch);
    assert!(at(&silent, 0.5).abs() < 1e-6);
    patch
        .set_program(phrases, "theme: e4 g4".to_owned())
        .unwrap();
    let pitch = render(&patch);
    assert!(at(&pitch, 0.5).abs() < 1e-6);
    assert!((at(&pitch, 1.25) - 16.0 / 12.0).abs() < 1e-6);
    assert!((at(&pitch, 1.75) - 19.0 / 12.0).abs() < 1e-6);
    // Corriger la phrase corrige le motif.
    patch.set_program(phrases, "theme: f4".to_owned()).unwrap();
    assert!((at(&render(&patch), 1.5) - 17.0 / 12.0).abs() < 1e-6);
}

#[test]
fn a_pattern_that_waits_plays_only_on_its_cues() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // Une mesure de deux secondes, dont le gate reste ouvert.
    let (mut patch, pattern) = pattern_patch("c4", "gate");
    let gates = |patch: &Patch| -> Vec<bool> {
        let gate = render_with(patch, SR, 12.0, &[], playing).unwrap();
        let middle = |bar: usize| gate[(bar * 2 + 1) * SR as usize];
        (0..6).map(|bar| middle(bar) > 0.5).collect()
    };
    assert_eq!(gates(&patch), [true; 6]);
    // Il attend son départ : sans départ, il se tait.
    patch.set_param(pattern, "cued", 1.0).unwrap();
    assert_eq!(gates(&patch), [false; 6]);
    // Un départ à la mesure 2, et un autre tenu sur les mesures 4 et 5.
    patch.set_cues(pattern, "2 4-5").unwrap();
    assert_eq!(gates(&patch), [false, true, false, true, true, false]);
    // Un texte de deux mesures va au bout, puis reprend tant que le départ
    // dure à sa fin.
    patch.set_program(pattern, "<c4 d4>".to_owned()).unwrap();
    assert_eq!(gates(&patch), [false, true, true, true, true, false]);
    // Le réglage « Départ », tenu : il joue dès le début, en boucle.
    patch.set_cues(pattern, "").unwrap();
    patch.set_param(pattern, "start", 1.0).unwrap();
    assert_eq!(gates(&patch), [true; 6]);
}

#[test]
fn a_track_plays_on_the_cues_of_its_group_and_of_its_button() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let (mut patch, pattern) = pattern_patch("c4", "gate");
    let gates = |patch: &Patch| -> Vec<bool> {
        let gate = render_with(patch, SR, 12.0, &[], playing).unwrap();
        let middle = |bar: usize| gate[(bar * 2 + 1) * SR as usize];
        (0..6).map(|bar| middle(bar) > 0.5).collect()
    };
    // Groupée, la piste attend ; les départs du groupe s'ajoutent aux siens.
    let group = patch.group_tracks(&[vec![pattern]]).unwrap();
    assert_eq!(gates(&patch), [false; 6]);
    patch.set_cues(pattern, "2").unwrap();
    let cues = ear_patch::Cues::parse("4-5").unwrap();
    patch.set_track_group_cues(group, &cues);
    assert_eq!(gates(&patch), [false, true, false, true, true, false]);
    // Le départ du groupe, tenu depuis la « Box » : elle joue en boucle.
    patch.set_track_group_live(group, true);
    assert_eq!(gates(&patch), [true; 6]);
    // Sortie du groupe, elle n'a plus que ses départs ; lancée seule depuis
    // la « Box », elle joue de nouveau en boucle.
    patch.ungroup_track(&[pattern]);
    assert_eq!(gates(&patch), [false, true, false, false, false, false]);
    patch.launch_track(&[pattern], true);
    assert_eq!(gates(&patch), [true; 6]);
}

#[test]
fn a_cue_starts_the_section_it_is_given_in() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // Deux sections de deux mesures ; A joue un do grave, B un do aigu.
    let (mut patch, pattern) = pattern_patch("A: c3\nB: c5", "pitch");
    patch.set_form("A@2 B@2".to_owned()).unwrap();
    patch.set_param(pattern, "cued", 1.0).unwrap();
    patch.set_cues(pattern, "2 3").unwrap();
    let pitch = render_with(&patch, SR, 8.0, &[], playing).unwrap();
    let middle = |bar: usize| pitch[(bar * 2 + 1) * SR as usize];
    // Le départ de la mesure 2 lance A, celui de la mesure 3 lance B.
    assert!(middle(2) - middle(1) > 1.5, "{} {}", middle(1), middle(2));
    // Un séquenceur et un piano roll attendent aussi leur départ.
    for kind in [ModuleKind::Sequencer, ModuleKind::PianoRoll] {
        let mut patch = Patch::new();
        let source = patch.add_node(kind, [0.0, 0.0]);
        let math = patch.add_node(ModuleKind::Math, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_param(out, "volume", 1.0).unwrap();
        patch
            .connect(PortRef::new(math, "out"), PortRef::new(out, "in"))
            .unwrap();
        if kind == ModuleKind::PianoRoll {
            let note = ear_patch::ClipNote {
                start: 0.0,
                length: 4.0,
                note: 60,
                velocity: 1.0,
                controls: [0.0; 3],
            };
            patch.set_notes(source, vec![note]).unwrap();
        } else {
            patch.set_param(source, "gate", 1.0).unwrap();
        }
        patch
            .connect(PortRef::new(source, "gate"), PortRef::new(math, "a"))
            .unwrap();
        patch.set_param(source, "cued", 1.0).unwrap();
        patch.set_cues(source, "2").unwrap();
        let gate = render_with(&patch, SR, 6.0, &[], playing).unwrap();
        let open: Vec<bool> = (0..3)
            .map(|bar| gate[(bar * 2 + 1) * SR as usize - 100].abs() > 0.1)
            .collect();
        assert_eq!(open, [false, true, false], "{kind:?}");
    }
}

#[test]
fn percussions_that_wait_strike_only_on_their_cues() {
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let mut patch = Patch::new();
    let drums = patch.add_node(ModuleKind::Percussion, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_program(drums, "bd*4".to_owned()).unwrap();
    patch
        .connect(PortRef::new(drums, "out"), PortRef::new(out, "in"))
        .unwrap();
    patch.set_param(drums, "cued", 1.0).unwrap();
    patch.set_cues(drums, "3").unwrap();
    let sound = render_with(&patch, SR, 8.0, &[], playing).unwrap();
    // Deux secondes par mesure : rien avant la troisième, puis les coups.
    assert!(peak(seconds(&sound, 0.0, 3.9)) < 1e-4);
    assert!(peak(seconds(&sound, 4.0, 4.5)) > 0.05);
    assert!(peak(seconds(&sound, 5.5, 6.0)) > 0.05);
    // La mesure d'après, plus de coup : seulement la fin du dernier.
    assert!(peak(seconds(&sound, 7.0, 8.0)) < 1e-2);
}

#[test]
fn a_microphone_and_a_recorder_play_back_what_they_recorded() {
    // Deux secondes d'une rampe, des deux côtés : la prise.
    let path = std::env::temp_dir().join(format!("ear-take-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for frame in 0..96_000 {
        writer.write_sample(frame as f32 / 96_000.0).unwrap();
        writer.write_sample(frame as f32 / 96_000.0).unwrap();
    }
    writer.finalize().unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let stereo = |patch: &Patch, transport: Transport| {
        ear_engine::render_stereo(patch, 48_000, 3.0, &[], transport).unwrap()
    };

    // L'enregistreur : rien tant qu'il n'a rien enregistré, puis sa prise
    // sur ses deux sorties, calée sur le morceau comme une bande son.
    let mut patch = Patch::new();
    let recorder = patch.add_node(ModuleKind::Recorder, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    for (from, to) in [("out", "in"), ("right", "right")] {
        patch
            .connect(PortRef::new(recorder, from), PortRef::new(out, to))
            .unwrap();
    }
    let [left, _] = stereo(&patch, playing);
    assert_eq!(peak(&left), 0.0);
    patch
        .set_sample(recorder, Some(path.display().to_string()))
        .unwrap();
    let [left, right] = stereo(&patch, playing);
    assert!((left[48_000] - 0.5).abs() < 1e-3, "{}", left[48_000]);
    assert!((right[48_000] - 0.5).abs() < 1e-3, "{}", right[48_000]);
    assert_eq!(peak(&left[97_000..]), 0.0, "la prise est finie");
    let [left, _] = stereo(&patch, Transport::default());
    assert_eq!(peak(&left), 0.0, "à l'arrêt, rien");
    // Ses réglages sont ceux d'une bande son : à mi-niveau, depuis une
    // demi-seconde du début.
    patch.set_param(recorder, "level", 0.5).unwrap();
    patch.set_param(recorder, "offset", 0.5).unwrap();
    let [left, _] = stereo(&patch, playing);
    assert!((left[48_000] - 0.375).abs() < 1e-3, "{}", left[48_000]);

    // Le micro : sa prise sur son unique sortie, à son gain.
    let mut patch = Patch::new();
    let mic = patch.add_node(ModuleKind::Microphone, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .connect(PortRef::new(mic, "out"), PortRef::new(out, "in"))
        .unwrap();
    patch
        .set_sample(mic, Some(path.display().to_string()))
        .unwrap();
    patch.set_param(mic, "gain", 2.0).unwrap();
    let [left, _] = stereo(&patch, playing);
    assert!((left[48_000] - 1.0).abs() < 2e-3, "{}", left[48_000]);
    // Il attend son départ : sans départ, rien.
    patch.set_param(mic, "cued", 1.0).unwrap();
    let [left, _] = stereo(&patch, playing);
    assert_eq!(peak(&left), 0.0);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_cued_soundtrack_starts_on_the_grain_of_its_cues() {
    // Un dixième de seconde d'un niveau constant.
    let path = std::env::temp_dir().join(format!("ear-grain-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..4_800 {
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
    patch.set_param(track, "cued", 1.0).unwrap();
    // Au temps, avec un départ tenu sur les temps 2 et 3 de la mesure 1 : à
    // 120, le son part à 0,5 s, reprend à 1 s, et pas après.
    patch.set_param(track, "grain", 2.0).unwrap();
    patch.set_cues(track, "1.2-1.3").unwrap();
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let [sound, _] = ear_engine::render_stereo(&patch, 48_000, 3.0, &[], playing).unwrap();
    let heard = |from: f64, to: f64| peak(seconds(&sound, from, to));
    assert_eq!(heard(0.0, 0.49), 0.0);
    assert!(heard(0.52, 0.58) > 0.4);
    assert!(heard(0.7, 0.99) < 1e-3);
    assert!(heard(1.02, 1.08) > 0.4);
    assert!(heard(1.2, 3.0) < 1e-3);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_soundtrack_changes_speed_without_jumping_in_its_file() {
    // Quatre secondes d'un niveau qui monte : il dit où en est la lecture.
    let path = std::env::temp_dir().join(format!("ear-jack-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for frame in 0..192_000 {
        writer.write_sample(frame as f32 / 192_000.0).unwrap();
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
    // La vitesse a sa prise : elle se règle sans recompiler le patch.
    let speed = ModuleKind::Soundtrack.param_index("speed").unwrap();
    assert!(ModuleKind::Soundtrack.input_of_param(speed).is_some());
    assert!(ModuleKind::Microphone.input_of_param(speed).is_some());

    let (mut handle, mut engine) = ear_engine::engine(48_000.0);
    handle.set_patch(&patch).unwrap();
    handle.set_playback(true, 120.0).unwrap();
    let mut play = |seconds: f64| {
        let mut sound = vec![0.0; (seconds * 48_000.0) as usize];
        engine.process(&mut sound);
        sound
    };
    // Une seconde à la vitesse du fichier : le quart du chemin.
    let sound = play(1.0);
    let before = *sound.last().unwrap();
    assert!((before - 0.25).abs() < 0.01, "{before}");
    // Deux fois plus vite : la lecture continue de là, sans saut, et fait
    // en une seconde le chemin de deux.
    handle.set_param(track, speed, 2.0).unwrap();
    let sound = play(1.0);
    assert!((sound[0] - before).abs() < 0.01, "{}", sound[0]);
    let after = *sound.last().unwrap();
    assert!((after - 0.75).abs() < 0.02, "{after}");
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_faster_or_slower_soundtrack_keeps_its_pitch() {
    // Deux secondes d'un la grave, 220 Hz.
    let path = std::env::temp_dir().join(format!("ear-speed-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for frame in 0..96_000 {
        let phase = std::f32::consts::TAU * 220.0 * frame as f32 / 48_000.0;
        writer.write_sample(0.5 * phase.sin()).unwrap();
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
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    // Passages par zéro en montant, par seconde : la hauteur.
    let pitch = |sound: &[f32]| {
        let rising = sound.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0);
        rising.count() as f32 * 48_000.0 / sound.len() as f32
    };
    for (speed, lasts) in [(2.0, 1.0), (0.5, 4.0), (1.5, 2.0 / 1.5)] {
        patch.set_param(track, "speed", speed).unwrap();
        let [sound, _] = ear_engine::render_stereo(&patch, 48_000, 5.0, &[], playing).unwrap();
        // Le son dure moins ou plus longtemps…
        let end = (lasts * 48_000.0) as usize;
        assert_eq!(peak(&sound[end + 480..]), 0.0, "vitesse {speed}");
        let heard = &sound[4_800..end - 4_800];
        // … à la même hauteur, et sans trou ni bosse d'un grain à l'autre.
        let pitch = pitch(heard);
        assert!((pitch - 220.0).abs() < 3.0, "vitesse {speed} : {pitch} Hz");
        for window in heard.chunks(480) {
            let level = peak(window);
            assert!((0.4..0.6).contains(&level), "vitesse {speed} : {level}");
        }
    }
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_soundtrack_plays_its_file_in_time_with_the_song() {
    // Deux secondes : une rampe à gauche, la même à l'envers à droite.
    let path = std::env::temp_dir().join(format!("ear-track-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for frame in 0..96_000 {
        writer.write_sample(frame as f32 / 96_000.0).unwrap();
        writer.write_sample(-(frame as f32) / 96_000.0).unwrap();
    }
    writer.finalize().unwrap();

    let mut patch = Patch::new();
    let track = patch.add_node(ModuleKind::Soundtrack, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .set_sample(track, Some(path.display().to_string()))
        .unwrap();
    for port in ["out", "right"] {
        let to = if port == "out" { "in" } else { "right" };
        patch
            .connect(PortRef::new(track, port), PortRef::new(out, to))
            .unwrap();
    }
    let playing = |beats: f64| Transport {
        playing: true,
        tempo: 120.0,
        beats,
    };
    let stereo = |patch: &Patch, seconds: f64, transport: Transport| {
        ear_engine::render_stereo(patch, 48_000, seconds, &[], transport).unwrap()
    };
    // À l'arrêt, rien ; en lecture, le fichier depuis son début, sur ses
    // deux canaux.
    let [left, _] = stereo(&patch, 0.5, Transport::default());
    assert_eq!(peak(&left), 0.0);
    let [left, right] = stereo(&patch, 3.0, playing(0.0));
    assert!((left[48_000] - 0.5).abs() < 1e-3, "{}", left[48_000]);
    assert!((right[48_000] + 0.5).abs() < 1e-3, "{}", right[48_000]);
    assert_eq!(peak(&left[97_000..]), 0.0, "le son est fini");
    assert_eq!(peak(&right[97_000..]), 0.0, "le son est fini");
    // La lecture placée au deuxième temps, à 120 : une demi-seconde plus loin.
    let [left, _] = stereo(&patch, 0.5, playing(1.0));
    assert!((left[4_800] - 0.3).abs() < 1e-3, "{}", left[4_800]);

    // Une demi-seconde de silence, puis une seconde prise à 0,5 s du début,
    // avec un fondu de sortie d'une demi-seconde, à mi-niveau.
    for (param, value) in [
        ("offset", 0.5),
        ("length", 1.0),
        ("fade_out", 0.5),
        ("level", 0.5),
    ] {
        patch.set_param(track, param, value).unwrap();
    }
    let [left, _] = stereo(&patch, 2.0, playing(0.0));
    assert!((left[24_000] - 0.25).abs() < 1e-3, "{}", left[24_000]);
    assert!(
        (left[36_000] - 0.3125 * 0.5).abs() < 1e-3,
        "{}",
        left[36_000]
    );
    assert_eq!(peak(&left[48_100..]), 0.0);
    patch.set_param(track, "offset", -0.5).unwrap();
    let [left, _] = stereo(&patch, 2.0, playing(0.0));
    assert_eq!(peak(&left[..23_900]), 0.0, "le silence d'avant");
    assert!((left[48_000] - 0.125).abs() < 1e-3, "{}", left[48_000]);

    // En attente de son départ : il commence au début de la mesure où il
    // est donné, la deuxième (deux secondes à 120).
    patch.set_param(track, "offset", 0.0).unwrap();
    patch.set_param(track, "fade_out", 0.0).unwrap();
    patch.set_param(track, "cued", 1.0).unwrap();
    patch.set_cues(track, "2").unwrap();
    let [left, _] = stereo(&patch, 4.0, playing(0.0));
    assert_eq!(peak(&left[..95_900]), 0.0, "rien avant le départ");
    assert!((left[96_000 + 24_000] - 0.125).abs() < 1e-3);
    assert_eq!(peak(&left[96_000 + 48_500..]), 0.0, "joué une fois");
    std::fs::remove_file(&path).unwrap();
}

/// Un fichier d'une seconde dont le niveau monte de 0 à 1 : il dit où en
/// est la lecture.
fn ramp_file(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("ear-{name}-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for frame in 0..48_000 {
        writer.write_sample(frame as f32 / 48_000.0).unwrap();
    }
    writer.finalize().unwrap();
    path
}

#[test]
fn a_sound_follows_the_song_until_notes_play_it_at_their_pitch() {
    let path = ramp_file("sound");
    let mut patch = Patch::new();
    let sound = patch.add_node(ModuleKind::Sound, [0.0, 0.0]);
    let out = patch.add_node(ModuleKind::Output, [300.0, 0.0]);
    patch.set_param(out, "volume", 1.0).unwrap();
    patch
        .set_sample(sound, Some(path.display().to_string()))
        .unwrap();
    for (from, to) in [("out", "in"), ("right", "right")] {
        patch
            .connect(PortRef::new(sound, from), PortRef::new(out, to))
            .unwrap();
    }
    let playing = Transport {
        playing: true,
        tempo: 120.0,
        beats: 0.0,
    };
    let render = |patch: &Patch| {
        let [left, _] = ear_engine::render_stereo(patch, 48_000, 2.0, &[], playing).unwrap();
        left
    };
    let near = |sound: &[f32], at: f64, wanted: f32| {
        let heard = sound[(at * 48_000.0) as usize];
        assert!((heard - wanted).abs() < 0.02, "à {at} s : {heard}");
    };

    // Sans notes, c'est une bande son : elle commence avec le morceau, et
    // sa place est dans la frise.
    assert!(patch.plays_sound(sound));
    let heard = render(&patch);
    near(&heard, 0.5, 0.5);
    assert_eq!(peak(seconds(&heard, 1.1, 2.0)), 0.0);

    // Un motif le joue : do 4 pendant une seconde, puis do 5. Sur sa note,
    // le son passe tel quel ; une octave plus haut, deux fois plus vite.
    let notes = patch.add_node(ModuleKind::Pattern, [0.0, 300.0]);
    patch.set_program(notes, "c4 c5".to_owned()).unwrap();
    for port in ["pitch", "gate"] {
        patch
            .connect(PortRef::new(notes, port), PortRef::new(sound, port))
            .unwrap();
    }
    assert!(patch.sound_follows_notes(sound) && !patch.plays_sound(sound));
    let heard = render(&patch);
    near(&heard, 0.5, 0.5);
    near(&heard, 1.25, 0.5);
    assert_eq!(peak(seconds(&heard, 1.6, 2.0)), 0.0);

    // La note du son et son accord fin calent sa hauteur : réglé sur do 5,
    // il passe tel quel au do 5, et deux fois moins vite au do 4.
    patch.set_param(sound, "root", 72.0).unwrap();
    let heard = render(&patch);
    near(&heard, 0.5, 0.25);
    near(&heard, 1.5, 0.5);
    // Un demi-ton plus bas que do 5 : le do 5 le joue un demi-ton plus vite.
    patch.set_param(sound, "fine", -1.0).unwrap();
    let heard = render(&patch);
    near(&heard, 1.5, 0.5 * 2f32.powf(1.0 / 12.0));

    patch.set_param(sound, "root", 60.0).unwrap();
    patch.set_param(sound, "fine", 0.0).unwrap();
    // « Garde la durée » : une octave plus haut, il dure toujours sa
    // seconde, au lieu d'une demie.
    patch.set_param(sound, "keep", 1.0).unwrap();
    let heard = render(&patch);
    near(&heard, 0.5, 0.5);
    assert!(peak(seconds(&heard, 1.6, 1.95)) > 0.5);
    patch.set_param(sound, "keep", 0.0).unwrap();
    // Le départ qu'il attendrait ne compte plus : les notes le jouent.
    patch.set_param(sound, "cued", 1.0).unwrap();
    near(&render(&patch), 0.5, 0.5);
    // La vitesse raccourcit le son sans toucher à la hauteur de la note.
    patch.set_param(sound, "speed", 2.0).unwrap();
    let heard = render(&patch);
    assert!(peak(seconds(&heard, 0.1, 0.4)) > 0.1);
    assert!(peak(seconds(&heard, 0.6, 0.95)) < 1e-3);
    std::fs::remove_file(&path).ok();
}

/// Un morceau composé s'entend d'un bout à l'autre, dans chaque style, sans
/// saturer la sortie.
#[test]
fn a_composed_song_is_heard_in_every_section() {
    for style in [Style::Pop, Style::Ambient] {
        let mut patch = Patch::new();
        patch.set_tempo(240.0);
        patch.set_form("intro@1 A@2 B@2 fin@1".to_owned()).unwrap();
        let composed = compose(&patch, &Plan::new(style));
        // Seul, comme à l'écoute depuis le panneau.
        let alone = composed.alone(&patch).unwrap();
        let end = alone.form().beats();
        let sound = render_song(&alone, SR, 0.0, Some(end), 240.0, false).unwrap();
        let left = &sound[0];
        assert!(left.iter().all(|sample| sample.is_finite()), "{style:?}");
        // Une mesure dure une seconde : du son dans chacune des six.
        for bar in 0..6 {
            let heard = peak(seconds(left, f64::from(bar), f64::from(bar) + 1.0));
            assert!(heard > 0.01, "{style:?}, mesure {bar} : {heard}");
            assert!(heard < 1.0, "{style:?}, mesure {bar} : {heard}");
        }
    }
}
