//! Mesures remontées du moteur vers l'interface : niveau de chaque sortie
//! de module, et traces des oscilloscopes.
//!
//! Le moteur écrit dans des cases atomiques, l'interface les lit : aucun
//! verrou, aucune allocation, et une lecture légèrement décalée est sans
//! conséquence pour un affichage.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use ear_patch::{ModuleKind, Patch, PatchError, Playhead};

use crate::flatten::{FlatId, FlatNode, flatten};
use crate::midi::{MidiAction, MidiEvent};
use crate::surround::CHANNELS;

/// Nombre de sorties dont le niveau est mesuré.
pub const METER_SLOTS: usize = 512;
/// Nombre d'oscilloscopes affichables.
pub const SCOPE_SLOTS: usize = 4;
/// Nombre de points d'une trace d'oscilloscope.
pub const SCOPE_POINTS: usize = 256;
/// Nombre de modules « Motif » dont la position de lecture est publiée.
pub const PATTERN_SLOTS: usize = 16;
/// Nombre de modules « Courbe » dont le segment joué est publié.
pub const CURVE_SLOTS: usize = 64;
/// Nombre de modules dont l'état de lecture est publié (voir [`Playhead`]).
pub const PLAYHEAD_SLOTS: usize = 64;
/// Nombre de prises « Couper » câblées que l'interface peut suivre.
pub const MUTE_SLOTS: usize = 256;
/// Nombre de réglages pilotés par un câble dont la valeur est publiée.
pub const PARAM_SLOTS: usize = 512;
/// Nombre de transcripteurs dont la note entendue est publiée.
pub const HEARD_SLOTS: usize = 8;
/// Nombre d'enregistreurs servis.
pub const RECORD_SLOTS: usize = 4;
/// Nombre d'images gardées pour chaque enregistreur, le temps que le
/// fil d'écriture les lise : plus d'une seconde à 48 kHz.
pub const RECORD_FRAMES: usize = 1 << 16;
/// Nombre de notes à envoyer en MIDI gardées, le temps que le fil d'envoi
/// les lise.
const MIDI_EVENTS: usize = 1 << 10;

/// Range un état de lecture dans un entier : son genre, puis sa valeur.
fn pack(playhead: Playhead) -> u64 {
    let (tag, value) = match playhead {
        Playhead::Silent => (0u64, 0.0),
        Playhead::Armed => (1, 0.0),
        Playhead::Coming(beats) => (2, beats),
        Playhead::Playing {
            progress,
            ending: false,
        } => (3, progress),
        Playhead::Playing {
            progress,
            ending: true,
        } => (4, progress),
    };
    tag << 32 | u64::from(value.to_bits())
}

fn unpack(packed: u64) -> Playhead {
    let value = f32::from_bits(packed as u32);
    match packed >> 32 {
        1 => Playhead::Armed,
        2 => Playhead::Coming(value),
        tag @ (3 | 4) => Playhead::Playing {
            progress: value,
            ending: tag == 4,
        },
        _ => Playhead::Silent,
    }
}

