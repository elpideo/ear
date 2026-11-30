//! Rendu hors ligne : déterminisme et contenu du patch de référence.

use ear_engine::{NoteEvent, render, render_to_wav};
use ear_patch::{ModuleKind, Patch, PortRef};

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
