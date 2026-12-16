//! Sortie MIDI : les notes des modules « Sortie MIDI » partent vers les
//! appareils branchés.
//!
//! Le moteur note ce qu'il faut jouer dans ses mesures ; un fil à part les
//! lit et les envoie, pour que ni le fil audio ni l'interface n'attendent un
//! appareil. C'est aussi lui qui sait quelles notes sont tenues, et les
//! relâche quand un module, un appareil ou l'application s'en va.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use ear_engine::{FlatId, MeterBank, MidiAction, MidiEvent, flat_id};
use ear_patch::{ModuleKind, Patch};
use midir::{MidiOutput, MidiOutputConnection};
use parking_lot::Mutex;

/// Intervalle entre deux lectures des notes à envoyer.
const POLL: Duration = Duration::from_millis(1);

/// Où vont les notes d'un module « Sortie MIDI ».
#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    /// Appareil choisi ; `None` : tous.
    device: Option<String>,
    /// Canal, de 0 à 15.
    channel: u8,
    /// Instrument à choisir sur l'appareil ; `None` : le sien.
    program: Option<u8>,
}

/// Route de chaque module, trié par identifiant.
type Routes = BTreeMap<FlatId, Route>;

/// Routes demandées par les modules « Sortie MIDI » du patch, groupes
/// compris. Un module coupé, ou dans un groupe coupé ou
/// contourné, n'en a pas : ses notes tenues sont relâchées.
fn wanted_routes(patch: &Patch) -> Routes {
    fn collect(patch: &Patch, parent: Option<FlatId>, routes: &mut Routes) {
        for node in patch.nodes().iter().filter(|node| !node.is_off()) {
            let id = flat_id(parent, node.id);
            let value = |id: &str| node.param(id).unwrap_or(0.0) as u8;
            if node.kind == ModuleKind::MidiOutput {
                let route = Route {
                    device: node.device.clone(),
                    channel: value("channel").min(15),
                    program: (value("choose") == 0).then(|| value("program").min(127)),
                };
                routes.insert(id, route);
            }
            if let Some(inner) = node.inner() {
                collect(inner, Some(id), routes);
            }
        }
    }
    let mut routes = Routes::new();
    collect(patch, None, &mut routes);
    routes
}

/// Port virtuel qui renvoie à l'ordinateur ce qu'on y envoie : sans choix
/// explicite, Ear n'y joue pas, car il s'écouterait lui-même sans fin.
fn is_loopback(name: &str) -> bool {
    name.contains("IAC") || name.contains("Midi Through")
}

impl Route {
    fn reaches(&self, port: &str) -> bool {
        match &self.device {
            Some(device) => device == port,
            None => !is_loopback(port),
        }
    }
}

/// Traduit les actions des modules en messages MIDI, et retient ce qui
/// sonne. `send` reçoit le port et le message.
#[derive(Default)]
struct Dispatcher {
    routes: Routes,
    /// Ports ouverts.
    ports: Vec<String>,
    /// Notes tenues : module, port, canal, note.
    sounding: Vec<(FlatId, String, u8, u8)>,
    /// Instrument choisi sur chaque canal de chaque port.
    programs: HashMap<(String, u8), u8>,
}

impl Dispatcher {
    /// Adopte les routes et les ports ouverts : relâche les notes dont la
    /// route change, et choisit les instruments sur les appareils.
    fn update(&mut self, routes: Routes, ports: Vec<String>, send: &mut impl FnMut(&str, &[u8])) {
        let changed: Vec<FlatId> = self
            .routes
            .iter()
            .filter(|(id, old)| {
                routes
                    .get(id)
                    .is_none_or(|new| new.device != old.device || new.channel != old.channel)
            })
            .map(|(&id, _)| id)
            .collect();
        self.release(send, |id| changed.contains(&id));
        // Un port fermé n'a plus ni note tenue ni instrument choisi.
        self.sounding.retain(|(_, port, ..)| ports.contains(port));
        self.programs.retain(|(port, _), _| ports.contains(port));
        self.routes = routes;
        self.ports = ports;

        let mut wanted = BTreeMap::new();
        for route in self.routes.values() {
            for port in self.ports.iter().filter(|port| route.reaches(port)) {
                let slot = wanted.entry((port.clone(), route.channel)).or_insert(None);
                *slot = route.program.or(*slot);
            }
        }
        // Un canal qui n'est plus réglé par Ear le sera de nouveau si on le
        // lui redemande.
        self.programs
            .retain(|key, _| matches!(wanted.get(key), Some(Some(_))));
        for ((port, channel), program) in wanted {
            let Some(program) = program else {
                continue;
            };
            if self.programs.insert((port.clone(), channel), program) != Some(program) {
                // Banque 0 d'abord : celle des sons de General MIDI.
                send(&port, &[0xb0 | channel, 0, 0]);
                send(&port, &[0xb0 | channel, 32, 0]);
                send(&port, &[0xc0 | channel, program]);
            }
        }
    }

