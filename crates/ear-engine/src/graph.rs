//! Compilation d'un patch en graphe exécutable.

use std::collections::HashMap;

use ear_patch::{
    KEYBOARD_VOICES, MACRO_COUNT, MAX_VOICES, ModuleKind, Node, NodeId, Param, Patch, PatchError,
    Pattern, SEQUENCER_CHORDS, SignalKind, TrackStart,
};

use crate::dsp::{
    Context, FEW_INPUTS, MAX_BLOCK, MAX_INPUTS, MAX_OUTPUTS, Played, Processor, Tempo, Voice,
};
use crate::engine::Transport;
use crate::flatten::{Flat, FlatId, FlatNode, Link, flat_id_at, flatten};
use crate::meters::{
    HEARD_SLOTS, METER_SLOTS, MeterBank, PATTERN_SLOTS, RECORD_SLOTS, SCOPE_SLOTS, driven_params,
    has_playhead, shifting_input,
};
use crate::samples::SampleCache;
use crate::surround::CHANNELS;

/// Sortie d'un nœud, vue depuis une entrée qu'elle alimente.
#[derive(Clone)]
struct Source {
    /// Rang du nœud source.
    node: usize,
    /// Coupures que le signal traverse (rangs dans [`CompiledGraph`]).
    mutes: Vec<usize>,
    /// La sortie transporte du son : une coupure le fond au lieu de
    /// l'arrêter net.
    audio: bool,
    /// La source est une courbe.
    curve: bool,
    /// Tampon de la sortie pour la première voix du nœud source.
    buffer: usize,
    /// Écart entre les tampons de deux voix successives du nœud source.
    stride: usize,
    /// Nombre de voix du nœud source.
    voices: usize,
    /// Source à une voix mêlée aux voix d'une source polyphonique (voir
    /// [`CompiledGraph`]) : seule la première voix du nœud la reçoit.
    joins_voices: bool,
    /// Du son qui ne vient pas d'une chaîne jouée par les notes
    /// (percussions, bande son, micro…) : quand il arrive dans une telle
    /// chaîne, il en réveille les voix endormies.
    outside: bool,
    /// Ce son s'entendait au dernier bloc.
    heard: bool,
}

/// Durée du fondu d'un module que sa prise coupe ou rétablit, en secondes.
const MUTE_SECONDS: f32 = 0.005;

/// Prise « Couper » câblée d'un module ou d'un groupe : elle arrête ce qui en
/// sort tant qu'elle reçoit 1.
struct Mute {
    id: FlatId,
    sources: Vec<Source>,
    /// Rang du nœud avant lequel l'évaluer.
    at: usize,
    /// Un nœud vivant en dépend.
    used: bool,
    /// Rien n'a encore été lu : la première valeur s'applique sans fondu.
    fresh: bool,
    /// La prise reçoit 1.
    shut: bool,
    /// Plus rien ne sort du module, et ce qui ne servait qu'à lui n'est plus
    /// calculé.
    closed: bool,
    /// Part du son qui passe, au début et à la fin du bloc.
    from: f32,
    to: f32,
}

impl Mute {
    /// Lit la prise pour un bloc où son signal est au plus `peak`.
    fn update(&mut self, peak: f32, step: f32) {
        self.shut = peak >= 0.5;
        let target = if self.shut { 0.0 } else { 1.0 };
        if std::mem::take(&mut self.fresh) {
            self.to = target;
            self.from = target;
            return;
        }
        self.from = self.to;
        // Rétabli, le module attend un bloc : ce qui l'alimente se réveille.
        if self.shut || !self.closed {
            self.to = target.clamp(self.from - step, self.from + step);
        }
    }

    /// Les valeurs de contrôle passent : elles s'arrêtent net, sans fondu.
    fn passes(&self) -> bool {
        !self.shut && !self.closed
    }
}

/// Indique si un signal de contrôle traverse toutes les coupures `ranks`.
fn passes(mutes: &[Mute], ranks: &[usize]) -> bool {
    ranks.iter().all(|&rank| mutes[rank].passes())
}

/// Part du son qui traverse les coupures `ranks`, au début et à la fin du
/// bloc.
fn gain(mutes: &[Mute], ranks: &[usize]) -> (f32, f32) {
    ranks.iter().fold((1.0, 1.0), |(from, to), &rank| {
        (from * mutes[rank].from, to * mutes[rank].to)
    })
}

/// Réglage d'un nœud piloté par des câbles branchés sur sa prise.
struct Modulation {
    /// Rang du paramètre dans [`ModuleKind::params`].
    param: usize,
    description: &'static Param,
    /// Valeur réglée au potentiomètre ou par une macro : le câble module
    /// autour d'elle.
    base: f32,
    sources: Vec<Source>,
    /// Une courbe arrive sur la prise, sans être coupée : le signal donne la
    /// valeur même du réglage, dans son unité, au lieu de déplacer le
    /// potentiomètre.
    absolute: bool,
}

impl Modulation {
    /// Valeur du réglage quand le câble apporte `signal` : le signal
    /// s'ajoute à la course du potentiomètre, de 0 à 1 ; un signal de 1
    /// parcourt donc toute la plage du réglage.
    fn value(&self, signal: f32) -> f32 {
        let description = self.description;
        if self.absolute {
            return description.clamp(signal);
        }
        description.denormalize(description.normalize(self.base) + signal)
    }

    /// Valeur demandée par le câble, sans s'arrêter aux limites du réglage :
    /// c'est celle que montre l'interface.
    fn wanted(&self, signal: f32) -> f32 {
        if self.absolute {
            return signal;
        }
        let description = self.description;
        description.extrapolate(description.normalize(self.base) + signal)
    }
}

/// Réglage piloté par un câble, et la valeur qu'il reçoit, pour l'interface.
struct Reading {
    param: usize,
    /// Valeur reçue au dernier bloc calculé ; `None` avant.
    value: Option<f32>,
}

