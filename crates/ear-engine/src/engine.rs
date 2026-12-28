//! Moteur temps réel et sa télécommande.

use std::fmt;

use ear_patch::{Links, MACRO_COUNT, MAX_VOICES, NodeId, Patch, PatchError};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::dsp::{MAX_BLOCK, Voice};
use std::sync::Arc;

use crate::graph::{CompiledGraph, compile_with};
use crate::listen::InputTap;
use crate::meters::MeterBank;
use crate::midi::{DEFAULT_VELOCITY, MIDI_CHANNELS, MidiMessage};
use crate::samples::SampleCache;
use crate::surround::{CHANNELS, downmix};

/// Durée du fondu entre l'ancien et le nouveau graphe.
const CROSSFADE_SECONDS: f32 = 0.02;
const MESSAGE_CAPACITY: usize = 1024;
const GARBAGE_CAPACITY: usize = 16;
const MAX_HELD_NOTES: usize = 16;

/// Un bloc de son sur les six canaux du 5.1.
type Frame = [[f32; MAX_BLOCK]; CHANNELS];

/// Position de lecture de l'hôte.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Transport {
    pub playing: bool,
    /// Tempo, en battements par minute.
    pub tempo: f64,
    /// Position, en battements (noires) depuis le début du morceau.
    pub beats: f64,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            playing: false,
            tempo: 120.0,
            beats: 0.0,
        }
    }
}

enum Message {
    Swap(Box<CompiledGraph>),
    Param {
        node: NodeId,
        param: usize,
        value: f32,
    },
    NoteOn(u8, f32),
    NoteOff(u8),
    Midi(MidiMessage),
    AllNotesOff,
    Playback {
        playing: bool,
        tempo: f64,
    },
    Loop(Option<(f64, f64)>),
    /// Fin du morceau, en temps : la lecture s'y arrête. `None` : elle ne
    /// s'arrête pas d'elle-même.
    End(Option<f64>),
    Seek(f64),
    /// Métronome : la longueur d'un temps et celle d'une mesure, en temps du
    /// tempo. `None` : il se tait.
    Metronome(Option<(f64, f64)>),
    /// Une note à faire entendre seule par un « Motif ».
    Sound(NodeId, u8),
}

/// Durée de la note qu'un « Motif » fait entendre seule, en secondes.
const SOUNDED: f32 = 0.3;

/// Durée du clic du métronome, en secondes, et le temps qu'il met à
/// s'éteindre.
const CLICK: f32 = 0.03;
const CLICK_DECAY: f32 = 0.006;
/// Hauteur du clic, en hertz : celui du premier temps de la mesure, puis
/// celui des autres.
const CLICK_PITCH: [f32; 2] = [1760.0, 1175.0];
const CLICK_LEVEL: f32 = 0.5;

/// Nombre de temps, au moins, entre le lancement de la lecture et son départ
/// quand le métronome s'entend.
const COUNT_IN: f64 = 5.0;

/// Métronome : un clic à chaque temps, plus aigu au premier de la mesure. Il
/// bat en lecture comme à l'arrêt, et s'ajoute à la sortie, après le patch.
#[derive(Clone, Copy, Debug, Default)]
struct Metronome {
    /// Longueur d'un temps et d'une mesure, en temps du tempo ; `None` : il
    /// se tait.
    grid: Option<(f64, f64)>,
    /// Position atteinte, en temps du tempo : celle de la lecture, d'où il
    /// continue d'avancer à l'arrêt.
    beats: f64,
    /// Départ attendu, en temps du métronome : la lecture part quand il y
    /// arrive. `None` : pas de compte à rebours.
    count_in: Option<f64>,
    /// Rang du dernier temps rencontré ; `None` s'il se tait.
    last: Option<i64>,
    /// Clic en cours : son âge, en échantillons, et sa hauteur.
    click: Option<(u32, f32)>,
}

impl Metronome {
    /// Premier début de mesure à [`COUNT_IN`] temps au moins ; `None` s'il se
    /// tait.
    fn downbeat_to_start_on(&self) -> Option<f64> {
        let (step, bar) = self.grid?;
        Some(((self.beats + COUNT_IN * step) / bar - 1e-9).ceil() * bar)
    }

    /// Temps restant avant le départ attendu, arrondi au temps entier.
    fn counting(&self) -> Option<u32> {
        let ((step, _), at) = self.grid.zip(self.count_in)?;
        Some(((at - self.beats) / step - 1e-6).ceil().max(1.0) as u32)
    }

    /// Ajoute aux `len` premiers échantillons de `out` les clics des temps
    /// franchis, par la lecture ou, à l'arrêt, par le métronome seul.
    fn process(&mut self, transport: &Transport, sample_rate: f32, out: &mut Frame, len: usize) {
        let beats_per_sample = transport.tempo / 60.0 / f64::from(sample_rate);
        let from = if transport.playing {
            transport.beats
        } else {
            self.beats
        };
        self.beats = from + beats_per_sample * len as f64;
        let Some((step, bar)) = self.grid else {
            self.last = None;
            self.click = None;
            return;
        };
        let [left, right, ..] = out;
        for (i, (left, right)) in left.iter_mut().zip(right).take(len).enumerate() {
            let beats = from + beats_per_sample * i as f64;
            let rank = (beats / step + 1e-9).floor() as i64;
            // Un temps franchi ; ou le métronome ou la lecture qui part, ou
            // saute, pile sur un temps.
            let line = rank as f64 * step;
            let struck = match self.last {
                Some(last) => rank != last && (rank == last + 1 || beats - line < 0.01),
                None => beats - line < 0.01,
            };
            self.last = Some(rank);
            if struck {
                let first = line.rem_euclid(bar) < 1e-6;
                self.click = Some((0, CLICK_PITCH[usize::from(!first)]));
            }
            let Some((age, pitch)) = self.click else {
                continue;
            };
            let at = age as f32 / sample_rate;
            let sample = (std::f32::consts::TAU * pitch * at).sin()
                * (-at / CLICK_DECAY).exp()
                * CLICK_LEVEL;
            *left += sample;
            *right += sample;
            self.click = (at < CLICK).then_some((age + 1, pitch));
        }
    }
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
    let meters = Arc::new(MeterBank::default());
    let handle = EngineHandle {
        messages: message_tx,
        garbage: garbage_rx,
        samples: SampleCache::default(),
        meters: meters.clone(),
    };
    let engine = Engine {
        sample_rate,
        voices: [Voice::default(); MAX_VOICES],
        voice_count: 1,
        legato: false,
        ages: [0; MAX_VOICES],
        clock: 0,
        transport: Transport::default(),
        playback_loop: None,
        song_end: None,
        start: 0.0,
        macros: [None; MACRO_COUNT],
        meters,
        held: [(0, None); MAX_HELD_NOTES],
        held_len: 0,
        down: 0,
        channels: u16::MAX,
        bends: [0.0; MIDI_CHANNELS],
        modulations: [0.0; MIDI_CHANNELS],
        current: None,
        previous: None,
        fading: false,
        fade_pos: 0,
        messages: message_rx,
        garbage: garbage_tx,
        input: None,
        metronome: Metronome::default(),
    };
    (handle, engine)
}

/// Télécommande du moteur, utilisable depuis n'importe quel thread non
/// temps réel.
pub struct EngineHandle {
    messages: Producer<Message>,
    garbage: Consumer<Box<CompiledGraph>>,
    /// Fichiers d'échantillons déjà lus.
    samples: SampleCache,
    meters: Arc<MeterBank>,
}

