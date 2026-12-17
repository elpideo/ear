//! Notes et réglages MIDI : ceux que le moteur reçoit, pour les modules
//! « Entrée MIDI », et les notes qu'il envoie, par les modules « Sortie
//! MIDI ».

use crate::dsp::{Context, Keyboard, Smoothed, Voice};
use crate::flatten::FlatId;

/// Nombre de canaux MIDI.
pub(crate) const MIDI_CHANNELS: usize = 16;
/// Force d'une note jouée sans vélocité : 100 en MIDI.
pub(crate) const DEFAULT_VELOCITY: f32 = 100.0 / 127.0;
/// Écart, en demi-tons, à partir duquel une note tenue en devient une autre :
/// un peu plus d'un demi, pour qu'un vibrato n'en rejoue pas sans cesse.
const NEXT_NOTE: f32 = 0.6;

/// Message d'un clavier MIDI. Les canaux vont de 0 à 15.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum MidiMessage {
    /// Touche enfoncée ; `velocity` va de 0 à 1.
    NoteOn {
        channel: u8,
        note: u8,
        velocity: f32,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    /// Molette de hauteur, de -1 à 1.
    Bend {
        channel: u8,
        value: f32,
    },
    /// Molette de modulation, de 0 à 1.
    Modulation {
        channel: u8,
        value: f32,
    },
}

/// Ce que demande un module « Sortie MIDI ».
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MidiAction {
    /// Joue `note` ; `velocity` va de 1 à 127.
    On { note: u8, velocity: u8 },
    /// Relâche `note`.
    Off { note: u8 },
    /// Relâche toutes les notes du module.
    AllOff,
}

/// Action du module « Sortie MIDI » `node`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    pub node: FlatId,
    pub action: MidiAction,
}

impl MidiAction {
    /// L'action, rangée dans un entier.
    pub(crate) fn pack(self) -> u32 {
        match self {
            MidiAction::AllOff => 0,
            MidiAction::Off { note } => 1 << 16 | u32::from(note),
            MidiAction::On { note, velocity } => {
                2 << 16 | u32::from(velocity) << 8 | u32::from(note)
            }
        }
    }

    pub(crate) fn unpack(packed: u32) -> Self {
        let [note, velocity, kind, _] = packed.to_le_bytes();
        match kind {
            2 => MidiAction::On { note, velocity },
            1 => MidiAction::Off { note },
            _ => MidiAction::AllOff,
        }
    }
}

/// Module « Entrée MIDI » : une voix, si elle joue sur le canal écouté.
#[derive(Clone, Debug)]
pub(crate) struct MidiInput {
    pub keys: Keyboard,
    /// Canal écouté ; `None` : tous.
    pub channel: Option<u8>,
    /// Course de la molette de hauteur, en demi-tons.
    pub range: f32,
    pub bend: Smoothed,
    pub modulation: Smoothed,
    /// Voix telle qu'elle jouait sur le canal écouté pour la dernière fois.
    pub last: Voice,
}

impl MidiInput {
    pub fn new() -> Self {
        Self {
            keys: Keyboard::new(),
            channel: None,
            range: 2.0,
            bend: Smoothed::new(0.0),
            modulation: Smoothed::new(0.0),
            last: Voice::default(),
        }
    }

    pub fn adopt(&mut self, old: &Self) {
        self.keys.adopt(&old.keys);
        self.bend.adopt(&old.bend);
        self.modulation.adopt(&old.modulation);
        self.last = old.last;
    }

    /// Sorties, dans l'ordre : hauteur, gate, vélocité, modulation.
    pub fn process(&mut self, ctx: &Context, outputs: [&mut [f32]; 4]) {
        let [pitch, gate, velocity, modulation] = outputs;
        let listened = ctx
            .voice
            .channel
            .is_some_and(|channel| self.channel.is_none_or(|wanted| wanted == channel));
        if listened {
            self.last = *ctx.voice;
        } else {
            // Une autre source a pris la voix : la note d'ici est finie.
            self.last.gate = false;
        }
        self.keys.process(&self.last, pitch, gate);
        self.bend.set(self.last.bend);
        self.modulation.set(self.last.modulation);
        velocity.fill(self.last.velocity);
        for (pitch, modulation) in pitch.iter_mut().zip(modulation) {
            *pitch += self.bend.next() * self.range / 12.0;
            *modulation = self.modulation.next();
        }
    }
}