/// Cases partagées entre le moteur et l'interface.
pub struct MeterBank {
    levels: Vec<AtomicU32>,
    scopes: Vec<AtomicU32>,
    /// Prochain point écrit de chaque oscilloscope.
    scope_heads: Vec<AtomicUsize>,
    /// Touches enfoncées : un bit par note MIDI, en deux moitiés.
    notes: [AtomicU64; 2],
    /// Notes que les voix jouent, un bit par note MIDI.
    sounding: [AtomicU64; 2],
    /// Signal reçu par chaque enregistreur, en anneau : [`CHANNELS`] cases
    /// par image, dont un enregistreur stéréo n'occupe que les deux
    /// premières.
    records: Vec<AtomicU32>,
    /// Nombre total d'images écrites par chaque enregistreur.
    record_heads: Vec<AtomicU64>,
    /// Tempo joué, en battements par minute (bits d'un `f64`).
    tempo: AtomicU64,
    /// Segment joué du programme de tempo, plus un (0 : aucun).
    program: AtomicUsize,
    /// Position de lecture du patch, en temps (bits d'un `f64` ; NaN à
    /// l'arrêt) : elle fait battre le métronome de l'interface.
    beats: AtomicU64,
    /// Temps restant avant le départ de la lecture (0 : pas de compte à
    /// rebours).
    count_in: AtomicU32,
    /// La lecture s'est arrêtée d'elle-même à la fin du morceau, et
    /// l'interface ne l'a pas encore vu.
    ended: std::sync::atomic::AtomicBool,
    /// Position de lecture de chaque motif, en temps depuis le début de sa
    /// boucle (bits d'un `f64` ; NaN à l'arrêt).
    patterns: Vec<AtomicU64>,
    /// État de lecture de chaque module qui en publie un (voir
    /// [`pack`]).
    playheads: Vec<AtomicU64>,
    /// Segment joué de chaque courbe, plus un (0 : aucun).
    curves: Vec<AtomicUsize>,
    /// Pour chaque prise « Couper » câblée : 1 quand elle coupe.
    mutes: Vec<AtomicUsize>,
    /// Valeur que reçoit chaque réglage piloté par un câble (NaN : aucune).
    params: Vec<AtomicU32>,
    /// Note entendue par chaque transcripteur, plus un (0 : aucune).
    heard: Vec<AtomicU32>,
    /// Position de l'horloge de chaque transcripteur, en temps (NaN : pas
    /// d'horloge, ou à l'arrêt).
    heard_at: Vec<AtomicU64>,
    /// Notes à envoyer en MIDI, en anneau : le module qui les envoie et
    /// l'action, rangée dans un entier.
    midi: Vec<(AtomicU64, AtomicU32)>,
    /// Nombre total de notes envoyées.
    midi_head: AtomicU64,
}

impl Default for MeterBank {
    fn default() -> Self {
        let zeros = |count| (0..count).map(|_| AtomicU32::new(0)).collect();
        Self {
            levels: zeros(METER_SLOTS),
            scopes: zeros(SCOPE_SLOTS * SCOPE_POINTS),
            scope_heads: (0..SCOPE_SLOTS).map(|_| AtomicUsize::new(0)).collect(),
            notes: [AtomicU64::new(0), AtomicU64::new(0)],
            sounding: [AtomicU64::new(0), AtomicU64::new(0)],
            records: zeros(RECORD_SLOTS * RECORD_FRAMES * CHANNELS),
            record_heads: (0..RECORD_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            tempo: AtomicU64::new(120f64.to_bits()),
            program: AtomicUsize::new(0),
            beats: AtomicU64::new(f64::NAN.to_bits()),
            count_in: AtomicU32::new(0),
            ended: std::sync::atomic::AtomicBool::new(false),
            patterns: (0..PATTERN_SLOTS)
                .map(|_| AtomicU64::new(f64::NAN.to_bits()))
                .collect(),
            playheads: (0..PLAYHEAD_SLOTS).map(|_| AtomicU64::new(0)).collect(),
            curves: (0..CURVE_SLOTS).map(|_| AtomicUsize::new(0)).collect(),
            mutes: (0..MUTE_SLOTS).map(|_| AtomicUsize::new(0)).collect(),
            params: (0..PARAM_SLOTS)
                .map(|_| AtomicU32::new(f32::NAN.to_bits()))
                .collect(),
            heard: zeros(HEARD_SLOTS),
            heard_at: (0..HEARD_SLOTS)
                .map(|_| AtomicU64::new(f64::NAN.to_bits()))
                .collect(),
            midi: (0..MIDI_EVENTS)
                .map(|_| (AtomicU64::new(0), AtomicU32::new(0)))
                .collect(),
            midi_head: AtomicU64::new(0),
        }
    }
}

impl MeterBank {
    pub(crate) fn set_tempo(&self, tempo: f64, segment: Option<usize>) {
        self.tempo.store(tempo.to_bits(), Ordering::Relaxed);
        let segment = segment.map_or(0, |s| s + 1);
        self.program.store(segment, Ordering::Relaxed);
    }