struct GraphNode {
    /// Identifiant à plat : celui du nœud pour le patch principal.
    id: FlatId,
    /// Un traitement par voix ; un seul pour un nœud monophonique.
    processors: Vec<Processor>,
    /// Pour chaque entrée, les sorties qui y arrivent.
    inputs: [Vec<Source>; MAX_INPUTS],
    /// Entrées à remettre à zéro avant chaque bloc : celles que le module
    /// peut lire.
    rows: usize,
    /// Réglages modulés par un câble, appliqués au début de chaque bloc.
    modulations: Vec<Modulation>,
    /// Réglages pilotés par un câble, dans l'ordre de leurs cases de mesure,
    /// et la première de ces cases.
    readings: Vec<Reading>,
    first_reading: usize,
    kind: ModuleKind,
    /// Entrée câblée qui déplace un réglage, et ce réglage (voir
    /// [`shifting_input`]).
    shift: Option<(usize, usize)>,
    /// Case de mesure d'un motif.
    pattern: Option<usize>,
    /// Case de mesure d'une courbe.
    curve: Option<usize>,
    /// Case de son état de lecture, s'il en publie un.
    playhead: Option<usize>,
    /// Rang de son réglage « Départ », s'il en a un.
    release: Option<usize>,
    /// Coupures câblées du module et des groupes qui le contiennent.
    mutes: Vec<usize>,
    /// Un nœud vivant est calculé tant qu'aucune coupure câblée ne le rend
    /// inutile.
    awake: bool,
    /// Il l'était avant la dernière coupure.
    was_awake: bool,
    /// Nœud endormi dont les tampons sont déjà muets.
    hushed: bool,
    /// Pour un nœud qui n'est pas calculé : moment où il a cessé de l'être ;
    /// `None` s'il ne l'a jamais été.
    stopped: Option<Played>,
    /// Rang du premier tampon du nœud.
    first_buffer: usize,
    /// Case de mesure de la première sortie du nœud.
    first_meter: usize,
    /// Nombre de sorties du module.
    outputs: usize,
    /// Nombre de tampons par voix : un par sortie. Un module sans sortie en
    /// a un quand même, et la sortie générale un par canal qu'elle envoie au
    /// mix final : deux en stéréo, six en 5.1.
    buffer_count: usize,
    /// Le nœud mène à une sortie, un enregistreur, un oscilloscope ou règle
    /// le tempo, sans passer par un module coupé. Sinon, il n'est pas
    /// calculé.
    alive: bool,
    /// Ce qu'on entend ou voit sans câble en sortie : il compte par lui-même.
    sink: bool,
    /// Horloge : elle compte toujours, même coupée.
    rooted: bool,
    /// Le nœud fait partie d'une chaîne jouée par les notes : ses voix
    /// s'endorment quand elles se taisent.
    chain: bool,
    /// Nœud d'une chaîne dont le signal en sort : c'est lui qu'on écoute
    /// pour savoir si la voix se tait.
    exit: bool,
    /// Pour une source de notes : rang de sa sortie « Gate ».
    gate: Option<usize>,
    /// Micro, ou module « Son » au micro ouvert : celle de ses entrées qui
    /// reçoit le son de l'entrée audio.
    listens: Option<usize>,
}