/// Module « Sortie MIDI » : une voix, dont il note les débuts et les fins.
#[derive(Clone, Debug)]
pub(crate) struct MidiOutput {
    pub id: FlatId,
    /// Facteur appliqué à la vélocité.
    pub level: f32,
    /// Décalage des notes envoyées, en octaves.
    pub octave: f32,
    gate: bool,
    /// Note tenue sur l'appareil.
    active: Option<u8>,
    /// Les notes laissées par le graphe précédent sont à relâcher d'abord.
    restart: bool,
}

impl MidiOutput {
    pub fn new() -> Self {
        Self {
            id: 0,
            level: 1.0,
            octave: 0.0,
            gate: false,
            active: None,
            restart: false,
        }
    }

    pub fn adopt(&mut self, old: &Self) {
        self.gate = old.gate;
        self.active = old.active;
        self.restart = old.restart;
    }

    /// Repart de zéro : le nombre de voix a changé, et les notes tenues par
    /// celles qui disparaissent resteraient bloquées.
    pub fn restart(&mut self) {
        self.restart = true;
    }

    /// Entrées : gate, hauteur et, s'il y a un câble, vélocité.
    pub fn process(
        &mut self,
        ctx: &Context,
        gates: &[f32],
        pitches: &[f32],
        velocities: Option<&[f32]>,
    ) {
        // Le graphe sortant d'un fondu n'a pas de mesures : il se tait, le
        // nouveau a repris ses notes.
        let Some(meters) = ctx.meters else {
            return;
        };
        let send = |action| {
            meters.push_midi(MidiEvent {
                node: self.id,
                action,
            });
        };
        if std::mem::take(&mut self.restart) {
            send(MidiAction::AllOff);
        }
        for (i, (&gate, &pitch)) in gates.iter().zip(pitches).enumerate() {
            let gate = gate > 0.5;
            if self.gate && !gate {
                if let Some(note) = self.active.take() {
                    send(MidiAction::Off { note });
                }
            } else if gate {
                let pitch = 60.0 + 12.0 * (pitch + self.octave);
                let moved = self
                    .active
                    .is_none_or(|note| (pitch - f32::from(note)).abs() >= NEXT_NOTE);
                if !self.gate || moved {
                    let note = pitch.round().clamp(0.0, 127.0) as u8;
                    // Hors de l'étendue du MIDI, la note reste sur le bord :
                    // elle n'est pas rejouée à chaque échantillon.
                    if self.gate && self.active == Some(note) {
                        continue;
                    }
                    let velocity = velocities.map_or(DEFAULT_VELOCITY, |v| v[i]) * self.level;
                    let velocity = (velocity * 127.0).round().clamp(1.0, 127.0) as u8;
                    // La nouvelle note d'abord : un son monophonique les lie.
                    send(MidiAction::On { note, velocity });
                    if let Some(old) = self.active.replace(note) {
                        send(MidiAction::Off { note: old });
                    }
                }
            }
            self.gate = gate;
        }
    }
}

#[cfg(test)]
mod tests {
    use ear_patch::{ModuleKind, NodeId, Patch, PortRef};

    use super::*;
    use crate::engine::{Engine, EngineHandle, engine};
    use crate::graph::compile;

    fn on(channel: u8, note: u8, velocity: f32) -> MidiMessage {
        MidiMessage::NoteOn {
            channel,
            note,
            velocity,
        }
    }

    fn off(channel: u8, note: u8) -> MidiMessage {
        MidiMessage::NoteOff { channel, note }
    }

