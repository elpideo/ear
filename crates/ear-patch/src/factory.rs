//! Presets fournis avec Ear.

use crate::{BoxSlot, ClipNote, ModuleKind, NodeId, Patch, PlaybackLoop, PortRef};

/// Petit constructeur de patch, pour écrire les presets lisiblement.
struct Builder {
    patch: Patch,
}

impl Builder {
    fn new() -> Self {
        Self {
            patch: Patch::new(),
        }
    }

    /// Ajoute un module et règle ses paramètres.
    fn add(&mut self, kind: ModuleKind, params: &[(&str, f32)]) -> NodeId {
        let id = self.patch.add_node(kind, [0.0, 0.0]);
        for &(param, value) in params {
            self.patch
                .set_param(id, param, value)
                .expect("paramètre de preset valide");
        }
        id
    }

    /// Câble `from.port` vers `to.port`.
    fn wire(&mut self, from: (NodeId, &str), to: (NodeId, &str)) {
        self.patch
            .connect(PortRef::new(from.0, from.1), PortRef::new(to.0, to.1))
            .expect("câble de preset valide");
    }

    /// Câble les deux canaux d'un module stéréo sur la sortie générale.
    fn stereo(&mut self, from: NodeId, out: NodeId) {
        self.wire((from, "out"), (out, "in"));
        self.wire((from, "right"), (out, "right"));
    }

    /// Câble les six canaux d'un panoramique 5.1 sur la sortie 5.1.
    fn surround(&mut self, from: NodeId, out: NodeId) {
        let outputs = SurroundPan.outputs().iter();
        for (output, input) in outputs.zip(SurroundOutput.inputs()) {
            self.wire((from, output.id), (out, input.id));
        }
    }

    /// Enchaîne des modules par leurs ports `out` et `in`.
    fn chain(&mut self, nodes: &[NodeId]) {
        for pair in nodes.windows(2) {
            self.wire((pair[0], "out"), (pair[1], "in"));
        }
    }

    fn finish(mut self) -> Patch {
        self.patch.auto_layout();
        self.patch
    }
}

use ModuleKind::{
    Chorus, Compressor, Delay, Envelope, Filter, Instrument, Keyboard, Lfo, Meter, Mixer, Noise,
    Oscillator, Output, Pan, Pattern, Percussion, Phaser, PianoRoll, Reverb, Sequencer,
    SurroundOutput, SurroundPan, Tempo, Vca, Wavetable,
};

const SAW: f32 = 1.0;
const SQUARE: f32 = 2.0;
const SINE: f32 = 0.0;
const TRIANGLE: f32 = 3.0;

/// La voix simple qu'Ear ouvrait autrefois d'office, menée jusqu'à une
/// sortie stéréo : panoramique, puis, de chaque côté, VCA, mixeur et
/// vu-mètre. L'enveloppe tient les deux VCA.
fn default_voice() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[]);
    let osc = b.add(Oscillator, &[]);
    let filter = b.add(Filter, &[]);
    let env = b.add(Envelope, &[]);
    let pan = b.add(Pan, &[]);
    let out = b.add(Output, &[]);
    b.wire((keys, "pitch"), (osc, "pitch"));
    b.wire((keys, "gate"), (env, "gate"));
    b.chain(&[osc, filter, pan]);
    for (side, port, input) in [("gauche", "out", "in"), ("droit", "right", "right")] {
        let vca = b.add(Vca, &[]);
        let mixer = b.add(Mixer, &[]);
        let meter = b.add(Meter, &[]);
        for (id, name) in [(vca, "VCA"), (mixer, "Mixeur"), (meter, "Vu-mètre")] {
            let label = Some(format!("{name} {side}"));
            b.patch.set_label(id, label).expect("module de preset");
        }
        b.wire((pan, port), (vca, "in"));
        b.wire((env, "out"), (vca, "cv"));
        b.wire((vca, "out"), (mixer, "in1"));
        b.chain(&[mixer, meter]);
        b.wire((meter, "out"), (out, input));
    }
    b.finish()
}

