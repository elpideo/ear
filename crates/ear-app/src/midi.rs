//! Claviers MIDI : leurs notes rejoignent le moteur.

use std::sync::Arc;

use ear_engine::{EngineHandle, MidiMessage};
use midir::{MidiInput, MidiInputConnection};
use parking_lot::Mutex;

/// Claviers MIDI à écouter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidiSelection {
    /// Tous les claviers branchés.
    All,
    /// Seulement ceux-ci.
    Named(Vec<String>),
}

/// Fait suivre à Ear les claviers branchés ou débranchés en cours de route.
///
/// Sur macOS, CoreMIDI ne met à jour sa liste de claviers que sur la boucle
/// d'événements du fil qui a ouvert la première connexion MIDI du
/// programme, et celle de la fenêtre ne s'en charge pas : un clavier
/// branché après le lancement n'apparaissait jamais. Un fil à part ouvre
/// donc cette première connexion et fait tourner sa boucle. À appeler avant
/// tout autre usage du MIDI.
pub fn watch_devices() {
    #[cfg(target_os = "macos")]
    {
        use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
        let (ready, opened) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("ear-midi".into())
            .spawn(move || {
                let client = MidiInput::new("Ear (claviers)");
                let _ = ready.send(());
                let Ok(_client) = client else {
                    return;
                };
                loop {
                    // SAFETY: le mode par défaut est une constante de
                    // CoreFoundation, valable tout le temps du programme.
                    let mode = unsafe { kCFRunLoopDefaultMode };
                    CFRunLoop::run_in_mode(mode, std::time::Duration::from_secs(1), false);
                }
            });
        if spawned.is_ok() {
            let _ = opened.recv_timeout(std::time::Duration::from_secs(2));
        }
    }
}

/// Noms des entrées MIDI disponibles.
pub fn input_names() -> Vec<String> {
    let Ok(input) = MidiInput::new("Ear") else {
        return Vec::new();
    };
    input
        .ports()
        .iter()
        .filter_map(|port| input.port_name(port).ok())
        .collect()
}

/// Message d'un clavier, réduit à ce qu'Ear comprend. Les canaux vont de 0
/// à 15.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum MidiEvent {
    /// Note ou molette, pour le moteur.
    Play(MidiMessage),
    /// Pédale de maintien.
    Pedal {
        channel: u8,
        down: bool,
    },
    /// Instrument choisi sur le clavier.
    Program {
        channel: u8,
        program: u8,
    },
    AllNotesOff,
}

/// Décode un message MIDI ; `None` pour ceux qu'Ear ignore.
pub fn decode(message: &[u8]) -> Option<MidiEvent> {
    let (&status, data) = message.split_first()?;
    let channel = status & 0x0f;
    let first = data.first()? & 0x7f;
    let second = data.get(1).map(|&value| value & 0x7f);
    let unit = |value: u8| f32::from(value) / 127.0;
    let play = match (status & 0xf0, first, second) {
        (0x90, note, Some(velocity)) if velocity > 0 => MidiMessage::NoteOn {
            channel,
            note,
            velocity: unit(velocity),
        },
        // Une vélocité nulle vaut relâchement.
        (0x80 | 0x90, note, Some(_)) => MidiMessage::NoteOff { channel, note },
        (0xb0, 1, Some(value)) => MidiMessage::Modulation {
            channel,
            value: unit(value),
        },
        (0xb0, 64, Some(value)) => {
            let down = value >= 64;
            return Some(MidiEvent::Pedal { channel, down });
        }
        // « All notes off » et « all sound off ».
        (0xb0, 120 | 123, _) => return Some(MidiEvent::AllNotesOff),
        (0xc0, program, _) => return Some(MidiEvent::Program { channel, program }),
        (0xe0, low, Some(high)) => {
            let position = f32::from(u16::from(high) << 7 | u16::from(low));
            MidiMessage::Bend {
                channel,
                value: ((position - 8192.0) / 8191.0).max(-1.0),
            }
        }
        _ => return None,
    };
    Some(MidiEvent::Play(play))
}