    /// Entrée MIDI branchée sur une sortie MIDI.
    fn through(params: &[(&str, f32)]) -> (Patch, NodeId, NodeId) {
        let mut patch = Patch::new();
        let input = patch.add_node(ModuleKind::MidiInput, [0.0, 0.0]);
        let output = patch.add_node(ModuleKind::MidiOutput, [0.0, 0.0]);
        for (id, value) in params {
            patch.set_param(input, id, *value).unwrap();
        }
        for port in ["pitch", "gate", "velocity"] {
            patch
                .connect(PortRef::new(input, port), PortRef::new(output, port))
                .unwrap();
        }
        (patch, input, output)
    }

    struct Rig {
        handle: EngineHandle,
        engine: Engine,
        next: u64,
    }

    impl Rig {
        fn new(patch: &Patch) -> Self {
            let (handle, mut engine) = engine(48_000.0);
            engine.install(compile(patch).unwrap());
            Self {
                handle,
                engine,
                next: 0,
            }
        }

        /// Calcule un instant de son et renvoie ce que demande la sortie.
        fn run(&mut self) -> Vec<MidiAction> {
            self.engine.process(&mut [0.0; 4800]);
            let mut events = Vec::new();
            self.next = self
                .handle
                .meters()
                .read_midi(self.next, &mut events)
                .unwrap();
            events.into_iter().map(|e| e.action).collect()
        }
    }

    #[test]
    fn actions_survive_packing() {
        for action in [
            MidiAction::AllOff,
            MidiAction::Off { note: 127 },
            MidiAction::On {
                note: 0,
                velocity: 127,
            },
        ] {
            assert_eq!(MidiAction::unpack(action.pack()), action);
        }
    }

    #[test]
    fn a_signal_on_the_mute_jack_releases_the_notes_sent() {
        for mute_output in [true, false] {
            let (mut patch, input, output) = through(&[]);
            let switch = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
            patch.set_program(switch, "0@1s 1@9s".to_owned()).unwrap();
            let target = if mute_output { output } else { input };
            patch
                .connect(PortRef::new(switch, "out"), PortRef::new(target, "mute"))
                .unwrap();
            let mut rig = Rig::new(&patch);
            rig.engine.set_host_transport(true, Some(120.0), Some(0.0));
            rig.engine.midi(on(0, 60, 1.0));
            assert_eq!(rig.run().len(), 1, "la note part");
            let after: Vec<_> = (0..12).flat_map(|_| rig.run()).collect();
            assert_eq!(after, [MidiAction::Off { note: 60 }]);
        }
    }

    #[test]
    fn a_chord_played_in_goes_out_with_its_velocities() {
        let (patch, _, output) = through(&[]);
        let mut rig = Rig::new(&patch);
        assert!(rig.run().is_empty(), "rien tant que rien n'est joué");
        rig.engine.midi(on(0, 60, 1.0));
        rig.engine.midi(on(0, 64, 0.5));
        assert_eq!(
            rig.run(),
            [
                MidiAction::On {
                    note: 60,
                    velocity: 127
                },
                MidiAction::On {
                    note: 64,
                    velocity: 64
                },
            ]
        );
        // Chaque action porte l'identifiant du module.
        let mut events = Vec::new();
        rig.handle.meters().read_midi(0, &mut events).unwrap();
        assert!(events.iter().all(|e| e.node == output.0));
        rig.engine.midi(off(0, 60));
        assert_eq!(rig.run(), [MidiAction::Off { note: 60 }]);
        rig.engine.all_notes_off();
        assert_eq!(rig.run(), [MidiAction::Off { note: 64 }]);
        // Longtemps après, les voix endormies se réveillent.
        for _ in 0..10 {
            assert!(rig.run().is_empty());
        }
        rig.engine.midi(on(0, 67, 1.0));
        assert_eq!(rig.run().len(), 1);
    }