fn bass() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[("octave", 2.0), ("legato", 1.0)]);
    let osc = b.add(Oscillator, &[("waveform", SAW)]);
    let filter = b.add(
        Filter,
        &[("cutoff", 180.0), ("resonance", 0.35), ("mod_amount", 3.5)],
    );
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.003),
            ("decay", 0.25),
            ("sustain", 0.35),
            ("release", 0.12),
        ],
    );
    let vca = b.add(Vca, &[]);
    let out = b.add(Output, &[("volume", 0.6)]);
    b.wire((keys, "pitch"), (osc, "pitch"));
    b.wire((keys, "gate"), (env, "gate"));
    b.chain(&[osc, filter, vca, out]);
    b.wire((env, "out"), (filter, "cutoff"));
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

fn pad() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[("voices", 3.0)]);
    let osc_a = b.add(Oscillator, &[("waveform", SAW), ("fine", -8.0)]);
    let osc_b = b.add(Oscillator, &[("waveform", SAW), ("fine", 9.0)]);
    let mixer = b.add(Mixer, &[("level1", 0.5), ("level2", 0.5)]);
    let lfo = b.add(Lfo, &[("rate", 0.15), ("depth", 0.4)]);
    let filter = b.add(
        Filter,
        &[("cutoff", 900.0), ("resonance", 0.15), ("mod_amount", 1.0)],
    );
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.8),
            ("decay", 1.0),
            ("sustain", 0.8),
            ("release", 1.8),
        ],
    );
    let vca = b.add(Vca, &[]);
    let reverb = b.add(Reverb, &[("size", 0.85), ("damping", 0.5), ("mix", 0.45)]);
    let out = b.add(Output, &[("volume", 0.25)]);
    for osc in [osc_a, osc_b] {
        b.wire((keys, "pitch"), (osc, "pitch"));
    }
    b.wire((keys, "gate"), (env, "gate"));
    b.wire((osc_a, "out"), (mixer, "in1"));
    b.wire((osc_b, "out"), (mixer, "in2"));
    b.chain(&[mixer, filter, vca, reverb]);
    b.stereo(reverb, out);
    b.wire((lfo, "out"), (filter, "cutoff"));
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

fn lead() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[("octave", 4.0), ("legato", 1.0)]);
    let vibrato = b.add(Lfo, &[("rate", 5.5), ("depth", 0.012)]);
    let osc = b.add(Oscillator, &[("waveform", SQUARE)]);
    let filter = b.add(Filter, &[("cutoff", 2_400.0), ("resonance", 0.45)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.01),
            ("decay", 0.3),
            ("sustain", 0.75),
            ("release", 0.25),
        ],
    );
    let vca = b.add(Vca, &[]);
    let delay = b.add(Delay, &[("time", 0.33), ("feedback", 0.4), ("mix", 0.3)]);
    let out = b.add(Output, &[("volume", 0.4)]);
    b.wire((keys, "pitch"), (osc, "pitch"));
    b.wire((vibrato, "out"), (osc, "pitch"));
    b.wire((keys, "gate"), (env, "gate"));
    b.chain(&[osc, filter, vca, delay, out]);
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

fn bells() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[("voices", 3.0), ("octave", 4.0)]);
    let body = b.add(Oscillator, &[("waveform", SINE)]);
    let shimmer = b.add(Oscillator, &[("waveform", TRIANGLE), ("tune", 19.0)]);
    let mixer = b.add(Mixer, &[("level1", 0.7), ("level2", 0.2)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.002),
            ("decay", 1.2),
            ("sustain", 0.0),
            ("release", 1.2),
        ],
    );
    let vca = b.add(Vca, &[]);
    let reverb = b.add(Reverb, &[("size", 0.7), ("damping", 0.3), ("mix", 0.35)]);
    let out = b.add(Output, &[("volume", 0.35)]);
    for osc in [body, shimmer] {
        b.wire((keys, "pitch"), (osc, "pitch"));
    }
    b.wire((keys, "gate"), (env, "gate"));
    b.wire((body, "out"), (mixer, "in1"));
    b.wire((shimmer, "out"), (mixer, "in2"));
    b.chain(&[mixer, vca, reverb, out]);
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