/// Pédale de maintien d'un clavier : elle retient les relâchements.
#[derive(Default)]
struct Pedal {
    /// Canaux où elle est enfoncée, un bit par canal.
    down: u16,
    /// Touches relâchées qu'elle tient encore, par canal : un bit par note.
    kept: [u128; 16],
}

impl Pedal {
    /// Passe au moteur (`play`) les messages de notes et de molettes, dans
    /// l'état où les laisse la pédale.
    fn play(&mut self, message: MidiMessage, play: &mut impl FnMut(MidiMessage)) {
        match message {
            MidiMessage::NoteOn { channel, note, .. } => {
                self.kept[usize::from(channel)] &= !(1 << note);
            }
            MidiMessage::NoteOff { channel, note } if self.down >> channel & 1 == 1 => {
                self.kept[usize::from(channel)] |= 1 << note;
                return;
            }
            _ => {}
        }
        play(message);
    }

    fn press(&mut self, channel: u8, down: bool, play: &mut impl FnMut(MidiMessage)) {
        if down {
            self.down |= 1 << channel;
            return;
        }
        self.down &= !(1 << channel);
        let kept = std::mem::take(&mut self.kept[usize::from(channel)]);
        for note in (0..128).filter(|note| kept >> note & 1 == 1) {
            play(MidiMessage::NoteOff { channel, note });
        }
    }
}

/// Instruments choisis sur les claviers, pas encore vus par l'application :
/// canal et programme.
type Programs = Arc<Mutex<Vec<(u8, u8)>>>;

/// Connexions ouvertes vers les claviers MIDI.
#[derive(Default)]
pub struct MidiInputs {
    connections: Vec<MidiInputConnection<()>>,
    /// Noms des claviers écoutés.
    connected: Vec<String>,
    /// Ce qui a été demandé, et les ports présents à ce moment-là.
    state: Option<(MidiSelection, Vec<String>)>,
    programs: Programs,
}

impl MidiInputs {
    /// Ferme les claviers : le prochain [`MidiInputs::update`] les rouvre,
    /// même si rien ne semble avoir changé (clavier rebranché entre deux
    /// relevés).
    pub fn reset(&mut self) {
        self.connections.clear();
        self.connected.clear();
        self.state = None;
    }

    /// Instruments choisis sur les claviers depuis l'appel précédent :
    /// canal et programme.
    pub fn take_programs(&self) -> Vec<(u8, u8)> {
        std::mem::take(&mut self.programs.lock())
    }

    /// Noms des claviers écoutés.
    pub fn connected(&self) -> &[String] {
        &self.connected
    }

    /// Écoute les claviers choisis. Ne fait rien si ni le choix ni les
    /// ports présents n'ont changé depuis l'appel précédent.
    pub fn update(
        &mut self,
        selection: MidiSelection,
        available: Vec<String>,
        handle: &Arc<Mutex<EngineHandle>>,
    ) {
        let state = (selection, available);
        if self.state.as_ref() == Some(&state) {
            return;
        }
        let (selection, available) = &state;
        // Les relâchements d'un clavier qu'on ferme n'arriveront plus.
        if !self.connections.is_empty() {
            let _ = handle.lock().all_notes_off();
        }
        // Fermer d'abord : un clavier ne s'ouvre qu'une fois.
        self.connections.clear();
        self.connected.clear();
        for name in available {
            let wanted = match selection {
                MidiSelection::All => true,
                MidiSelection::Named(names) => names.contains(name),
            };
            if wanted && let Some(connection) = connect(name, handle.clone(), self.programs.clone())
            {
                self.connections.push(connection);
                self.connected.push(name.clone());
            }
        }
        self.state = Some(state);
    }
}