    #[test]
    fn only_the_chosen_channel_is_heard() {
        // Canal 2, une seule voix : une note d'un autre canal ne la prend pas.
        let (patch, ..) = through(&[("channel", 2.0), ("voices", 0.0)]);
        let mut rig = Rig::new(&patch);
        rig.engine.midi(on(1, 60, 1.0));
        assert_eq!(rig.run().len(), 1);
        rig.engine.midi(on(9, 36, 1.0));
        rig.engine.midi(off(9, 36));
        rig.engine.midi(off(0, 60));
        assert!(rig.run().is_empty());
        // Une touche du clavier à l'écran n'entre pas par le MIDI.
        rig.engine.midi(off(1, 60));
        rig.engine.note_on(72);
        assert_eq!(rig.run(), [MidiAction::Off { note: 60 }]);
    }

    #[test]
    fn a_legato_note_takes_over_and_wheels_reach_the_pitch() {
        let (patch, ..) = through(&[("voices", 0.0), ("legato", 1.0), ("bend", 12.0)]);
        let mut rig = Rig::new(&patch);
        rig.engine.midi(on(0, 60, 1.0));
        rig.run();
        rig.engine.midi(on(0, 62, 1.0));
        let [
            MidiAction::On { note: 62, .. },
            MidiAction::Off { note: 60 },
        ] = rig.run()[..]
        else {
            panic!("la nouvelle note, puis la fin de l'ancienne");
        };
        // Molette à fond, réglée sur une octave.
        rig.engine.midi(MidiMessage::Bend {
            channel: 0,
            value: 1.0,
        });
        let last = rig.run().into_iter().rev();
        let reached = last.clone().find_map(|action| match action {
            MidiAction::On { note, .. } => Some(note),
            _ => None,
        });
        assert_eq!(reached, Some(74));
    }

    #[test]
    fn an_edited_patch_keeps_held_notes_and_drops_none() {
        let (mut patch, input, _) = through(&[]);
        let mut rig = Rig::new(&patch);
        rig.engine.midi(on(0, 60, 1.0));
        rig.run();
        // Un module de plus : la note continue, sans être rejouée.
        patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
        rig.handle.set_patch(&patch).unwrap();
        assert!(rig.run().is_empty());
        // Moins de voix : tout est relâché d'abord.
        patch.set_param(input, "voices", 1.0).unwrap();
        rig.handle.set_patch(&patch).unwrap();
        assert_eq!(rig.run().first(), Some(&MidiAction::AllOff));
    }

    #[test]
    fn the_octave_moves_the_notes_sent_even_a_held_one() {
        let (mut patch, _, output) = through(&[]);
        patch.set_param(output, "octave", 1.0).unwrap();
        let mut rig = Rig::new(&patch);
        rig.engine.midi(on(0, 60, 1.0));
        let [MidiAction::On { note: 36, .. }] = rig.run()[..] else {
            panic!("deux octaves plus bas");
        };
        // Réglage changé pendant la note : elle repart à sa nouvelle hauteur,
        // et l'ancienne est relâchée.
        patch.set_param(output, "octave", 2.0).unwrap();
        rig.handle.set_patch(&patch).unwrap();
        let [
            MidiAction::On { note: 48, .. },
            MidiAction::Off { note: 36 },
        ] = rig.run()[..]
        else {
            panic!("la nouvelle note, puis la fin de l'ancienne");
        };
        rig.engine.midi(off(0, 60));
        assert_eq!(rig.run(), [MidiAction::Off { note: 48 }]);
    }

    #[test]
    fn a_single_voice_keyboard_misses_no_note_next_to_a_midi_input() {
        // Le clavier à une voix partage les voix de l'entrée MIDI.
        let (mut patch, ..) = through(&[]);
        let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        let second = patch.add_node(ModuleKind::MidiOutput, [0.0, 0.0]);
        for port in ["pitch", "gate"] {
            patch
                .connect(PortRef::new(keyboard, port), PortRef::new(second, port))
                .unwrap();
        }
        let mut rig = Rig::new(&patch);
        for note in [60, 64, 67] {
            rig.engine.midi(on(0, note, 1.0));
        }
        assert_eq!(rig.run().len(), 6, "trois notes sur chaque sortie");
    }
}
