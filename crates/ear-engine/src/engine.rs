//! Moteur temps réel et sa télécommande.

use std::fmt;

use ear_patch::{NodeId, Patch, PatchError};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::dsp::{MAX_BLOCK, Voice};
use crate::graph::{CompiledGraph, compile};

/// Durée du fondu entre l'ancien et le nouveau graphe.
const CROSSFADE_SECONDS: f32 = 0.02;
const MESSAGE_CAPACITY: usize = 1024;
const GARBAGE_CAPACITY: usize = 16;
const MAX_HELD_NOTES: usize = 16;

enum Message {
    Swap(Box<CompiledGraph>),
    Param {
        node: NodeId,
        param: usize,
        value: f32,
    },
    NoteOn(u8),
    NoteOff(u8),
}

/// Erreur renvoyée par [`EngineHandle`].
#[derive(Debug, PartialEq)]
pub enum EngineError {
    Patch(PatchError),
    /// Le moteur ne consomme plus ses messages (audio à l'arrêt ?).
    QueueFull,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Patch(error) => error.fmt(f),
            Self::QueueFull => write!(f, "la file de messages du moteur est pleine"),
        }
    }
}

impl std::error::Error for EngineError {}

/// Crée un moteur et sa télécommande. Le moteur va dans le thread audio, la
/// télécommande reste du côté de l'interface.
pub fn engine(sample_rate: f32) -> (EngineHandle, Engine) {
    let (message_tx, message_rx) = RingBuffer::new(MESSAGE_CAPACITY);
    let (garbage_tx, garbage_rx) = RingBuffer::new(GARBAGE_CAPACITY);
    let handle = EngineHandle {
        messages: message_tx,
        garbage: garbage_rx,
    };
    let engine = Engine {
        sample_rate,
        voice: Voice::default(),
        held: [0; MAX_HELD_NOTES],
        held_len: 0,
        current: None,
        previous: None,
        fading: false,
        fade_pos: 0,
        messages: message_rx,
        garbage: garbage_tx,
    };
    (handle, engine)
}

/// Télécommande du moteur, utilisable depuis n'importe quel thread non
/// temps réel.
pub struct EngineHandle {
    messages: Producer<Message>,
    garbage: Consumer<Box<CompiledGraph>>,
}