fn sequence() -> Patch {
    let mut b = Builder::new();
    let steps = [0.0, 12.0, 7.0, 3.0, 10.0, 7.0, 15.0, 12.0];
    let names = [
        "pitch1", "pitch2", "pitch3", "pitch4", "pitch5", "pitch6", "pitch7", "pitch8",
    ];
    let mut params = vec![("rate", 2.0), ("gate", 0.45)];
    params.extend(names.into_iter().zip(steps));
    let sequencer = b.add(Sequencer, &params);
    let osc = b.add(Oscillator, &[("waveform", SAW), ("tune", -12.0)]);
    let filter = b.add(
        Filter,
        &[("cutoff", 400.0), ("resonance", 0.55), ("mod_amount", 3.0)],
    );
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.002),
            ("decay", 0.12),
            ("sustain", 0.2),
            ("release", 0.08),
        ],
    );
    let vca = b.add(Vca, &[]);
    let delay = b.add(Delay, &[("time", 0.375), ("feedback", 0.35), ("mix", 0.25)]);
    let out = b.add(Output, &[("volume", 0.4)]);
    b.wire((sequencer, "pitch"), (osc, "pitch"));
    b.wire((sequencer, "gate"), (env, "gate"));
    b.chain(&[osc, filter, vca, delay, out]);
    b.wire((env, "out"), (filter, "cutoff"));
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

fn wind() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[]);
    let noise = b.add(Noise, &[("level", 0.8)]);
    let lfo = b.add(
        Lfo,
        &[("rate", 0.25), ("depth", 0.9), ("waveform", TRIANGLE)],
    );
    let filter = b.add(
        Filter,
        &[("cutoff", 700.0), ("resonance", 0.75), ("mod_amount", 1.5)],
    );
    let env = b.add(
        Envelope,
        &[
            ("attack", 1.2),
            ("decay", 1.0),
            ("sustain", 0.9),
            ("release", 2.5),
        ],
    );
    let vca = b.add(Vca, &[]);
    let reverb = b.add(Reverb, &[("size", 0.9), ("damping", 0.6), ("mix", 0.4)]);
    let out = b.add(Output, &[("volume", 0.3)]);
    b.wire((keys, "gate"), (env, "gate"));
    b.wire((noise, "out"), (filter, "in"));
    b.chain(&[filter, vca, reverb]);
    b.stereo(reverb, out);
    b.wire((lfo, "out"), (filter, "cutoff"));
    b.wire((keys, "pitch"), (filter, "cutoff"));
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

fn melody() -> Patch {
    let mut b = Builder::new();
    let roll = b.add(PianoRoll, &[("bars", 1.0)]);
    // Deux mesures : une montée en croches, puis une note tenue.
    let line = [60, 63, 67, 70, 72, 70, 67, 63, 58, 62, 65, 69];
    let mut notes: Vec<ClipNote> = line
        .into_iter()
        .enumerate()
        .map(|(index, note)| ClipNote {
            start: index as f32 * 0.5,
            length: 0.5,
            note,
            velocity: 1.0,
            controls: [0.0; 3],
        })
        .collect();
    notes.push(ClipNote {
        start: 6.0,
        length: 2.0,
        note: 67,
        velocity: 1.0,
        controls: [0.0; 3],
    });
    b.patch
        .set_notes(roll, notes)
        .expect("notes de preset valides");
    let osc = b.add(Oscillator, &[("waveform", TRIANGLE)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.005),
            ("decay", 0.2),
            ("sustain", 0.5),
            ("release", 0.15),
        ],
    );
    let vca = b.add(Vca, &[]);
    let reverb = b.add(Reverb, &[("size", 0.5), ("mix", 0.25)]);
    let out = b.add(Output, &[("volume", 0.5)]);
    b.wire((roll, "pitch"), (osc, "pitch"));
    b.wire((roll, "gate"), (env, "gate"));
    b.chain(&[osc, vca, reverb]);
    b.stereo(reverb, out);
    b.wire((env, "out"), (vca, "cv"));
    b.finish()
}