    pub(crate) fn set_beats(&self, beats: Option<f64>) {
        let beats = beats.unwrap_or(f64::NAN);
        self.beats.store(beats.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn set_count_in(&self, beats: Option<u32>) {
        self.count_in.store(beats.unwrap_or(0), Ordering::Relaxed);
    }

    /// Compte à rebours avant le départ de la lecture : le nombre de temps
    /// restants ; `None` quand il n'y en a pas.
    pub fn count_in(&self) -> Option<u32> {
        Some(self.count_in.load(Ordering::Relaxed)).filter(|beats| *beats > 0)
    }

    pub(crate) fn set_ended(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }

    /// La lecture s'est arrêtée d'elle-même à la fin du morceau depuis le
    /// dernier appel (voir [`crate::EngineHandle::set_end`]).
    pub fn take_ended(&self) -> bool {
        self.ended.swap(false, Ordering::Relaxed)
    }

    /// Position de lecture du patch, en temps depuis le début ; `None` à
    /// l'arrêt.
    pub fn beats(&self) -> Option<f64> {
        Some(f64::from_bits(self.beats.load(Ordering::Relaxed))).filter(|b| b.is_finite())
    }

    /// Tempo joué au dernier bloc, en battements par minute.
    pub fn tempo(&self) -> f64 {
        f64::from_bits(self.tempo.load(Ordering::Relaxed))
    }

    /// Segment joué du programme du module « Tempo » ; `None` sans
    /// programme ou à l'arrêt.
    pub fn program_segment(&self) -> Option<usize> {
        self.program.load(Ordering::Relaxed).checked_sub(1)
    }

    pub(crate) fn set_pattern_position(&self, slot: usize, position: Option<f64>) {
        if let Some(cell) = self.patterns.get(slot) {
            let position = position.unwrap_or(f64::NAN);
            cell.store(position.to_bits(), Ordering::Relaxed);
        }
    }

    /// Position de lecture du motif `slot`, en temps depuis le début de sa
    /// boucle ; `None` à l'arrêt.
    pub fn pattern_position(&self, slot: usize) -> Option<f64> {
        let cell = self.patterns.get(slot)?;
        Some(f64::from_bits(cell.load(Ordering::Relaxed))).filter(|p| p.is_finite())
    }

    pub(crate) fn set_playhead(&self, slot: usize, playhead: Playhead) {
        if let Some(cell) = self.playheads.get(slot) {
            cell.store(pack(playhead), Ordering::Relaxed);
        }
    }

    /// État de lecture du module `slot` (voir [`MeterLayout::playhead_slot`]).
    pub fn playhead(&self, slot: usize) -> Playhead {
        self.playheads.get(slot).map_or(Playhead::Silent, |cell| {
            unpack(cell.load(Ordering::Relaxed))
        })
    }

    pub(crate) fn set_curve_segment(&self, slot: usize, segment: Option<usize>) {
        if let Some(cell) = self.curves.get(slot) {
            cell.store(segment.map_or(0, |s| s + 1), Ordering::Relaxed);
        }
    }

    /// Segment que joue la courbe `slot` ; `None` si elle n'avance pas.
    pub fn curve_segment(&self, slot: usize) -> Option<usize> {
        let cell = self.curves.get(slot)?;
        cell.load(Ordering::Relaxed).checked_sub(1)
    }

    pub(crate) fn set_shut(&self, slot: usize, shut: bool) {
        if let Some(cell) = self.mutes.get(slot) {
            cell.store(usize::from(shut), Ordering::Relaxed);
        }
    }

    /// La prise « Couper » `slot` reçoit 1 : son module est coupé.
    pub fn is_shut(&self, slot: usize) -> bool {
        self.mutes
            .get(slot)
            .is_some_and(|cell| cell.load(Ordering::Relaxed) != 0)
    }

    pub(crate) fn set_param_value(&self, slot: usize, value: Option<f32>) {
        if let Some(cell) = self.params.get(slot) {
            cell.store(value.unwrap_or(f32::NAN).to_bits(), Ordering::Relaxed);
        }
    }

    /// Valeur que son câble donne au réglage `slot`, dans son unité. Elle
    /// peut sortir de ses limites : le module s'y arrête, lui. `None` si le
    /// module n'est pas calculé.
    pub fn param_value(&self, slot: usize) -> Option<f32> {
        let cell = self.params.get(slot)?;
        Some(f32::from_bits(cell.load(Ordering::Relaxed))).filter(|v| !v.is_nan())
    }

    pub(crate) fn set_heard(&self, slot: usize, note: Option<u8>) {
        if let Some(cell) = self.heard.get(slot) {
            cell.store(note.map_or(0, |n| u32::from(n) + 1), Ordering::Relaxed);
        }
    }

    /// Note MIDI que le transcripteur `slot` entend et joue ; `None` s'il
    /// n'entend rien.
    pub fn heard(&self, slot: usize) -> Option<u8> {
        let value = self.heard.get(slot)?.load(Ordering::Relaxed);
        value.checked_sub(1).map(|n| n as u8)
    }

    pub(crate) fn set_heard_position(&self, slot: usize, position: Option<f64>) {
        if let Some(cell) = self.heard_at.get(slot) {
            cell.store(position.unwrap_or(f64::NAN).to_bits(), Ordering::Relaxed);
        }
    }

    /// Position, en temps, de l'horloge branchée sur le transcripteur
    /// `slot` ; `None` sans horloge ou à l'arrêt.
    pub fn heard_position(&self, slot: usize) -> Option<f64> {
        let cell = self.heard_at.get(slot)?;
        Some(f64::from_bits(cell.load(Ordering::Relaxed))).filter(|p| p.is_finite())
    }

    pub(crate) fn set_level(&self, slot: usize, level: f32) {
        if let Some(cell) = self.levels.get(slot) {
            cell.store(level.to_bits(), Ordering::Relaxed);
        }
    }

    /// Niveau crête récent de la sortie `slot`.
    pub fn level(&self, slot: usize) -> f32 {
        self.levels
            .get(slot)
            .map_or(0.0, |cell| f32::from_bits(cell.load(Ordering::Relaxed)))
    }

    pub(crate) fn push_scope(&self, scope: usize, value: f32) {
        let Some(head) = self.scope_heads.get(scope) else {
            return;
        };
        let position = head.load(Ordering::Relaxed) % SCOPE_POINTS;
        self.scopes[scope * SCOPE_POINTS + position].store(value.to_bits(), Ordering::Relaxed);
        head.store((position + 1) % SCOPE_POINTS, Ordering::Relaxed);
    }

    /// Trace de l'oscilloscope `scope`, du point le plus ancien au plus
    /// récent.
    pub fn scope(&self, scope: usize) -> Vec<f32> {
        let Some(head) = self.scope_heads.get(scope) else {
            return Vec::new();
        };
        let head = head.load(Ordering::Relaxed) % SCOPE_POINTS;
        (0..SCOPE_POINTS)
            .map(|i| {
                let cell = &self.scopes[scope * SCOPE_POINTS + (head + i) % SCOPE_POINTS];
                f32::from_bits(cell.load(Ordering::Relaxed))
            })
            .collect()
    }

    /// Anneau de l'enregistreur `slot`.
    fn record_ring(&self, slot: usize) -> &[AtomicU32] {
        let len = RECORD_FRAMES * CHANNELS;
        &self.records[slot * len..(slot + 1) * len]
    }

    /// Ajoute un bloc au signal de l'enregistreur `slot` : ses canaux, de
    /// même longueur.
    pub(crate) fn push_record<const N: usize>(&self, slot: usize, channels: [&[f32]; N]) {
        const { assert!(N > 0 && N <= CHANNELS) };
        let Some(head) = self.record_heads.get(slot) else {
            return;
        };
        let start = head.load(Ordering::Relaxed);
        let ring = self.record_ring(slot);
        for (channel, samples) in channels.iter().enumerate() {
            for (i, x) in samples.iter().enumerate() {
                let frame = (start as usize + i) % RECORD_FRAMES;
                ring[frame * CHANNELS + channel].store(x.to_bits(), Ordering::Relaxed);
            }
        }
        // Publié après les échantillons : le lecteur ne voit que des images
        // complètes.
        head.store(start + channels[0].len() as u64, Ordering::Release);
    }

    /// Nombre total d'images reçues par l'enregistreur `slot`.
    pub fn record_head(&self, slot: usize) -> u64 {
        self.record_heads
            .get(slot)
            .map_or(0, |head| head.load(Ordering::Acquire))
    }

    /// Lit les images `from..to` de l'enregistreur `slot` : ses `channels`
    /// premiers canaux (six au plus), entrelacés. Seules les [`RECORD_FRAMES`] dernières sont gardées :
    /// les plus anciennes sont perdues, et lues comme du silence.
    pub fn read_record(
        &self,
        slot: usize,
        channels: usize,
        from: u64,
        to: u64,
        out: &mut Vec<f32>,
    ) {
        if slot >= RECORD_SLOTS {
            return;
        }
        let channels = channels.min(CHANNELS);
        let oldest = to.saturating_sub(RECORD_FRAMES as u64);
        let ring = self.record_ring(slot);
        for frame in from..to {
            if frame < oldest {
                out.extend(std::iter::repeat_n(0.0, channels));
                continue;
            }
            let position = frame as usize % RECORD_FRAMES * CHANNELS;
            let cells = &ring[position..position + channels];
            out.extend(
                cells
                    .iter()
                    .map(|x| f32::from_bits(x.load(Ordering::Relaxed))),
            );
        }
    }

    pub(crate) fn push_midi(&self, event: MidiEvent) {
        let head = self.midi_head.load(Ordering::Relaxed);
        let (node, action) = &self.midi[head as usize % MIDI_EVENTS];
        node.store(event.node, Ordering::Relaxed);
        action.store(event.action.pack(), Ordering::Relaxed);
        // Publiée après ses cases : le lecteur la voit entière.
        self.midi_head.store(head + 1, Ordering::Release);
    }

    /// Nombre total de notes demandées par les modules « Sortie MIDI ».
    pub fn midi_head(&self) -> u64 {
        self.midi_head.load(Ordering::Acquire)
    }

    /// Ajoute à `out` les notes à envoyer depuis la `from`-ième, et renvoie
    /// le rang de la suivante. `None` si certaines sont perdues, lues trop
    /// tard.
    pub fn read_midi(&self, from: u64, out: &mut Vec<MidiEvent>) -> Option<u64> {
        let head = self.midi_head();
        if head - from >= MIDI_EVENTS as u64 {
            return None;
        }
        let start = out.len();
        for rank in from..head {
            let (node, action) = &self.midi[rank as usize % MIDI_EVENTS];
            out.push(MidiEvent {
                node: node.load(Ordering::Relaxed),
                action: MidiAction::unpack(action.load(Ordering::Relaxed)),
            });
        }
        // Écrites pendant la lecture, les plus anciennes ont pu être
        // recouvertes.
        std::sync::atomic::fence(Ordering::Acquire);
        if self.midi_head.load(Ordering::Relaxed) >= from + MIDI_EVENTS as u64 {
            out.truncate(start);
            return None;
        }
        Some(head)
    }

    pub(crate) fn set_notes(&self, notes: u128) {
        self.notes[0].store(notes as u64, Ordering::Relaxed);
        self.notes[1].store((notes >> 64) as u64, Ordering::Relaxed);
    }

    pub(crate) fn set_sounding(&self, notes: u128) {
        self.sounding[0].store(notes as u64, Ordering::Relaxed);
        self.sounding[1].store((notes >> 64) as u64, Ordering::Relaxed);
    }

    /// Notes que les voix jouent : parmi les touches enfoncées, celles qui
    /// s'entendent. Avec une seule voix, c'est la dernière touche enfoncée.
    pub fn sounding(&self) -> u128 {
        let low = u128::from(self.sounding[0].load(Ordering::Relaxed));
        let high = u128::from(self.sounding[1].load(Ordering::Relaxed));
        low | high << 64
    }

    /// Touches enfoncées, clavier MIDI et clavier à l'écran confondus : le
    /// bit `n` est à 1 si la note MIDI `n` est tenue.
    pub fn notes(&self) -> u128 {
        let low = u128::from(self.notes[0].load(Ordering::Relaxed));
        let high = u128::from(self.notes[1].load(Ordering::Relaxed));
        low | high << 64
    }

    /// Remet tout à zéro.
    pub fn clear(&self) {
        for cell in self.levels.iter().chain(&self.scopes) {
            cell.store(0, Ordering::Relaxed);
        }
    }
}

/// Où lire, dans une [`MeterBank`], les mesures d'un patch compilé.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeterLayout {
    /// Case du niveau de chaque sortie : (module, rang de la sortie).
    levels: HashMap<(FlatId, usize), usize>,
    /// Rang de l'oscilloscope de chaque module « Oscilloscope ».
    scopes: HashMap<FlatId, usize>,
    /// Rang de chaque module « Enregistreur ».
    records: HashMap<FlatId, usize>,
    /// Rang de chaque module « Motif ».
    patterns: HashMap<FlatId, usize>,
    /// Rang de chaque module qui publie son état de lecture.
    playheads: HashMap<FlatId, usize>,
    /// Rang de chaque module « Courbe ».
    curves: HashMap<FlatId, usize>,
    /// Rang de chaque prise « Couper » câblée, par module ou groupe.
    mutes: HashMap<FlatId, usize>,
    /// Case de chaque réglage piloté par un câble : (module, rang du
    /// réglage).
    params: HashMap<(FlatId, usize), usize>,
    /// Rang de chaque transcripteur.
    listeners: HashMap<FlatId, usize>,
}

impl MeterLayout {
    /// Rang de l'état de lecture du module `id`.
    pub fn playhead_slot(&self, id: FlatId) -> Option<usize> {
        self.playheads.get(&id).copied()
    }

