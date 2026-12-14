//! Module « Instrument » : justesse et niveau des sons de la banque.

use std::time::{Duration, Instant};

use ear_engine::{EngineHandle, NoteEvent, Transport, engine, render, render_with};
use ear_patch::{INSTRUMENTS, ModuleKind, Patch, PortRef};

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
