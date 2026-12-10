//! Claviers MIDI : leurs notes rejoignent le moteur.

use std::sync::Arc;

use ear_engine::EngineHandle;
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

/// Message MIDI reçu, réduit à ce que le moteur comprend.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MidiEvent {
    NoteOn(u8),
    NoteOff(u8),
    AllNotesOff,
}

/// Décode un message MIDI ; `None` pour ceux qu'Ear ignore.
pub fn decode(message: &[u8]) -> Option<MidiEvent> {
    let (&status, data) = message.split_first()?;
    let note = data.first().map(|&n| n & 0x7f);
    let velocity = data.get(1).copied().unwrap_or(0);
    match status & 0xf0 {
        // Une vélocité nulle vaut relâchement.
        0x90 if velocity > 0 => note.map(MidiEvent::NoteOn),
        0x80 | 0x90 => note.map(MidiEvent::NoteOff),
        // « All notes off » et « all sound off ».
        0xb0 if matches!(note, Some(120 | 123)) => Some(MidiEvent::AllNotesOff),
        _ => None,
    }
}

/// Connexions ouvertes vers les claviers MIDI.
#[derive(Default)]
pub struct MidiInputs {
    connections: Vec<MidiInputConnection<()>>,
    /// Noms des claviers écoutés.
    connected: Vec<String>,
    /// Ce qui a été demandé, et les ports présents à ce moment-là.
    state: Option<(MidiSelection, Vec<String>)>,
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
        // Fermer d'abord : un clavier ne s'ouvre qu'une fois.
        self.connections.clear();
        self.connected.clear();
        for name in available {
            let wanted = match selection {
                MidiSelection::All => true,
                MidiSelection::Named(names) => names.contains(name),
            };
            if wanted && let Some(connection) = connect(name, handle.clone()) {
                self.connections.push(connection);
                self.connected.push(name.clone());
            }
        }
        self.state = Some(state);
    }
}

/// Ouvre le clavier `name` ; ses notes passent par la télécommande du
/// moteur, jamais verrouillée par le fil audio.
fn connect(name: &str, handle: Arc<Mutex<EngineHandle>>) -> Option<MidiInputConnection<()>> {
    let input = MidiInput::new("Ear").ok()?;
    let port = input
        .ports()
        .into_iter()
        .find(|port| input.port_name(port).is_ok_and(|found| found == name))?;
    input
        .connect(
            &port,
            "Ear",
            move |_, message, _| {
                let mut handle = handle.lock();
                let _ = match decode(message) {
                    Some(MidiEvent::NoteOn(note)) => handle.note_on(note),
                    Some(MidiEvent::NoteOff(note)) => handle.note_off(note),
                    Some(MidiEvent::AllNotesOff) => handle.all_notes_off(),
                    None => Ok(()),
                };
            },
            (),
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_decoded_on_every_channel() {
        assert_eq!(decode(&[0x90, 60, 100]), Some(MidiEvent::NoteOn(60)));
        assert_eq!(decode(&[0x9f, 61, 1]), Some(MidiEvent::NoteOn(61)));
        assert_eq!(decode(&[0x90, 60, 0]), Some(MidiEvent::NoteOff(60)));
        assert_eq!(decode(&[0x83, 60, 64]), Some(MidiEvent::NoteOff(60)));
        assert_eq!(decode(&[0xb0, 123, 0]), Some(MidiEvent::AllNotesOff));
        // Molette, horloge, message tronqué : ignorés.
        assert_eq!(decode(&[0xe0, 0, 64]), None);
        assert_eq!(decode(&[0xf8]), None);
        assert_eq!(decode(&[0x90]), None);
        assert_eq!(decode(&[]), None);
    }
}