impl EngineHandle {
    /// Compile le patch et le transmet au moteur, qui l'adopte à chaud.
    pub fn set_patch(&mut self, patch: &Patch) -> Result<(), EngineError> {
        self.collect_garbage();
        self.samples.retain_used_by(patch);
        let graph = compile_with(patch, &mut self.samples).map_err(EngineError::Patch)?;
        let graph = Box::new(graph);
        self.messages
            .push(Message::Swap(graph))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Attend désormais, à chaque patch reçu, que ses instruments soient
    /// entièrement prêts, au lieu de les laisser arriver pendant la lecture :
    /// pour un moteur qui joue aussitôt un passage court, dont les premières
    /// notes ne doivent pas manquer.
    pub fn wait_for_instruments(&mut self) {
        let links = self.samples.links().clone();
        self.samples = SampleCache::complete();
        self.samples.set_links(&links);
    }

    /// Dit d'où partent les liens de fichiers des patchs à venir. À faire
    /// suivre d'un [`EngineHandle::set_patch`].
    pub fn set_links(&mut self, links: &Links) {
        self.samples.set_links(links);
    }

    /// Change un paramètre sans recompiler. `param` est le rang du paramètre
    /// dans [`ear_patch::ModuleKind::params`].
    pub fn set_param(&mut self, node: NodeId, param: usize, value: f32) -> Result<(), EngineError> {
        self.messages
            .push(Message::Param { node, param, value })
            .map_err(|_| EngineError::QueueFull)
    }

    /// Mesures publiées par le moteur : niveaux et oscilloscopes. Leur
    /// répartition est donnée par [`crate::meter_layout`].
    pub fn meters(&self) -> &MeterBank {
        &self.meters
    }

    /// Les mêmes mesures, à partager avec un autre fil (écriture des
    /// enregistrements).
    pub fn shared_meters(&self) -> Arc<MeterBank> {
        self.meters.clone()
    }

    /// Transmet un message d'un clavier MIDI.
    pub fn midi(&mut self, message: MidiMessage) -> Result<(), EngineError> {
        self.messages
            .push(Message::Midi(message))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Fait entendre `note` seule par le « Motif » `node`, un court instant,
    /// à travers ce qui est câblé après lui : ce que joue son éditeur quand
    /// une note y est déplacée.
    pub fn sound_note(&mut self, node: NodeId, note: u8) -> Result<(), EngineError> {
        self.messages
            .push(Message::Sound(node, note))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Joue une note du clavier à l'écran : seuls les modules « Clavier »
    /// l'entendent.
    pub fn note_on(&mut self, note: u8) -> Result<(), EngineError> {
        self.note_on_with(note, DEFAULT_VELOCITY)
    }

    /// Comme [`EngineHandle::note_on`], à la force `velocity`, de 0 à 1.
    pub fn note_on_with(&mut self, note: u8, velocity: f32) -> Result<(), EngineError> {
        self.messages
            .push(Message::NoteOn(note, velocity.clamp(0.0, 1.0)))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Relâche une note jouée par [`EngineHandle::note_on`].
    pub fn note_off(&mut self, note: u8) -> Result<(), EngineError> {
        self.messages
            .push(Message::NoteOff(note))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Relâche toutes les notes, d'où qu'elles viennent : c'est le recours
    /// quand une note reste bloquée (relâchement jamais reçu).
    pub fn all_notes_off(&mut self) -> Result<(), EngineError> {
        self.messages
            .push(Message::AllNotesOff)
            .map_err(|_| EngineError::QueueFull)
    }

    /// Lance ou arrête la lecture, pour un moteur sans hôte (application
    /// autonome) : le moteur compte alors lui-même les battements, à partir
    /// de zéro à chaque lancement. Quand le métronome s'entend (voir
    /// [`EngineHandle::set_metronome`]), la lecture ne part qu'au premier
    /// début de mesure à cinq temps au moins ; d'ici là, le compte à rebours
    /// est donné par [`crate::Meters::count_in`].
    pub fn set_playback(&mut self, playing: bool, tempo: f64) -> Result<(), EngineError> {
        self.messages
            .push(Message::Playback { playing, tempo })
            .map_err(|_| EngineError::QueueFull)
    }

    /// Boucle de lecture de l'application autonome, en temps depuis le
    /// début : arrivée à la fin, la lecture reprend au départ, et elle part
    /// du départ quand on la lance. `None` : pas de boucle.
    pub fn set_loop(&mut self, region: Option<(f64, f64)>) -> Result<(), EngineError> {
        self.messages
            .push(Message::Loop(region))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Fin du morceau de l'application autonome, en temps depuis le début :
    /// sans boucle, la lecture s'y arrête d'elle-même (voir
    /// [`crate::Meters::take_ended`]). `None` : elle continue.
    pub fn set_end(&mut self, end: Option<f64>) -> Result<(), EngineError> {
        self.messages
            .push(Message::End(end))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Place la lecture de l'application autonome à `beats` temps du début :
    /// tout de suite si elle est lancée, et c'est de là qu'elle repartira
    /// ensuite, plutôt que du début. Une boucle garde la priorité : la
    /// lecture part de son départ quand la position est en dehors.
    pub fn seek(&mut self, beats: f64) -> Result<(), EngineError> {
        self.messages
            .push(Message::Seek(beats))
            .map_err(|_| EngineError::QueueFull)
    }

    /// Fait entendre le métronome de l'application autonome, en lecture comme
    /// à l'arrêt : un clic à chaque temps, long de `step` temps du tempo, plus
    /// aigu au début de chaque mesure de `bar` temps. `None` : il se tait.
    pub fn set_metronome(&mut self, grid: Option<(f64, f64)>) -> Result<(), EngineError> {
        self.messages
            .push(Message::Metronome(grid))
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
    voices: [Voice; MAX_VOICES],
    /// Nombre de voix du graphe courant.
    voice_count: usize,
    legato: bool,
    /// Date du dernier enfoncement ou relâchement de chaque voix : sert à
    /// choisir la voix à réutiliser.
    ages: [u64; MAX_VOICES],
    clock: u64,
    transport: Transport,
    /// Boucle de lecture (départ, fin), en temps ; jamais vide.
    playback_loop: Option<(f64, f64)>,
    /// Fin du morceau, en temps : sans boucle, la lecture s'y arrête.
    song_end: Option<f64>,
    /// Position d'où part la lecture, en temps.
    start: f64,
    /// Dernière position reçue pour chaque macro, de 0 à 1.
    macros: [Option<f32>; MACRO_COUNT],
    /// Mesures destinées à l'interface.
    meters: Arc<MeterBank>,
    /// En monophonie : notes tenues et leur canal, de la plus ancienne à la plus récente.
    held: [(u8, Option<u8>); MAX_HELD_NOTES],
    held_len: usize,
    /// Touches enfoncées, un bit par note MIDI : pour l'affichage.
    down: u128,
    /// Canaux MIDI écoutés par le graphe courant, un bit par canal : les
    /// notes des autres ne prennent pas de voix.
    channels: u16,
    /// Molettes de hauteur et de modulation de chaque canal.
    bends: [f32; MIDI_CHANNELS],
    modulations: [f32; MIDI_CHANNELS],
    current: Option<Box<CompiledGraph>>,
    /// Graphe sortant, pendant un fondu.
    previous: Option<Box<CompiledGraph>>,
    fading: bool,
    fade_pos: usize,
    messages: Consumer<Message>,
    garbage: Producer<Box<CompiledGraph>>,
    /// Son de l'entrée audio, pour les modules « Micro ».
    input: Option<InputTap>,
    metronome: Metronome,
}

impl Engine {
    /// Branche l'entrée audio : les modules « Micro » joueront ce qu'elle
    /// reçoit. À faire avant de confier le moteur au fil audio.
    pub fn set_input(&mut self, tap: InputTap) {
        self.input = Some(tap);
    }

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
        Self::apply_macros(&self.macros, &mut graph);
        if let Some(current) = &self.current {
            graph.adopt_state(current);
        }
        self.adopt_voice_settings(&graph);
        self.current = Some(Box::new(graph));
        self.previous = None;
        self.fading = false;
    }

    /// Donne la position (de 0 à 1) de la macro `index`, telle que l'hôte
    /// l'automatise. Elle s'applique au graphe courant et aux suivants.
    pub fn set_macro(&mut self, index: usize, normalized: f32) {
        if let Some(slot) = self.macros.get_mut(index) {
            *slot = Some(normalized);
            if let Some(graph) = &mut self.current {
                graph.set_macro(index, normalized);
            }
        }
    }

    /// Applique à un graphe les positions de macros déjà reçues.
    fn apply_macros(macros: &[Option<f32>; MACRO_COUNT], graph: &mut CompiledGraph) {
        for (index, value) in macros.iter().enumerate() {
            if let Some(value) = *value {
                graph.set_macro(index, value);
            }
        }
    }

    /// Adopte le nombre de voix et le mode legato d'un graphe. Si le nombre
    /// de voix change, les notes tenues sont relâchées.
    fn adopt_voice_settings(&mut self, graph: &CompiledGraph) {
        self.legato = graph.legato();
        self.channels = graph.channels();
        let count = graph.voices().clamp(1, MAX_VOICES);
        if count != self.voice_count {
            self.voice_count = count;
            self.held_len = 0;
            self.down = 0;
            for voice in &mut self.voices {
                voice.gate = false;
            }
        }
    }

    /// Donne la position de lecture de l'hôte pour le prochain bloc.
    pub fn set_transport(&mut self, transport: Transport) {
        self.transport = transport;
    }

    /// Comme [`Engine::set_transport`], pour un hôte qui ne donne pas
    /// toujours sa position : sans elle, le moteur continue de compter les
    /// battements lui-même.
    pub fn set_host_transport(&mut self, playing: bool, tempo: Option<f64>, beats: Option<f64>) {
        self.transport.playing = playing;
        if let Some(tempo) = tempo.filter(|t| t.is_finite() && *t > 0.0) {
            self.transport.tempo = tempo;
        }
        if let Some(beats) = beats.filter(|b| b.is_finite()) {
            self.transport.beats = beats;
        }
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
        self.voices = [Voice::default(); MAX_VOICES];
        self.ages = [0; MAX_VOICES];
        self.held_len = 0;
        self.down = 0;
        if let Some(graph) = &mut self.current {
            graph.reset();
        }
    }

    /// Message d'un clavier MIDI.
    pub fn midi(&mut self, message: MidiMessage) {
        match message {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } => {
                if self.channels >> (channel & 15) & 1 == 1 {
                    self.press(note, Some(channel & 15), velocity);
                }
            }
            MidiMessage::NoteOff { channel, note } => self.release(note, Some(channel & 15)),
            MidiMessage::Bend { channel, value } => {
                self.bends[usize::from(channel & 15)] = value;
                self.turn_wheels(channel & 15);
            }
            MidiMessage::Modulation { channel, value } => {
                self.modulations[usize::from(channel & 15)] = value;
                self.turn_wheels(channel & 15);
            }
        }
    }

    /// Donne la position des molettes d'un canal aux voix qui y jouent.
    fn turn_wheels(&mut self, channel: u8) {
        for voice in &mut self.voices {
            if voice.channel == Some(channel) {
                voice.bend = self.bends[usize::from(channel)];
                voice.modulation = self.modulations[usize::from(channel)];
            }
        }
    }

    /// Enfoncement d'une touche du clavier à l'écran.
    pub fn note_on(&mut self, note: u8) {
        self.note_on_with(note, DEFAULT_VELOCITY);
    }

    /// La même, à la force `velocity`, de 0 à 1.
    pub fn note_on_with(&mut self, note: u8, velocity: f32) {
        self.press(note, None, velocity);
    }

    /// Relâchement d'une touche du clavier à l'écran.
    pub fn note_off(&mut self, note: u8) {
        self.release(note, None);
    }

    /// Fait jouer à la voix `index` une note du canal `channel`.
    fn assign(&mut self, index: usize, note: u8, channel: Option<u8>) {
        let wheel = |wheels: &[f32; MIDI_CHANNELS]| channel.map_or(0.0, |c| wheels[usize::from(c)]);
        let (bend, modulation) = (wheel(&self.bends), wheel(&self.modulations));
        let voice = &mut self.voices[index];
        voice.note = f32::from(note);
        voice.channel = channel;
        voice.bend = bend;
        voice.modulation = modulation;
        voice.gate = true;
    }

    /// Enfoncement d'une touche.
    ///
    /// En monophonie, la dernière note jouée a la priorité. En polyphonie,
    /// la note prend une voix libre (celle relâchée depuis le plus
    /// longtemps) ou, à défaut, la voix enfoncée depuis le plus longtemps.
    fn press(&mut self, note: u8, channel: Option<u8>, velocity: f32) {
        self.clock += 1;
        self.down |= 1 << (note & 127);
        if self.voice_count == 1 {
            self.release_held(note, channel);
            let overlapping = self.held_len > 0;
            if self.held_len == MAX_HELD_NOTES {
                self.held.copy_within(1.., 0);
                self.held_len -= 1;
            }
            self.held[self.held_len] = (note, channel);
            self.held_len += 1;
            self.assign(0, note, channel);
            let voice = &mut self.voices[0];
            voice.velocity = velocity;
            if !(self.legato && overlapping) {
                voice.trigger = voice.trigger.wrapping_add(1);
            }
            return;
        }
        let candidates = 0..self.voice_count;
        let same_note = candidates
            .clone()
            .find(|&v| self.voices[v].plays(note, channel));
        let free = candidates
            .clone()
            .filter(|&v| !self.voices[v].gate)
            .min_by_key(|&v| self.ages[v]);
        let oldest = candidates.min_by_key(|&v| self.ages[v]);
        let Some(index) = same_note.or(free).or(oldest) else {
            return;
        };
        self.assign(index, note, channel);
        let voice = &mut self.voices[index];
        voice.velocity = velocity;
        voice.trigger = voice.trigger.wrapping_add(1);
        self.ages[index] = self.clock;
    }

    /// Relâchement d'une touche. En monophonie, si d'autres touches sont
    /// encore tenues, la plus récente reprend la main sans réattaquer.
    fn release(&mut self, note: u8, channel: Option<u8>) {
        self.clock += 1;
        self.down &= !(1 << (note & 127));
        if self.voice_count == 1 {
            self.release_held(note, channel);
            match self.held[..self.held_len].last() {
                Some(&(previous, channel)) => self.assign(0, previous, channel),
                None => self.voices[0].gate = false,
            }
            return;
        }
        for index in 0..self.voice_count {
            if self.voices[index].plays(note, channel) {
                self.voices[index].gate = false;
                self.ages[index] = self.clock;
            }
        }
    }

    /// Relâche toutes les notes. Les enveloppes font leur relâche : le son
    /// s'éteint sans clic.
    pub fn all_notes_off(&mut self) {
        self.clock += 1;
        self.held_len = 0;
        self.down = 0;
        for (voice, age) in self.voices.iter_mut().zip(&mut self.ages) {
            if voice.gate {
                voice.gate = false;
                *age = self.clock;
            }
        }
    }

    fn release_held(&mut self, note: u8, channel: Option<u8>) {
        let held = &self.held[..self.held_len];
        if let Some(index) = held.iter().position(|&key| key == (note, channel)) {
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
                    Self::apply_macros(&self.macros, &mut graph);
                    if let Some(current) = &self.current {
                        graph.adopt_state(current);
                    }
                    self.adopt_voice_settings(&graph);
                    self.previous = self.current.replace(graph);
                    self.fading = true;
                    self.fade_pos = 0;
                }
                Ok(Message::Param { node, param, value }) => {
                    if let Some(graph) = &mut self.current {
                        graph.set_param(node, param, value);
                    }
                }
                Ok(Message::NoteOn(note, velocity)) => self.note_on_with(note, velocity),
                Ok(Message::NoteOff(note)) => self.note_off(note),
                Ok(Message::Midi(message)) => self.midi(message),
                Ok(Message::AllNotesOff) => self.all_notes_off(),
                Ok(Message::Playback { playing, tempo }) => {
                    let running = playing && self.transport.playing;
                    self.set_host_transport(running, Some(tempo), None);
                    if !playing {
                        self.metronome.count_in = None;
                    } else if !running && self.metronome.count_in.is_none() {
                        match self.metronome.downbeat_to_start_on() {
                            Some(at) => self.metronome.count_in = Some(at),
                            None => self.launch(),
                        }
                    }
                }
                Ok(Message::Loop(region)) => {
                    self.playback_loop =
                        region.filter(|(start, end)| start.is_finite() && end > start);
                    // Déjà au-delà de la fin : retour au départ.
                    if let Some((start, end)) = self.playback_loop
                        && self.transport.beats >= end
                    {
                        self.transport.beats = start;
                    }
                }
                Ok(Message::End(end)) => {
                    self.song_end = end.filter(|end| end.is_finite() && *end > 0.0);
                }
                Ok(Message::Sound(node, note)) => {
                    let samples = (SOUNDED * self.sample_rate) as u32;
                    if let Some(graph) = &mut self.current {
                        graph.sound(node, note, samples);
                    }
                }
                Ok(Message::Metronome(grid)) => {
                    let grid = grid.filter(|(step, bar)| *step > 0.0 && *bar >= *step);
                    let was = std::mem::replace(&mut self.metronome.grid, grid);
                    // Allumé, il part d'un premier temps.
                    if was.is_none() {
                        self.metronome.beats = 0.0;
                    }
                    // Chiffrage changé pendant le compte à rebours : le
                    // départ suit les nouvelles mesures.
                    if grid.is_some() && grid != was && self.metronome.count_in.is_some() {
                        self.metronome.count_in = self.metronome.downbeat_to_start_on();
                    }
                }
                Ok(Message::Seek(beats)) => {
                    if beats.is_finite() {
                        self.start = beats.max(0.0);
                        self.transport.beats = self.start;
                    }
                }
                Err(_) => return,
            }
        }
    }

    /// Lance la lecture, depuis la position d'où elle doit partir.
    fn launch(&mut self) {
        self.transport.beats = match self.playback_loop {
            // Hors de la boucle, la lecture part de son départ.
            Some((start, end)) if !(start..end).contains(&self.start) => start,
            Some(_) => self.start,
            // Placée à la fin du morceau ou après : il repart du début.
            None if self.song_end.is_some_and(|end| self.start >= end) => 0.0,
            None => self.start,
        };
        self.transport.playing = true;
        self.metronome.count_in = None;
        // La lecture a ses propres temps : le premier s'entend s'il tombe au
        // départ.
        self.metronome.last = None;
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

    /// Calcule `out.len()` échantillons en mono : la moyenne des deux
    /// canaux. Un patch sans module stéréo donne le même signal des deux
    /// côtés, donc exactement ce signal.
    pub fn process(&mut self, out: &mut [f32]) {
        self.drain_messages();
        for chunk in out.chunks_mut(MAX_BLOCK) {
            let [left, right, ..] = self.process_downmixed(chunk.len());
            for ((out, left), right) in chunk.iter_mut().zip(left).zip(right) {
                *out = (left + right) * 0.5;
            }
        }
    }

    /// Calcule un bloc stéréo ; `left` et `right` ont la même longueur. Un
    /// patch en 5.1 y est réduit à deux canaux.
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        debug_assert_eq!(left.len(), right.len());
        self.drain_messages();
        for (left, right) in left.chunks_mut(MAX_BLOCK).zip(right.chunks_mut(MAX_BLOCK)) {
            let frame = self.process_downmixed(left.len());
            left.copy_from_slice(&frame[0][..left.len()]);
            right.copy_from_slice(&frame[1][..right.len()]);
        }
    }

    /// Calcule un bloc 5.1 : gauche, droite, centre, graves (LFE), arrière
    /// gauche, arrière droite, de même longueur. Un patch stéréo n'occupe
    /// que les deux premiers canaux.
    pub fn process_surround(&mut self, mut channels: [&mut [f32]; CHANNELS]) {
        self.drain_messages();
        let total = channels[0].len();
        debug_assert!(channels.iter().all(|channel| channel.len() == total));
        for start in (0..total).step_by(MAX_BLOCK) {
            let len = (total - start).min(MAX_BLOCK);
            let mut frame = [[0.0; MAX_BLOCK]; CHANNELS];
            self.process_chunk(&mut frame, len);
            for (channel, block) in channels.iter_mut().zip(&frame) {
                channel[start..start + len].copy_from_slice(&block[..len]);
            }
        }
    }

    fn process_downmixed(&mut self, len: usize) -> Frame {
        let mut frame = [[0.0; MAX_BLOCK]; CHANNELS];
        self.process_chunk(&mut frame, len);
        downmix(&mut frame, len);
        frame
    }

    /// [`Engine::process_chunk`] en deux parts, de `at` puis `len - at`
    /// échantillons, quand quelque chose change à `at`.
    fn process_split(&mut self, out: &mut Frame, at: usize, len: usize) {
        self.process_chunk(out, at);
        let mut rest = [[0.0; MAX_BLOCK]; CHANNELS];
        self.process_chunk(&mut rest, len - at);
        for (out, rest) in out.iter_mut().zip(&rest) {
            out[at..len].copy_from_slice(&rest[..len - at]);
        }
    }

    /// Calcule au plus [`MAX_BLOCK`] échantillons, fondu compris, au début
    /// de chaque canal.
    fn process_chunk(&mut self, out: &mut Frame, len: usize) {
        self.meters.set_notes(self.down);
        let sounding = self.voices[..self.voice_count]
            .iter()
            .filter(|voice| voice.gate)
            .fold(0u128, |notes, voice| notes | 1 << (voice.note as u8 & 127));
        self.meters.set_sounding(sounding);
        let fade_len = self.fade_len();
        // Compte à rebours : la lecture part quand le métronome arrive au
        // début de mesure attendu, ou tout de suite s'il est coupé.
        if let Some(at) = self.metronome.count_in {
            let left = at - self.metronome.beats;
            if self.metronome.grid.is_some() && left > 1e-6 {
                let tempo = self
                    .current
                    .as_ref()
                    .and_then(|graph| graph.tempo(false))
                    .unwrap_or(self.transport.tempo);
                let beats_per_sample = tempo / 60.0 / f64::from(self.sample_rate);
                // Sans le reste des arrondis, qui décalerait le départ.
                let until_start = (left / beats_per_sample - 1e-6).ceil() as usize;
                if until_start < len {
                    self.process_split(out, until_start, len);
                    return;
                }
            } else {
                self.launch();
            }
        }
        // Fin de la boucle atteinte pile à la fin du bloc précédent : retour
        // au départ.
        if self.transport.playing
            && let Some((start, end)) = self.playback_loop
            && self.transport.beats >= end
        {
            self.transport.beats = start + (self.transport.beats - end).min(end - start);
        }
        // Fin du morceau, sans boucle : la lecture s'arrête.
        if self.transport.playing
            && self.playback_loop.is_none()
            && self.song_end.is_some_and(|end| self.transport.beats >= end)
        {
            self.transport.playing = false;
            self.meters.set_ended();
        }
        let mut transport = self.transport;
        // Un module « Tempo » dans le patch remplace le tempo de l'hôte.
        if let Some(tempo) = self
            .current
            .as_ref()
            .and_then(|graph| graph.tempo(transport.playing))
        {
            transport.tempo = tempo;
        }
        if transport.playing {
            let beats_per_sample = transport.tempo / 60.0 / f64::from(self.sample_rate);
            // La fin de la boucle tombe dans ce bloc : il est coupé en deux,
            // et la seconde part reprend au départ.
            // De même à la fin du morceau, où la seconde part est à l'arrêt.
            let boundary = self.playback_loop.map(|(_, end)| end).or(self.song_end);
            if let Some(end) = boundary
                && transport.beats < end
            {
                let until_end = ((end - transport.beats) / beats_per_sample).ceil() as usize;
                if until_end < len {
                    // La première part s'arrête sur la fin ; la seconde
                    // repart du départ, au début du bloc suivant.
                    self.process_split(out, until_end, len);
                    return;
                }
            }
            self.transport.beats += beats_per_sample * len as f64;
        }
        let mut input = [0.0; MAX_BLOCK];
        let input = &mut input[..len];
        if let Some(tap) = &mut self.input {
            tap.read(input);
        }
        match &mut self.current {
            Some(graph) => {
                let meters = Some(&*self.meters);
                graph.process_block(
                    self.sample_rate,
                    &self.voices,
                    &transport,
                    meters,
                    input,
                    out,
                );
            }
            None => *out = [[0.0; MAX_BLOCK]; CHANNELS],
        }
        let program = self.current.as_ref().and_then(|g| g.program_segment());
        self.meters.set_tempo(transport.tempo, program);
        self.meters
            .set_beats(transport.playing.then_some(transport.beats));
        self.meters.set_count_in(self.metronome.counting());
        if !self.fading {
            self.metronome
                .process(&transport, self.sample_rate, out, len);
            return;
        }
        let mut old = [[0.0; MAX_BLOCK]; CHANNELS];
        if let Some(previous) = &mut self.previous {
            // Seul le graphe entrant publie ses mesures.
            previous.process_block(
                self.sample_rate,
                &self.voices,
                &transport,
                None,
                input,
                &mut old,
            );
        }
        for i in 0..len {
            let mix = (self.fade_pos as f32 / fade_len as f32).min(1.0);
            for (out, old) in out.iter_mut().zip(&old) {
                out[i] = old[i] + (out[i] - old[i]) * mix;
            }
            self.fade_pos += 1;
        }
        if self.fade_pos >= fade_len {
            self.finish_fade();
        }
        // Après le fondu : un patch qui change ne baisse pas le clic.
        self.metronome
            .process(&transport, self.sample_rate, out, len);
    }
}

#[cfg(test)]
mod tests {
    use ear_patch::{ModuleKind, PortRef};

    use super::*;
    use crate::graph::compile;

    /// Moteur dont le clavier est réglé sur `voices` voix (valeur du
    /// paramètre) et `legato`.
    fn engine_with(voices: f32, legato: f32) -> Engine {
        let mut patch = Patch::default_synth();
        let keyboard = patch
            .nodes()
            .iter()
            .find(|n| n.kind == ModuleKind::Keyboard)
            .unwrap()
            .id;
        patch.set_param(keyboard, "voices", voices).unwrap();
        patch.set_param(keyboard, "legato", legato).unwrap();
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        engine
    }

    /// Calcule `seconds` secondes ; renvoie le niveau crête.
    fn run(engine: &mut Engine, seconds: f32) -> f32 {
        let mut out = vec![0.0; (48_000.0 * seconds) as usize];
        engine.process(&mut out);
        out.iter().fold(0.0, |m: f32, x| m.max(x.abs()))
    }

    fn work(engine: &Engine) -> (usize, usize) {
        let graph = engine.current.as_ref().unwrap();
        (graph.work(), graph.full_work())
    }

    #[test]
    fn silent_voices_fall_asleep_and_wake_on_the_next_note() {
        let mut engine = engine_with(2.0, 0.0);
        // Rien ne joue : la chaîne du clavier dort, seul le reste tourne.
        assert_eq!(run(&mut engine, 0.1), 0.0);
        let (idle, full) = work(&engine);
        assert!(idle < full / 2, "{idle} sur {full}");

        // Une note réveille la voix dès son premier bloc.
        engine.note_on(60);
        let mut first = vec![0.0; 2 * MAX_BLOCK];
        engine.process(&mut first);
        assert!(
            first.iter().any(|&x| x != 0.0),
            "l'attaque n'est pas perdue"
        );
        assert!(run(&mut engine, 0.2) > 0.05);
        let (playing, _) = work(&engine);
        assert!(playing > idle);

        // Relâchée, la note s'éteint (l'enveloppe se coupe vers 0,6 s), puis
        // la voix dort.
        engine.note_off(60);
        assert!(run(&mut engine, 0.1) > 0.0, "la relâche s'entend");
        run(&mut engine, 1.0);
        assert_eq!(work(&engine).0, idle);
    }

    #[test]
    fn a_chain_that_never_falls_silent_stays_awake() {
        // Oscillateur branché sur la hauteur du clavier, sans enveloppe : il
        // sonne même sans note, et doit continuer.
        let mut patch = Patch::new();
        let keyboard = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(keyboard, "pitch"), PortRef::new(osc, "pitch"))
            .unwrap();
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
            .unwrap();
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.5);
        assert!(run(&mut engine, 0.1) > 0.1, "le son continue");
        let (done, full) = work(&engine);
        assert_eq!(done, full);
    }

    #[test]
    fn modules_that_lead_nowhere_are_not_computed() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
            .unwrap();
        // Un oscillateur et un filtre branchés nulle part.
        let lonely = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        patch
            .connect(PortRef::new(lonely, "out"), PortRef::new(filter, "in"))
            .unwrap();
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        assert!(run(&mut engine, 0.05) > 0.1);
        assert_eq!(work(&engine), (2, 4));
    }

    #[test]
    fn a_muted_output_lets_no_sound_through() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(osc, "out"), PortRef::new(out, "in"))
            .unwrap();
        patch.set_muted(osc, true).unwrap();
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        assert_eq!(run(&mut engine, 0.05), 0.0);
        patch.set_muted(osc, false).unwrap();
        engine.install(compile(&patch).unwrap());
        assert!(run(&mut engine, 0.05) > 0.1);
    }

    /// Câbles d'un patch de test, donnés par leurs prises.
    fn wire(patch: &mut Patch, cables: &[(NodeId, &str, NodeId, &str)]) {
        for &(from, output, to, input) in cables {
            patch
                .connect(PortRef::new(from, output), PortRef::new(to, input))
                .unwrap();
        }
    }

    #[test]
    fn what_only_feeds_a_muted_output_is_not_computed() {
        let mut patch = Patch::new();
        let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        let shared = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        wire(
            &mut patch,
            &[
                (lfo, "out", osc, "param:tune"),
                (osc, "out", filter, "in"),
                (shared, "out", filter, "in"),
                (filter, "out", mixer, "in1"),
                (shared, "out", mixer, "in2"),
                (mixer, "out", out, "in"),
            ],
        );
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.01);
        assert_eq!(work(&engine), (6, 6));

        // Filtre coupé : ni lui, ni l'oscillateur, ni le LFO. L'oscillateur
        // partagé s'entend encore par le mixeur.
        patch.set_muted(filter, true).unwrap();
        engine.install(compile(&patch).unwrap());
        assert!(run(&mut engine, 0.05) > 0.1);
        assert_eq!(work(&engine), (3, 6));

        // Tout est coupé au bout : seule la sortie reste.
        patch.set_muted(mixer, true).unwrap();
        engine.install(compile(&patch).unwrap());
        assert_eq!(run(&mut engine, 0.05), 0.0);
        assert_eq!(work(&engine), (1, 6));
    }

    #[test]
    fn a_wired_transcriber_counts_only_if_something_plays_its_notes() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let listener = patch.add_node(ModuleKind::Transcriber, [0.0, 0.0]);
        let voice = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        wire(&mut patch, &[(osc, "out", listener, "in")]);
        let (_, mut engine) = engine(48_000.0);
        // Seul, il montre ce qu'il entend : lui et sa source sont calculés.
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.01);
        assert_eq!(work(&engine).0, 3, "transcripteur, source et sortie");

        // Câblé jusqu'à une sortie : toute la chaîne.
        wire(
            &mut patch,
            &[
                (listener, "pitch", voice, "pitch"),
                (voice, "out", out, "in"),
            ],
        );
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.01);
        assert_eq!(work(&engine).0, 4);

        // Sortie coupée : plus rien ne justifie de l'écouter.
        patch.set_muted(out, true).unwrap();
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.01);
        assert_eq!(work(&engine).0, 0, "plus rien n'est calculé");
    }

    #[test]
    fn a_muted_curve_leaves_the_setting_where_it_was() {
        let (mut patch, curve, filter) = curve_patch("100@1s");
        patch.set_param(filter, "cutoff", 4_000.0).unwrap();
        let (handle, mut engine) = engine(48_000.0);
        let mut mute = |engine: &mut Engine, muted| {
            patch.set_muted(curve, muted).unwrap();
            engine.install(compile(&patch).unwrap());
            run(engine, 0.05);
            let layout = crate::meter_layout(&patch).unwrap();
            let slot = layout.param_slot(filter.0, 0)?;
            handle.meters().param_value(slot)
        };
        assert_eq!(mute(&mut engine, false), Some(100.0));
        let full = work(&engine).0;
        assert_eq!(mute(&mut engine, true), None, "comme sans câble");
        assert_eq!(work(&engine).0, full - 1, "elle n'est plus calculée");
        assert_eq!(mute(&mut engine, false), Some(100.0));
    }

    /// Ajoute une courbe qui coupe `target` de la première à la deuxième
    /// seconde de lecture.
    fn mute_by_curve(patch: &mut Patch, target: NodeId) -> NodeId {
        let switch = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
        patch
            .set_program(switch, "0@1s 1@1s 0@10s".to_owned())
            .unwrap();
        wire(patch, &[(switch, "out", target, "mute")]);
        switch
    }

    #[test]
    fn a_signal_on_the_mute_jack_cuts_the_module_and_what_feeds_it() {
        // Un groupe, un module de la chaîne, la sortie elle-même, puis un
        // module contourné.
        for case in 0..4 {
            let mut patch = Patch::new();
            let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
            let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
            let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
            let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
            patch.set_param(osc, "waveform", 0.0).unwrap();
            wire(
                &mut patch,
                &[
                    (lfo, "out", osc, "param:tune"),
                    (osc, "out", filter, "in"),
                    (filter, "out", out, "in"),
                ],
            );
            let target = match case {
                0 => patch.group(&[osc, filter]).unwrap(),
                1 | 3 => filter,
                _ => out,
            };
            patch.set_bypassed(target, case == 3).unwrap();
            mute_by_curve(&mut patch, target);
            let layout = crate::meter_layout(&patch).unwrap();
            let slot = layout.mute_slot(target.0).unwrap();
            let (handle, mut engine) = engine(48_000.0);
            engine.install(compile(&patch).unwrap());
            engine.set_host_transport(true, Some(120.0), Some(0.0));

            assert!(run(&mut engine, 0.9) > 0.1, "cas {case}");
            assert!(!handle.meters().is_shut(slot));
            let full = work(&engine).0;
            run(&mut engine, 0.2);
            assert!(handle.meters().is_shut(slot));
            assert_eq!(run(&mut engine, 0.8), 0.0, "cas {case}");
            // Restent la courbe et, quand ce n'est pas elle, la sortie.
            let left = if case == 2 { 1 } else { 2 };
            assert_eq!(work(&engine).0, left, "cas {case}");
            assert!(run(&mut engine, 0.3) > 0.1, "cas {case}");
            assert!(!handle.meters().is_shut(slot));
            assert_eq!(work(&engine).0, full, "cas {case}");
        }
    }

    #[test]
    fn the_mute_jack_fades_the_sound_without_a_click() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_param(osc, "waveform", 0.0).unwrap();
        wire(&mut patch, &[(osc, "out", out, "in")]);
        let jump = |patch: &Patch| {
            let (_, mut engine) = engine(48_000.0);
            engine.install(compile(patch).unwrap());
            engine.set_host_transport(true, Some(120.0), Some(0.0));
            let mut sound = vec![0.0f32; 144_000];
            engine.process(&mut sound);
            let steps = sound.windows(2).map(|w| (w[1] - w[0]).abs());
            steps.fold(0.0, f32::max)
        };
        let plain = jump(&patch);
        let switch = mute_by_curve(&mut patch, osc);
        assert!(jump(&patch) < plain * 1.3, "{} {plain}", jump(&patch));
        patch.remove_node(switch).unwrap();
        mute_by_curve(&mut patch, out);
        assert!(jump(&patch) < plain * 1.3, "{} {plain}", jump(&patch));
    }

    #[test]
    fn a_curve_written_in_beats_follows_the_playback_position() {
        // Coupure du filtre que pilote la courbe, un instant plus tard.
        let cutoff = |engine: &mut Engine, handle: &EngineHandle, patch: &Patch| {
            let layout = crate::meter_layout(patch).unwrap();
            let filter = patch.nodes().iter().find(|n| n.kind == ModuleKind::Filter);
            run(engine, 0.1);
            let slot = layout.param_slot(filter.unwrap().id.0, 0).unwrap();
            handle.meters().param_value(slot).unwrap()
        };
        // À 120 bpm : quatre temps à 100, quatre à 200, huit à 300.
        let (patch, ..) = curve_patch("100@4t 200@1m 300@8t");
        {
            let (mut handle, mut engine) = engine(48_000.0);
            engine.install(compile(&patch).unwrap());
            handle.set_playback(true, 120.0).unwrap();
            assert_eq!(cutoff(&mut engine, &handle, &patch), 100.0);
            // La lecture placée au dixième temps : la courbe y est aussi.
            handle.seek(10.0).unwrap();
            assert_eq!(cutoff(&mut engine, &handle, &patch), 300.0);
            handle.seek(5.0).unwrap();
            assert_eq!(cutoff(&mut engine, &handle, &patch), 200.0);
            // Une boucle sur la deuxième mesure : la courbe y reste, tour
            // après tour.
            handle.set_loop(Some((4.0, 8.0))).unwrap();
            for _ in 0..30 {
                assert_eq!(cutoff(&mut engine, &handle, &patch), 200.0);
            }
            handle.set_loop(None).unwrap();
            // Passé sa fin, la courbe en boucle recommence avec le morceau.
            handle.seek(17.0).unwrap();
            assert_eq!(cutoff(&mut engine, &handle, &patch), 100.0);
        }
        // Écrite en secondes, elle compte le temps écoulé : la lecture
        // déplacée ne la déplace pas.
        let (patch, ..) = curve_patch("100@2s 200@2s 300@4s");
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        handle.set_playback(true, 120.0).unwrap();
        run(&mut engine, 0.1);
        handle.seek(10.0).unwrap();
        assert_eq!(cutoff(&mut engine, &handle, &patch), 100.0);
    }

    #[test]
    fn a_tempo_written_in_beats_follows_the_playback_position() {
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&tempo_program("60@4t 120@2m 90@4t", false)).unwrap());
        handle.set_playback(true, 90.0).unwrap();
        engine.process(&mut [0.0; 4_800]);
        assert_eq!(handle.meters().tempo(), 60.0);
        // La lecture placée dans la deuxième mesure : son tempo.
        handle.seek(6.0).unwrap();
        engine.process(&mut [0.0; 4_800]);
        assert_eq!(handle.meters().tempo(), 120.0);
        assert_eq!(handle.meters().program_segment(), Some(1));
        // Revenue au début : le premier tempo, et non le dernier joué.
        handle.seek(1.0).unwrap();
        engine.process(&mut [0.0; 4_800]);
        assert_eq!(handle.meters().tempo(), 60.0);
        handle.seek(13.0).unwrap();
        engine.process(&mut [0.0; 4_800]);
        assert_eq!(handle.meters().tempo(), 90.0);
    }

    #[test]
    fn a_curve_cut_by_its_jack_gives_the_knob_back_and_stays_in_time() {
        let (mut patch, curve, filter) = curve_patch("100@1s 200@1s 300@10s");
        patch.set_param(filter, "cutoff", 4_000.0).unwrap();
        mute_by_curve(&mut patch, curve);
        let layout = crate::meter_layout(&patch).unwrap();
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        engine.set_host_transport(true, Some(120.0), Some(0.0));
        let cutoff = || {
            let slot = layout.param_slot(filter.0, 0).unwrap();
            handle.meters().param_value(slot).unwrap()
        };
        for expected in [100.0, 4_000.0, 300.0] {
            run(&mut engine, 0.4);
            let shown = cutoff();
            assert!((shown - expected).abs() < 1.0, "{shown} pour {expected}");
            // Une modification du patch n'y change rien.
            engine.install(compile(&patch).unwrap());
            run(&mut engine, 0.4);
            let shown = cutoff();
            assert!((shown - expected).abs() < 1.0, "{shown} pour {expected}");
            // Écarte la lecture des changements.
            run(&mut engine, 0.2);
        }
    }

    #[test]
    fn a_muted_mute_signal_cuts_nothing() {
        // Une courbe coupe l'oscillateur, une autre coupe la première : la
        // coupure de l'oscillateur est levée d'autant.
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        let always = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
        patch.set_program(always, "1".to_owned()).unwrap();
        wire(
            &mut patch,
            &[(osc, "out", out, "in"), (always, "out", osc, "mute")],
        );
        mute_by_curve(&mut patch, always);
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        engine.set_host_transport(true, Some(120.0), Some(0.0));
        assert_eq!(run(&mut engine, 0.9), 0.0, "coupé dès le premier bloc");
        run(&mut engine, 0.2);
        assert!(run(&mut engine, 0.8) > 0.1, "rétabli");
        run(&mut engine, 0.2);
        assert_eq!(run(&mut engine, 0.5), 0.0, "coupé de nouveau");
    }

    #[test]
    fn the_mute_jack_of_a_module_works_through_its_group() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        wire(&mut patch, &[(osc, "out", out, "in")]);
        mute_by_curve(&mut patch, osc);
        patch.group(&[osc]).unwrap();
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        engine.set_host_transport(true, Some(120.0), Some(0.0));
        assert!(run(&mut engine, 0.9) > 0.1);
        run(&mut engine, 0.2);
        assert_eq!(run(&mut engine, 0.8), 0.0);
        assert!(run(&mut engine, 0.3) > 0.1);
    }

    #[test]
    fn nothing_is_computed_in_a_muted_group_or_output() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let scope = patch.add_node(ModuleKind::Scope, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        wire(
            &mut patch,
            &[(osc, "out", scope, "in"), (osc, "out", out, "in")],
        );
        let (_, mut engine) = engine(48_000.0);
        let group = patch.group(&[osc, scope]).unwrap();
        for (id, left) in [(group, 1), (out, 2)] {
            engine.install(compile(&patch).unwrap());
            assert!(run(&mut engine, 0.05) > 0.1);
            assert_eq!(work(&engine), (3, 3));
            patch.set_muted(id, true).unwrap();
            engine.install(compile(&patch).unwrap());
            assert_eq!(run(&mut engine, 0.05), 0.0);
            assert_eq!(work(&engine), (left, 3));
            patch.set_muted(id, false).unwrap();
        }
    }

    #[test]
    fn a_bypassed_module_gives_what_it_receives() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let lfo = patch.add_node(ModuleKind::Lfo, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        let vca = patch.add_node(ModuleKind::Vca, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_param(filter, "cutoff", 100.0).unwrap();
        patch.set_param(vca, "gain", 0.25).unwrap();
        wire(
            &mut patch,
            &[
                (osc, "out", filter, "in"),
                (lfo, "out", filter, "cutoff"),
                (filter, "out", vca, "in"),
                (vca, "out", out, "in"),
            ],
        );
        let mut straight = Patch::new();
        let osc2 = straight.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let out2 = straight.add_node(ModuleKind::Output, [0.0, 0.0]);
        wire(&mut straight, &[(osc2, "out", out2, "in")]);

        let sound = |patch: &Patch| crate::render(patch, 48_000, 0.1, &[]).unwrap();
        let expected = sound(&straight);
        assert!(sound(&patch) != expected);
        patch.set_bypassed(filter, true).unwrap();
        patch.set_bypassed(vca, true).unwrap();
        assert!(sound(&patch) == expected, "deux modules à la suite");
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.05);
        assert_eq!(work(&engine), (2, 5), "ni eux, ni le LFO");

        // Les mêmes dans un groupe : le son y entre et en sort.
        let group = patch.group(&[filter, vca]).unwrap();
        assert!(sound(&patch) == expected, "dans un groupe");

        // Le groupe entier, contourné.
        let inner = patch.subpatch_mut(&[group]).unwrap();
        inner.set_bypassed(filter, false).unwrap();
        inner.set_bypassed(vca, false).unwrap();
        assert!(sound(&patch) != expected);
        patch.set_bypassed(group, true).unwrap();
        assert!(sound(&patch) == expected, "un groupe entier");

        // Coupé l'emporte sur contourné.
        patch.set_muted(group, true).unwrap();
        assert!(sound(&patch).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn only_a_tempo_that_serves_is_computed() {
        let mut patch = Patch::new();
        patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
        let spare = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
        let roll = patch.add_node(ModuleKind::PianoRoll, [0.0, 0.0]);
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.01);
        assert_eq!(work(&engine).0, 1, "celui qui règle le tempo du patch");
        // Une horloge câblée compte toujours, pour ne pas prendre de retard.
        wire(&mut patch, &[(spare, "position", roll, "clock")]);
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.01);
        assert_eq!(work(&engine).0, 2);
    }

    /// Courbe qui pilote la coupure d'un filtre, et son oscillateur.
    fn curve_patch(program: &str) -> (Patch, NodeId, NodeId) {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_program(curve, program.to_owned()).unwrap();
        wire(
            &mut patch,
            &[
                (osc, "out", filter, "in"),
                (curve, "out", filter, "param:cutoff"),
                (filter, "out", out, "in"),
            ],
        );
        (patch, curve, filter)
    }

    #[test]
    fn a_curve_shows_its_segment_and_the_value_it_gives() {
        let (patch, curve, filter) = curve_patch("117@1s 800@1s 50000@1s");
        let layout = crate::meter_layout(&patch).unwrap();
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        let seen = || {
            let meters = handle.meters();
            (
                meters.curve_segment(layout.curve_slot(curve.0).unwrap()),
                meters.param_value(layout.param_slot(filter.0, 0).unwrap()),
            )
        };
        assert_eq!(layout.param_slot(filter.0, 1), None, "réglage sans câble");
        run(&mut engine, 0.1);
        assert_eq!(seen(), (None, Some(117.0)), "à l'arrêt");
        engine.set_host_transport(true, Some(120.0), Some(0.0));
        run(&mut engine, 0.5);
        assert_eq!(seen(), (Some(0), Some(117.0)));
        run(&mut engine, 1.0);
        assert_eq!(seen(), (Some(1), Some(800.0)));
        // Hors limites, la valeur reçue reste telle quelle.
        run(&mut engine, 1.0);
        assert_eq!(seen(), (Some(2), Some(50_000.0)));
        assert!(!ModuleKind::Filter.params()[0].in_range(50_000.0));
    }

    #[test]
    fn an_input_that_shifts_a_knob_is_shown_on_it() {
        // Un signal constant sur l'entrée « Coupure », pas sur la prise du
        // potentiomètre.
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let curve = patch.add_node(ModuleKind::Curve, [0.0, 0.0]);
        let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_program(curve, "1".to_owned()).unwrap();
        patch.set_param(filter, "cutoff", 500.0).unwrap();
        patch.set_param(filter, "mod_amount", 3.0).unwrap();
        wire(
            &mut patch,
            &[
                (osc, "out", filter, "in"),
                (curve, "out", filter, "cutoff"),
                (filter, "out", out, "in"),
            ],
        );
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.05);
        let cutoff = |patch: &Patch| {
            let layout = crate::meter_layout(patch).unwrap();
            handle
                .meters()
                .param_value(layout.param_slot(filter.0, 0).unwrap())
        };
        let shown = cutoff(&patch).unwrap();
        assert!((shown - 4_000.0).abs() < 1.0, "trois octaves : {shown}");

        // Coupé en aval, plus rien n'est reçu.
        patch.set_muted(filter, true).unwrap();
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.05);
        assert_eq!(cutoff(&patch), None);
    }

    #[test]
    fn a_curve_muted_for_a_while_comes_back_in_time() {
        let program = "100@1s 200@1s 300@1s 400@1s";
        let (mut patch, curve, filter) = curve_patch(program);
        let layout = crate::meter_layout(&patch).unwrap();
        let (handle, mut engine) = engine(48_000.0);
        let segment = || {
            let slot = layout.curve_slot(curve.0).unwrap();
            handle.meters().curve_segment(slot)
        };
        let mut mute = |engine: &mut Engine, muted| {
            patch.set_muted(filter, muted).unwrap();
            engine.install(compile(&patch).unwrap());
        };
        mute(&mut engine, false);
        engine.set_host_transport(true, Some(120.0), Some(0.0));
        run(&mut engine, 0.5);
        assert_eq!(segment(), Some(0));
        mute(&mut engine, true);
        run(&mut engine, 1.0);
        assert_eq!(segment(), None, "elle n'est plus calculée");
        // Une modification pendant la coupure n'y change rien.
        mute(&mut engine, true);
        run(&mut engine, 5.0);
        mute(&mut engine, false);
        run(&mut engine, 0.1);
        assert_eq!(segment(), Some(2), "6,6 s : un tour et 2,6 s");

        // Lecture relancée pendant la coupure : elle repart de là.
        mute(&mut engine, true);
        engine.set_host_transport(false, None, None);
        run(&mut engine, 0.5);
        engine.set_host_transport(true, Some(120.0), Some(0.0));
        run(&mut engine, 1.4);
        mute(&mut engine, false);
        run(&mut engine, 0.1);
        assert_eq!(segment(), Some(1));
    }

    #[test]
    fn an_echo_cut_by_a_mute_does_not_come_back() {
        let mut patch = Patch::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [0.0, 0.0]);
        let delay = patch.add_node(ModuleKind::Delay, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch.set_param(delay, "mix", 1.0).unwrap();
        wire(
            &mut patch,
            &[(osc, "out", delay, "in"), (delay, "out", out, "in")],
        );
        let (_, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        assert!(run(&mut engine, 2.0) > 0.1);
        patch.set_muted(delay, true).unwrap();
        engine.install(compile(&patch).unwrap());
        run(&mut engine, 0.1);
        // Rétabli, mais plus rien n'y entre.
        patch.set_muted(delay, false).unwrap();
        patch.set_muted(osc, true).unwrap();
        engine.install(compile(&patch).unwrap());
        assert_eq!(run(&mut engine, 2.0), 0.0);
    }

    fn sounding(engine: &Engine) -> Vec<u8> {
        let mut notes: Vec<u8> = engine.voices[..engine.voice_count]
            .iter()
            .filter(|v| v.gate)
            .map(|v| v.note as u8)
            .collect();
        notes.sort_unstable();
        notes
    }

    #[test]
    fn each_note_of_a_chord_gets_its_own_voice() {
        let mut engine = engine_with(2.0, 0.0);
        assert_eq!(engine.voice_count, 4);
        for note in [60, 64, 67] {
            engine.note_on(note);
        }
        assert_eq!(sounding(&engine), [60, 64, 67]);
        engine.note_off(64);
        assert_eq!(sounding(&engine), [60, 67]);
        // La voix libérée est reprise, les autres ne bougent pas.
        engine.note_on(72);
        assert_eq!(sounding(&engine), [60, 67, 72]);
    }

    #[test]
    fn a_repeated_note_reuses_its_voice() {
        let mut engine = engine_with(2.0, 0.0);
        engine.note_on(60);
        let trigger = engine.voices[0].trigger;
        engine.note_on(60);
        assert_eq!(sounding(&engine), [60]);
        assert_ne!(engine.voices[0].trigger, trigger, "la note est réattaquée");
    }

    #[test]
    fn the_oldest_voice_is_stolen_when_all_are_busy() {
        let mut engine = engine_with(1.0, 0.0);
        assert_eq!(engine.voice_count, 2);
        engine.note_on(60);
        engine.note_on(64);
        engine.note_on(67);
        assert_eq!(sounding(&engine), [64, 67]);
    }

    #[test]
    fn free_voices_are_reused_longest_released_first() {
        let mut engine = engine_with(1.0, 0.0);
        engine.note_on(60);
        engine.note_on(64);
        engine.note_off(60);
        engine.note_off(64);
        // La voix de 60, relâchée en premier, a eu le plus de temps pour
        // finir sa relâche.
        engine.note_on(72);
        assert_eq!(engine.voices[0].note, 72.0);
        assert_eq!(engine.voices[1].note, 64.0);
    }

    #[test]
    fn legato_only_retriggers_after_all_keys_are_released() {
        let mut plain = engine_with(0.0, 0.0);
        plain.note_on(60);
        plain.note_on(64);
        assert_eq!(plain.voices[0].trigger, 2);

        let mut legato = engine_with(0.0, 1.0);
        legato.note_on(60);
        legato.note_on(64);
        assert_eq!(legato.voices[0].note, 64.0);
        assert_eq!(legato.voices[0].trigger, 1, "pas de réattaque");
        legato.note_off(64);
        legato.note_off(60);
        legato.note_on(62);
        assert_eq!(legato.voices[0].trigger, 2);
    }

    #[test]
    fn changing_the_voice_count_releases_held_notes() {
        let mut engine = engine_with(2.0, 0.0);
        engine.note_on(60);
        engine.note_on(64);
        let mut patch = Patch::default_synth();
        let keyboard = patch.nodes()[5].id;
        patch.set_param(keyboard, "voices", 0.0).unwrap();
        engine.install(compile(&patch).unwrap());
        assert_eq!(engine.voice_count, 1);
        assert!(sounding(&engine).is_empty());
    }

    #[test]
    fn all_notes_off_releases_a_stuck_note() {
        // Monophonie : une note sans relâchement reprendrait la main après
        // chaque autre note.
        let mut engine = engine_with(0.0, 0.0);
        engine.note_on(96);
        engine.note_on(60);
        engine.note_off(60);
        assert_eq!(sounding(&engine), [96], "la note bloquée revient");
        engine.all_notes_off();
        assert!(sounding(&engine).is_empty());
        engine.note_on(60);
        engine.note_off(60);
        assert!(sounding(&engine).is_empty(), "elle ne revient plus");

        // Polyphonie : toutes les voix sont relâchées.
        let mut engine = engine_with(2.0, 0.0);
        for note in [60, 64, 67] {
            engine.note_on(note);
        }
        engine.all_notes_off();
        assert!(sounding(&engine).is_empty());
    }

    #[test]
    fn all_notes_off_reaches_the_engine_through_its_handle() {
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&Patch::default_synth()).unwrap());
        handle.note_on(72).unwrap();
        engine.process(&mut [0.0; 64]);
        assert_eq!(sounding(&engine), [72]);
        handle.all_notes_off().unwrap();
        engine.process(&mut [0.0; 64]);
        assert!(sounding(&engine).is_empty());
    }

    #[test]
    fn playback_starts_from_the_first_beat_at_the_given_tempo() {
        let (mut handle, mut engine) = engine(48_000.0);
        handle.set_playback(true, 120.0).unwrap();
        engine.process(&mut [0.0; 24_000]);
        assert!((engine.transport.beats - 1.0).abs() < 1e-9, "une noire");
        // L'interface lit la position, au début du dernier bloc calculé.
        let shown = handle.meters().beats().unwrap();
        assert!(shown > 0.9 && shown < 1.0, "{shown}");
        handle.set_playback(false, 120.0).unwrap();
        engine.process(&mut [0.0; 24_000]);
        assert!((engine.transport.beats - 1.0).abs() < 1e-9, "à l'arrêt");
        assert_eq!(handle.meters().beats(), None);
        // Relancée, la lecture repart du début, au nouveau tempo.
        handle.set_playback(true, 60.0).unwrap();
        engine.process(&mut [0.0; 48_000]);
        assert!((engine.transport.beats - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_metronome_clicks_on_each_beat_once_it_is_turned_on() {
        let (mut handle, mut engine) = engine(48_000.0);
        let play = |engine: &mut Engine| {
            let mut out = vec![0.0; 72_000];
            engine.process(&mut out);
            out
        };
        let peak = |sound: &[f32]| sound.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
        // Passages par zéro en montant, sur les dix premières millisecondes
        // d'un clic : sa hauteur.
        let turns = |sound: &[f32]| {
            let rising = sound[..480]
                .windows(2)
                .filter(|w| w[0] <= 0.0 && w[1] > 0.0);
            rising.count()
        };
        // D'office, il se tait.
        handle.set_playback(true, 120.0).unwrap();
        assert_eq!(peak(&play(&mut engine)), 0.0);
        handle.set_playback(false, 120.0).unwrap();
        engine.process(&mut [0.0; 64]);

        // Allumé, à l'arrêt, en trois temps à 120 : un clic toutes les
        // demi-secondes, plus aigu au premier temps de chaque mesure.
        handle.set_metronome(Some((1.0, 3.0))).unwrap();
        let out = play(&mut engine);
        for beat in 0..3 {
            let at = beat * 24_000;
            assert!(peak(&out[at..at + 480]) > 0.2, "temps {beat}");
            assert!(peak(&out[at + 2_400..at + 23_900]) < 1e-3, "temps {beat}");
        }
        assert!(turns(&out) > turns(&out[24_000..]));
        assert_eq!(turns(&out[24_000..]), turns(&out[48_000..]));
        // La mesure suivante commence par un clic aigu.
        let first = turns(&out);
        let out = play(&mut engine);
        assert_eq!(turns(&out), first);
        // Éteint : plus rien, à l'arrêt comme en lecture.
        handle.set_metronome(None).unwrap();
        assert_eq!(peak(&play(&mut engine)), 0.0);
        handle.set_playback(true, 120.0).unwrap();
        assert_eq!(peak(&play(&mut engine)), 0.0);
    }

    #[test]
    fn with_the_metronome_playback_starts_on_a_downbeat_after_a_count_in() {
        let (mut handle, mut engine) = engine(48_000.0);
        // Quatre temps à 120 : un temps dure 24 000 échantillons. Une
        // demi-seconde s'écoule à l'arrêt, puis on lance la lecture.
        handle.set_metronome(Some((1.0, 4.0))).unwrap();
        engine.process(&mut [0.0; 36_000]);
        handle.set_playback(true, 120.0).unwrap();
        // Le début de mesure à cinq temps au moins est le huitième temps.
        engine.process(&mut [0.0; 64]);
        assert!(!engine.transport.playing);
        assert_eq!(handle.meters().count_in(), Some(7));
        assert_eq!(handle.meters().beats(), None);
        // Il tombe au milieu d'un bloc : la lecture en part à l'échantillon.
        let mut out = vec![0.0; 192_000 - 36_064 + 1_000];
        engine.process(&mut out);
        assert!(engine.transport.playing);
        assert_eq!(handle.meters().count_in(), None);
        assert!((engine.transport.beats - 1_000.0 / 24_000.0).abs() < 1e-9);
        let start = 192_000 - 36_064;
        assert!(out[start..start + 480].iter().any(|s| s.abs() > 0.2));
        assert!(out[start - 480..start].iter().all(|s| s.abs() < 1e-3));
        // Changer le tempo ne relance pas de compte à rebours ; arrêter
        // l'annule.
        handle.set_playback(true, 100.0).unwrap();
        engine.process(&mut [0.0; 64]);
        assert!(engine.transport.playing);
        handle.set_playback(false, 100.0).unwrap();
        handle.set_playback(true, 100.0).unwrap();
        handle.set_playback(false, 100.0).unwrap();
        engine.process(&mut [0.0; 512]);
        assert!(!engine.transport.playing);
        assert_eq!(handle.meters().count_in(), None);
        // Métronome coupé pendant le compte à rebours, ou avant : la lecture
        // part aussitôt.
        handle.set_playback(true, 100.0).unwrap();
        engine.process(&mut [0.0; 64]);
        handle.set_metronome(None).unwrap();
        engine.process(&mut [0.0; 64]);
        assert!(engine.transport.playing);
        handle.set_playback(false, 100.0).unwrap();
        handle.set_playback(true, 100.0).unwrap();
        engine.process(&mut [0.0; 64]);
        assert!(engine.transport.playing);
    }

    #[test]
    fn playback_stops_at_the_end_of_the_song_unless_it_loops() {
        let (mut handle, mut engine) = engine(48_000.0);
        // Un morceau de deux temps, à 120 bpm : une seconde.
        handle.set_end(Some(2.0)).unwrap();
        handle.set_playback(true, 120.0).unwrap();
        engine.process(&mut [0.0; 72_000]);
        assert!(!engine.transport.playing);
        assert!((engine.transport.beats - 2.0).abs() < 1e-3);
        assert!(handle.meters().take_ended());
        assert!(!handle.meters().take_ended(), "dit une seule fois");
        assert_eq!(handle.meters().beats(), None);
        // Relancée, elle repart d'où on l'a placée ; placée après la fin,
        // elle repart du début.
        handle.seek(5.0).unwrap();
        handle.set_playback(true, 120.0).unwrap();
        engine.process(&mut [0.0; 24_000]);
        assert!((engine.transport.beats - 1.0).abs() < 1e-3);
        // Avec une boucle, la fin du morceau ne compte pas.
        handle.set_loop(Some((0.0, 2.0))).unwrap();
        engine.process(&mut [0.0; 96_000]);
        assert!(engine.transport.playing);
        assert!(!handle.meters().take_ended());
    }

    #[test]
    fn playback_loops_between_two_bars() {
        let (mut handle, mut engine) = engine(48_000.0);
        // Mesure 2 : du temps 4 au temps 8.
        handle.set_loop(Some((4.0, 8.0))).unwrap();
        handle.set_playback(true, 120.0).unwrap();
        engine.process(&mut [0.0; 1]);
        assert!(
            (engine.transport.beats - 4.0).abs() < 1e-3,
            "départ au début de la boucle"
        );
        // À 120 bpm, deux temps par seconde : 2,5 s font cinq temps, soit
        // la fin de la boucle passée d'un temps.
        engine.process(&mut [0.0; 120_000]);
        assert!(
            (engine.transport.beats - 5.0).abs() < 1e-3,
            "{}",
            engine.transport.beats
        );
        // Sans boucle, la lecture continue.
        handle.set_loop(None).unwrap();
        engine.process(&mut [0.0; 96_000]);
        assert!((engine.transport.beats - 9.0).abs() < 1e-3);
        // Une boucle posée en arrière ramène au départ.
        handle.set_loop(Some((0.0, 4.0))).unwrap();
        engine.process(&mut [0.0; 1]);
        assert!(engine.transport.beats < 0.01);
    }

    #[test]
    fn playback_starts_where_it_was_placed() {
        let (mut handle, mut engine) = engine(48_000.0);
        // Placée à l'arrêt : la lecture partira de là.
        handle.seek(16.0).unwrap();
        handle.set_playback(true, 120.0).unwrap();
        engine.process(&mut [0.0; 24_000]);
        assert!((engine.transport.beats - 17.0).abs() < 1e-3);
        // Déplacée en cours de lecture : tout de suite.
        handle.seek(4.0).unwrap();
        engine.process(&mut [0.0; 24_000]);
        assert!((engine.transport.beats - 5.0).abs() < 1e-3);
        // Arrêtée puis relancée : de nouveau de la position donnée.
        handle.set_playback(false, 120.0).unwrap();
        engine.process(&mut [0.0; 64]);
        handle.set_playback(true, 120.0).unwrap();
        engine.process(&mut [0.0; 1]);
        assert!((engine.transport.beats - 4.0).abs() < 1e-3);
        // Une boucle ailleurs garde la priorité ; autour de la position,
        // la lecture part de la position.
        for (region, start) in [((8.0, 12.0), 8.0), ((0.0, 8.0), 4.0)] {
            handle.set_playback(false, 120.0).unwrap();
            handle.set_loop(Some(region)).unwrap();
            engine.process(&mut [0.0; 64]);
            handle.set_playback(true, 120.0).unwrap();
            engine.process(&mut [0.0; 1]);
            assert!((engine.transport.beats - start).abs() < 1e-3, "{region:?}");
        }
        // Une position négative ou absurde ne casse rien.
        handle.seek(-3.0).unwrap();
        handle.seek(f64::NAN).unwrap();
        engine.process(&mut [0.0; 1]);
        assert!(engine.transport.beats.abs() < 1e-3);
    }

    /// Patch dont le module « Tempo » suit `program`, en boucle ou non.
    fn tempo_program(program: &str, looping: bool) -> Patch {
        let mut patch = Patch::new();
        let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
        patch.set_program(tempo, program.to_owned()).unwrap();
        patch
            .set_param(tempo, "loop", f32::from(u8::from(looping)))
            .unwrap();
        patch
    }

    #[test]
    fn the_tempo_follows_its_program_from_the_start_of_playback() {
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&tempo_program("60@1s 120@1s >40@1s", true)).unwrap());
        handle.set_playback(true, 90.0).unwrap();
        engine.process(&mut [0.0; 48_000]);
        let beats = engine.transport.beats;
        assert!((beats - 1.0).abs() < 1e-6, "une seconde à 60 : {beats}");
        assert_eq!(handle.meters().tempo(), 60.0);
        engine.process(&mut [0.0; 24_000]);
        assert_eq!(handle.meters().tempo(), 120.0, "saut à 120");
        assert_eq!(handle.meters().program_segment(), Some(1));
        engine.process(&mut [0.0; 24_000]);
        let beats = engine.transport.beats;
        assert!((beats - 3.0).abs() < 1e-6, "une seconde à 120 : {beats}");
        // Rampe de 120 à 40 : 80 bpm en moyenne, un tiers de temps en plus.
        engine.process(&mut [0.0; 48_000]);
        let ramp = engine.transport.beats - 3.0;
        assert!((ramp - 4.0 / 3.0).abs() < 0.01, "{ramp}");
        // En boucle, le programme recommence.
        engine.process(&mut [0.0; 24_000]);
        assert_eq!(handle.meters().tempo(), 60.0);
        assert_eq!(handle.meters().program_segment(), Some(0));
    }

    #[test]
    fn a_program_counts_beats_at_the_tempo_it_plays() {
        // Quatre temps à 60 : quatre secondes ; puis deux mesures à 120.
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&tempo_program("60@4t 120@2m", false)).unwrap());
        handle.set_playback(true, 90.0).unwrap();
        engine.process(&mut vec![0.0; 4 * 48_000 - 64]);
        assert_eq!(handle.meters().tempo(), 60.0);
        engine.process(&mut [0.0; 128]);
        assert_eq!(handle.meters().tempo(), 120.0);
        assert_eq!(handle.meters().program_segment(), Some(1));
    }

    #[test]
    fn a_program_without_loop_keeps_its_last_tempo_and_restarts_with_playback() {
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&tempo_program("200@0.5s 50@0.5s", false)).unwrap());
        handle.set_playback(true, 90.0).unwrap();
        engine.process(&mut [0.0; 96_000]);
        assert_eq!(handle.meters().tempo(), 50.0, "dernier tempo gardé");
        handle.set_playback(false, 90.0).unwrap();
        engine.process(&mut [0.0; 64]);
        assert_eq!(handle.meters().program_segment(), None, "à l'arrêt");
        // Relancée, la lecture reprend le programme au début.
        handle.set_playback(true, 90.0).unwrap();
        engine.process(&mut [0.0; 64]);
        assert_eq!(handle.meters().tempo(), 200.0);
    }

    #[test]
    fn held_keys_are_published_for_the_on_screen_keyboard() {
        let (handle, mut engine) = engine(48_000.0);
        engine.install(compile(&Patch::default_synth()).unwrap());
        let mut block = [0.0; 64];
        engine.note_on(60);
        engine.note_on(67);
        engine.process(&mut block);
        assert_eq!(handle.meters().notes(), 1 << 60 | 1 << 67);
        engine.note_off(60);
        engine.process(&mut block);
        assert_eq!(handle.meters().notes(), 1 << 67);
        // Les notes hautes tiennent dans la seconde moitié du masque.
        engine.note_on(127);
        engine.process(&mut block);
        assert_eq!(handle.meters().notes(), 1 << 67 | 1 << 127);
        engine.all_notes_off();
        engine.process(&mut block);
        assert_eq!(handle.meters().notes(), 0);
    }

    #[test]
    fn the_notes_that_sound_are_published_apart_from_the_held_keys() {
        let mut block = [0.0; 64];
        let chord = 1 << 60 | 1 << 64 | 1 << 67;
        // Une seule voix : de trois touches tenues, la dernière s'entend ;
        // relâchée, elle rend la voix à la précédente.
        let (handle, mut engine) = engine(48_000.0);
        let mut patch = Patch::default_synth();
        let keyboard = |node: &&ear_patch::Node| node.kind == ModuleKind::Keyboard;
        let keys = patch.nodes().iter().find(keyboard).unwrap().id;
        patch.set_param(keys, "voices", 0.0).unwrap();
        engine.install(compile(&patch).unwrap());
        for note in [60, 64, 67] {
            engine.note_on(note);
        }
        engine.process(&mut block);
        assert_eq!(handle.meters().notes(), chord);
        assert_eq!(handle.meters().sounding(), 1 << 67);
        engine.note_off(67);
        engine.process(&mut block);
        assert_eq!(handle.meters().sounding(), 1 << 64);
        engine.all_notes_off();
        engine.process(&mut block);
        assert_eq!(handle.meters().sounding(), 0);

        // Quatre voix : tout l'accord s'entend.
        patch.set_param(keys, "voices", 2.0).unwrap();
        engine.install(compile(&patch).unwrap());
        for note in [60, 64, 67] {
            engine.note_on(note);
        }
        engine.process(&mut block);
        assert_eq!(handle.meters().sounding(), chord);
    }

    #[test]
    fn the_microphone_plays_the_input_and_the_transcriber_names_its_note() {
        let mut patch = Patch::new();
        let mic = patch.add_node(ModuleKind::Microphone, [0.0, 0.0]);
        let listener = patch.add_node(ModuleKind::Transcriber, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(mic, "out"), PortRef::new(listener, "in"))
            .unwrap();
        patch
            .connect(PortRef::new(mic, "out"), PortRef::new(out, "in"))
            .unwrap();
        patch.set_param(out, "volume", 1.0).unwrap();
        let (handle, mut engine) = engine(48_000.0);
        let (mut feed, tap) = crate::audio_input(48_000.0);
        engine.set_input(tap);
        engine.install(compile(&patch).unwrap());

        // La 220 Hz chanté au micro, bloc après bloc comme une vraie entrée.
        let mut block = [0.0f32; 480];
        let mut loudest = 0.0f32;
        for n in 0..40 {
            for i in 0..480 {
                let t = (n * 480 + i) as f32 / 48_000.0;
                feed.push(0.3 * (std::f32::consts::TAU * 220.0 * t).sin());
            }
            engine.process(&mut block);
            loudest = block.iter().fold(loudest, |m, x| m.max(x.abs()));
        }
        assert!(loudest > 0.25, "le micro s'entend : {loudest}");
        let layout = crate::meter_layout(&patch).unwrap();
        let slot = layout.heard_slot(crate::flat_id_at(&[], listener)).unwrap();
        assert_eq!(handle.meters().heard(slot), Some(57));
        // Sans horloge branchée, il ne donne pas de position.
        assert_eq!(handle.meters().heard_position(slot), None);
    }

    #[test]
    fn a_sound_hears_the_input_only_with_its_microphone_open() {
        let mut patch = Patch::new();
        let sound = patch.add_node(ModuleKind::Sound, [0.0, 0.0]);
        let out = patch.add_node(ModuleKind::Output, [0.0, 0.0]);
        patch
            .connect(PortRef::new(sound, "out"), PortRef::new(out, "in"))
            .unwrap();
        patch.set_param(out, "volume", 1.0).unwrap();
        let loudest = |patch: &Patch| {
            let (_handle, mut engine) = engine(48_000.0);
            let (mut feed, tap) = crate::audio_input(48_000.0);
            engine.set_input(tap);
            engine.install(compile(patch).unwrap());
            let mut block = [0.0f32; 480];
            let mut loudest = 0.0f32;
            for n in 0..20 {
                for i in 0..480 {
                    let t = (n * 480 + i) as f32 / 48_000.0;
                    feed.push(0.3 * (std::f32::consts::TAU * 220.0 * t).sin());
                }
                engine.process(&mut block);
                loudest = block.iter().fold(loudest, |m, x| m.max(x.abs()));
            }
            loudest
        };
        // Micro fermé : il n'écoute pas, et ne prend pas de case
        // d'enregistrement.
        let slot = |patch: &Patch| {
            let layout = crate::meter_layout(patch).unwrap();
            layout.record_slot(crate::flat_id_at(&[], sound))
        };
        assert_eq!(loudest(&patch), 0.0);
        assert_eq!(slot(&patch), None);
        // Micro ouvert, sans rien d'enregistré : il s'entend, à son gain.
        patch.set_param(sound, "listen", 1.0).unwrap();
        patch.set_param(sound, "level", 2.0).unwrap();
        let heard = loudest(&patch);
        assert!(heard > 0.5, "le micro s'entend : {heard}");
        assert!(slot(&patch).is_some());
        // Même quand des notes le jouent, et que sa voix dort.
        let notes = patch.add_node(ModuleKind::Keyboard, [0.0, 0.0]);
        for port in ["pitch", "gate"] {
            patch
                .connect(PortRef::new(notes, port), PortRef::new(sound, port))
                .unwrap();
        }
        assert!(loudest(&patch) > 0.5);
    }

    #[test]
    fn a_sound_records_its_microphone_with_nothing_wired_to_it() {
        for kind in [ModuleKind::Microphone, ModuleKind::Sound] {
            let mut patch = Patch::new();
            let sound = patch.add_node(kind, [0.0, 0.0]);
            if kind == ModuleKind::Sound {
                patch.set_param(sound, "listen", 1.0).unwrap();
            }
            let filter = patch.add_node(ModuleKind::Filter, [0.0, 0.0]);
            let (handle, mut engine) = engine(48_000.0);
            let (mut feed, tap) = crate::audio_input(48_000.0);
            engine.set_input(tap);
            engine.install(compile(&patch).unwrap());
            let mut warm = [0.0f32; 480];
            engine.process(&mut warm);
            // Le patch change en cours de route, comme à chaque geste dans
            // l'éditeur : le graphe suivant reprend l'état du précédent.
            // Ici, un câble qui ne mène nulle part.
            patch
                .connect(PortRef::new(sound, "out"), PortRef::new(filter, "in"))
                .unwrap();
            engine.install(compile(&patch).unwrap());
            let layout = crate::meter_layout(&patch).unwrap();
            let slot = layout.record_slot(crate::flat_id_at(&[], sound)).unwrap();
            let before = handle.meters().record_head(slot);
            let mut block = [0.0f32; 480];
            for _ in 0..10 {
                for _ in 0..480 {
                    feed.push(0.3);
                }
                engine.process(&mut block);
            }
            let after = handle.meters().record_head(slot);
            assert!(after > before, "{kind:?} : {before} puis {after}");
        }
    }

    #[test]
    fn a_transcriber_gives_the_position_of_its_clock_while_playing() {
        let mut patch = Patch::new();
        let tempo = patch.add_node(ModuleKind::Tempo, [0.0, 0.0]);
        let listener = patch.add_node(ModuleKind::Transcriber, [0.0, 0.0]);
        patch
            .connect(
                PortRef::new(tempo, "position"),
                PortRef::new(listener, "clock"),
            )
            .unwrap();
        let (mut handle, mut engine) = engine(48_000.0);
        engine.install(compile(&patch).unwrap());
        let layout = crate::meter_layout(&patch).unwrap();
        let slot = layout.heard_slot(crate::flat_id_at(&[], listener)).unwrap();
        let mut block = [0.0f32; 480];
        // À l'arrêt : pas de position.
        engine.process(&mut block);
        assert_eq!(handle.meters().heard_position(slot), None);
        // En lecture, une seconde à 120 : deux temps.
        handle.set_playback(true, 120.0).unwrap();
        for _ in 0..100 {
            engine.process(&mut block);
        }
        let position = handle.meters().heard_position(slot).unwrap();
        assert!((position - 2.0).abs() < 0.05, "{position}");
    }
}