/// Piano électrique : un sinus dont la phase est modulée par un autre, une
/// octave au-dessus, que sa propre enveloppe fait vite retomber.
fn electric_piano() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[("voices", 3.0)]);
    let modulator = b.add(Oscillator, &[("waveform", SINE), ("tune", 12.0)]);
    let strike = b.add(
        Envelope,
        &[
            ("attack", 0.001),
            ("decay", 0.35),
            ("sustain", 0.15),
            ("release", 0.3),
        ],
    );
    let amount = b.add(Vca, &[]);
    let carrier = b.add(Oscillator, &[("waveform", SINE), ("fm", 2.5)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.002),
            ("decay", 1.2),
            ("sustain", 0.3),
            ("release", 0.4),
        ],
    );
    let vca = b.add(Vca, &[]);
    let chorus = b.add(Chorus, &[("rate", 0.6), ("depth", 0.4), ("mix", 0.4)]);
    let out = b.add(Output, &[("volume", 0.3)]);
    for osc in [modulator, carrier] {
        b.wire((keys, "pitch"), (osc, "pitch"));
    }
    for envelope in [strike, env] {
        b.wire((keys, "gate"), (envelope, "gate"));
    }
    b.wire((modulator, "out"), (amount, "in"));
    b.wire((strike, "out"), (amount, "cv"));
    b.wire((amount, "out"), (carrier, "fm"));
    b.chain(&[carrier, vca, chorus]);
    b.wire((env, "out"), (vca, "cv"));
    b.stereo(chorus, out);
    b.finish()
}

/// Table d'ondes dont un LFO promène lentement la position.
fn moving_table() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[("voices", 2.0)]);
    let osc = b.add(Wavetable, &[("table", 2.0), ("position", 0.5)]);
    let lfo = b.add(Lfo, &[("rate", 0.12), ("depth", 0.5)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.3),
            ("decay", 0.8),
            ("sustain", 0.8),
            ("release", 1.2),
        ],
    );
    let vca = b.add(Vca, &[]);
    let phaser = b.add(Phaser, &[("rate", 0.2), ("mix", 0.6)]);
    let reverb = b.add(Reverb, &[("size", 0.75), ("mix", 0.35)]);
    let out = b.add(Output, &[("volume", 0.3)]);
    b.wire((keys, "pitch"), (osc, "pitch"));
    b.wire((keys, "gate"), (env, "gate"));
    b.wire((lfo, "out"), (osc, "position"));
    b.chain(&[osc, vca, phaser, reverb]);
    b.wire((env, "out"), (vca, "cv"));
    b.stereo(reverb, out);
    b.finish()
}

/// Séquence d'accords mineurs, resserrée par un compresseur.
fn chords() -> Patch {
    let mut b = Builder::new();
    let params = [
        ("rate", 1.0),
        ("gate", 0.8),
        ("chord", 4.0),
        ("pitch1", 0.0),
        ("pitch2", 0.0),
        ("pitch3", -4.0),
        ("pitch4", -4.0),
        ("pitch5", -7.0),
        ("pitch6", -7.0),
        ("pitch7", -5.0),
        ("pitch8", -5.0),
    ];
    let sequencer = b.add(Sequencer, &params);
    let osc = b.add(Oscillator, &[("waveform", SAW)]);
    let filter = b.add(Filter, &[("cutoff", 1_400.0), ("resonance", 0.2)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.01),
            ("decay", 0.3),
            ("sustain", 0.6),
            ("release", 0.25),
        ],
    );
    let vca = b.add(Vca, &[]);
    let compressor = b.add(Compressor, &[("threshold", -20.0), ("makeup", 4.0)]);
    let chorus = b.add(Chorus, &[("mix", 0.35)]);
    let out = b.add(Output, &[("volume", 0.3)]);
    b.wire((sequencer, "pitch"), (osc, "pitch"));
    b.wire((sequencer, "gate"), (env, "gate"));
    b.chain(&[osc, filter, vca, compressor, chorus]);
    b.wire((env, "out"), (vca, "cv"));
    b.stereo(chorus, out);
    b.finish()
}

