//! Module « Instrument » : justesse et niveau des sons de la banque.

use std::time::{Duration, Instant};

use ear_engine::{EngineHandle, NoteEvent, Transport, engine, render, render_with};
use ear_patch::{INSTRUMENTS, MIDI_DRUM_NOTES, MIDI_KITS, ModuleKind, Patch, PortRef};

const SR: u32 = 48_000;
/// Premier des bruitages et percussions, sans hauteur nette.
const UNPITCHED: usize = 112;

fn instrument_patch(program: usize) -> Patch {
    let mut patch = Patch::new();
    let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
    let instrument = patch.add_node(ModuleKind::Instrument, [0.0, 0.0]);
    let output = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    for (from, port, to, input) in [
        (keyboard, "gate", instrument, "gate"),
        (keyboard, "pitch", instrument, "pitch"),
        (instrument, "out", output, "in"),
    ] {
        patch
            .connect(PortRef::new(from, port), PortRef::new(to, input))
            .unwrap();
    }
    patch
        .set_param(instrument, "program", program as f32)
        .unwrap();
    patch.set_param(instrument, "level", 1.0).unwrap();
    patch.set_param(output, "volume", 1.0).unwrap();
    patch
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}
fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

/// Écart en cents à la note (octave près) et netteté, par autocorrélation.
fn deviation(x: &[f32], note: u8) -> (f32, f32) {
    let hz = 440.0 * ((f32::from(note) - 69.0) / 12.0).exp2();
    let period = SR as f32 / hz;
    // Quatre périodes : insensible aux octaves graves, précis.
    let lag0 = 4.0 * period;
    let n = 12_000;
    let score = |lag: usize| {
        let (a, b) = (&x[..n], &x[lag..lag + n]);
        let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
        dot / (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>())
            .sqrt()
            .max(1e-9)
    };
    let range = (lag0 * 0.9715) as usize..=(lag0 * 1.0293) as usize;
    let best = range
        .max_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap();
    let (a, b, c) = (score(best - 1), score(best), score(best + 1));
    let fine = best as f32 + 0.5 * (a - c) / (a - 2.0 * b + c);
    (-1200.0 * (fine / lag0).log2(), b)
}

/// Une note tenue une seconde, puis une seconde d'extinction.
fn note(patch: &Patch, note: u8) -> Vec<f32> {
    let events = [NoteEvent::on(0.0, note), NoteEvent::off(1.0, note)];
    render(patch, SR, 2.0, &events).unwrap()
}

#[test]
fn every_instrument_is_heard_and_in_tune() {
    for (program, name) in INSTRUMENTS.iter().enumerate() {
        let sound = note(&instrument_patch(program), 72);
        let peak = peak(&sound);
        assert!((0.05..1.2).contains(&peak), "{name}: {peak}");
        let (cents, clarity) = deviation(&sound[9_600..], 72);
        if program < UNPITCHED && clarity > 0.7 {
            assert!(cents.abs() < 20.0, "{name}: {cents} cents");
        }
    }
}

#[test]
fn a_released_note_fades_away() {
    // Un orgue tient tant que la touche est enfoncée.
    let sound = note(&instrument_patch(16), 60);
    let second = SR as usize;
    let held = rms(&sound[second / 2..second]);
    assert!(held > 0.05);
    assert!(rms(&sound[second * 3 / 2..]) < held / 100.0);
    // Pas de claquement au relâchement : le son ne saute jamais.
    let jump = |x: &[f32]| x.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(jump(&sound[second - 100..second + 2_000]) < 1.5 * jump(&sound[second / 2..second]));
}

/// Un motif qui joue le piano ; `gate` branche aussi son gate.
fn pattern_patch(text: &str, gate: bool) -> Patch {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let instrument = patch.add_node(ModuleKind::Instrument, [0.0, 0.0]);
    let output = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_program(pattern, text.to_owned()).unwrap();
    for (from, port, to, input) in [
        (pattern, "pitch", instrument, "pitch"),
        (pattern, "velocity", instrument, "velocity"),
        (instrument, "out", output, "in"),
        (pattern, "gate", instrument, "gate"),
    ] {
        if gate || port != "gate" {
            patch
                .connect(PortRef::new(from, port), PortRef::new(to, input))
                .unwrap();
        }
    }
    patch
}

fn play(patch: &Patch, seconds: f64) -> Vec<f32> {
    let transport = Transport {
        playing: true,
        ..Transport::default()
    };
    render_with(patch, SR, seconds, &[], transport).unwrap()
}

#[test]
fn velocity_makes_notes_louder() {
    let loudness = |text| rms(&play(&pattern_patch(text, true), 1.0));
    let (soft, strong) = (loudness("c3:v0.3"), loudness("c3:v1"));
    assert!(soft > 0.001 && strong > 3.0 * soft, "{soft} {strong}");
}