    /// Case du niveau de la sortie `output` du module `id`.
    pub fn level_slot(&self, id: FlatId, output: usize) -> Option<usize> {
        self.levels.get(&(id, output)).copied()
    }

    /// Rang de l'oscilloscope du module `id`.
    pub fn scope_slot(&self, id: FlatId) -> Option<usize> {
        self.scopes.get(&id).copied()
    }

    /// Rang du motif `id`.
    pub fn pattern_slot(&self, id: FlatId) -> Option<usize> {
        self.patterns.get(&id).copied()
    }

    /// Rang de la courbe `id`.
    pub fn curve_slot(&self, id: FlatId) -> Option<usize> {
        self.curves.get(&id).copied()
    }

    /// Rang de la prise « Couper » du module ou du groupe `id`, si un câble y
    /// arrive.
    pub fn mute_slot(&self, id: FlatId) -> Option<usize> {
        self.mutes.get(&id).copied()
    }

    /// Case du réglage `param` du module `id`, si un câble le pilote.
    pub fn param_slot(&self, id: FlatId, param: usize) -> Option<usize> {
        self.params.get(&(id, param)).copied()
    }

    /// Rang du transcripteur `id`.
    pub fn heard_slot(&self, id: FlatId) -> Option<usize> {
        self.listeners.get(&id).copied()
    }