impl EngineHandle {
    /// Compile le patch et le transmet au moteur, qui l'adopte à chaud.
    pub fn set_patch(&mut self, patch: &Patch) -> Result<(), EngineError> {
        self.collect_garbage();
        let graph = Box::new(compile(patch).map_err(EngineError::Patch)?);
        self.messages
            .push(Message::Swap(graph))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Change un paramètre sans recompiler. `param` est le rang du paramètre
    /// dans [`ear_patch::ModuleKind::params`].
    pub fn set_param(&mut self, node: NodeId, param: usize, value: f32) -> Result<(), EngineError> {
        self.messages
            .push(Message::Param { node, param, value })
            .map_err(|_| EngineError::QueueFull)
    }

    /// Joue une note, comme le ferait le clavier MIDI (clavier à l'écran).
    pub fn note_on(&mut self, note: u8) -> Result<(), EngineError> {
        self.messages
            .push(Message::NoteOn(note))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Relâche une note jouée par [`EngineHandle::note_on`].
    pub fn note_off(&mut self, note: u8) -> Result<(), EngineError> {
        self.messages
            .push(Message::NoteOff(note))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Indique si la file de messages est pleine : le moteur ne les consomme
    /// plus, et le prochain envoi échouerait.
    pub fn is_full(&self) -> bool {
        self.messages.is_full()
    }

    /// Libère les graphes que le moteur n'utilise plus.
    pub fn collect_garbage(&mut self) {
        while self.garbage.pop().is_ok() {}
    }
}

/// Moteur audio. Aucune de ses méthodes n'alloue, ne verrouille ni ne fait
/// d'entrée-sortie, sauf [`Engine::install`].
pub struct Engine {
    sample_rate: f32,
    voice: Voice,
    /// Notes tenues, de la plus ancienne à la plus récente.
    held: [u8; MAX_HELD_NOTES],
    held_len: usize,
    current: Option<Box<CompiledGraph>>,
    /// Graphe sortant, pendant un fondu.
    previous: Option<Box<CompiledGraph>>,
    fading: bool,
    fade_pos: usize,
    messages: Consumer<Message>,
    garbage: Producer<Box<CompiledGraph>>,
}

impl Engine {
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for graph in [&mut self.current, &mut self.previous]
            .into_iter()
            .flatten()
        {
            graph.prepare(sample_rate);
        }
    }

    /// Remplace immédiatement le graphe, sans fondu. Réservé aux moments où
    /// l'audio ne tourne pas (initialisation, rendu hors ligne) : l'ancien
    /// graphe est libéré ici même.
    pub fn install(&mut self, mut graph: CompiledGraph) {
        graph.prepare(self.sample_rate);
        if let Some(current) = &self.current {
            graph.adopt_state(current);
        }
        self.current = Some(Box::new(graph));
        self.previous = None;
        self.fading = false;
    }

    /// Jette les messages en attente. À appeler juste avant
    /// [`Engine::install`], hors du traitement audio : le graphe installé
    /// reflète déjà le patch courant, et des messages plus anciens le
    /// feraient régresser.
    pub fn discard_messages(&mut self) {
        while self.messages.pop().is_ok() {}
    }

    /// Coupe les notes et remet l'état des modules à zéro.
    pub fn reset(&mut self) {
        self.voice = Voice::default();
        self.held_len = 0;
        if let Some(graph) = &mut self.current {
            graph.reset();
        }
    }

    /// Enfoncement d'une touche. La dernière note jouée a la priorité.
    pub fn note_on(&mut self, note: u8) {
        self.release_held(note);
        if self.held_len == MAX_HELD_NOTES {
            self.held.copy_within(1.., 0);
            self.held_len -= 1;
        }
        self.held[self.held_len] = note;
        self.held_len += 1;
        self.voice.note = f32::from(note);
        self.voice.gate = true;
        self.voice.trigger = self.voice.trigger.wrapping_add(1);
    }

    /// Relâchement d'une touche. Si d'autres touches sont encore tenues, la
    /// plus récente reprend la main sans réattaquer.
    pub fn note_off(&mut self, note: u8) {
        self.release_held(note);
        match self.held[..self.held_len].last() {
            Some(&previous) => self.voice.note = f32::from(previous),
            None => self.voice.gate = false,
        }
    }

    fn release_held(&mut self, note: u8) {
        if let Some(index) = self.held[..self.held_len].iter().position(|&n| n == note) {
            self.held.copy_within(index + 1..self.held_len, index);
            self.held_len -= 1;
        }
    }

    fn fade_len(&self) -> usize {
        ((CROSSFADE_SECONDS * self.sample_rate) as usize).max(1)
    }

    fn drain_messages(&mut self) {
        loop {
            match self.messages.peek() {
                // Un remplacement attend la fin du fondu en cours, et qu'il
                // reste de la place pour rendre l'ancien graphe.
                Ok(Message::Swap(_)) if self.fading || self.garbage.is_full() => return,
                Ok(_) => {}
                Err(_) => return,
            }
            match self.messages.pop() {
                Ok(Message::Swap(mut graph)) => {
                    graph.prepare(self.sample_rate);
                    if let Some(current) = &self.current {
                        graph.adopt_state(current);
                    }
                    self.previous = self.current.replace(graph);
                    self.fading = true;
                    self.fade_pos = 0;
                }
                Ok(Message::Param { node, param, value }) => {
                    if let Some(graph) = &mut self.current {
                        graph.set_param(node, param, value);
                    }
                }
                Ok(Message::NoteOn(note)) => self.note_on(note),
                Ok(Message::NoteOff(note)) => self.note_off(note),
                Err(_) => return,
            }
        }
    }

    fn finish_fade(&mut self) {
        self.fading = false;
        if let Some(previous) = self.previous.take() {
            // La place a été vérifiée au début du fondu, et seul ce thread
            // remplit cette file.
            let pushed = self.garbage.push(previous);
            debug_assert!(pushed.is_ok());
            if let Err(rtrb::PushError::Full(graph)) = pushed {
                // Ne jamais libérer ici : on garde le graphe en attendant.
                self.previous = Some(graph);
            }
        }
    }

    /// Calcule `out.len()` échantillons (mono).
    pub fn process(&mut self, out: &mut [f32]) {
        self.drain_messages();
        let fade_len = self.fade_len();
        for chunk in out.chunks_mut(MAX_BLOCK) {
            match &mut self.current {
                Some(graph) => graph.process_block(self.sample_rate, &self.voice, chunk),
                None => chunk.fill(0.0),
            }
            if !self.fading {
                continue;
            }
            let mut outgoing = [0.0; MAX_BLOCK];
            if let Some(previous) = &mut self.previous {
                previous.process_block(self.sample_rate, &self.voice, &mut outgoing[..chunk.len()]);
            }
            for (sample, &old) in chunk.iter_mut().zip(&outgoing) {
                let mix = (self.fade_pos as f32 / fade_len as f32).min(1.0);
                *sample = old + (*sample - old) * mix;
                self.fade_pos += 1;
            }
            if self.fade_pos >= fade_len {
                self.finish_fade();
            }
        }
    }
}