/// Une note qui tourne autour de l'auditeur, en 5.1 : un tour en quatre
/// secondes, par la scie d'un LFO.
fn merry_go_round() -> Patch {
    let mut b = Builder::new();
    let keys = b.add(Keyboard, &[]);
    let osc = b.add(Oscillator, &[("waveform", SAW)]);
    let filter = b.add(Filter, &[("cutoff", 1_800.0), ("resonance", 0.3)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.05),
            ("decay", 0.5),
            ("sustain", 0.8),
            ("release", 0.8),
        ],
    );
    let vca = b.add(Vca, &[]);
    let turn = b.add(Lfo, &[("waveform", SAW), ("rate", 0.25)]);
    let pan = b.add(SurroundPan, &[("lfe", 0.3)]);
    let out = b.add(SurroundOutput, &[("volume", 0.5)]);
    b.wire((keys, "pitch"), (osc, "pitch"));
    b.wire((keys, "gate"), (env, "gate"));
    b.chain(&[osc, filter, vca, pan]);
    b.wire((env, "out"), (vca, "cv"));
    b.wire((turn, "out"), (pan, "angle"));
    b.surround(pan, out);
    b.finish()
}

/// Forme du morceau d'exemple : sept passages, vingt-deux mesures.
const SONG_FORM: &str = "intro@2 A@4 B@4 A pont@2 B fin@2";

const SONG_BASS: &str = "\
// Une ligne « nom: » par section de la forme
intro: c2@3 g1
A: <c2 a1 f1 g1> ~ <c2 a1 f1 g1> <g1 e1 c2 d2>
B: <f1 g1 e1 a1>!4
pont: <d2 g1>@3 <a1 b1>
fin: <[c2 g1 c2 g1] c2>";

const SONG_CHORDS: &str = "\
intro: ~ [c4,e4,g4] ~ [c4,e4,g4]
A: ~ <[c4,e4,g4] [a3,c4,e4] [a3,c4,f4] [g3,b3,d4]>!2 ~
// Le même texte pour deux sections
B, pont:
  <[f3,a3,c4] [g3,b3,d4] [e3,g3,b3] [a3,c4,e4]>
fin: <[c4,e4,g4]*2 [c4,e4,g4,c5]>";

const SONG_MELODY: &str = "\
// Pas de texte pour l'intro : elle s'y tait
A: <[e5 g5 ~ e5] [c5 e5 ~ a4] [a4 c5 f5 e5] [d5@3 b4]>
B: <[a5 g5 f5 a5] [g5@2 d5 g5] [g5 e5 b4 e5] a4>
pont: <[f5 e5 d5 a4] [g5@3 b4]>
fin: <[c5 e5 g5 c6] c6>";

const SONG_DRUMS: &str = "\
// Avant la première section : le rythme des
// sections qui n'ont pas le leur (A et B)
bd sd bd sd, hh*8
intro: hh*4
pont: bd*4, cp(3,8)
fin: <[bd sd bd sd, hh*8] [bd,cr]>";