    fn play(&mut self, event: MidiEvent, send: &mut impl FnMut(&str, &[u8])) {
        let Some(route) = self.routes.get(&event.node) else {
            return;
        };
        match event.action {
            MidiAction::On { note, velocity } => {
                for port in self.ports.iter().filter(|port| route.reaches(port)) {
                    send(port, &[0x90 | route.channel, note, velocity]);
                    self.sounding
                        .push((event.node, port.clone(), route.channel, note));
                }
            }
            MidiAction::Off { note } => {
                let ports = self.ports.clone();
                for port in ports {
                    let held = self
                        .sounding
                        .iter()
                        .position(|(id, p, _, n)| *id == event.node && *p == port && *n == note);
                    if let Some(index) = held {
                        self.stop(index, send);
                    }
                }
            }
            MidiAction::AllOff => self.release(send, |id| id == event.node),
        }
    }

    /// Relâche la note tenue de rang `index`, sauf si une autre voix tient
    /// la même.
    fn stop(&mut self, index: usize, send: &mut impl FnMut(&str, &[u8])) {
        let (_, port, channel, note) = self.sounding.remove(index);
        let shared = self
            .sounding
            .iter()
            .any(|(_, p, c, n)| (p, *c, *n) == (&port, channel, note));
        if !shared {
            send(&port, &[0x80 | channel, note, 0]);
        }
    }

    /// Relâche les notes des modules que désigne `which`.
    fn release(&mut self, send: &mut impl FnMut(&str, &[u8]), which: impl Fn(FlatId) -> bool) {
        while let Some(index) = self.sounding.iter().position(|(id, ..)| which(*id)) {
            self.stop(index, send);
        }
    }

    /// Relâche tout, y compris ce qu'Ear n'aurait pas su retenir.
    fn silence(&mut self, send: &mut impl FnMut(&str, &[u8])) {
        self.release(send, |_| true);
        for route in self.routes.values() {
            for port in self.ports.iter().filter(|port| route.reaches(port)) {
                send(port, &[0xb0 | route.channel, 123, 0]);
            }
        }
    }
}

enum Command {
    /// Routes voulues et ports présents. `reopen` : fermer d'abord les ports.
    Update {
        routes: Routes,
        available: Vec<String>,
        reopen: bool,
    },
    /// Le moteur qui joue a changé.
    Engine(Arc<MeterBank>),
    Silence,
}

/// Noms des sorties MIDI disponibles.
pub fn output_names() -> Vec<String> {
    let Ok(output) = MidiOutput::new("Ear") else {
        return Vec::new();
    };
    output
        .ports()
        .iter()
        .filter_map(|port| output.port_name(port).ok())
        .collect()
}

fn open(name: &str) -> Option<MidiOutputConnection> {
    let output = MidiOutput::new("Ear").ok()?;
    let port = output
        .ports()
        .into_iter()
        .find(|port| output.port_name(port).is_ok_and(|found| found == name))?;
    output.connect(&port, "Ear").ok()
}