/// Graphe prêt à être exécuté par le thread audio : nœuds en ordre
/// topologique et tampons pré-alloués. L'exécution n'alloue jamais.
///
/// Polyphonie : un nœud est polyphonique s'il dépend d'une source de notes
/// à plusieurs voix (clavier ou piano roll réglé sur plusieurs voix,
/// séquenceur qui joue un accord). Il a alors un traitement et des tampons
/// par voix. Quand un nœud polyphonique alimente un nœud monophonique (la
/// sortie, par exemple), ses voix sont additionnées.
///
/// Une source à une voix qui entre dans un nœud polyphonique y est en
/// général recopiée dans chaque voix : un bourdon passé dans un VCA que
/// chaque voix ouvre avec son enveloppe. Mais si elle y est mêlée à une
/// source polyphonique, sur la même entrée ou sur une autre entrée d'un
/// mixeur, elle ne fait que s'ajouter aux voix : recopiée, elle serait
/// comptée autant de fois qu'il y a de voix une fois celles-ci additionnées.
/// Elle n'entre alors que dans la première voix.
pub struct CompiledGraph {
    nodes: Vec<GraphNode>,
    /// Prises « Couper » câblées, dans l'ordre d'évaluation.
    mutes: Vec<Mute>,
    /// Tampons de sortie des nœuds, dans l'ordre des nœuds.
    buffers: Vec<[f32; MAX_BLOCK]>,
    /// Rang de chaque nœud, trié par identifiant.
    lookup: Vec<(FlatId, usize)>,
    /// Modules de sortie : rang du premier tampon et nombre de canaux.
    outputs: Vec<(usize, usize)>,
    /// Nombre de voix que les claviers demandent au moteur. Un nœud
    /// polyphonique peut avoir plus de traitements, si un piano roll ou un
    /// accord de séquenceur en demande davantage.
    voices: usize,
    legato: bool,
    /// Canaux MIDI écoutés, un bit par canal.
    channels: u16,
    /// Rang du module « Tempo » qui règle le tempo du patch.
    tempo: Option<usize>,
    /// Pour chaque macro : rang du nœud, rang du paramètre, description.
    macros: [Option<(usize, usize, &'static Param)>; MACRO_COUNT],
    /// Niveau crête récent de chaque sortie mesurée, qui retombe lentement.
    peaks: Vec<f32>,
    /// Voix endormies : les chaînes jouées par les notes n'y sont pas
    /// calculées.
    asleep: [bool; MAX_VOICES],
    /// Nombre de blocs de suite où chaque voix s'est tue.
    quiet: [u32; MAX_VOICES],
    /// Voix dont le gate était ouvert au dernier bloc, et dernière voix à
    /// s'ouvrir : c'est elle que montrent les réglages pilotés.
    gates: [bool; MAX_VOICES],
    lead: usize,
    /// Temps de lecture écoulé.
    played: Played,
    /// Nombre de traitements exécutés au dernier bloc.
    work: usize,
}

/// Une voix s'endort après ce nombre de blocs de silence, gate fermé
/// (une vingtaine de millisecondes).
const SLEEP_BLOCKS: u32 = 16;
/// En dessous de ce niveau (-100 dB), une voix est tenue pour muette.
const SILENCE: f32 = 1e-5;

/// Modules qui donnent les notes : leur gate réveille les voix.
fn note_source(kind: ModuleKind) -> bool {
    matches!(
        kind,
        ModuleKind::Keyboard
            | ModuleKind::MidiInput
            | ModuleKind::Sequencer
            | ModuleKind::PianoRoll
            | ModuleKind::Pattern
            | ModuleKind::Transcriber
    )
}

/// Modules qui comptent même sans câble en sortie : on les entend ou on les
/// voit.
fn sink(kind: ModuleKind) -> bool {
    matches!(
        kind,
        ModuleKind::Output
            | ModuleKind::SurroundOutput
            | ModuleKind::Recorder
            | ModuleKind::SurroundRecorder
            | ModuleKind::Scope
            | ModuleKind::Meter
            | ModuleKind::MidiOutput
    )
}

/// Rôle d'un nœud mis à plat : voir les champs de même nom de [`GraphNode`].
#[derive(Copy, Clone)]
struct Role {
    alive: bool,
    /// Le nœud compte même si rien n'en part.
    sink: bool,
    rooted: bool,
    chain: bool,
    exit: bool,
}

/// Rôle de chaque nœud mis à plat, dans l'ordre, et si un nœud vivant dépend
/// de chaque coupure. `tempo` : le module qui règle le tempo du patch.
fn roles(flat: &Flat<'_>, tempo: Option<FlatId>) -> (Vec<Role>, Vec<bool>) {
    let mutes = &flat.mutes;
    let flat = &flat.nodes;
    let count = flat.len();
    let feeds = |i: usize| flat[i].sources.iter().flatten().map(|link| link.node);
    let mute_feeds = || mutes.iter().flat_map(|mute| &mute.sources);
    let kind = |i: usize| flat[i].node.kind;
    // Les sources précèdent toujours leurs nœuds.
    let mut chain = vec![false; count];
    for i in 0..count {
        // Une sortie MIDI ne dort pas : il lui reste une note à relâcher.
        chain[i] = per_voice(kind(i))
            && kind(i) != ModuleKind::MidiOutput
            && !note_source(kind(i))
            && feeds(i).any(|s| note_source(kind(s)) || chain[s]);
    }
    let mut alive = vec![false; count];
    // Une horloge dont un câble part compte toujours : coupée un moment, elle
    // reprendrait en retard.
    let mut clock: Vec<bool> = (0..count)
        .map(|i| flat[i].off && kind(i) == ModuleKind::Tempo)
        .collect();
    for i in 0..count {
        for source in feeds(i) {
            clock[source] |= kind(source) == ModuleKind::Tempo;
        }
    }
    for link in mute_feeds() {
        clock[link.node] |= kind(link.node) == ModuleKind::Tempo;
    }
    // Retient une coupure, et tout ce qui la commande.
    fn depend(rank: usize, mutes: &[crate::flatten::FlatMute], used: &mut [bool]) {
        if std::mem::replace(&mut used[rank], true) {
            return;
        }
        for &inner in mutes[rank].sources.iter().flat_map(|link| &link.mutes) {
            depend(inner, mutes, used);
        }
    }
    // Un transcripteur dont rien ne part se suffit : il montre ce qu'il
    // entend et s'enregistre en motif. Câblé, il ne compte que si ce qu'il
    // commande compte.
    let mut wired = vec![false; count];
    for source in (0..count)
        .flat_map(feeds)
        .chain(mute_feeds().map(|l| l.node))
    {
        wired[source] = true;
    }
    // Ce qui écoute l'entrée audio la donne à enregistrer, que rien n'en
    // parte ou que ce qui en part ne mène nulle part.
    let alone = |i: usize| kind(i) == ModuleKind::Transcriber && !wired[i];
    let ends = |i: usize| sink(kind(i)) || alone(i) || flat[i].node.listens();
    let mut used = vec![false; mutes.len()];
    for i in (0..count).rev() {
        alive[i] |= (ends(i) && !flat[i].off) || clock[i] || tempo == Some(flat[i].id);
        if alive[i] {
            for source in feeds(i) {
                alive[source] = true;
            }
            let crossed = flat[i].sources.iter().flatten().flat_map(|l| &l.mutes);
            for &rank in flat[i].mutes.iter().chain(crossed) {
                depend(rank, mutes, &mut used);
            }
            // Ce qui commande une coupure est évalué avant le nœud.
            for (mute, _) in mutes.iter().zip(&used).filter(|(_, used)| **used) {
                for link in &mute.sources {
                    alive[link.node] = true;
                }
            }
        }
    }
    let mut exit = vec![false; count];
    for i in (0..count).filter(|&i| !chain[i]) {
        for source in feeds(i) {
            exit[source] |= chain[source];
        }
    }
    // Une voix qui commande une coupure ne s'endort pas.
    for link in mute_feeds() {
        exit[link.node] |= chain[link.node];
    }
    let roles = (0..count)
        .map(|i| Role {
            alive: alive[i],
            sink: ends(i),
            rooted: clock[i] || tempo == Some(flat[i].id),
            chain: chain[i],
            exit: exit[i],
        })
        .collect();
    (roles, used)
}

/// Facteur de retombée des niveaux crête, par bloc.
const PEAK_DECAY: f32 = 0.97;

/// Indique si un module peut exister en un exemplaire par voix. Les autres
/// restent uniques et reçoivent la somme des voix.
fn per_voice(kind: ModuleKind) -> bool {
    !matches!(
        kind,
        ModuleKind::Output
            | ModuleKind::SurroundOutput
            | ModuleKind::Soundtrack
            | ModuleKind::Tempo
            | ModuleKind::Delay
            | ModuleKind::Reverb
            | ModuleKind::Chorus
            | ModuleKind::Compressor
            | ModuleKind::Scope
            | ModuleKind::Meter
            | ModuleKind::Recorder
            | ModuleKind::SurroundRecorder
            | ModuleKind::Microphone
            | ModuleKind::Transcriber
            | ModuleKind::Percussion
    )
}

/// Le charleston fermé d'une voix étouffe l'ouvert d'une autre. Deux coups
/// frappés ensemble, eux, sonnent tous les deux.
fn choke_across_voices(processors: &mut [Processor]) {
    let mut struck = [0; MAX_VOICES];
    for (struck, processor) in struck.iter_mut().zip(processors.iter_mut()) {
        if let Processor::Instrument(voice) = processor {
            *struck = voice.take_struck();
        }
    }
    let all = struck.iter().fold(0, |all, groups| all | groups);
    if all == 0 {
        return;
    }
    for (struck, processor) in struck.into_iter().zip(processors) {
        if let Processor::Instrument(voice) = processor {
            voice.choke(all & !struck);
        }
    }
}

/// Nombre de voix qu'une source de notes joue à elle seule ; 1 pour les
/// autres modules.
fn own_voices(node: &Node, pattern: &Pattern) -> usize {
    let choice = |id: &str| node.param(id).unwrap_or(0.0) as usize;
    match node.kind {
        ModuleKind::Keyboard | ModuleKind::MidiInput | ModuleKind::PianoRoll => {
            KEYBOARD_VOICES.get(choice("voices")).copied().unwrap_or(1)
        }
        ModuleKind::Sequencer => SEQUENCER_CHORDS.get(choice("chord")).map_or(1, |c| c.len()),
        // Autant de voix que de notes jouées ensemble.
        ModuleKind::Pattern => pattern.voices().min(MAX_VOICES),
        _ => 1,
    }
}

/// Réglages de voix du patch, sous-patchs compris.
struct VoiceSettings {
    /// Nombre de traitements d'un nœud polyphonique : le plus grand nombre
    /// de voix demandé par une source de notes.
    total: usize,
    /// Nombre de voix entre lesquelles le moteur répartit les notes jouées
    /// au clavier.
    keyboard: usize,
    legato: bool,
    /// Canaux MIDI écoutés, un bit par canal.
    channels: u16,
}

fn voice_settings(nodes: &[FlatNode], patterns: &[Pattern]) -> VoiceSettings {
    let mut settings = VoiceSettings {
        total: 1,
        keyboard: 1,
        legato: false,
        channels: 0,
    };
    for (node, pattern) in nodes.iter().map(|n| n.node).zip(patterns) {
        settings.total = settings.total.max(own_voices(node, pattern));
        if node.kind.is_note_input() {
            // Un module « Clavier » n'a pas de canal : il les écoute tous.
            settings.channels |= match node.param("channel").unwrap_or(0.0) as u32 {
                0 => u16::MAX,
                channel => 1 << (channel - 1),
            };
            settings.keyboard = settings.keyboard.max(own_voices(node, pattern));
            settings.legato |= node.param("legato").unwrap_or(0.0) >= 0.5;
        }
    }
    if settings.channels == 0 {
        settings.channels = u16::MAX;
    }
    settings
}

/// Compile un patch, prêt pour un rendu hors ligne : ses instruments sont
/// entièrement chargés. À appeler hors du thread audio.
pub fn compile(patch: &Patch) -> Result<CompiledGraph, PatchError> {
    compile_with(patch, &mut SampleCache::complete())
}

/// Compile un patch en prenant les échantillons dans `samples`, qui garde en
/// mémoire les fichiers déjà lus. À appeler hors du thread audio.
pub fn compile_with(patch: &Patch, samples: &mut SampleCache) -> Result<CompiledGraph, PatchError> {
    // Les sous-patchs disparaissent ici : il ne reste que des modules
    // ordinaires, dans l'ordre d'évaluation.
    let flat = flatten(patch)?;
    // Un motif écrit par sections se déroule sur la forme du morceau, celle
    // du patch principal, où que soit son module.
    let form = patch.form();
    // Départs que les pistes reçoivent de leur groupe ou de la « Box ».
    let mut starts: HashMap<FlatId, TrackStart> = HashMap::new();
    let grouped = patch.track_groups().iter().flat_map(|group| &group.tracks);
    for key in grouped.chain(patch.launched()) {
        if let (Some((id, path)), Some(start)) = (key.split_last(), patch.track_start(key)) {
            starts.insert(flat_id_at(path, *id), start);
        }
    }
    let patterns: Vec<Pattern> = flat
        .nodes
        .iter()
        .map(|flat_node| flat_node.node.pattern_in(&form))
        .collect();
    let VoiceSettings {
        total: voices,
        keyboard: keyboard_voices,
        legato,
        channels,
    } = voice_settings(&flat.nodes, &patterns);

    // La polyphonie d'un nœud se déduit de celle de ses sources, déjà
    // connue puisqu'elles le précèdent.
    let mut nodes: Vec<GraphNode> = Vec::with_capacity(flat.nodes.len());
    let mut outputs = Vec::new();
    let mut buffer_total = 0;
    // Même répartition que `meter_layout` : une case par sortie, dans l'ordre.
    let mut meter_total = 0;
    let mut scope_total = 0;
    let mut record_total = 0;
    let mut pattern_total = 0;
    let mut playhead_total = 0;
    let mut heard_total = 0;
    let mut curve_total = 0;
    let mut reading_total = 0;
    let (roles, used) = roles(&flat, patch.tempo_module().map(|id| id.0));
    let connect = |link: &Link, nodes: &[GraphNode]| {
        let source = nodes.get(link.node).ok_or(PatchError::Cycle)?;
        let audio = source.kind.outputs()[link.output].kind == SignalKind::Audio;
        Ok(Source {
            node: link.node,
            mutes: link.mutes.clone(),
            audio,
            curve: source.kind == ModuleKind::Curve,
            buffer: source.first_buffer + link.output,
            stride: source.buffer_count,
            voices: source.processors.len(),
            joins_voices: false,
            outside: audio && !source.chain,
            heard: false,
        })
    };
    for (flat_node, &role) in flat.nodes.iter().zip(&roles) {
        let node = flat_node.node;
        assert!(node.kind.inputs().len() <= MAX_INPUTS);
        assert!(node.kind.outputs().len() <= MAX_OUTPUTS);

        let mut inputs: [Vec<Source>; MAX_INPUTS] = Default::default();
        let mut modulations = Vec::new();
        let values: Vec<f32> = node.param_values().collect();
        for (port, cables) in flat_node.sources.iter().enumerate() {
            if port == node.mute_input() {
                // La prise « Couper » ne va pas au traitement du module.
                continue;
            }
            let sources = cables
                .iter()
                .map(|link| connect(link, &nodes))
                .collect::<Result<Vec<_>, _>>()?;
            match node.kind.param_of_input(port) {
                Some(param) if !sources.is_empty() => modulations.push(Modulation {
                    param,
                    description: &node.kind.params()[param],
                    base: values.get(param).copied().unwrap_or_default(),
                    absolute: sources.iter().any(|s| s.curve),
                    sources,
                }),
                Some(_) => {}
                None => inputs[port] = sources,
            }
        }

        let fed_by_voices = inputs
            .iter()
            .chain(modulations.iter().map(|m| &m.sources))
            .flatten()
            .any(|s| s.voices > 1);
        // Les notes jouées se répartissent entre les voix du moteur : toutes
        // leurs entrées ont donc les mêmes, celles de la plus exigeante.
        let own = if node.kind.is_note_input() {
            keyboard_voices
        } else {
            own_voices(node, &patterns[nodes.len()])
        };
        let polyphonic = voices > 1 && per_voice(node.kind) && (own > 1 || fed_by_voices);
        let node_voices = if polyphonic { voices } else { 1 };
        // Points de mélange : une entrée qui reçoit déjà des voix, ou toutes
        // les entrées d'un mixeur dès que l'une d'elles en reçoit.
        let polyphonic_port = |sources: &[Source]| sources.iter().any(|s| s.voices > 1);
        let mixer_mixes =
            node.kind == ModuleKind::Mixer && inputs.iter().any(|port| polyphonic_port(port));
        for port in &mut inputs {
            if mixer_mixes || polyphonic_port(port) {
                for source in port.iter_mut().filter(|s| s.voices == 1) {
                    source.joins_voices = true;
                }
            }
        }
        let buffer_count = match node.kind {
            ModuleKind::Output => 2,
            ModuleKind::SurroundOutput => CHANNELS,
            kind => kind.outputs().len().max(1),
        };
        if node.kind.is_output() {
            outputs.push((buffer_total, buffer_count));
        }
        // Un fichier illisible donne un échantillonneur muet, pas une erreur.
        let soundtrack = node.kind.plays_sound();
        let file = node.sample.as_deref();
        let sample = file
            .filter(|_| !soundtrack)
            .and_then(|path| samples.get(path));
        let sound = file
            .filter(|_| soundtrack)
            .and_then(|path| samples.sound(path));
        let instrument = samples.instrument(node);
        let scope =
            (node.kind == ModuleKind::Scope && scope_total < SCOPE_SLOTS).then_some(scope_total);
        scope_total += usize::from(node.kind == ModuleKind::Scope);
        // L'enregistreur prend sa case comme l'oscilloscope la sienne.
        let scope = match node.kind {
            _ if node.recorded_channels().is_some() => {
                record_total += 1;
                (record_total <= RECORD_SLOTS).then_some(record_total - 1)
            }
            kind if kind.plays_pattern() => {
                pattern_total += 1;
                (pattern_total <= PATTERN_SLOTS).then_some(pattern_total - 1)
            }
            ModuleKind::Transcriber => {
                heard_total += 1;
                (heard_total <= HEARD_SLOTS).then_some(heard_total - 1)
            }
            _ => scope,
        };
        let readings: Vec<Reading> = driven_params(flat_node)
            .into_iter()
            .map(|param| Reading { param, value: None })
            .collect();
        let first_reading = reading_total;
        reading_total += readings.len();
        let playhead = has_playhead(node.kind).then_some(playhead_total);
        playhead_total += usize::from(playhead.is_some());
        let curve = (node.kind == ModuleKind::Curve).then_some(curve_total);
        curve_total += usize::from(curve.is_some());
        let segments = node.segments_in(form.bar());
        let pattern = &patterns[nodes.len()];
        let (pattern_notes, expressions) = node.performed_from(pattern);
        // Ses départs, et ceux que lui donnent le groupe de sa piste ou son
        // bouton de la « Box ».
        let start = starts.get(&flat_node.id);
        let cues = match start {
            Some(start) => node.cues().union(&start.zones),
            None => node.cues(),
        };
        let launch = start.is_some_and(|start| start.launch);
        let cue_texts = node.cue_texts(&form);
        let cue_zones = cues.spans(form.bar());
        let cue_grain = node.cue_grain(form.bar());
        nodes.push(GraphNode {
            id: flat_node.id,
            processors: (0..node_voices)
                .map(|voice| {
                    let mut processor = Processor::new(
                        node.kind,
                        node.param_values(),
                        voice,
                        sample.clone(),
                        node.notes(),
                        scope,
                    );
                    if let Some(instrument) = &instrument {
                        processor.set_instrument(instrument.clone());
                    }
                    processor.set_sound(sound.clone());
                    processor.set_identity(flat_node.id);
                    processor.set_bar(form.bar());
                    processor.set_program(&segments);
                    processor.set_pattern(
                        &pattern_notes,
                        pattern.length(),
                        pattern.voices(),
                        voice,
                    );
                    processor.set_expressions(
                        &pattern_notes,
                        &expressions,
                        pattern.voices(),
                        voice,
                    );
                    processor.set_cues(
                        node.is_cued(),
                        &cue_zones,
                        &cue_texts,
                        form.bar(),
                        cue_grain,
                    );
                    processor.set_launch(launch);
                    processor
                })
                .collect(),
            // Un mixeur ne lit que ses entrées branchées.
            rows: match node.kind {
                ModuleKind::Mixer => inputs
                    .iter()
                    .rposition(|sources| !sources.is_empty())
                    .map_or(0, |last| last + 1),
                _ => FEW_INPUTS,
            },
            inputs,
            modulations,
            readings,
            first_reading,
            kind: node.kind,
            shift: shifting_input(node.kind)
                .filter(|&(port, _)| !flat_node.sources[port].is_empty()),
            pattern: scope.filter(|_| node.kind.plays_pattern()),
            curve,
            playhead,
            release: node.kind.param_index("start"),
            mutes: flat_node.mutes.clone(),
            awake: role.alive,
            was_awake: role.alive,
            hushed: true,
            stopped: None,
            first_buffer: buffer_total,
            first_meter: meter_total,
            outputs: node.kind.outputs().len(),
            buffer_count,
            alive: role.alive,
            sink: role.sink,
            rooted: role.rooted,
            chain: role.chain,
            exit: role.exit,
            gate: note_source(node.kind)
                .then(|| node.kind.output_index("gate"))
                .flatten(),
            listens: match node.kind {
                ModuleKind::Microphone => Some(crate::soundtrack::LIVE_INPUT),
                ModuleKind::Sound if node.listens() => Some(crate::soundtrack::SOUND_LIVE_INPUT),
                _ => None,
            },
        });
        buffer_total += buffer_count * node_voices;
        meter_total += node.kind.outputs().len();
    }

    let mutes = flat
        .mutes
        .iter()
        .zip(used)
        .map(|(mute, used)| {
            Ok(Mute {
                id: mute.id,
                sources: mute
                    .sources
                    .iter()
                    .map(|link| connect(link, &nodes))
                    .collect::<Result<_, _>>()?,
                at: mute.at,
                used,
                fresh: true,
                shut: false,
                closed: false,
                from: 1.0,
                to: 1.0,
            })
        })
        .collect::<Result<_, PatchError>>()?;

    let mut lookup: Vec<_> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    lookup.sort_unstable();
    let rank = |id: FlatId| {
        lookup
            .binary_search_by_key(&id, |&(id, _)| id)
            .ok()
            .map(|i| lookup[i].1)
    };
    let mut macros = [None; MACRO_COUNT];
    for (index, slot) in macros.iter_mut().enumerate() {
        *slot = patch
            .macro_binding(index)
            .and_then(|(target, param, description)| {
                let id = flat_id_at(&target.path, target.node);
                Some((rank(id)?, param, description))
            });
    }
    let tempo = patch.tempo_module().and_then(|id| rank(id.0));
    if let Some(index) = tempo {
        for processor in &mut nodes[index].processors {
            processor.set_master();
        }
    }
    Ok(CompiledGraph {
        tempo,
        buffers: vec![[0.0; MAX_BLOCK]; buffer_total],
        nodes,
        mutes,
        lookup,
        outputs,
        voices: keyboard_voices,
        legato,
        channels,
        macros,
        peaks: vec![0.0; meter_total.min(METER_SLOTS)],
        asleep: [false; MAX_VOICES],
        quiet: [0; MAX_VOICES],
        gates: [false; MAX_VOICES],
        lead: 0,
        played: Played::default(),
        work: 0,
    })
}

impl GraphNode {
    /// Retient la valeur que reçoit le réglage `param`.
    fn read(&mut self, param: usize, value: f32) {
        if let Some(reading) = self.readings.iter_mut().find(|r| r.param == param) {
            // Un signal qui n'est pas un nombre n'est pas une valeur valide.
            reading.value = Some(if value.is_nan() { f32::INFINITY } else { value });
        }
    }

    /// Règle un paramètre de toutes les voix. Un réglage modulé retient la
    /// valeur, autour de laquelle son câble le fait varier.
    fn set_param(&mut self, param: usize, value: f32) {
        let modulation = self.modulations.iter_mut().find(|m| m.param == param);
        let value = match modulation {
            Some(modulation) => {
                modulation.base = value;
                modulation.value(0.0)
            }
            None => value,
        };
        for processor in &mut self.processors {
            processor.set_param(param, value);
        }
    }
}

impl CompiledGraph {
    /// Nombre de traitements exécutés au dernier bloc : une voix endormie
    /// ou un module sans effet n'en comptent pas.
    pub fn work(&self) -> usize {
        self.work
    }

    /// Nombre de traitements d'un bloc où tout serait calculé.
    pub fn full_work(&self) -> usize {
        self.nodes.iter().map(|node| node.processors.len()).sum()
    }

    /// Nombre de voix entre lesquelles répartir les notes jouées au clavier
    /// (1 : monophonique).
    pub fn voices(&self) -> usize {
        self.voices
    }

    /// En monophonie, une note jouée sans relâcher la précédente ne
    /// redéclenche pas les enveloppes.
    pub fn legato(&self) -> bool {
        self.legato
    }

    /// Canaux MIDI écoutés par le patch, un bit par canal.
    pub(crate) fn channels(&self) -> u16 {
        self.channels
    }

    /// Tempo réglé par le module « Tempo » du patch, s'il y en a un :
    /// il remplace celui de l'hôte. Une modulation prend effet au bloc
    /// suivant ; un programme le fait varier pendant la lecture.
    pub(crate) fn tempo(&self, playing: bool) -> Option<f64> {
        self.tempo_module().map(|tempo| tempo.tempo(playing))
    }

    /// Segment joué du programme du module « Tempo » ; `None` sans
    /// programme ou à l'arrêt.
    pub(crate) fn program_segment(&self) -> Option<usize> {
        self.tempo_module()?.segment()
    }

    fn tempo_module(&self) -> Option<&Tempo> {
        let node = &self.nodes[self.tempo?];
        match node.processors.first()? {
            Processor::Tempo(tempo) => Some(tempo),
            _ => None,
        }
    }

    fn index_of(&self, id: FlatId) -> Option<usize> {
        self.lookup
            .binary_search_by_key(&id, |&(id, _)| id)
            .ok()
            .map(|i| self.lookup[i].1)
    }

    fn processors_mut(&mut self) -> impl Iterator<Item = &mut Processor> {
        self.nodes.iter_mut().flat_map(|n| n.processors.iter_mut())
    }

    pub(crate) fn prepare(&mut self, sample_rate: f32) {
        self.processors_mut().for_each(|p| p.prepare(sample_rate));
    }

    pub(crate) fn reset(&mut self) {
        self.processors_mut().for_each(Processor::reset);
    }

    /// Décide, d'après les coupures, quels nœuds vivants calculer : ceux dont
    /// le signal arrive encore quelque part, ou commande une coupure.
    fn settle(&mut self) {
        let mutes = &self.mutes;
        let open = |ranks: &[usize]| ranks.iter().all(|&rank| !mutes[rank].closed);
        for node in &mut self.nodes {
            node.awake = node.alive && (node.rooted || (node.sink && open(&node.mutes)));
        }
        for mute in mutes.iter().filter(|mute| mute.used) {
            for source in mute.sources.iter().filter(|s| open(&s.mutes)) {
                self.nodes[source.node].awake = true;
            }
        }
        // Les sources précèdent toujours leurs nœuds.
        for index in (0..self.nodes.len()).rev() {
            let (before, rest) = self.nodes.split_at_mut(index);
            let node = &rest[0];
            if !node.awake {
                continue;
            }
            let modulations = node.modulations.iter().flat_map(|m| &m.sources);
            for source in node.inputs.iter().flatten().chain(modulations) {
                if open(&source.mutes) {
                    before[source.node].awake = true;
                }
            }
        }
    }

    /// Endort les nœuds que les coupures viennent de rendre inutiles, et
    /// réveille les autres, à leur place dans le temps.
    fn rouse(&mut self) {
        let mut changed = false;
        for mute in &mut self.mutes {
            let closed = mute.shut && mute.to <= 0.0;
            changed |= closed != mute.closed;
            mute.closed = closed;
        }
        if !changed {
            return;
        }
        for node in &mut self.nodes {
            // Retient l'état d'avant, le temps de le comparer.
            node.was_awake = node.awake;
        }
        self.settle();
        for node in &mut self.nodes {
            match (node.was_awake, node.awake) {
                (true, false) => {
                    node.stopped = Some(self.played);
                    node.hushed = false;
                }
                (false, true) => {
                    if let Some(stopped) = node.stopped.take() {
                        for processor in &mut node.processors {
                            processor.wake(&stopped, &self.played);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Reprend l'état des nœuds qui existaient déjà dans `old`, voix par voix.
    pub(crate) fn adopt_state(&mut self, old: &CompiledGraph) {
        self.played = old.played;
        self.gates = old.gates;
        self.lead = old.lead;
        for mute in &mut self.mutes {
            if let Some(before) = old.mutes.iter().find(|m| m.id == mute.id && m.used) {
                mute.fresh = before.fresh;
                mute.shut = before.shut;
                mute.closed = before.closed;
                (mute.from, mute.to) = (before.from, before.to);
            }
        }
        self.settle();
        for node in &mut self.nodes {
            let Some(index) = old.index_of(node.id) else {
                continue;
            };
            let before = &old.nodes[index];
            if !node.awake {
                node.hushed = !before.awake && before.hushed;
                node.stopped = match before.awake {
                    true => Some(old.played),
                    false => before.stopped,
                };
            } else if !before.awake {
                // Il n'était plus calculé : il reprend à neuf, à sa place
                // dans le temps.
                if let Some(stopped) = &before.stopped {
                    for (new, old) in node.processors.iter_mut().zip(&before.processors) {
                        new.resume(old, stopped, &self.played);
                    }
                }
                continue;
            }
            let old = &before.processors;
            if node.processors.len() != old.len()
                && let Some(Processor::MidiOutput(first)) = node.processors.first_mut()
            {
                first.restart();
                continue;
            }
            for (new, old) in node.processors.iter_mut().zip(old) {
                new.adopt(old);
            }
        }
    }

    pub(crate) fn set_param(&mut self, node: NodeId, param: usize, value: f32) {
        if let Some(index) = self.index_of(node.0) {
            let node = &mut self.nodes[index];
            node.set_param(param, value);
            // Un départ retiré à la main avant d'être parti est annulé.
            if node.release == Some(param) && value < 0.5 {
                for processor in &mut node.processors {
                    processor.cancel_cue();
                }
            }
        }
    }

    /// Fait entendre `note` seule par le « Motif » `node`, sur sa première
    /// voix, pendant `samples` échantillons.
    pub(crate) fn sound(&mut self, node: NodeId, note: u8, samples: u32) {
        let index = self.index_of(node.0);
        let voice = index.and_then(|index| self.nodes[index].processors.first_mut());
        if let Some(voice) = voice {
            voice.sound(note, samples);
        }
    }

    /// Règle le paramètre piloté par la macro `index` ; `normalized` est la
    /// position de la macro, de 0 à 1.
    pub(crate) fn set_macro(&mut self, index: usize, normalized: f32) {
        if let Some(Some((node, param, description))) = self.macros.get(index).copied() {
            self.nodes[node].set_param(param, description.denormalize(normalized));
        }
    }

    /// Publie le niveau crête de chaque sortie, toutes voix confondues, la
    /// valeur des réglages pilotés et le segment joué des courbes.
    fn measure(&mut self, meters: &MeterBank, len: usize) {
        for (slot, mute) in self.mutes.iter().enumerate() {
            meters.set_shut(slot, mute.shut);
        }
        for node in &self.nodes {
            for (slot, reading) in (node.first_reading..).zip(&node.readings) {
                meters.set_param_value(slot, reading.value.filter(|_| node.awake));
            }
            if let Some(slot) = node.curve {
                let processor = node.processors.get(self.lead).or(node.processors.first());
                let segment = match processor {
                    Some(Processor::Curve(curve)) if node.awake => curve.segment(),
                    _ => None,
                };
                meters.set_curve_segment(slot, segment);
            }
            if let Some(slot) = node.playhead {
                let processor = node.processors.get(self.lead).or(node.processors.first());
                let playhead = processor.filter(|_| node.awake).map(Processor::playhead);
                meters.set_playhead(slot, playhead.unwrap_or_default());
            }
            // Un motif calculé publie lui-même sa position.
            if let Some(slot) = node.pattern.filter(|_| !node.awake) {
                meters.set_pattern_position(slot, None);
            }
            // Un module sans sortie a un tampon, mais pas de mesure.
            for output in 0..node.outputs {
                let slot = node.first_meter + output;
                let Some(held) = self.peaks.get_mut(slot) else {
                    continue;
                };
                let mut peak = 0.0f32;
                for voice in 0..node.processors.len() {
                    let buffer =
                        &self.buffers[node.first_buffer + voice * node.buffer_count + output];
                    for &x in &buffer[..len] {
                        peak = peak.max(x.abs());
                    }
                }
                *held = peak.max(*held * PEAK_DECAY);
                meters.set_level(slot, *held);
            }
        }
    }

    /// Calcule au plus [`MAX_BLOCK`] échantillons : la somme des modules de
    /// sortie est écrite au début de chaque canal de `out` ; une sortie
    /// stéréo n'occupe que les deux premiers. `voices` contient
    /// [`ear_patch::MAX_VOICES`] voix. `input` est le son de l'entrée audio
    /// (micro) : sa longueur donne celle du bloc.
    pub(crate) fn process_block(
        &mut self,
        sample_rate: f32,
        voices: &[Voice],
        transport: &Transport,
        meters: Option<&MeterBank>,
        input: &[f32],
        out: &mut [[f32; MAX_BLOCK]; CHANNELS],
    ) {
        let len = input.len();
        debug_assert!(len <= MAX_BLOCK);
        // Voix dont un gate s'ouvre, et voix qu'on entend, dans ce bloc.
        let mut gate_open = [false; MAX_VOICES];
        let mut loud = [false; MAX_VOICES];
        // Entrées du module en cours ; chacun n'en vide que ce qu'il lit.
        let mut scratch = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        self.work = 0;
        let seconds = len as f64 / f64::from(sample_rate);
        self.played.advance(transport, seconds);
        let mute_step = (len as f32 / (MUTE_SECONDS * sample_rate)).min(1.0);
        let mut next_mute = 0;
        for (rank, node) in self.nodes.iter_mut().enumerate() {
            // Les coupures dont tout ce qui les commande est calculé.
            while self.mutes.get(next_mute).is_some_and(|m| m.at <= rank) {
                update_mute(&mut self.mutes, next_mute, &self.buffers, len, mute_step);
                next_mute += 1;
            }
            let mutes = &self.mutes;
            if !node.awake {
                // Ses tampons sont muets depuis la compilation, ou le
                // deviennent ici.
                if node.alive && !std::mem::replace(&mut node.hushed, true) {
                    let count = node.buffer_count * node.processors.len();
                    let buffers = &mut self.buffers[node.first_buffer..][..count];
                    if node.kind == ModuleKind::MidiOutput {
                        // Ses notes sont à relâcher.
                        for (voice, processor) in node.processors.iter_mut().enumerate() {
                            let ctx = Context {
                                sample_rate,
                                voice: &voices[voice],
                                transport,
                                meters,
                            };
                            let inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
                            let connected = [false; MAX_INPUTS];
                            processor.process(&ctx, &inputs, connected, buffers, len);
                        }
                    }
                    buffers.iter_mut().for_each(|buffer| buffer.fill(0.0));
                }
                continue;
            }
            // L'ordre topologique garantit que les sources précèdent le nœud.
            let (sources, rest) = self.buffers.split_at_mut(node.first_buffer);
            let polyphonic = node.processors.len() > 1;
            let shown = if polyphonic { self.lead } else { 0 };
            if node.chain {
                // Un son venu d'ailleurs que des notes commence (un coup de
                // percussions, une bande son) : aucun gate ne l'annonce, et
                // les voix endormies qu'il traverse se réveillent pour lui.
                for source in node.inputs.iter_mut().flatten().filter(|s| s.outside) {
                    let (from, to) = gain(mutes, &source.mutes);
                    let sounding = (from > 0.0 || to > 0.0)
                        && (0..source.voices).any(|voice| {
                            let buffer = &sources[source.buffer + voice * source.stride];
                            buffer[..len].iter().any(|x| x.abs() > SILENCE)
                        });
                    let heard = std::mem::replace(&mut source.heard, sounding);
                    if sounding && !heard {
                        let reached = match source.joins_voices {
                            true => 1,
                            false => node.processors.len(),
                        };
                        self.asleep[..reached].fill(false);
                        self.quiet[..reached].fill(0);
                    }
                }
            }
            for voice in 0..node.processors.len() {
                let first = voice * node.buffer_count;
                // La voix qui écoute le micro ne dort pas : elle le donne à
                // enregistrer.
                let hears = node.listens.is_some() && voice == 0;
                if node.chain && self.asleep[voice] && !gate_open[voice] && !hears {
                    // Voix endormie : rien à calculer, rien à entendre.
                    for buffer in &mut rest[first..first + node.buffer_count] {
                        buffer[..len].fill(0.0);
                    }
                    continue;
                }
                self.work += 1;
                let inputs = &mut scratch;
                for row in &mut inputs[..node.rows] {
                    row[..len].fill(0.0);
                }
                let mut connected = [false; MAX_INPUTS];
                for (port, cables) in node.inputs.iter().enumerate() {
                    for source in cables {
                        let (from, to) = match source.audio {
                            true => gain(mutes, &source.mutes),
                            false if passes(mutes, &source.mutes) => (1.0, 1.0),
                            false => (0.0, 0.0),
                        };
                        if from <= 0.0 && to <= 0.0 {
                            // Coupé : comme si le câble n'était pas là.
                            continue;
                        }
                        connected[port] = true;
                        // Une source polyphonique donne sa voix à un nœud
                        // polyphonique, et la somme de ses voix aux autres.
                        // Une source à une voix mêlée à des voix ne va qu'à
                        // la première.
                        let range = match (polyphonic, source.voices > 1) {
                            (true, true) => voice..voice + 1,
                            (true, false) if source.joins_voices => 0..usize::from(voice == 0),
                            _ => 0..source.voices,
                        };
                        for source_voice in range {
                            let buffer = &sources[source.buffer + source_voice * source.stride];
                            let sums = inputs[port][..len].iter_mut().zip(buffer);
                            if from >= 1.0 && to >= 1.0 {
                                sums.for_each(|(sum, &x)| *sum += x);
                                continue;
                            }
                            let slope = (to - from) / len as f32;
                            for (i, (sum, &x)) in sums.enumerate() {
                                *sum += x * (from + slope * i as f32);
                            }
                        }
                    }
                }
                if let Some(live) = node.listens.filter(|_| voice == 0) {
                    inputs[live][..len].copy_from_slice(&input[..len]);
                    connected[live] = true;
                }
                for index in 0..node.modulations.len() {
                    let modulation = &mut node.modulations[index];
                    let mut sum = 0.0;
                    modulation.absolute = false;
                    for source in &modulation.sources {
                        if !passes(mutes, &source.mutes) {
                            continue;
                        }
                        modulation.absolute |= source.curve;
                        let range = match (polyphonic, source.voices > 1) {
                            (true, true) => voice..voice + 1,
                            _ => 0..source.voices,
                        };
                        for source_voice in range {
                            let buffer = &sources[source.buffer + source_voice * source.stride];
                            sum += buffer[..len].iter().sum::<f32>();
                        }
                    }
                    // Moyenne sur le bloc : le réglage change une fois par
                    // bloc, et le lissage des modules fait le reste.
                    let signal = sum / len.max(1) as f32;
                    let (param, value) = (modulation.param, modulation.value(signal));
                    let wanted = modulation.wanted(signal);
                    node.processors[voice].set_param(param, value);
                    if voice == shown {
                        node.read(param, wanted);
                    }
                }
                if voice == shown
                    && let Some((port, param)) = node.shift
                {
                    let signal = inputs[port][..len].iter().sum::<f32>() / len.max(1) as f32;
                    // Une valeur refusée sur la prise du réglage se montre
                    // d'abord.
                    let description = &node.kind.params()[param];
                    let refused = node.readings.iter().any(|r| {
                        r.param == param
                            && node.modulations.iter().any(|m| m.param == param)
                            && r.value.is_some_and(|v| !description.in_range(v))
                    });
                    if let Some(value) = node.processors[voice].shifted(signal)
                        && !refused
                    {
                        node.read(param, value);
                    }
                }
                let ctx = Context {
                    sample_rate,
                    voice: &voices[voice],
                    transport,
                    meters,
                };
                let outputs = &mut rest[first..first + node.buffer_count];
                node.processors[voice].process(&ctx, inputs, connected, outputs, len);
                if node.kind.is_output() && !node.mutes.is_empty() {
                    let (from, to) = gain(mutes, &node.mutes);
                    let slope = (to - from) / len as f32;
                    for buffer in outputs.iter_mut() {
                        for (i, x) in buffer[..len].iter_mut().enumerate() {
                            *x *= from + slope * i as f32;
                        }
                    }
                }
                if let Some(gate) = node.gate
                    && outputs[gate][..len].iter().any(|&x| x != 0.0)
                {
                    // Une source à une voix joue dans toutes les voix.
                    if polyphonic {
                        gate_open[voice] = true;
                    } else {
                        gate_open = [true; MAX_VOICES];
                    }
                }
                if node.exit && !loud[voice] {
                    loud[voice] = outputs
                        .iter()
                        .any(|buffer| buffer[..len].iter().any(|x| x.abs() > SILENCE));
                }
            }
            if node.kind == ModuleKind::DrumKit && polyphonic {
                choke_across_voices(&mut node.processors);
            }
        }
        // Celles qui ne concernent aucun module, pour l'interface.
        for rank in next_mute..self.mutes.len() {
            update_mute(&mut self.mutes, rank, &self.buffers, len, mute_step);
        }
        // La voix dont le gate vient de s'ouvrir devient celle qu'on montre.
        let opened = (0..MAX_VOICES).find(|&voice| gate_open[voice] && !self.gates[voice]);
        self.lead = opened.unwrap_or(self.lead);
        self.gates = gate_open;
        // Une voix se tait quand aucun gate ne s'ouvre et qu'on ne l'entend
        // plus : passé un court délai, elle s'endort.
        for voice in 0..MAX_VOICES {
            if gate_open[voice] || loud[voice] {
                self.quiet[voice] = 0;
                self.asleep[voice] = false;
            } else {
                self.quiet[voice] = self.quiet[voice].saturating_add(1);
                self.asleep[voice] = self.quiet[voice] >= SLEEP_BLOCKS;
            }
        }
        if let Some(meters) = meters {
            self.measure(meters, len);
        }
        for channel in out.iter_mut() {
            channel[..len].fill(0.0);
        }
        for &(first, count) in &self.outputs {
            for (channel, buffer) in out.iter_mut().zip(&self.buffers[first..first + count]) {
                for (out, &x) in channel[..len].iter_mut().zip(buffer) {
                    *out += x;
                }
            }
        }
        self.rouse();
    }
}

/// Lit la coupure `rank` : elle coupe dès que son signal atteint 1/2 dans le
/// bloc, toutes voix confondues.
fn update_mute(
    mutes: &mut [Mute],
    rank: usize,
    buffers: &[[f32; MAX_BLOCK]],
    len: usize,
    step: f32,
) {
    let (before, rest) = mutes.split_at_mut(rank);
    let mute = &mut rest[0];
    let mut sum = [0.0; MAX_BLOCK];
    for source in mute.sources.iter().filter(|s| passes(before, &s.mutes)) {
        for voice in 0..source.voices {
            let buffer = &buffers[source.buffer + voice * source.stride];
            for (sum, &x) in sum[..len].iter_mut().zip(buffer) {
                *sum += x;
            }
        }
    }
    let peak = sum[..len].iter().copied().fold(0.0, f32::max);
    mute.update(peak, step);
}