/// Un morceau entier, pour la frise : une forme, trois instruments et des
/// percussions écrits par sections, un tempo, un mixage.
fn song() -> Patch {
    let mut b = Builder::new();
    // Une piste par ligne, comme dans la frise ; le mixage à droite.
    const ROW: f32 = 390.0;
    let place = |b: &mut Builder, id: NodeId, x: f32, y: f32| {
        b.patch.set_position(id, [x, y]).expect("module de preset");
    };
    let tempo = b.add(Tempo, &[("bpm", 100.0)]);
    place(&mut b, tempo, 1000.0, 0.0);
    let mixer = b.add(
        Mixer,
        &[
            ("level1", 0.8),
            ("level2", 0.5),
            ("level3", 0.6),
            ("level4", 0.7),
        ],
    );
    // Instruments de la banque General MIDI : basse au doigt, piano, flûte.
    let tracks = [
        ("Basse", SONG_BASS, Some(33.0)),
        ("Accords", SONG_CHORDS, Some(0.0)),
        ("Mélodie", SONG_MELODY, Some(73.0)),
        ("Batterie", SONG_DRUMS, None),
    ];
    for (index, (name, text, program)) in tracks.into_iter().enumerate() {
        let input = format!("in{}", index + 1);
        let label = Some(name.to_owned());
        let source = match program {
            Some(program) => {
                let notes = b.add(Pattern, &[]);
                let instrument = b.add(Instrument, &[("program", program)]);
                for port in ["pitch", "gate", "velocity"] {
                    b.wire((notes, port), (instrument, port));
                }
                b.wire((instrument, "out"), (mixer, &input));
                place(&mut b, instrument, 560.0, index as f32 * ROW);
                notes
            }
            None => {
                let drums = b.add(Percussion, &[]);
                b.wire((drums, "out"), (mixer, &input));
                drums
            }
        };
        place(&mut b, source, 0.0, index as f32 * ROW);
        b.patch
            .set_program(source, text.to_owned())
            .expect("programme de preset valide");
        b.patch
            .set_label(source, label)
            .expect("nom de preset valide");
    }
    let reverb = b.add(Reverb, &[("size", 0.5), ("mix", 0.2)]);
    let out = b.add(Output, &[("volume", 0.5)]);
    b.chain(&[mixer, reverb]);
    b.stereo(reverb, out);
    place(&mut b, mixer, 1000.0, ROW);
    place(&mut b, reverb, 1540.0, ROW);
    place(&mut b, out, 1940.0, ROW);
    b.patch
        .set_form(SONG_FORM.to_owned())
        .expect("forme de preset valide");
    b.patch
}

// « Ambiant » : la mineur, fa, do, sol, une mesure par accord.

const AMBIENT_ARPEGGIO: &str = "\
<[a3 e4 a4 c5 e4 a4 c5 e4]:v0.7
 [f3 c4 f4 a4 c4 f4 a4 c4]:v0.7
 [c4 g4 c5 e5 g4 c5 e5 g4]:v0.7
 [g3 d4 g4 b4 d4 g4 b4 d4]:v0.7>";

const AMBIENT_MELODY: &str = "\
<[e5@2 d5 c5]
 [a4@2 c5 f5]
 [e5@2 g5 e5]
 [d5@3 b4]>";

const AMBIENT_COUNTER: &str = "\
<[a3 c4 e4 [c4 e4]]:v0.8
 [f3 a3 c4 [a3 c4]]:v0.8
 [g3 c4 e4 [c4 g4]]:v0.8
 [g3 b3 d4 [b3 g3]]:v0.8>";

const AMBIENT_TRUMPET: &str = "\
<[~ a4@2 c5]:v0.75
 [c5@3 a4]:v0.75
 [~ g4@2 e5]:v0.75
 d5:v0.75>";

const AMBIENT_PAD: &str = "<[a3,c4,e4] [a3,c4,f4] [g3,c4,e4] [g3,b3,d4]>";

const AMBIENT_BASS: &str = "\
<[a1@2 ~ a1 e2@2 a1 c2]
 [f1@2 ~ f1 c2@2 f1 a1]
 [c2@2 ~ c2 g2@2 c2 e2]
 [g1@2 ~ g1 d2@2 g1 b1]>";

const AMBIENT_SIMPLE_DRUMS: &str = "\
bd ~ sd ~,
hh*4:v0.4";