/// Boucle du fil d'envoi, jusqu'à ce que l'application se ferme.
fn run(commands: &Receiver<Command>, connected: &Mutex<Vec<String>>) {
    let mut open_ports: HashMap<String, MidiOutputConnection> = HashMap::new();
    let mut dispatcher = Dispatcher::default();
    let mut meters: Option<(Arc<MeterBank>, u64)> = None;
    let mut events = Vec::new();
    loop {
        // Sans module « Sortie MIDI », rien à guetter : le fil dort.
        let command = if dispatcher.routes.is_empty() {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            commands.recv_timeout(POLL)
        };
        if let Ok(Command::Update {
            routes,
            available,
            reopen,
        }) = &command
        {
            if *reopen {
                // Appareil peut-être rebranché : ses notes s'arrêtent, et ses
                // réglages, qu'il a pu oublier, seront renvoyés.
                let mut send = |port: &str, message: &[u8]| {
                    if let Some(connection) = open_ports.get_mut(port) {
                        let _ = connection.send(message);
                    }
                };
                dispatcher.release(&mut send, |_| true);
                dispatcher.programs.clear();
            }
            // Un port disparu se ferme ; un port voulu s'ouvre. Un port qui
            // ne l'est plus reste ouvert le temps de relâcher ses notes.
            open_ports.retain(|name, _| available.contains(name) && !reopen);
            for name in available {
                if routes.values().any(|route| route.reaches(name))
                    && !open_ports.contains_key(name)
                    && let Some(connection) = open(name)
                {
                    open_ports.insert(name.clone(), connection);
                }
            }
        }
        let names: Vec<String> = open_ports.keys().cloned().collect();
        let mut send = |port: &str, message: &[u8]| {
            if let Some(connection) = open_ports.get_mut(port) {
                let _ = connection.send(message);
            }
        };
        match command {
            Ok(Command::Update { routes, .. }) => {
                dispatcher.update(routes, names, &mut send);
                let routes = &dispatcher.routes;
                open_ports.retain(|name, _| routes.values().any(|route| route.reaches(name)));
                let mut names: Vec<String> = open_ports.keys().cloned().collect();
                names.sort();
                dispatcher.ports.clone_from(&names);
                *connected.lock() = names;
            }
            Ok(Command::Engine(bank)) => {
                dispatcher.release(&mut send, |_| true);
                let head = bank.midi_head();
                meters = Some((bank, head));
            }
            Ok(Command::Silence) => dispatcher.silence(&mut send),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                dispatcher.release(&mut send, |_| true);
                return;
            }
        }
        if let Some((bank, next)) = &mut meters {
            let mut send = |port: &str, message: &[u8]| {
                if let Some(connection) = open_ports.get_mut(port) {
                    let _ = connection.send(message);
                }
            };
            events.clear();
            match bank.read_midi(*next, &mut events) {
                Some(head) => *next = head,
                None => {
                    // Trop de retard : des relâchements ont pu se perdre.
                    dispatcher.release(&mut send, |_| true);
                    *next = bank.midi_head();
                }
            }
            for &event in &events {
                dispatcher.play(event, &mut send);
            }
        }
    }
}

/// Fil d'envoi, vu de l'application. Il se lance avec le premier module
/// « Sortie MIDI ».
#[derive(Default)]
pub struct MidiOutputs {
    worker: Option<(Sender<Command>, JoinHandle<()>)>,
    /// Appareils ouverts.
    connected: Arc<Mutex<Vec<String>>>,
    /// Ce qui a été demandé, et les ports présents à ce moment-là.
    state: Option<(Routes, Vec<String>)>,
    /// Moteur dont on lit les notes.
    engine: Option<Arc<MeterBank>>,
    reopen: bool,
}

impl MidiOutputs {
    /// Noms des appareils où Ear joue.
    pub fn connected(&self) -> Vec<String> {
        self.connected.lock().clone()
    }

    /// Rouvre les appareils au prochain [`MidiOutputs::update`].
    pub fn reset(&mut self) {
        self.state = None;
        self.reopen = true;
    }

    /// Relâche toutes les notes envoyées.
    pub fn silence(&self) {
        self.send(Command::Silence);
    }

    fn send(&self, command: Command) {
        if let Some((sender, _)) = &self.worker {
            let _ = sender.send(command);
        }
    }

    /// Suit le patch, les appareils présents et le moteur qui joue. Ne fait
    /// rien si rien n'a changé depuis l'appel précédent.
    pub fn update(&mut self, patch: &Patch, available: &[String], engine: Arc<MeterBank>) {
        let routes = wanted_routes(patch);
        if self.worker.is_none() {
            if routes.is_empty() {
                return;
            }
            let (sender, receiver) = channel();
            let connected = self.connected.clone();
            self.worker = std::thread::Builder::new()
                .name("ear-midi-out".into())
                .spawn(move || run(&receiver, &connected))
                .ok()
                .map(|thread| (sender, thread));
        }
        if self
            .engine
            .as_ref()
            .is_none_or(|current| !Arc::ptr_eq(current, &engine))
        {
            self.send(Command::Engine(engine.clone()));
            self.engine = Some(engine);
        }
        let state = (routes, available.to_vec());
        if self.state.as_ref() != Some(&state) {
            let reopen = std::mem::take(&mut self.reopen);
            self.send(Command::Update {
                routes: state.0.clone(),
                available: state.1.clone(),
                reopen,
            });
            self.state = Some(state);
        }
    }
}