    /// Rang de l'enregistreur `id`.
    pub fn record_slot(&self, id: FlatId) -> Option<usize> {
        self.records.get(&id).copied()
    }
}

/// Entrée qui déplace un réglage du module sans passer par sa prise, et ce
/// réglage : sur un filtre, l'entrée « Coupure » et le potentiomètre du même
/// nom.
pub(crate) fn shifting_input(kind: ModuleKind) -> Option<(usize, usize)> {
    match kind {
        ModuleKind::Filter | ModuleKind::Pan | ModuleKind::SurroundPan => Some((1, 0)),
        ModuleKind::Wavetable => Some((1, 1)),
        _ => None,
    }
}

/// Réglages de `node` qu'un câble pilote, dans l'ordre de leurs cases.
pub(crate) fn driven_params(node: &FlatNode) -> Vec<usize> {
    let kind = node.node.kind;
    let cabled = |port: &usize| !node.sources[*port].is_empty();
    let mut params: Vec<usize> = (0..node.sources.len())
        .filter(cabled)
        .filter_map(|port| kind.param_of_input(port))
        .collect();
    if let Some((port, param)) = shifting_input(kind)
        && cabled(&port)
        && !params.contains(&param)
    {
        params.push(param);
    }
    params
}

/// Le module publie son état de lecture : il attend un départ, ou tourne
/// en boucle.
pub(crate) fn has_playhead(kind: ModuleKind) -> bool {
    kind.takes_cues()
        || matches!(
            kind,
            ModuleKind::Tempo | ModuleKind::Curve | ModuleKind::Sampler
        )
}

/// Répartition des mesures d'un patch, identique à celle que suit le graphe
/// compilé du même patch.
pub fn meter_layout(patch: &Patch) -> Result<MeterLayout, PatchError> {
    let mut layout = MeterLayout::default();
    let mut next_level = 0;
    let mut next_scope = 0;
    let mut next_record = 0;
    let mut next_pattern = 0;
    let mut next_playhead = 0;
    let mut next_heard = 0;
    let mut next_curve = 0;
    let mut next_param = 0;
    let flat = flatten(patch)?;
    for (slot, mute) in flat.mutes.iter().enumerate().take(MUTE_SLOTS) {
        layout.mutes.insert(mute.id, slot);
    }
    for node in flat.nodes {
        for param in driven_params(&node) {
            if next_param < PARAM_SLOTS {
                layout.params.insert((node.id, param), next_param);
            }
            next_param += 1;
        }
        if node.node.kind == ModuleKind::Curve {
            if next_curve < CURVE_SLOTS {
                layout.curves.insert(node.id, next_curve);
            }
            next_curve += 1;
        }
        if node.node.kind == ModuleKind::Transcriber {
            if next_heard < HEARD_SLOTS {
                layout.listeners.insert(node.id, next_heard);
            }
            next_heard += 1;
        }
        if has_playhead(node.node.kind) {
            if next_playhead < PLAYHEAD_SLOTS {
                layout.playheads.insert(node.id, next_playhead);
            }
            next_playhead += 1;
        }
        if node.node.kind.plays_pattern() {
            if next_pattern < PATTERN_SLOTS {
                layout.patterns.insert(node.id, next_pattern);
            }
            next_pattern += 1;
        }
        if node.node.recorded_channels().is_some() {
            if next_record < RECORD_SLOTS {
                layout.records.insert(node.id, next_record);
            }
            next_record += 1;
        }
        for output in 0..node.node.kind.outputs().len() {
            if next_level < METER_SLOTS {
                layout.levels.insert((node.id, output), next_level);
            }
            next_level += 1;
        }
        if node.node.kind == ModuleKind::Scope {
            if next_scope < SCOPE_SLOTS {
                layout.scopes.insert(node.id, next_scope);
            }
            next_scope += 1;
        }
    }
    Ok(layout)
}