const AMBIENT_BUSY_DRUMS: &str = "\
bd ~ ~ [~ bd] ~ ~ bd ~,
~ ~ rim ~ ~ rim ~ [rim rim:v0.5],
sh*16:v0.35,
~ oh:d0.5:v0.5 ~ ~ ~ oh:d0.5:v0.5 ~ ~,
<~ ~ ~ [~ ~ ~ ~ ~ lt mt ht]>";

/// Quatre mesures qui tournent, pour la « Box » : deux groupes de mélodies,
/// deux percussions, une nappe et une basse, chacun à sa place entre la
/// gauche et la droite.
fn ambient() -> Patch {
    let mut b = Builder::new();
    let add = |b: &mut Builder, kind: ModuleKind, name: &str, params: &[(&str, f32)]| {
        let id = b.add(kind, params);
        b.patch
            .set_label(id, Some(name.to_owned()))
            .expect("nom de preset valide");
        id
    };
    let write = |b: &mut Builder, id: NodeId, text: &str| {
        b.patch
            .set_program(id, text.to_owned())
            .expect("programme de preset valide");
    };
    b.add(Tempo, &[("bpm", 120.0)]);

    // Mélodies, sur des instruments General MIDI : texte, nom de la piste,
    // instrument, son rang, son niveau, sa place.
    let melodies = [
        (
            AMBIENT_ARPEGGIO,
            "Guitare 1 · arpège",
            "Guitare nylon",
            24.0,
            0.9,
            -0.6,
        ),
        (
            AMBIENT_MELODY,
            "Guitare 2 · mélodie",
            "Guitare claire",
            27.0,
            0.8,
            0.6,
        ),
        (
            AMBIENT_COUNTER,
            "Guitare 3 · contre-chant",
            "Guitare jazz",
            26.0,
            0.9,
            -0.35,
        ),
        (
            AMBIENT_TRUMPET,
            "Trompette · chant",
            "Trompette",
            56.0,
            0.6,
            0.35,
        ),
        (AMBIENT_BASS, "Basse", "Basse aux doigts", 33.0, 1.0, 0.0),
    ];
    let mut tracks = Vec::new();
    let mut pans = Vec::new();
    for (text, name, instrument, program, level, place) in melodies {
        let notes = add(&mut b, Pattern, name, &[]);
        write(&mut b, notes, text);
        let params = [("program", program), ("level", level)];
        let sound = add(&mut b, Instrument, instrument, &params);
        for port in ["pitch", "gate", "velocity"] {
            b.wire((notes, port), (sound, port));
        }
        let pan = add(
            &mut b,
            Pan,
            &format!("Pan · {instrument}"),
            &[("pan", place)],
        );
        b.wire((sound, "out"), (pan, "in"));
        tracks.push(notes);
        pans.push(pan);
    }
    let [arpeggio, melody, counter, trumpet, bass] = tracks[..] else {
        unreachable!("cinq mélodies");
    };
    let bass_pan = pans.pop().expect("la basse");

    // Deux percussions : l'une simple, l'autre plus travaillée.
    let drums = [
        (
            AMBIENT_SIMPLE_DRUMS,
            "Percussions simples",
            0.0,
            0.7,
            0.0,
            -0.2,
        ),
        (
            AMBIENT_BUSY_DRUMS,
            "Percussions travaillées",
            1.0,
            0.6,
            0.3,
            0.25,
        ),
    ];
    let mut base = Vec::new();
    for (text, name, kit, level, human, place) in drums {
        let params = [("kit", kit), ("level", level), ("human", human)];
        let hits = add(&mut b, Percussion, name, &params);
        write(&mut b, hits, text);
        let pan = add(&mut b, Pan, &format!("Pan · {name}"), &[("pan", place)]);
        b.wire((hits, "out"), (pan, "in"));
        tracks.push(hits);
        base.push(pan);
    }

    // Une nappe : un accord par mesure, à l'attaque lente.
    let pad = add(&mut b, Pattern, "Synthé · nappe", &[]);
    write(&mut b, pad, AMBIENT_PAD);
    let osc = b.add(Oscillator, &[("waveform", SAW)]);
    let filter = b.add(Filter, &[("cutoff", 900.0), ("resonance", 0.15)]);
    let env = b.add(
        Envelope,
        &[
            ("attack", 0.35),
            ("decay", 0.6),
            ("sustain", 0.8),
            ("release", 1.2),
        ],
    );
    let vca = b.add(Vca, &[("gain", 0.5)]);
    let pad_pan = add(&mut b, Pan, "Pan · Synthé", &[("pan", 0.1)]);
    b.wire((pad, "pitch"), (osc, "pitch"));
    b.wire((pad, "gate"), (env, "gate"));
    b.chain(&[osc, filter, vca]);
    b.wire((env, "out"), (vca, "cv"));
    b.wire((vca, "out"), (pad_pan, "in"));
    base.extend([pad_pan, bass_pan]);

    // Un panoramique sort deux canaux et un mixeur n'en mêle qu'un : les
    // mixeurs vont par deux, un par côté, comme les réverbes.
    let out = b.add(Output, &[("volume", 0.5)]);
    for (side, port, input) in [("gauche", "out", "in"), ("droite", "right", "right")] {
        let levels = [("level2", 0.8), ("level3", 0.9)];
        let melodies = add(&mut b, Mixer, &format!("Mélodies · {side}"), &levels);
        let levels = [
            ("level1", 0.9),
            ("level2", 0.9),
            ("level3", 0.8),
            ("level4", 0.65),
        ];
        let rest = add(&mut b, Mixer, &format!("Base · {side}"), &levels);
        for (mixer, sounds) in [(melodies, &pans), (rest, &base)] {
            for (index, &pan) in sounds.iter().enumerate() {
                b.wire((pan, port), (mixer, &format!("in{}", index + 1)));
            }
        }
        let all = add(
            &mut b,
            Mixer,
            &format!("Général · {side}"),
            &[("master", 0.8)],
        );
        b.wire((melodies, "out"), (all, "in1"));
        b.wire((rest, "out"), (all, "in2"));
        let room = [("size", 0.75), ("damping", 0.5), ("mix", 0.3)];
        let reverb = add(&mut b, Reverb, &format!("Réverbe · {side}"), &room);
        b.wire((all, "out"), (reverb, "in"));
        // Chaque réverbe ne donne que son côté.
        b.wire((reverb, port), (out, input));
    }

    // Les boutons de la « Box » : les deux groupes, puis les pistes seules.
    // Tout est allumé au chargement, et tourne sur les quatre mesures.
    let mut patch = b.finish();
    let groups = [
        ("Guitares", [arpeggio, melody]),
        ("Guitare et trompette", [counter, trumpet]),
    ];
    let mut order = Vec::new();
    for (name, members) in groups {
        let keys = members.map(|id| vec![id]);
        let group = patch.group_tracks(&keys).expect("pistes de preset");
        patch.rename_track_group(group, name);
        patch.set_track_group_live(group, true);
        order.push(BoxSlot::Group(group));
    }
    let alone = [tracks[5], tracks[6], pad, bass];
    order.extend(alone.map(|id| BoxSlot::Track(vec![id])));
    patch.set_box_order(order);
    patch.set_playback_loop(PlaybackLoop {
        enabled: true,
        whole: true,
        ..PlaybackLoop::default()
    });
    patch
}

/// Les presets fournis, avec leur nom.
pub fn factory_presets() -> Vec<(&'static str, Patch)> {
    vec![
        ("Défaut", default_voice()),
        ("Basse ronde", bass()),
        ("Nappe", pad()),
        ("Lead", lead()),
        ("Carillon", bells()),
        ("Séquence", sequence()),
        ("Mélodie", melody()),
        ("Vent", wind()),
        ("Piano électrique", electric_piano()),
        ("Table mouvante", moving_table()),
        ("Accords", chords()),
        ("Manège 5.1", merry_go_round()),
        ("Morceau", song()),
        ("Ambiant", ambient()),
    ]
}