#[test]
fn without_a_gate_a_new_pitch_strikes_a_new_note() {
    let sound = play(&pattern_patch("c3 g3", false), 2.0);
    let second = SR as usize;
    // À 120 à la noire, la seconde note commence après une seconde.
    let before = rms(&sound[second - 4_800..second]);
    let after = rms(&sound[second..second + 4_800]);
    assert!(after > 1.5 * before, "{before} {after}");
    let (cents, _) = deviation(&sound[second + 9_600..], 55);
    assert!(cents.abs() < 20.0, "{cents}");
}

/// Attend qu'un moteur en marche se fasse entendre.
fn wait_for_sound(handle: &mut EngineHandle, engine: &mut ear_engine::Engine) -> bool {
    let start = Instant::now();
    let mut block = [0.0; 480];
    while start.elapsed() < Duration::from_secs(20) {
        engine.process(&mut block);
        handle.collect_garbage();
        if peak(&block) > 0.01 {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn a_held_note_changes_instrument_while_playing() {
    let (mut handle, mut engine) = engine(SR as f32);
    handle.set_patch(&instrument_patch(16)).unwrap();
    engine.process(&mut [0.0; 480]);
    engine.note_on(60);
    // Les sons arrivent en arrière-plan : la note les attend.
    assert!(wait_for_sound(&mut handle, &mut engine));
    handle.set_patch(&instrument_patch(73)).unwrap();
    // L'orgue s'efface, puis la flûte prend la note tenue.
    engine.process(&mut [0.0; 4_800]);
    assert!(wait_for_sound(&mut handle, &mut engine));
}

/// Un motif sur une batterie. `wired` : les entrées de la batterie câblées
/// sur les sorties de même nom du motif.
fn drum_patch(text: &str, kit: usize, wired: &[&str]) -> Patch {
    let mut patch = Patch::new();
    let pattern = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
    let drums = patch.add_node(ModuleKind::DrumKit, [0.0, 0.0]);
    let output = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
    patch.set_program(pattern, text.to_owned()).unwrap();
    patch.set_param(pattern, "gate", 1.0).unwrap();
    patch.set_param(drums, "kit", kit as f32).unwrap();
    patch.set_param(output, "volume", 1.0).unwrap();
    for port in wired {
        patch
            .connect(PortRef::new(pattern, port), PortRef::new(drums, port))
            .unwrap();
    }
    patch
        .connect(PortRef::new(drums, "out"), PortRef::new(output, "in"))
        .unwrap();
    patch
}

#[test]
fn every_standard_drum_is_heard_in_every_kit() {
    for (kit, name) in MIDI_KITS.iter().enumerate() {
        for note in MIDI_DRUM_NOTES {
            let sound = play(&drum_patch(&format!("{note}"), kit, &["pitch"]), 0.5);
            let peak = peak(&sound);
            assert!((0.005..1.0).contains(&peak), "{name} {note}: {peak}");
        }
        // Hors de la batterie : rien, plutôt qu'une percussion voisine.
        assert_eq!(peak(&play(&drum_patch("110", kit, &["pitch"]), 0.5)), 0.0);
    }
}

#[test]
fn the_pitch_cable_is_enough_to_play_a_rhythm() {
    // Quatre coups sur la même note : sans gate, il n'y en aurait qu'un.
    let sound = play(&drum_patch("36 36 36:v0.3 36", 0, &["pitch"]), 2.0);
    let beat = SR as usize / 2;
    let attack = |n: usize| peak(&sound[n * beat..n * beat + 4_800]);
    let before = |n: usize| peak(&sound[n * beat - 2_400..n * beat]);
    for n in [1, 3] {
        assert!(
            attack(n) > 3.0 * before(n),
            "{n}: {} {}",
            attack(n),
            before(n)
        );
    }
    // La vélocité suit aussi.
    assert!(attack(2) < 0.5 * attack(1), "{} {}", attack(2), attack(1));
    let wired = drum_patch("36 36 36:v0.3 36", 0, &["pitch", "gate", "velocity"]);
    assert_eq!(sound, play(&wired, 2.0));
}

#[test]
fn a_closed_hat_chokes_the_open_one_even_on_another_voice() {
    let beat = SR as usize / 2;
    let tail = |text: &str| {
        let sound = play(&drum_patch(text, 0, &["pitch"]), 1.0);
        rms(&sound[beat + 12_000..beat + 20_000])
    };
    // Le fermé seul, puis après un ouvert : à une voix, et à deux.
    let closed = tail("~ 42 ~ ~");
    let ringing = tail("46 ~ ~ ~");
    assert!(ringing > 4.0 * closed, "{ringing} {closed}");
    for text in ["46 42 ~ ~", "[46@3 ~], [~ 42 ~ ~]", "[~ 42 ~ ~], [46@3 ~]"] {
        assert!(tail(text) < 1.5 * closed, "{text}: {} {closed}", tail(text));
    }
}

#[test]
fn a_full_rhythm_does_not_clip() {
    for (kit, name) in MIDI_KITS.iter().enumerate() {
        for text in ["36 38 [36 36] 38, 42*8", "[36,49] [38,42] [36,46] [38,39]"] {
            let sound = play(&drum_patch(text, kit, &["pitch"]), 2.0);
            let peak = peak(&sound);
            assert!((0.2..1.0).contains(&peak), "{name}, {text} : {peak}");
        }
    }
}

#[test]
fn a_human_pattern_plays_its_hits_a_little_late_and_softer() {
    let sound = |human: f32, kind: ModuleKind| {
        let mut patch = if kind == ModuleKind::Pattern {
            drum_patch("36*8", 0, &["pitch"])
        } else {
            let mut patch = Patch::new();
            let drums = patch.add_node(ModuleKind::Percussion, [0.0, 0.0]);
            let output = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
            patch.set_program(drums, "rim*8".to_owned()).unwrap();
            patch
                .connect(PortRef::new(drums, "out"), PortRef::new(output, "in"))
                .unwrap();
            patch
        };
        let node = patch.nodes().iter().find(|n| n.kind == kind).unwrap().id;
        patch.set_param(node, "human", human).unwrap();
        play(&patch, 2.0)
    };
    for kind in [ModuleKind::Pattern, ModuleKind::Percussion] {
        let (exact, human) = (sound(0.0, kind), sound(1.0, kind));
        assert_eq!(human, sound(1.0, kind), "{kind:?} : reproductible");
        // Début de chaque coup : le premier échantillon qui s'entend.
        let hit = SR as usize / 4;
        let starts = |sound: &[f32]| -> Vec<usize> {
            let loud = |n: usize| sound[n * hit..][..hit].iter().position(|x| x.abs() > 0.02);
            (1..8).map(|n| loud(n).expect("le coup s'entend")).collect()
        };
        let (exact, human) = (starts(&exact), starts(&human));
        // Jamais en avance, d'au plus 20 ms, et pas tous du même retard.
        let late: Vec<i64> = human
            .iter()
            .zip(&exact)
            .map(|(h, e)| *h as i64 - *e as i64)
            .collect();
        assert!(
            late.iter().all(|l| (-50..1_100).contains(l)),
            "{kind:?} {late:?}"
        );
        assert!(
            late.iter().max().unwrap() - late.iter().min().unwrap() > 200,
            "{kind:?} {late:?}"
        );
    }
}

#[test]
fn a_sectioned_pattern_follows_the_form_of_the_song() {
    // Trois mesures de deux secondes : des coups dans A, rien dans B.
    let mut patch = drum_patch("A: 37*4\nB: ~", 0, &["pitch"]);
    patch.set_form("A@1 B@1 A@1".to_owned()).unwrap();
    let sound = play(&patch, 8.0);
    let bar = |n: usize| peak(&sound[n * 2 * SR as usize + 4_800..][..2 * SR as usize - 4_800]);
    assert!(bar(0) > 0.05, "A : {}", bar(0));
    assert!(bar(1) < 0.002, "B : {}", bar(1));
    assert!(bar(2) > 0.05, "A : {}", bar(2));
    // Le morceau reboucle : A de nouveau.
    assert!(bar(3) > 0.05, "{}", bar(3));
    // Sans forme, le motif tourne sur sa première section.
    patch.set_form(String::new()).unwrap();
    let sound = play(&patch, 4.0);
    assert!(peak(&sound[2 * SR as usize + 4_800..]) > 0.05);
}

#[test]
fn a_motif_sounds_a_note_alone_when_its_editor_asks() {
    let patch = pattern_patch("c3", true);
    let pattern = patch.nodes()[0].id;
    let (mut handle, mut engine) = engine(SR as f32);
    handle.set_patch(&patch).unwrap();
    let hear = |engine: &mut ear_engine::Engine| {
        let mut out = vec![0.0; SR as usize];
        engine.process(&mut out);
        out
    };
    // À l'arrêt, le motif se tait.
    assert!(peak(&hear(&mut engine)) < 1e-4);
    // Une note demandée : elle s'entend aussitôt, sans lancer la lecture,
    // puis s'éteint.
    // L'instrument se charge à part : on redemande la note tant qu'il
    // n'est pas prêt.
    let mut struck = 0.0;
    for _ in 0..100 {
        handle.sound_note(pattern, 60).unwrap();
        let sound = hear(&mut engine);
        struck = rms(&sound[..SR as usize / 4]);
        if struck > 0.001 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(struck > 0.001, "{struck}");
    let after = hear(&mut engine);
    assert!(rms(&after[SR as usize / 2..]) < struck / 10.0);
    // Un autre module ne l'entend pas.
    let other = patch.nodes()[1].id;
    handle.sound_note(other, 60).unwrap();
    assert!(rms(&hear(&mut engine)[SR as usize / 2..]) < struck / 10.0);
}