impl Drop for MidiOutputs {
    /// Attend que les notes tenues soient relâchées.
    fn drop(&mut self) {
        if let Some((sender, thread)) = self.worker.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Sent = Vec<(String, Vec<u8>)>;

    fn route(device: Option<&str>, channel: u8, program: Option<u8>) -> Route {
        Route {
            device: device.map(str::to_owned),
            channel,
            program,
        }
    }

    /// Applique `action` et renvoie les messages envoyés.
    fn sent(
        dispatcher: &mut Dispatcher,
        action: impl FnOnce(&mut Dispatcher, &mut dyn FnMut(&str, &[u8])),
    ) -> Sent {
        let mut sent = Sent::new();
        action(dispatcher, &mut |port, message| {
            sent.push((port.to_owned(), message.to_vec()));
        });
        sent
    }

    fn update(dispatcher: &mut Dispatcher, routes: &[(FlatId, Route)], ports: &[&str]) -> Sent {
        let routes = routes.iter().cloned().collect();
        let ports = ports.iter().map(|&p| p.to_owned()).collect();
        sent(dispatcher, |d, mut send| d.update(routes, ports, &mut send))
    }

    fn play(dispatcher: &mut Dispatcher, node: FlatId, action: MidiAction) -> Sent {
        let event = MidiEvent { node, action };
        sent(dispatcher, |d, mut send| d.play(event, &mut send))
    }

    fn on(note: u8) -> MidiAction {
        MidiAction::On { note, velocity: 90 }
    }

    fn message(port: &str, bytes: &[u8]) -> (String, Vec<u8>) {
        (port.to_owned(), bytes.to_vec())
    }

    #[test]
    fn the_instrument_is_chosen_once_then_notes_are_played() {
        let mut d = Dispatcher::default();
        let violin = [(1, route(None, 2, Some(40)))];
        assert_eq!(
            update(&mut d, &violin, &["Piano", "Gestionnaire IAC Bus 1"]),
            [
                message("Piano", &[0xb2, 0, 0]),
                message("Piano", &[0xb2, 32, 0]),
                message("Piano", &[0xc2, 40]),
            ],
            "pas de port qui renverrait tout à Ear"
        );
        assert!(update(&mut d, &violin, &["Piano"]).is_empty());
        assert_eq!(play(&mut d, 1, on(60)), [message("Piano", &[0x92, 60, 90])]);
        let off = MidiAction::Off { note: 60 };
        assert_eq!(play(&mut d, 1, off), [message("Piano", &[0x82, 60, 0])]);
        assert!(play(&mut d, 1, off).is_empty(), "déjà relâchée");
        assert!(play(&mut d, 7, on(60)).is_empty(), "module inconnu");

        // Le son de l'appareil, puis de nouveau celui d'Ear.
        assert!(update(&mut d, &[(1, route(None, 2, None))], &["Piano"]).is_empty());
        assert_eq!(update(&mut d, &violin, &["Piano"]).len(), 3);
        // Débranché et rebranché : l'instrument est à choisir de nouveau.
        assert!(update(&mut d, &violin, &[]).is_empty());
        assert_eq!(update(&mut d, &violin, &["Piano"]).len(), 3);
    }

    #[test]
    fn held_notes_are_released_when_their_route_goes() {
        let mut d = Dispatcher::default();
        update(&mut d, &[(1, route(None, 0, None))], &["Piano"]);
        play(&mut d, 1, on(60));
        // Autre canal : la note s'éteint sur l'ancien.
        assert_eq!(
            update(&mut d, &[(1, route(None, 3, None))], &["Piano"]),
            [message("Piano", &[0x80, 60, 0])]
        );
        play(&mut d, 1, on(62));
        assert_eq!(
            update(&mut d, &[], &["Piano"]),
            [message("Piano", &[0x83, 62, 0])],
            "module supprimé"
        );
    }

    #[test]
    fn a_note_held_twice_stops_with_the_last_voice() {
        let mut d = Dispatcher::default();
        let both = [(1, route(None, 0, None)), (2, route(None, 0, None))];
        update(&mut d, &both, &["Piano"]);
        play(&mut d, 1, on(60));
        play(&mut d, 2, on(60));
        assert!(play(&mut d, 1, MidiAction::AllOff).is_empty());
        assert_eq!(
            play(&mut d, 2, MidiAction::AllOff),
            [message("Piano", &[0x80, 60, 0])]
        );
    }

    #[test]
    fn routes_follow_the_patch_and_its_groups() {
        let mut patch = Patch::new();
        let out = patch.add_node(ModuleKind::MidiOutput, [0.0, 0.0]);
        patch.set_param(out, "program", 40.0).unwrap();
        patch.set_param(out, "channel", 9.0).unwrap();
        patch.set_device(out, Some("Piano".into())).unwrap();
        let expected = route(Some("Piano"), 9, Some(40));
        assert_eq!(wanted_routes(&patch)[&out.0], expected);
        patch.set_param(out, "choose", 1.0).unwrap();
        assert_eq!(wanted_routes(&patch)[&out.0].program, None);

        let mut outer = Patch::new();
        let group = outer.add_subpatch(patch, None, [0.0, 0.0]);
        let id = ear_engine::flat_id_at(&[group], out);
        assert_eq!(wanted_routes(&outer)[&id].channel, 9);
    }
}