/// Ouvre le clavier `name` ; ses notes passent par la télécommande du
/// moteur, jamais verrouillée par le fil audio.
fn connect(
    name: &str,
    handle: Arc<Mutex<EngineHandle>>,
    programs: Programs,
) -> Option<MidiInputConnection<()>> {
    let input = MidiInput::new("Ear").ok()?;
    let port = input
        .ports()
        .into_iter()
        .find(|port| input.port_name(port).is_ok_and(|found| found == name))?;
    let mut pedal = Pedal::default();
    input
        .connect(
            &port,
            "Ear",
            move |_, message, _| {
                let Some(event) = decode(message) else {
                    return;
                };
                let mut handle = handle.lock();
                let mut play = |message| {
                    let _ = handle.midi(message);
                };
                match event {
                    MidiEvent::Play(message) => pedal.play(message, &mut play),
                    MidiEvent::Pedal { channel, down } => pedal.press(channel, down, &mut play),
                    MidiEvent::Program { channel, program } => {
                        programs.lock().push((channel, program));
                    }
                    MidiEvent::AllNotesOff => {
                        pedal.kept = [0; 16];
                        let _ = handle.all_notes_off();
                    }
                }
            },
            (),
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(channel: u8, note: u8, velocity: u8) -> MidiMessage {
        MidiMessage::NoteOn {
            channel,
            note,
            velocity: f32::from(velocity) / 127.0,
        }
    }

    fn off(channel: u8, note: u8) -> MidiMessage {
        MidiMessage::NoteOff { channel, note }
    }

    #[test]
    fn messages_are_decoded_on_every_channel() {
        let play = |message| Some(MidiEvent::Play(message));
        assert_eq!(decode(&[0x90, 60, 100]), play(on(0, 60, 100)));
        assert_eq!(decode(&[0x9f, 61, 1]), play(on(15, 61, 1)));
        assert_eq!(decode(&[0x90, 60, 0]), play(off(0, 60)));
        assert_eq!(decode(&[0x83, 60, 64]), play(off(3, 60)));
        assert_eq!(decode(&[0xb0, 123, 0]), Some(MidiEvent::AllNotesOff));
        assert_eq!(
            decode(&[0xc1, 40]),
            Some(MidiEvent::Program {
                channel: 1,
                program: 40
            })
        );
        // Molettes : repos, butées, modulation à fond.
        for (bytes, value) in [([0, 64], 0.0), ([0, 0], -1.0), ([127, 127], 1.0)] {
            let bend = MidiMessage::Bend { channel: 0, value };
            assert_eq!(decode(&[0xe0, bytes[0], bytes[1]]), play(bend));
        }
        let modulation = MidiMessage::Modulation {
            channel: 0,
            value: 1.0,
        };
        assert_eq!(decode(&[0xb0, 1, 127]), play(modulation));
        // Horloge, messages tronqués : ignorés.
        assert_eq!(decode(&[0xf8]), None);
        assert_eq!(decode(&[0x90]), None);
        assert_eq!(decode(&[0x90, 60]), None);
        assert_eq!(decode(&[]), None);
    }

    #[test]
    fn the_pedal_holds_released_notes() {
        let mut pedal = Pedal::default();
        let mut played = Vec::new();
        let mut play = |message| played.push(message);
        pedal.press(0, true, &mut play);
        pedal.play(on(0, 60, 100), &mut play);
        pedal.play(off(0, 60), &mut play);
        pedal.play(on(0, 64, 100), &mut play);
        pedal.play(off(0, 64), &mut play);
        // Un autre canal n'a pas de pédale.
        pedal.play(off(1, 60), &mut play);
        // Rejouée et tenue : la pédale ne la relâche pas en se levant.
        pedal.play(on(0, 60, 80), &mut play);
        pedal.press(0, false, &mut play);
        pedal.play(off(0, 60), &mut play);
        assert_eq!(
            played,
            [
                on(0, 60, 100),
                on(0, 64, 100),
                off(1, 60),
                on(0, 60, 80),
                off(0, 64),
                off(0, 60),
            ]
        );
    }

    /// Aller et retour par de vrais ports MIDI, virtuels : à lancer à la
    /// main, car il demande le service MIDI du système.
    #[cfg(unix)]
    #[test]
    #[ignore = "demande le service MIDI du système"]
    fn a_virtual_device_plays_ear_and_is_played_by_it() {
        use ear_patch::{ModuleKind, Patch, PortRef};
        use midir::MidiOutput;
        use midir::os::unix::{VirtualInput, VirtualOutput};
        use std::time::{Duration, Instant};

        watch_devices();
        let name = format!("Ear essai {}", std::process::id());
        // L'appareil : ses touches, et ce qu'il reçoit.
        let mut keys = MidiOutput::new("essai")
            .unwrap()
            .create_virtual(&name)
            .unwrap();
        let received = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let log = received.clone();
        let _sounds = MidiInput::new("essai")
            .unwrap()
            .create_virtual(&name, move |_, m, _| log.lock().push(m.to_vec()), ())
            .unwrap();
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !done() {
                assert!(start.elapsed() < Duration::from_secs(5), "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let find = |names: Vec<String>| names.into_iter().find(|n| n.contains(&name));
        wait("entrée visible", &|| find(input_names()).is_some());
        wait("sortie visible", &|| {
            find(crate::midi_out::output_names()).is_some()
        });
        let input = find(input_names()).unwrap();
        let output = find(crate::midi_out::output_names()).unwrap();

        // Une entrée MIDI branchée sur une sortie MIDI, canal 2, violon.
        let mut patch = Patch::new();
        let from = patch.add_node(ModuleKind::MidiInput, [0.0, 0.0]);
        let to = patch.add_node(ModuleKind::MidiOutput, [0.0, 0.0]);
        patch.set_device(from, Some(input.clone())).unwrap();
        patch.set_device(to, Some(output.clone())).unwrap();
        patch.set_param(to, "program", 40.0).unwrap();
        patch.set_param(to, "channel", 1.0).unwrap();
        for port in ["pitch", "gate", "velocity"] {
            patch
                .connect(PortRef::new(from, port), PortRef::new(to, port))
                .unwrap();
        }
        let (handle, mut engine) = ear_engine::engine(48_000.0);
        engine.install(ear_engine::compile(&patch).unwrap());
        let meters = handle.shared_meters();
        let handle = Arc::new(Mutex::new(handle));
        let mut inputs = MidiInputs::default();
        inputs.update(
            MidiSelection::Named(vec![input.clone()]),
            vec![input.clone()],
            &handle,
        );
        assert_eq!(inputs.connected(), [input]);
        let mut outputs = crate::midi_out::MidiOutputs::default();
        outputs.update(&patch, &[output], meters);
        wait("instrument choisi", &|| {
            received.lock().contains(&vec![0xc1, 40])
        });

        let engine = std::cell::RefCell::new(engine);
        let step = || engine.borrow_mut().process(&mut [0.0; 64]);
        keys.send(&[0x90, 60, 90]).unwrap();
        wait("note jouée", &|| {
            step();
            received.lock().contains(&vec![0x91, 60, 90])
        });
        keys.send(&[0x80, 60, 0]).unwrap();
        wait("note relâchée", &|| {
            step();
            received.lock().contains(&vec![0x81, 60, 0])
        });
        keys.send(&[0xc0, 11]).unwrap();
        wait("instrument du clavier", &|| {
            !inputs.programs.lock().is_empty()
        });
        assert_eq!(inputs.take_programs(), [(0, 11)]);

        // Ear se ferme, note tenue : elle est relâchée.
        keys.send(&[0x90, 72, 90]).unwrap();
        wait("seconde note", &|| {
            step();
            received.lock().contains(&vec![0x91, 72, 90])
        });
        drop(outputs);
        wait("fermeture propre", &|| {
            received.lock().contains(&vec![0x81, 72, 0])
        });
    }
}
