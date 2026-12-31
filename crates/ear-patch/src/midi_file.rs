//! Lecture d'un fichier MIDI standard (`.mid`) et sa traduction en patch :
//! un module « Motif » par piste et par instrument, branché sur un
//! « Instrument » ou une « Batterie MIDI », les changements de tempo en
//! programme d'un module « Tempo », et les réglages des canaux (volume,
//! expression, panoramique, réverbération, chorus) en réglages. Ce qui bouge
//! pendant les notes (pitch bend, portamento, molette, pression, volume,
//! panoramique) est écrit sur elles, dans le texte des motifs. Le chiffrage devient celui du
//! morceau ; les marqueurs, ou la longueur d'un morceau trop long pour un
//! seul motif, en font la forme.

use std::collections::HashSet;

use crate::midi_marks::Marks;
use crate::pattern::{
    MAX_NOTES, Pattern, WriteOptions, parse_pattern, unfold_phrase, write_layer, write_marked,
    write_measures,
};
use crate::repeats::{Piece, fold};
use crate::{
    ClipNote, INSTRUMENTS, MAX_BEND, MAX_CYCLES, MAX_SONG_BARS, MIXER_SLOTS, ModuleKind, NodeId,
    Patch, Phrases, PortRef, TEMPO_RANGE, TimeSignature, VIBRATO_RATE,
};

/// Canal des percussions de General MIDI (le dixième).
const DRUM_CHANNEL: u8 = 9;
/// Programmes des batteries du module « Batterie MIDI », dans l'ordre de son
/// réglage `kit`.
const DRUM_PROGRAMS: [u8; 7] = [0, 8, 16, 24, 25, 32, 40];
/// Grilles essayées, en pas par temps : la double croche, puis de quoi
/// écrire des triolets, puis des triples croches et des triolets de doubles.
const GRIDS: [u32; 3] = [4, 12, 24];
/// Écart toléré entre une note et la grille, en temps.
const GRID_TOLERANCE: f64 = 1.0 / 96.0;
/// Plus grand nombre de changements de tempo repris dans le programme.
const MAX_TEMPO_CHANGES: usize = 512;
/// Volume (contrôleur 7) d'un canal que le fichier ne règle pas.
const DEFAULT_VOLUME: f32 = 100.0;
/// Étendue du pitch bend sans réglage, en demi-tons de part et d'autre.
const DEFAULT_BEND_RANGE: f32 = 2.0;
/// Part du son qu'un canal à l'envoi maximal donne à la réverbération.
const REVERB_SEND: f32 = 0.35;
/// De même pour le chorus.
const CHORUS_SEND: f32 = 0.5;
/// Envoi sous lequel un canal ne va pas à la réverbération, ou au chorus.
const SEND_FLOOR: f32 = 0.02;
/// Part de sa vélocité que garde une note jouée avec la pédale douce.
const SOFT_PEDAL: f32 = 0.7;
/// Durée du glissement d'un portamento réglé à fond (contrôleur 5), en
/// secondes ; elle suit le carré du réglage.
const LONGEST_GLIDE: f32 = 2.0;
/// Au-delà, les marqueurs ne sont plus des sections : des repères de
/// montage, pas la forme d'un morceau.
const MAX_MARKERS: usize = 64;
/// Plus grand nombre de sections de la forme d'un morceau importé.
const MAX_SECTIONS: usize = 256;
/// Lettres du nom d'une partie reprises sur son VCA, et largeur de la
/// colonne qui les loge.
const FADER_NAME: usize = 20;
/// Longueur du titre d'une partie gardée dans le nom de ses phrases.
const PHRASE_NAME: usize = 12;
/// Colonne des instruments, à droite des motifs.
const SOUND_COLUMN: f32 = 580.0;
/// Écart entre le module « Phrases » et les motifs, à sa droite.
const PHRASES_COLUMN: f32 = 460.0;
const FADER_COLUMN: f32 = 480.0;
/// Largeur de la colonne des vu-mètres, devant la sortie.
const METER_COLUMN: f32 = 330.0;
/// Écart entre un mixeur et ce qui le suit, à droite et en dessous.
const MIXER_GAP: [f32; 2] = [120.0, 50.0];

/// Ce qui va à une entrée de la sortie : un vu-mètre, et devant lui un
/// mixeur où chaque son a son entrée et son niveau. Passé ce qu'un mixeur
/// reçoit, un autre le relaie devant le même vu-mètre.
pub(crate) struct Bus {
    pub(crate) meter: NodeId,
    pub(crate) label: Option<&'static str>,
    pub(crate) mixers: Vec<NodeId>,
    /// Entrées prises sur le dernier mixeur.
    pub(crate) used: usize,
}

impl Bus {
    /// Branche la sortie `port` de `from` sur la prochaine entrée libre.
    pub(crate) fn plug(
        &mut self,
        patch: &mut Patch,
        from: NodeId,
        port: &str,
    ) -> Result<(), String> {
        let failed = |error: crate::PatchError| error.to_string();
        if self.mixers.is_empty() || self.used == MIXER_SLOTS {
            let mixer = patch.add_node(ModuleKind::Mixer, [0.0, 0.0]);
            patch
                .set_label(mixer, self.label.map(str::to_owned))
                .map_err(failed)?;
            patch
                .connect(PortRef::new(mixer, "out"), PortRef::new(self.meter, "in"))
                .map_err(failed)?;
            self.mixers.push(mixer);
            self.used = 0;
        }
        let mixer = self.mixers[self.mixers.len() - 1];
        self.used += 1;
        let input = format!("in{}", self.used);
        patch
            .connect(PortRef::new(from, port), PortRef::new(mixer, &input))
            .map_err(failed)
    }
}

/// Partie d'un fichier MIDI : les notes qu'un instrument joue sur un canal
/// d'une piste.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiPart {
    /// Nom de la piste ; vide si elle n'en a pas.
    pub name: String,
    /// Canal MIDI, de 0 à 15.
    pub channel: u8,
    /// Instrument choisi sur le canal quand ces notes commencent. Un canal
    /// qui change d'instrument en cours de piste donne une partie par
    /// instrument.
    pub program: u8,
    /// Notes triées par début, en temps depuis le début du morceau. Les
    /// pédales sont déjà comptées : de maintien et sostenuto dans leur
    /// longueur, douce dans leur vélocité.
    pub notes: Vec<ClipNote>,
}

impl MidiPart {
    /// La partie joue des percussions : chaque note en est une.
    pub fn is_drums(&self) -> bool {
        self.channel == DRUM_CHANNEL
    }
}

/// Réglages d'un canal au fil du morceau. Chacun est une suite de points
/// (temps, valeur) triés, le premier au temps 0 : la valeur à la première
/// note du canal. Un seul point : le réglage ne bouge pas.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiMix {
    /// Niveau : volume et expression réunis ; 1 pour un canal que le fichier
    /// ne règle pas.
    pub level: Vec<(f64, f32)>,
    /// Position, de -1 (gauche) à 1 (droite).
    pub pan: Vec<(f64, f32)>,
    /// Pitch bend, en demi-tons.
    pub bend: Vec<(f64, f32)>,
    /// Molette de modulation ou pression du canal, la plus forte des deux,
    /// de 0 à 1.
    pub modulation: Vec<(f64, f32)>,
    /// Vitesse du vibrato qu'elles donnent (contrôleur 76), en par seconde.
    pub vibrato_rate: Vec<(f64, f32)>,
    /// Facteur de son amplitude (contrôleur 77).
    pub vibrato_depth: Vec<(f64, f32)>,
    /// Son retard (contrôleur 78), en secondes.
    pub vibrato_delay: Vec<(f64, f32)>,
    /// Envoi vers la réverbération à la première note, de 0 à 1.
    pub reverb: f32,
    /// De même pour le chorus (contrôleur 93).
    pub chorus: f32,
    /// Notes qui partent d'une autre hauteur (portamento), triées par début.
    pub glides: Vec<MidiGlide>,
}

/// Note qui glisse vers sa hauteur depuis celle d'une autre.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MidiGlide {
    /// Début de la note, en temps depuis le début du morceau.
    pub beat: f32,
    pub note: u8,
    /// Écart au départ, en demi-tons.
    pub from: f32,
    /// Durée du glissement, en secondes.
    pub seconds: f32,
}

impl Default for MidiMix {
    fn default() -> Self {
        Self {
            level: vec![(0.0, 1.0)],
            pan: vec![(0.0, 0.0)],
            bend: vec![(0.0, 0.0)],
            modulation: vec![(0.0, 0.0)],
            vibrato_rate: vec![(0.0, VIBRATO_RATE)],
            vibrato_depth: vec![(0.0, 1.0)],
            vibrato_delay: vec![(0.0, 0.0)],
            reverb: 0.0,
            chorus: 0.0,
            glides: Vec::new(),
        }
    }
}

/// Contenu d'un fichier MIDI.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiSong {
    pub parts: Vec<MidiPart>,
    /// Tempos, triés : le temps où chacun commence, et sa valeur en
    /// battements par minute. Vide : le fichier n'en donne pas.
    pub tempos: Vec<(f64, f32)>,
    /// Réglages des seize canaux.
    pub mixes: Vec<MidiMix>,
    /// Chiffrages de mesure, triés : le temps où chacun commence.
    pub signatures: Vec<(f64, TimeSignature)>,
    /// Marqueurs, triés : le temps où chacun est posé, et son texte.
    pub markers: Vec<(f64, String)>,
}

/// Lecteur d'octets qui ne déborde jamais : hors du fichier, `None`.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(slice)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Nombre de longueur variable : sept bits par octet, au plus quatre.
    fn variable(&mut self) -> Option<u32> {
        let mut value = 0;
        for _ in 0..4 {
            let byte = self.byte()?;
            value = value << 7 | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
}

/// Ce qui arrive à un canal en dehors de ses notes.
#[derive(Copy, Clone, Debug)]
enum Event {
    Program(u8),
    /// Contrôleur et sa valeur.
    Control(u8, u8),
    /// Pression du canal (« aftertouch »).
    Pressure(u8),
    /// Pitch bend, sur quatorze bits : 8192 au repos.
    Bend(u16),
}

/// Note lue, en tics.
#[derive(Copy, Clone, Debug)]
struct RawNote {
    track: usize,
    channel: u8,
    start: u64,
    end: u64,
    note: u8,
    velocity: u8,
    /// Instrument du canal quand la note commence.
    program: u8,
}

/// Tout ce qui est lu des pistes, en tics. Un canal est le même d'une piste
/// à l'autre : ses contrôleurs valent pour toutes ses notes.
#[derive(Default)]
struct Score {
    tempos: Vec<(u64, u32)>,
    /// Chiffrages : numérateur, et puissance de deux du dénominateur.
    signatures: Vec<(u64, u8, u8)>,
    markers: Vec<(u64, String)>,
    /// Événements de chaque canal, dans l'ordre du fichier.
    events: [Vec<(u64, Event)>; 16],
    notes: Vec<RawNote>,
    /// Dernier tic lu.
    end: u64,
}

/// Lit la piste de rang `track`, et rend son nom. Une piste coupée avant sa
/// fin garde ce qui a été lu.
fn read_track(data: &[u8], track: usize, score: &mut Score) -> String {
    let mut reader = Reader { bytes: data, at: 0 };
    // Notes tenues de chaque canal : note, tic de début, vélocité.
    let mut open: [Vec<(u8, u64, u8)>; 16] = Default::default();
    let mut name = String::new();
    let mut tick = 0u64;
    let mut status = 0u8;
    let mut read = || -> Option<()> {
        let release = |open: &mut Vec<(u8, u64, u8)>,
                       notes: &mut Vec<RawNote>,
                       channel: u8,
                       note: u8,
                       tick: u64| {
            if let Some(index) = open.iter().position(|&(held, ..)| held == note) {
                let (note, start, velocity) = open.remove(index);
                notes.push(RawNote {
                    track,
                    channel,
                    start,
                    end: tick.max(start + 1),
                    note,
                    velocity,
                    program: 0,
                });
            }
        };
        loop {
            tick += u64::from(reader.variable()?);
            let mut first = reader.byte()?;
            if first >= 0x80 {
                status = first;
                if status < 0xF0 {
                    first = reader.byte()?;
                }
            }
            match status {
                0xFF => {
                    let kind = reader.byte()?;
                    let length = reader.variable()? as usize;
                    let data = reader.take(length)?;
                    match (kind, data) {
                        (0x03, text) if name.is_empty() => {
                            name = String::from_utf8_lossy(text).trim().to_owned();
                        }
                        (0x06, text) => {
                            let text = String::from_utf8_lossy(text).trim().to_owned();
                            score.markers.push((tick, text));
                        }
                        (0x51, &[a, b, c]) => {
                            score.tempos.push((tick, u32::from_be_bytes([0, a, b, c])));
                        }
                        (0x58, &[count, power, ..]) => {
                            score.signatures.push((tick, count, power));
                        }
                        (0x2F, _) => return Some(()),
                        _ => {}
                    }
                }
                0xF0 | 0xF7 => {
                    let length = reader.variable()? as usize;
                    reader.take(length)?;
                }
                // Messages système à un ou deux octets, rares dans un fichier.
                0xF1 | 0xF3 => {
                    reader.byte()?;
                }
                0xF2 => {
                    reader.take(2)?;
                }
                0xF4..=0xFE => {}
                _ if status < 0x80 => return None,
                _ => {
                    let channel = status & 15;
                    let held = &mut open[usize::from(channel)];
                    let events = &mut score.events[usize::from(channel)];
                    match status & 0xF0 {
                        0x80 => {
                            reader.byte()?;
                            release(held, &mut score.notes, channel, first & 127, tick);
                        }
                        0x90 => {
                            let note = first & 127;
                            let velocity = reader.byte()? & 127;
                            // Une note rejouée finit d'abord.
                            release(held, &mut score.notes, channel, note, tick);
                            if velocity > 0 {
                                held.push((note, tick, velocity));
                            }
                        }
                        0xB0 => {
                            let value = reader.byte()? & 127;
                            events.push((tick, Event::Control(first & 127, value)));
                        }
                        0xC0 => events.push((tick, Event::Program(first & 127))),
                        // Pression du canal : un seul octet.
                        0xD0 => events.push((tick, Event::Pressure(first & 127))),
                        0xE0 => {
                            let high = reader.byte()? & 127;
                            let bend = u16::from(high) << 7 | u16::from(first & 127);
                            events.push((tick, Event::Bend(bend)));
                        }
                        // Pression d'une touche : non reprise.
                        _ => {
                            reader.byte()?;
                        }
                    }
                }
            }
        }
    };
    let _ = read();
    // Les notes restées tenues finissent avec la piste.
    for (channel, held) in open.iter_mut().enumerate() {
        for (note, start, velocity) in std::mem::take(held) {
            score.notes.push(RawNote {
                track,
                channel: channel as u8,
                start,
                end: tick.max(start + 1),
                note,
                velocity,
                program: 0,
            });
        }
    }
    score.end = score.end.max(tick);
    name
}

/// Périodes, en tics, où la pédale du contrôleur `number` est enfoncée.
fn pedal(events: &[(u64, Event)], number: u8, end: u64) -> Vec<(u64, u64)> {
    let mut held = Vec::new();
    let mut down = None;
    for &(tick, event) in events {
        let pressed = match event {
            Event::Control(control, value) if control == number => value >= 64,
            // « Tous les contrôleurs au repos » relâche les pédales.
            Event::Control(121, _) => false,
            _ => continue,
        };
        match (pressed, down) {
            (true, None) => down = Some(tick),
            (false, Some(start)) => {
                held.push((start, tick));
                down = None;
            }
            _ => {}
        }
    }
    if let Some(start) = down {
        held.push((start, end));
    }
    held
}

/// Compte les pédales dans les notes : la douce (contrôleur 67) les joue
/// moins fort ; la sostenuto (66) allonge celles qui sont enfoncées quand
/// elle descend, et la pédale de maintien (64) toutes celles qu'on relâche
/// sous elle, jusqu'à ce qu'elle remonte ou que la même note soit rejouée.
fn pedals(score: &mut Score) {
    for channel in 0..16u8 {
        if channel == DRUM_CHANNEL {
            continue;
        }
        let events = &score.events[usize::from(channel)];
        let soft = pedal(events, 67, u64::MAX);
        let sostenuto = pedal(events, 66, score.end);
        let damper = pedal(events, 64, score.end);
        if soft.is_empty() && sostenuto.is_empty() && damper.is_empty() {
            continue;
        }
        let mut notes: Vec<&mut RawNote> = score
            .notes
            .iter_mut()
            .filter(|note| note.channel == channel)
            .collect();
        notes.sort_by_key(|note| (note.note, note.start));
        for index in 0..notes.len() {
            let mut note = *notes[index];
            let pressed = soft.partition_point(|&(_, up)| up <= note.start);
            if soft
                .get(pressed)
                .is_some_and(|&(down, _)| down <= note.start)
            {
                let softer = (f32::from(note.velocity) * SOFT_PEDAL).round();
                note.velocity = (softer as u8).max(1);
            }
            // La même note rejouée la reprend.
            let again = notes
                .get(index + 1)
                .filter(|next| next.note == note.note && next.start > note.start)
                .map_or(u64::MAX, |next| next.start);
            // Sostenuto : les touches enfoncées à ce moment-là seulement.
            let released = note.end;
            for &(down, up) in &sostenuto {
                if note.start <= down && down < released {
                    note.end = note.end.max(up.min(again));
                }
            }
            let period = damper.partition_point(|&(_, up)| up <= note.end);
            if let Some(&(down, up)) = damper.get(period)
                && down <= note.end
            {
                note.end = note.end.max(up.min(again));
            }
            *notes[index] = note;
        }
    }
}

/// Glissements que le portamento donne aux notes d'un canal : activé par le
/// contrôleur 65, réglé par le 5, chaque note part de la hauteur de la
/// précédente ; le contrôleur 84 nomme celle d'où part la suivante.
fn glides(
    events: &[(u64, Event)],
    notes: &[RawNote],
    channel: u8,
    division: f64,
) -> Vec<MidiGlide> {
    if channel == DRUM_CHANNEL {
        return Vec::new();
    }
    let mut notes: Vec<&RawNote> = notes.iter().filter(|n| n.channel == channel).collect();
    notes.sort_by_key(|note| (note.start, note.note));
    let mut events = events.iter().peekable();
    let (mut on, mut time, mut source) = (false, 0u8, None);
    // Hauteurs frappées ensemble juste avant.
    let mut before: Vec<u8> = Vec::new();
    let mut found = Vec::new();
    for struck in notes.chunk_by(|a, b| a.start == b.start) {
        let start = struck[0].start;
        while let Some(&(_, event)) = events.next_if(|&&(tick, _)| tick <= start) {
            match event {
                Event::Control(65, value) => on = value >= 64,
                Event::Control(5, value) => time = value,
                Event::Control(84, value) => source = Some(value),
                Event::Control(121, _) => on = false,
                _ => {}
            }
        }
        let named = source.take();
        let seconds = LONGEST_GLIDE * (f32::from(time) / 127.0).powi(2);
        for note in struck {
            // La plus proche des notes d'avant.
            let nearest = before
                .iter()
                .min_by_key(|&&pitch| pitch.abs_diff(note.note));
            let Some(from) = named.or(nearest.copied().filter(|_| on)) else {
                continue;
            };
            let from = (f32::from(from) - f32::from(note.note)).clamp(-MAX_BEND, MAX_BEND);
            if from != 0.0 && seconds > 0.0 {
                found.push(MidiGlide {
                    beat: (note.start as f64 / division) as f32,
                    note: note.note,
                    from,
                    seconds,
                });
            }
        }
        before = struck.iter().map(|note| note.note).collect();
    }
    found
}

/// Donne à chaque note l'instrument de son canal quand elle commence. Les
/// percussions gardent la batterie de leur première note.
fn assign_programs(score: &mut Score) {
    for channel in 0..16u8 {
        let changes: Vec<(u64, u8)> = score.events[usize::from(channel)]
            .iter()
            .filter_map(|&(tick, event)| match event {
                Event::Program(program) => Some((tick, program)),
                _ => None,
            })
            .collect();
        let at = |tick: u64| {
            let after = changes.partition_point(|&(change, _)| change <= tick);
            after.checked_sub(1).map_or(0, |index| changes[index].1)
        };
        let notes = || score.notes.iter().filter(|note| note.channel == channel);
        let first = notes().map(|note| note.start).min();
        let kit = first.map_or(0, at);
        for note in score.notes.iter_mut().filter(|n| n.channel == channel) {
            note.program = match channel {
                DRUM_CHANNEL => kit,
                _ => at(note.start),
            };
        }
    }
}

/// Points d'un réglage : celui de la première note au temps 0, puis ses
/// changements, en temps, au centième. Deux valeurs égales qui se suivent
/// n'en font qu'une.
fn settle(points: &[(u64, f32)], initial: f32, first_note: u64, division: f64) -> Vec<(f64, f32)> {
    let mut settled = vec![(0.0, initial)];
    for &(tick, value) in points {
        if tick <= first_note {
            settled[0].1 = value;
            continue;
        }
        let beat = (tick as f64 / division * 100.0).round() / 100.0;
        match settled.last_mut() {
            // Plusieurs valeurs au même instant : la dernière l'emporte.
            Some(last) if last.0 >= beat => last.1 = value,
            _ => settled.push((beat, value)),
        }
    }
    settled.dedup_by(|next, previous| next.1 == previous.1);
    settled
}

/// Réglages d'un canal, d'après ses contrôleurs et son pitch bend ;
/// `first_note` est le tic de sa première note.
fn mix(events: &[(u64, Event)], first_note: u64, division: f64) -> MidiMix {
    let (mut volume, mut expression) = (DEFAULT_VOLUME, 127.0f32);
    let (mut bend, mut range) = (8192.0f32, DEFAULT_BEND_RANGE);
    // Paramètre enregistré choisi : (0, 0) est l'étendue du pitch bend.
    let mut selected = (127u8, 127u8);
    let (mut reverb, mut chorus) = (0.0, 0.0);
    let (mut levels, mut pans, mut bends) = (Vec::new(), Vec::new(), Vec::new());
    let (mut wheel, mut pressure, mut modulations) = (0u8, 0u8, Vec::new());
    let (mut rates, mut depths, mut delays) = (Vec::new(), Vec::new(), Vec::new());
    let round = |value: f32, steps: f32| (value * steps).round() / steps;
    for &(tick, event) in events {
        let (mut level_moved, mut bend_moved, mut modulated) = (false, false, false);
        match event {
            Event::Control(1, value) => (wheel, modulated) = (value, true),
            Event::Pressure(value) => (pressure, modulated) = (value, true),
            // Les réglages du vibrato, neutres à 64 : la vitesse du simple
            // au double, l'amplitude de rien au double, le retard jusqu'à
            // deux secondes.
            Event::Control(76, value) => {
                let rate = VIBRATO_RATE * 2f32.powf((f32::from(value) - 64.0) / 64.0);
                rates.push((tick, round(rate, 10.0)));
            }
            Event::Control(77, value) => depths.push((tick, f32::from(value) / 64.0)),
            Event::Control(78, value) => {
                let delay = f32::from(value.saturating_sub(64)) / 63.0 * 2.0;
                delays.push((tick, round(delay, 100.0)));
            }
            Event::Control(7, value) => (volume, level_moved) = (f32::from(value), true),
            Event::Control(11, value) => (expression, level_moved) = (f32::from(value), true),
            Event::Control(10, value) => {
                let position = ((f32::from(value) - 64.0) / 63.0).clamp(-1.0, 1.0);
                pans.push((tick, round(position, 100.0)));
            }
            Event::Control(91, value) if tick <= first_note => reverb = f32::from(value) / 127.0,
            Event::Control(93, value) if tick <= first_note => chorus = f32::from(value) / 127.0,
            Event::Control(101, value) => selected.0 = value,
            Event::Control(100, value) => selected.1 = value,
            Event::Control(6, value) if selected == (0, 0) => {
                (range, bend_moved) = (f32::from(value) + range.fract(), true);
            }
            Event::Control(38, value) if selected == (0, 0) => {
                (range, bend_moved) = (range.trunc() + f32::from(value.min(99)) / 100.0, true);
            }
            // « Tous les contrôleurs au repos » : l'expression et le pitch
            // bend reviennent, pas le volume ni le panoramique.
            Event::Control(121, _) => {
                (expression, bend, selected) = (127.0, 8192.0, (127, 127));
                (level_moved, bend_moved) = (true, true);
                (wheel, pressure, modulated) = (0, 0, true);
            }
            Event::Bend(value) => (bend, bend_moved) = (f32::from(value), true),
            _ => {}
        }
        if level_moved {
            // Comme General MIDI le recommande : le son suit le carré du
            // volume et celui de l'expression.
            let level = (volume / DEFAULT_VOLUME).powi(2) * (expression / 127.0).powi(2);
            levels.push((tick, round(level, 1000.0)));
        }
        if modulated {
            modulations.push((tick, f32::from(wheel.max(pressure)) / 127.0));
        }
        if bend_moved {
            let semitones = (bend - 8192.0) / 8192.0 * range;
            bends.push((tick, round(semitones.clamp(-24.0, 24.0), 100.0)));
        }
    }
    MidiMix {
        level: settle(&levels, 1.0, first_note, division),
        pan: settle(&pans, 0.0, first_note, division),
        bend: settle(&bends, 0.0, first_note, division),
        modulation: settle(&modulations, 0.0, first_note, division),
        vibrato_rate: settle(&rates, VIBRATO_RATE, first_note, division),
        vibrato_depth: settle(&depths, 1.0, first_note, division),
        vibrato_delay: settle(&delays, 0.0, first_note, division),
        reverb,
        chorus,
        glides: Vec::new(),
    }
}

/// Lit un fichier MIDI standard, de format 0, 1 ou 2.
pub fn read_midi(bytes: &[u8]) -> Result<MidiSong, String> {
    // Un fichier RMID enveloppe le fichier MIDI : il commence plus loin.
    let start = bytes
        .windows(4)
        .take(4096)
        .position(|window| window == b"MThd")
        .ok_or("ce n'est pas un fichier MIDI")?;
    let mut reader = Reader {
        bytes,
        at: start + 4,
    };
    let truncated = "fichier MIDI incomplet";
    let length = reader.u32().ok_or(truncated)? as usize;
    let header = reader.take(length).ok_or(truncated)?;
    let &[_, _, _, _, high, low, ..] = header else {
        return Err(truncated.to_owned());
    };
    let division = u16::from_be_bytes([high, low]);
    if division & 0x8000 != 0 || division == 0 {
        return Err("base de temps en images par seconde, non prise en charge".to_owned());
    }
    let division = f64::from(division);
    let mut score = Score::default();
    let mut names = Vec::new();
    while let (Some(id), Some(length)) = (reader.take(4), reader.u32()) {
        // Une dernière piste coupée : ce qui en reste.
        let rest = &bytes[reader.at..];
        let data = reader.take(length as usize).unwrap_or(rest);
        if id == b"MTrk" {
            let name = read_track(data, names.len(), &mut score);
            names.push(name);
        }
        if reader.at >= bytes.len() {
            break;
        }
    }
    for events in &mut score.events {
        // Tri stable : au même tic, l'ordre du fichier reste.
        events.sort_by_key(|&(tick, _)| tick);
    }
    pedals(&mut score);
    assign_programs(&mut score);

    // Une partie par piste, par canal et par instrument, dans l'ordre des
    // pistes puis de leurs premières notes.
    score
        .notes
        .sort_by_key(|note| (note.track, note.channel, note.start, note.note));
    let mut parts: Vec<MidiPart> = Vec::new();
    // Piste de chaque partie, et nombre d'instruments de son canal.
    let mut tracks: Vec<usize> = Vec::new();
    for note in &score.notes {
        let found = (0..parts.len()).rev().find(|&index| {
            let part = &parts[index];
            (tracks[index], part.channel, part.program) == (note.track, note.channel, note.program)
        });
        let index = found.unwrap_or_else(|| {
            parts.push(MidiPart {
                name: String::new(),
                channel: note.channel,
                program: note.program,
                notes: Vec::new(),
            });
            tracks.push(note.track);
            parts.len() - 1
        });
        parts[index].notes.push(ClipNote {
            start: (note.start as f64 / division) as f32,
            length: ((note.end - note.start) as f64 / division) as f32,
            note: note.note,
            velocity: f32::from(note.velocity) / 127.0,
            controls: [0.0; 3],
        });
    }
    for index in 0..parts.len() {
        let same_track = |other: usize| tracks[other] == tracks[index];
        let same_channel = |other: usize| parts[other].channel == parts[index].channel;
        let all = 0..parts.len();
        // Une piste à plusieurs canaux (format 0) : son nom n'en désigne
        // aucun, chaque partie prendra celui de son instrument.
        let channels = all.clone().filter(|&o| same_track(o) && !same_channel(o));
        let instruments = all.filter(|&o| same_track(o) && same_channel(o)).count();
        let name = &names[tracks[index]];
        let program = usize::from(parts[index].program);
        parts[index].name = match (channels.count(), instruments) {
            (0, 1) => name.clone(),
            // Un canal qui change d'instrument : le nom dit lequel.
            (0, _) if !name.is_empty() && !parts[index].is_drums() => {
                format!(
                    "{name} · {}",
                    INSTRUMENTS.get(program).copied().unwrap_or("")
                )
            }
            _ => String::new(),
        };
        parts[index]
            .notes
            .sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
    }

    let mixes = (0..16u8)
        .map(|channel| {
            let notes = score.notes.iter().filter(|note| note.channel == channel);
            let events = &score.events[usize::from(channel)];
            match notes.map(|note| note.start).min() {
                Some(first) => MidiMix {
                    glides: glides(events, &score.notes, channel, division),
                    ..mix(events, first, division)
                },
                None => MidiMix::default(),
            }
        })
        .collect();

    score.tempos.sort_by_key(|&(tick, _)| tick);
    let mut tempos: Vec<(f64, f32)> = Vec::new();
    for (tick, micros) in score.tempos {
        if micros == 0 {
            continue;
        }
        let change = (
            tick as f64 / division,
            (6e9 / f64::from(micros)).round() as f32 / 100.0,
        );
        match tempos.last_mut() {
            // Deux tempos au même instant : le dernier écrit l'emporte.
            Some(last) if last.0 == change.0 => *last = change,
            Some(last) if last.1 == change.1 => {}
            _ => tempos.push(change),
        }
    }
    score.signatures.sort_by_key(|&(tick, ..)| tick);
    let mut signatures: Vec<(f64, TimeSignature)> = Vec::new();
    for (tick, count, power) in score.signatures {
        let unit = 1u8.checked_shl(u32::from(power)).unwrap_or(0);
        let Some(signature) = TimeSignature::new(count, unit) else {
            continue;
        };
        if signatures.last().is_none_or(|last| last.1 != signature) {
            signatures.push((tick as f64 / division, signature));
        }
    }
    score.markers.sort_by_key(|marker| marker.0);
    let markers = score
        .markers
        .into_iter()
        .filter(|(_, text)| !text.is_empty())
        .map(|(tick, text)| (tick as f64 / division, text))
        .collect();
    Ok(MidiSong {
        parts,
        tempos,
        mixes,
        signatures,
        markers,
    })
}

/// Grille la plus simple où tombent presque toutes les notes ; à défaut, la
/// double croche.
fn grid_for(notes: &[ClipNote]) -> u32 {
    let fits = |grid: u32| {
        let grid = f64::from(grid);
        let off = notes
            .iter()
            .filter(|note| {
                let steps = f64::from(note.start) * grid;
                (steps - steps.round()).abs() / grid > GRID_TOLERANCE
            })
            .count();
        off * 100 <= notes.len()
    };
    GRIDS
        .into_iter()
        .find(|&grid| fits(grid))
        .unwrap_or(GRIDS[0])
}

/// Patch tiré d'un fichier MIDI, et ce que l'import a fait.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiImport {
    pub patch: Patch,
    /// Nombre de parties importées, une par module « Motif ».
    pub parts: usize,
    /// Longueur du morceau importé, en mesures de son chiffrage.
    pub bars: u64,
    /// Le morceau était plus long, ou trop dense : tout n'est pas importé.
    pub truncated: bool,
    /// Le tempo change en cours de morceau : un module « Tempo » le suit.
    pub tempo_changes: bool,
    /// Nombre de sections de la forme donnée au morceau, d'après ses
    /// marqueurs ou sa longueur ; 0 : pas de forme.
    pub sections: usize,
    /// Le chiffrage change en cours de morceau : seul le premier est repris.
    pub signature_changes: bool,
    /// Nombre de passages répétés écrits une fois, dans un module
    /// « Phrases », et appelés par les motifs ; 0 : pas de module.
    pub phrases: usize,
}

/// Morceau de la forme d'un morceau importé, en mesures.
#[derive(Clone, Debug)]
struct Section {
    /// Nom tiré d'un marqueur ; `None` : un morceau découpé pour sa longueur.
    base: Option<String>,
    start: u64,
    bars: u64,
}

/// Partie à écrire : ses notes, leur grille, et le chiffrage du morceau.
struct Writer<'a> {
    part: &'a MidiPart,
    grid: u32,
    signature: TimeSignature,
    /// Variations à écrire sur ses notes.
    marks: Marks<'a>,
}

impl Writer<'_> {
    /// Notes de la partie dans `section`, comptées depuis son début, les
    /// variations de chacune et la façon de les écrire ; `None` si un motif
    /// ne peut pas en tenir autant.
    fn written(&self, section: &Section) -> Option<(Vec<ClipNote>, Vec<String>, WriteOptions)> {
        let bar = self.signature.bar();
        let (from, to) = (
            section.start as f64 * bar,
            (section.start + section.bars) as f64 * bar,
        );
        let notes = &self.part.notes;
        // Un début à un cheveu avant la barre de mesure est dans la mesure.
        let first = notes.partition_point(|note| f64::from(note.start) < from - GRID_TOLERANCE);
        let last = notes.partition_point(|note| f64::from(note.start) < to - GRID_TOLERANCE);
        if last - first > MAX_NOTES {
            return None;
        }
        let shifted: Vec<ClipNote> = notes[first..last]
            .iter()
            .map(|note| ClipNote {
                start: (f64::from(note.start) - from).max(0.0) as f32,
                ..*note
            })
            .collect();
        // Sur la grille où elles s'écrivent : la forme d'une note couvre ce
        // que son texte fait sonner.
        let grid = f64::from(self.grid);
        let step = |beat: f32| (f64::from(beat) * grid).round() / grid;
        let marks = shifted
            .iter()
            .zip(&notes[first..last])
            .map(|(note, original)| {
                let begin = step(note.start);
                let end = step(note.start + note.length).max(begin + 1.0 / grid);
                self.marks.of(from + begin, from + end, original)
            })
            .collect();
        let options = WriteOptions {
            steps_per_beat: self.grid,
            bars: Some(section.bars),
            loose_chords: true,
            numbers: self.part.is_drums(),
            lines: true,
            signature: self.signature,
        };
        Some((shifted, marks, options))
    }

    /// Texte de Motif de la partie dans `section` : vide si elle s'y tait,
    /// `None` si un motif ne peut pas tenir autant de notes.
    fn text(&self, section: &Section) -> Option<String> {
        let (notes, marks, options) = self.written(section)?;
        let text = write_marked(&notes, &marks, options);
        if text == "~" {
            return Some(String::new());
        }
        parse_pattern(&text, 0).is_ok().then_some(text)
    }

    /// Les mêmes notes mesure par mesure : pour chaque couche du texte, le
    /// texte de chacune de ses mesures.
    fn measures(&self, section: &Section) -> Vec<Vec<String>> {
        let written = self.written(section);
        written.map_or_else(Vec::new, |(notes, marks, options)| {
            write_measures(&notes, &marks, options)
        })
    }
}

/// Début du nom des phrases d'une partie, d'après son titre.
fn phrase_base(title: &str) -> String {
    let name: String = section_name(title).chars().take(PHRASE_NAME).collect();
    match name.trim_end_matches('_') {
        "" => "phrase".to_owned(),
        name => name.to_owned(),
    }
}

/// Les deux motifs jouent les mêmes notes, au millionième de temps.
fn same_notes(a: &Pattern, b: &Pattern) -> bool {
    let rounded = |value: f64| (value * 1e6).round() as i64;
    let notes = |pattern: &Pattern| {
        let notes = pattern.notes.iter();
        let mut notes: Vec<(i64, u8, i64, i64)> = notes
            .map(|n| {
                let velocity = rounded(f64::from(n.velocity));
                (rounded(n.start), n.note, rounded(n.length), velocity)
            })
            .collect();
        notes.sort_unstable();
        notes
    };
    a.cycles == b.cycles && notes(a) == notes(b)
}

/// Écrit une fois les passages qui reviennent dans le morceau : ils
/// deviennent des phrases, que les textes de `blocks` (par section, puis par
/// partie) appellent là où ils étaient. Renvoie le texte du module
/// « Phrases » et le nombre de phrases ; rien ne change si rien ne revient.
/// `titles` : le titre de chaque partie, qui nomme ses phrases.
fn share_phrases(
    writers: &[Writer],
    sections: &[Section],
    blocks: &mut [Vec<String>],
    titles: &[String],
) -> (String, usize) {
    // Les voix : chaque couche de chaque partie, section après section.
    let mut owners: Vec<(usize, usize)> = Vec::new();
    let mut voices: Vec<Vec<String>> = Vec::new();
    for (part, writer) in writers.iter().enumerate() {
        for (index, section) in sections.iter().enumerate() {
            if blocks[index][part].is_empty() {
                continue;
            }
            for layer in writer.measures(section) {
                owners.push((index, part));
                voices.push(layer);
            }
        }
    }
    let folded = fold(&voices);
    if folded.phrases.is_empty() {
        return (String::new(), 0);
    }
    let calls = |pieces: &[Piece]| -> Vec<usize> {
        let pieces = pieces.iter().rev();
        pieces
            .filter_map(|piece| match piece {
                Piece::Call(rank) => Some(*rank),
                Piece::Bar(_) => None,
            })
            .collect()
    };
    // Chaque phrase porte le nom de la première partie qui l'appelle, dans
    // l'ordre où le morceau les fait entendre.
    let mut names: Vec<String> = vec![String::new(); folded.phrases.len()];
    let mut order: Vec<usize> = Vec::new();
    let mut counts: std::collections::HashMap<String, usize> = Default::default();
    for (voice, pieces) in folded.voices.iter().enumerate() {
        let base = phrase_base(&titles[owners[voice].1]);
        let mut stack = calls(pieces);
        while let Some(rank) = stack.pop() {
            if !names[rank].is_empty() {
                continue;
            }
            let count = counts.entry(base.clone()).or_default();
            *count += 1;
            names[rank] = format!("{base}_{count}");
            order.push(rank);
            stack.extend(calls(&folded.phrases[rank]));
        }
    }
    let layer = |pieces: &[Piece]| {
        let pieces = pieces.iter();
        let measures = pieces.map(|piece| match piece {
            Piece::Bar(text) => text.clone(),
            Piece::Call(rank) => format!("${}", names[*rank]),
        });
        write_layer(measures.collect(), true)
    };
    let module = |kept: &[bool]| {
        let kept = order.iter().filter(|&&rank| kept[rank]);
        let phrases =
            kept.map(|&rank| format!("{}:\n{}", names[rank], layer(&folded.phrases[rank])));
        phrases.collect::<Vec<_>>().join("\n")
    };
    let phrases = Phrases::from_texts([module(&vec![true; names.len()]).as_str()]);
    // Chaque texte est relu : il n'est remplacé que s'il joue les mêmes
    // notes qu'avant.
    let mut used = vec![false; names.len()];
    let mut voice = 0;
    while voice < voices.len() {
        let (index, part) = owners[voice];
        let until = (voice..voices.len())
            .find(|&next| owners[next] != (index, part))
            .unwrap_or(voices.len());
        let layers: Vec<String> = folded.voices[voice..until]
            .iter()
            .map(|pieces| layer(pieces))
            .collect();
        let text = layers.join(",\n");
        let before = parse_pattern(&blocks[index][part], 0);
        let after = unfold_phrase(
            &text,
            false,
            before.as_ref().map_or(4.0, |p| p.bar),
            crate::Key::default(),
            &phrases,
        );
        if let (Ok(before), Ok(after)) = (before, after)
            && same_notes(&before, &after)
        {
            blocks[index][part] = text;
            let mut stack: Vec<usize> = folded.voices[voice..until]
                .iter()
                .flat_map(|pieces| calls(pieces))
                .collect();
            while let Some(rank) = stack.pop() {
                if !std::mem::replace(&mut used[rank], true) {
                    stack.extend(calls(&folded.phrases[rank]));
                }
            }
        }
        voice = until;
    }
    let count = used.iter().filter(|used| **used).count();
    (module(&used), count)
}

/// Garde d'un marqueur ce qui fait un nom de section : lettres, chiffres,
/// `_` et `'`.
fn section_name(marker: &str) -> String {
    let mut name = String::new();
    for c in marker.chars() {
        if c.is_alphanumeric() || c == '\'' {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
        if name.chars().count() == 24 {
            break;
        }
    }
    name.trim_end_matches('_').to_owned()
}

/// Sections que les marqueurs dessinent dans un morceau de `bars` mesures
/// de `bar` temps : chacune va de son marqueur au suivant, ramenés à la
/// barre de mesure la plus proche. Sans marqueur, tout le morceau.
fn marker_sections(markers: &[(f64, String)], bar: f64, bars: u64) -> Vec<Section> {
    let mut cuts: Vec<(u64, String)> = Vec::new();
    for (beat, text) in markers {
        let at = (beat / bar).round() as u64;
        let name = section_name(text);
        // Deux marqueurs sur la même mesure : le premier la nomme.
        if at < bars && !name.is_empty() && cuts.last().is_none_or(|last| last.0 < at) {
            cuts.push((at, name));
        }
    }
    if cuts.is_empty() || cuts.len() > MAX_MARKERS {
        return vec![Section {
            base: None,
            start: 0,
            bars,
        }];
    }
    let mut sections = Vec::new();
    if cuts[0].0 > 0 {
        sections.push(Section {
            base: Some("début".to_owned()),
            start: 0,
            bars: cuts[0].0,
        });
    }
    for (index, (start, name)) in cuts.iter().enumerate() {
        let end = cuts.get(index + 1).map_or(bars, |next| next.0);
        sections.push(Section {
            base: Some(name.clone()),
            start: *start,
            bars: end - start,
        });
    }
    sections
}

/// Nombre de notes tenues à chaque barre de mesure du morceau : une note
/// coupée là par une section s'arrêterait trop tôt.
fn crossings(parts: &[MidiPart], bar: f64, bars: u64) -> Vec<u32> {
    let mut held = vec![0i64; bars as usize + 2];
    for note in parts.iter().flat_map(|part| &part.notes) {
        let (start, end) = (f64::from(note.start), f64::from(note.start + note.length));
        // Barres strictement entre le début et la fin de la note.
        let first = ((start + GRID_TOLERANCE) / bar).floor() as usize + 1;
        let last = ((end - GRID_TOLERANCE) / bar).ceil() as usize;
        if first < last && first <= bars as usize {
            held[first] += 1;
            held[last.min(bars as usize + 1)] -= 1;
        }
    }
    let mut count = 0;
    held.iter()
        .map(|change| {
            count += change;
            count.max(0) as u32
        })
        .collect()
}

/// Découpe `section` jusqu'à ce que chaque morceau tienne dans un motif de
/// chaque partie, et range les morceaux dans `out` avec leurs textes. Une
/// section se coupe vers son milieu, sur la barre de mesure que le moins de
/// notes enjambent. Renvoie `false` si des notes ont dû être laissées.
fn fit(
    section: Section,
    writers: &[Writer],
    held: &[u32],
    out: &mut Vec<(Section, Vec<String>)>,
) -> bool {
    let texts: Vec<Option<String>> = match section.bars <= MAX_CYCLES {
        true => writers.iter().map(|writer| writer.text(&section)).collect(),
        false => Vec::new(),
    };
    let whole = !texts.is_empty() && texts.iter().all(Option::is_some);
    if whole || section.bars == 1 {
        // Une seule mesure qui déborde encore : la partie s'y tait.
        let texts = texts.into_iter().map(Option::unwrap_or_default).collect();
        out.push((section, texts));
        return whole;
    }
    let middle = section.start + section.bars / 2;
    let reach = section.bars / 4;
    let cut = (middle - reach..=middle + reach)
        .filter(|&bar| bar > section.start && bar < section.start + section.bars)
        .min_by_key(|&bar| (held[bar as usize], bar.abs_diff(middle)))
        .unwrap_or(middle);
    let (first, second) = (
        Section {
            base: section.base.clone(),
            start: section.start,
            bars: cut - section.start,
        },
        Section {
            base: section.base,
            start: cut,
            bars: section.start + section.bars - cut,
        },
    );
    let first = fit(first, writers, held, out);
    fit(second, writers, held, out) && first
}

/// Nomme les sections : celles d'un marqueur gardent son nom, numéroté s'il
/// revient ; les autres s'appellent `partie1`, `partie2`…
fn name_sections(sections: &[Section]) -> Vec<String> {
    let mut taken: HashSet<String> = HashSet::new();
    let mut unnamed = 0;
    sections
        .iter()
        .map(|section| {
            let mut name = match &section.base {
                Some(base) => base.clone(),
                None => {
                    unnamed += 1;
                    format!("partie{unnamed}")
                }
            };
            let base = name.clone();
            let mut rank = 1;
            while !taken.insert(name.clone()) {
                rank += 1;
                name = format!("{base}_{rank}");
            }
            name
        })
        .collect()
}

/// Programme du module « Tempo » : chaque tempo tenu jusqu'au suivant, en
/// temps, sur `beats` temps en tout.
fn tempo_program(tempos: &[(f64, f32)], beats: f64) -> String {
    let (low, high) = TEMPO_RANGE;
    let mut segments = Vec::new();
    for (index, &(start, bpm)) in tempos.iter().enumerate() {
        let end = tempos
            .get(index + 1)
            .map_or(beats, |next| next.0)
            .min(beats);
        // Au centième de temps, sans dérive : les bornes sont arrondies.
        let length = ((end * 100.0).round() - (start * 100.0).round()) / 100.0;
        if length > 0.0 {
            let bpm = (bpm.clamp(low, high) * 100.0).round() / 100.0;
            segments.push(format!("{bpm}@{length}t"));
        }
    }
    lines(&segments)
}

/// Quatre segments par ligne : une mesure se lit d'un coup d'œil.
fn lines(segments: &[String]) -> String {
    segments
        .chunks(4)
        .map(|line| line.join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Ce qu'un canal partage entre ses parties.
#[derive(Clone, Default)]
struct Strip {
    built: bool,
    /// Panoramique par où sortent les parties du canal, quand il ne bouge
    /// pas.
    pan: Option<NodeId>,
    /// Où envoyer le son pour la réverbération et pour le chorus.
    sends: Vec<NodeId>,
}

/// Effet que les canaux partagent : un envoi à la mesure de leur contrôleur,
/// puis l'effet seul.
struct Shared {
    kind: ModuleKind,
    label: &'static str,
    /// Gain de l'envoi commun.
    gain: f32,
    /// Envoi demandé par un canal.
    amount: fn(&MidiMix) -> f32,
}

const SHARED: [Shared; 2] = [
    Shared {
        kind: ModuleKind::Reverb,
        label: "Envoi réverbération",
        gain: REVERB_SEND,
        amount: |mix| mix.reverb,
    },
    Shared {
        kind: ModuleKind::Chorus,
        label: "Envoi chorus",
        gain: CHORUS_SEND,
        amount: |mix| mix.chorus,
    },
];

/// Traduit un fichier MIDI en patch : pour chaque partie, un « Motif » qui
/// joue un « Instrument » (ou une « Batterie MIDI » pour le canal 10), puis
/// un « VCA » à son nom, pour doser la partie à la main, tous vers une même
/// « Sortie », qu'un « Vu-mètre » précède sur chaque entrée câblée. Les
/// motifs ont tous la longueur du morceau, pour boucler ensemble ; un
/// morceau à marqueurs, ou trop long pour un seul motif, est découpé en
/// sections, et sa forme les enchaîne. Les passages qui reviennent, dans
/// une partie ou d'une partie à l'autre, sont écrits une fois dans un
/// module « Phrases » que les motifs appellent.
pub fn patch_from_midi(bytes: &[u8]) -> Result<MidiImport, String> {
    let song = read_midi(bytes)?;
    let signature = song
        .signatures
        .first()
        .map_or_else(TimeSignature::default, |s| s.1);
    let bar = signature.bar();
    let end = song
        .parts
        .iter()
        .flat_map(|part| &part.notes)
        .map(|note| f64::from(note.start + note.length))
        .fold(0.0, f64::max);
    if end <= 0.0 {
        return Err("le fichier ne contient aucune note".to_owned());
    }
    let whole = ((end - 1e-3) / bar).floor() as u64 + 1;
    let bars = whole.min(MAX_SONG_BARS);
    let mut truncated = bars < whole;

    // Les sections : celles des marqueurs, recoupées tant qu'un motif ne
    // peut pas les tenir.
    let writers: Vec<Writer> = song
        .parts
        .iter()
        .map(|part| Writer {
            part,
            grid: grid_for(&part.notes),
            signature,
            marks: Marks {
                mix: &song.mixes[usize::from(part.channel)],
                tempos: &song.tempos,
                drums: part.is_drums(),
            },
        })
        .collect();
    let held = crossings(&song.parts, bar, bars);
    let mut fitted = Vec::new();
    for section in marker_sections(&song.markers, bar, bars) {
        truncated |= !fit(section, &writers, &held, &mut fitted);
    }
    if fitted.len() > MAX_SECTIONS {
        fitted.truncate(MAX_SECTIONS);
        truncated = true;
    }
    let bars = fitted.iter().map(|(section, _)| section.bars).sum::<u64>();
    let (sections, mut blocks): (Vec<Section>, Vec<Vec<String>>) = fitted.into_iter().unzip();
    let names = name_sections(&sections);
    let title = |part: &MidiPart| -> String {
        let instrument = INSTRUMENTS.get(usize::from(part.program)).copied();
        match (part.name.as_str(), part.is_drums()) {
            ("", true) => "Batterie".to_owned(),
            ("", false) => instrument.unwrap_or("Piste").to_owned(),
            (name, _) => name.chars().take(40).collect(),
        }
    };
    let titles: Vec<String> = song.parts.iter().map(title).collect();
    let (phrases, phrase_count) = share_phrases(&writers, &sections, &mut blocks, &titles);
    // Un seul morceau sans nom : pas de forme, le motif s'écrit d'un trait.
    let plain = sections.len() == 1 && sections[0].base.is_none();
    let texts: Vec<String> = (0..song.parts.len())
        .map(|part| {
            if plain {
                return blocks[0][part].clone();
            }
            let written = names.iter().zip(&blocks);
            written
                .filter(|(_, block)| !block[part].is_empty())
                .map(|(name, block)| format!("{name}:\n{}", block[part]))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect();

    const ROW: f32 = 330.0;
    let mut patch = Patch::new();
    patch.set_time_signature(signature);
    let failed = |error: crate::PatchError| error.to_string();
    let played: Vec<(&MidiPart, &String)> = song
        .parts
        .iter()
        .zip(&texts)
        .filter(|(_, text)| !text.is_empty())
        .collect();
    if played.is_empty() {
        return Err("le fichier ne contient aucune note lisible".to_owned());
    }
    if !plain {
        let form: Vec<String> = names
            .iter()
            .zip(&sections)
            .map(|(name, section)| format!("{name}@{}", section.bars))
            .collect();
        patch
            .set_form(form.join(" "))
            .map_err(|error| error.to_string())?;
    }

    // Les passages qui reviennent, écrits une fois : à gauche des motifs.
    if phrase_count > 0 {
        let module = patch.add_node(ModuleKind::Phrases, [-PHRASES_COLUMN, 0.0]);
        patch.set_program(module, phrases).map_err(failed)?;
        patch
            .set_program_size(module, Some([300.0, 148.0]))
            .map_err(failed)?;
    }

    let beats = bars as f64 * bar;
    // Plusieurs instruments ensemble : chacun moins fort.
    let level = (1.0 / (played.len() as f32).sqrt()).clamp(0.3, 1.0);
    // Ce que les canaux joués demandent : des panoramiques, une
    // réverbération, un chorus.
    let mixes: Vec<&MidiMix> = played
        .iter()
        .map(|(part, _)| &song.mixes[usize::from(part.channel)])
        .collect();
    let moves = |points: &[(f64, f32)]| points.len() > 1;
    let panned = |mix: &MidiMix| mix.pan[0].1 != 0.0 || moves(&mix.pan);
    let effects: Vec<&Shared> = SHARED
        .iter()
        .filter(|effect| mixes.iter().any(|mix| (effect.amount)(mix) > SEND_FLOOR))
        .collect();
    let stereo = !effects.is_empty() || mixes.iter().any(|mix| panned(mix));
    let mut x = SOUND_COLUMN;
    let mut column = |wanted: bool, width: f32| {
        let at = x;
        if wanted {
            x += width;
        }
        at
    };
    let sound_x = column(true, 440.0);
    let fader_x = column(true, FADER_COLUMN);
    let pan_x = column(mixes.iter().any(|mix| panned(mix)), 330.0);
    // Un envoi presque entier va droit à l'effet commun.
    let partial = |amount: f32| amount > SEND_FLOOR && amount < 0.9;
    let send_x: Vec<f32> = effects
        .iter()
        .map(|effect| {
            let wanted = mixes.iter().any(|mix| partial((effect.amount)(mix)));
            column(wanted, 280.0)
        })
        .collect();
    let common_x = column(!effects.is_empty(), 370.0);
    let effect_x = column(!effects.is_empty(), 380.0);
    // Les mixeurs, les vu-mètres et la sortie viennent ensuite : leur place
    // dépend de ce que les mixeurs reçoivent, elle se règle à la fin.
    let mixer_x = x;

    let middle = (played.len() - 1) as f32 * ROW / 2.0;
    let output = patch.add_node(ModuleKind::Output, [mixer_x, middle]);
    // Un vu-mètre à chaque entrée câblée de la sortie, et devant lui un
    // mixeur : tout ce qui va à la sortie les traverse, le mixeur dose
    // chaque son et le vu-mètre montre leur somme.
    let mut bus = |port: &str, meter: Option<&str>, mixer| -> Result<Bus, String> {
        let node = patch.add_node(ModuleKind::Meter, [mixer_x, middle]);
        patch
            .set_label(node, meter.map(str::to_owned))
            .map_err(failed)?;
        patch
            .connect(PortRef::new(node, "out"), PortRef::new(output, port))
            .map_err(failed)?;
        Ok(Bus {
            meter: node,
            label: mixer,
            mixers: Vec::new(),
            used: 0,
        })
    };
    // Les deux canaux dès qu'une partie est placée ; sinon l'entrée gauche
    // seule, qui alimente les deux.
    let (mut left, mut right) = if stereo {
        let left = bus("in", Some("Gauche"), Some("Mixeur gauche"))?;
        let right = bus("right", Some("Droite"), Some("Mixeur droit"))?;
        (left, Some(right))
    } else {
        (bus("in", None, None)?, None)
    };
    let mut to_output = |patch: &mut Patch, from: NodeId, port: &str| -> Result<(), String> {
        left.plug(patch, from, "out")?;
        if let Some(right) = &mut right {
            right.plug(patch, from, port)?;
        }
        Ok(())
    };
    // La réverbération et le chorus communs : un envoi, puis l'effet seul.
    let mut common = Vec::new();
    for (row, effect) in effects.iter().enumerate() {
        let y = middle + (row + 1) as f32 * ROW;
        let send = patch.add_node(ModuleKind::Vca, [common_x, y]);
        patch.set_param(send, "gain", effect.gain).map_err(failed)?;
        patch
            .set_label(send, Some(effect.label.to_owned()))
            .map_err(failed)?;
        let node = patch.add_node(effect.kind, [effect_x, y]);
        patch.set_param(node, "mix", 1.0).map_err(failed)?;
        patch
            .connect(PortRef::new(send, "out"), PortRef::new(node, "in"))
            .map_err(failed)?;
        to_output(&mut patch, node, "right")?;
        common.push(send);
    }

    let mut strips = vec![Strip::default(); 16];
    for (row, (part, text)) in played.iter().enumerate() {
        let y = row as f32 * ROW;
        let mix = mixes[row];
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, y]);
        patch
            .set_program(pattern, (*text).clone())
            .map_err(failed)?;
        // Un champ court : le texte y défile.
        patch
            .set_program_size(pattern, Some([300.0, 64.0]))
            .map_err(failed)?;
        let sound = if part.is_drums() {
            let drums = patch.add_node(ModuleKind::DrumKit, [sound_x, y]);
            let kit = DRUM_PROGRAMS.iter().position(|&p| p == part.program);
            patch
                .set_param(drums, "kit", kit.unwrap_or(0) as f32)
                .map_err(failed)?;
            drums
        } else {
            let instrument = patch.add_node(ModuleKind::Instrument, [sound_x, y]);
            patch
                .set_param(instrument, "program", f32::from(part.program))
                .map_err(failed)?;
            instrument
        };
        // Un niveau qui bouge : l'instrument garde le plus fort, les notes
        // baissent le leur d'après « Volume ».
        let gain = match moves(&mix.level) {
            true => Marks::loudest(mix),
            false => mix.level[0].1,
        };
        patch
            .set_param(sound, "level", (level * gain).clamp(0.0, 2.0))
            .map_err(failed)?;
        // Un pitch bend qui ne bouge pas accorde l'instrument.
        if !part.is_drums() && !moves(&mix.bend) && mix.bend[0].1 != 0.0 {
            patch
                .set_param(sound, "tune", mix.bend[0].1)
                .map_err(failed)?;
        }
        let name = title(part);
        patch
            .set_label(pattern, Some(name.clone()))
            .map_err(failed)?;
        for port in ["pitch", "gate", "velocity"] {
            patch
                .connect(PortRef::new(pattern, port), PortRef::new(sound, port))
                .map_err(failed)?;
        }

        // Le niveau de la partie, à la main. Le « Volume » des notes y
        // arrive aussi. Tout ce qui suit part d'ici, la réverbération
        // comprise.
        let fader = patch.add_node(ModuleKind::Vca, [fader_x, y]);
        let short: String = name.chars().take(FADER_NAME).collect();
        patch
            .set_label(fader, Some(short.clone()))
            .map_err(failed)?;
        patch
            .connect(PortRef::new(sound, "out"), PortRef::new(fader, "in"))
            .map_err(failed)?;
        if moves(&mix.level) {
            patch
                .connect(PortRef::new(pattern, "volume"), PortRef::new(fader, "cv"))
                .map_err(failed)?;
        }

        // Les réglages du canal, posés à sa première partie.
        let strip = &mut strips[usize::from(part.channel)];
        if !strip.built {
            strip.built = true;
            if panned(mix) && !moves(&mix.pan) {
                let pan = patch.add_node(ModuleKind::Pan, [pan_x, y]);
                // À son nom, que reprend l'entrée du mixeur où il arrive.
                patch.set_label(pan, Some(short.clone())).map_err(failed)?;
                patch.set_param(pan, "pan", mix.pan[0].1).map_err(failed)?;
                to_output(&mut patch, pan, "right")?;
                strip.pan = Some(pan);
            }
            for ((effect, &send), &x) in effects.iter().zip(&common).zip(&send_x) {
                let amount = (effect.amount)(mix);
                if partial(amount) {
                    // Un envoi à part, à la mesure du contrôleur.
                    let own = patch.add_node(ModuleKind::Vca, [x, y]);
                    patch.set_param(own, "gain", amount).map_err(failed)?;
                    patch
                        .connect(PortRef::new(own, "out"), PortRef::new(send, "in"))
                        .map_err(failed)?;
                    strip.sends.push(own);
                } else if amount > SEND_FLOOR {
                    strip.sends.push(send);
                }
            }
        }
        let strip = strips[usize::from(part.channel)].clone();
        // Un panoramique qui bouge suit les notes : chaque partie a le sien.
        let pan = if moves(&mix.pan) {
            let pan = patch.add_node(ModuleKind::Pan, [pan_x, y]);
            patch.set_label(pan, Some(short.clone())).map_err(failed)?;
            patch
                .connect(PortRef::new(pattern, "pan"), PortRef::new(pan, "pan"))
                .map_err(failed)?;
            to_output(&mut patch, pan, "right")?;
            Some(pan)
        } else {
            strip.pan
        };
        match pan {
            Some(pan) => patch
                .connect(PortRef::new(fader, "out"), PortRef::new(pan, "in"))
                .map_err(failed)?,
            None => to_output(&mut patch, fader, "out")?,
        }
        for send in strip.sends {
            patch
                .connect(PortRef::new(fader, "out"), PortRef::new(send, "in"))
                .map_err(failed)?;
        }
    }

    // Les mixeurs l'un sous l'autre, autour du milieu ; chacun prend la
    // place de ses entrées. Puis les vu-mètres, à la hauteur du premier
    // mixeur de leur canal, et la sortie.
    let buses: Vec<&Bus> = std::iter::once(&left).chain(&right).collect();
    let mixers = buses.iter().flat_map(|bus| &bus.mixers);
    let sizes: Vec<[f32; 2]> = mixers
        .map(|&mixer| patch.mixer_size(mixer).unwrap_or([0.0; 2]))
        .collect();
    let tall = |size: &[f32; 2]| (size[1] + MIXER_GAP[1]).max(ROW);
    let total: f32 = sizes.iter().map(tall).sum();
    let widest = sizes.iter().map(|size| size[0]).fold(0.0, f32::max);
    let meter_x = mixer_x + widest + MIXER_GAP[0];
    let mut y = middle - (total - ROW) / 2.0;
    let mut sizes = sizes.iter();
    for bus in &buses {
        let _ = patch.set_position(bus.meter, [meter_x, y]);
        for (&mixer, size) in bus.mixers.iter().zip(&mut sizes) {
            let _ = patch.set_position(mixer, [mixer_x, y]);
            y += tall(size);
        }
    }
    let _ = patch.set_position(output, [meter_x + METER_COLUMN, middle]);

    let mut tempos: Vec<(f64, f32)> = song
        .tempos
        .iter()
        .copied()
        .filter(|&(start, _)| start < beats)
        .take(MAX_TEMPO_CHANGES)
        .collect();
    // Avant le premier tempo écrit, celui d'un fichier MIDI : 120.
    if tempos.first().is_none_or(|first| first.0 > 0.0) {
        tempos.insert(0, (0.0, 120.0));
    }
    let (low, high) = TEMPO_RANGE;
    let first = tempos[0].1.clamp(low, high);
    patch.set_tempo(first);
    let tempo_changes = tempos.len() > 1;
    if tempo_changes {
        let tempo = patch.add_node(ModuleKind::Tempo, [0.0, -ROW]);
        patch.set_param(tempo, "bpm", first).map_err(failed)?;
        patch
            .set_program(tempo, tempo_program(&tempos, beats))
            .map_err(failed)?;
        patch
            .set_program_size(tempo, Some([300.0, 64.0]))
            .map_err(failed)?;
    }
    Ok(MidiImport {
        patch,
        parts: played.len(),
        bars,
        truncated,
        tempo_changes,
        sections: if plain { 0 } else { sections.len() },
        signature_changes: song.signatures.len() > 1,
        phrases: phrase_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Node;

    /// Nombre de longueur variable.
    fn variable(mut value: u32) -> Vec<u8> {
        let mut bytes = vec![(value & 0x7F) as u8];
        while value > 0x7F {
            value >>= 7;
            bytes.insert(0, (value & 0x7F) as u8 | 0x80);
        }
        bytes
    }

    /// Piste faite d'événements (tic absolu, octets), triés ici.
    fn track(mut events: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
        events.sort_by_key(|event| event.0);
        let mut data = Vec::new();
        let mut at = 0;
        for (tick, bytes) in events {
            data.extend(variable(tick - at));
            data.extend(bytes);
            at = tick;
        }
        data.extend([0, 0xFF, 0x2F, 0]);
        let mut chunk = b"MTrk".to_vec();
        chunk.extend((data.len() as u32).to_be_bytes());
        chunk.extend(data);
        chunk
    }

    /// Fichier de format 1 à 480 tics par temps.
    fn file(tracks: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = b"MThd".to_vec();
        bytes.extend(6u32.to_be_bytes());
        bytes.extend(1u16.to_be_bytes());
        bytes.extend((tracks.len() as u16).to_be_bytes());
        bytes.extend(480u16.to_be_bytes());
        for track in tracks {
            bytes.extend(track);
        }
        bytes
    }

    /// Note du canal `channel`, du temps `start` pendant `length` temps.
    fn note(channel: u8, start: f64, length: f64, note: u8, velocity: u8) -> [(u32, Vec<u8>); 2] {
        let tick = |beats: f64| (beats * 480.0).round() as u32;
        [
            (tick(start), vec![0x90 | channel, note, velocity]),
            (tick(start + length), vec![0x80 | channel, note, 0]),
        ]
    }

    fn name(text: &str) -> (u32, Vec<u8>) {
        let mut bytes = vec![0xFF, 0x03];
        bytes.extend(variable(text.len() as u32));
        bytes.extend(text.bytes());
        (0, bytes)
    }

    fn tempo(beats: f64, bpm: f64) -> (u32, Vec<u8>) {
        let micros = (60_000_000.0 / bpm).round() as u32;
        let mut bytes = vec![0xFF, 0x51, 3];
        bytes.extend(&micros.to_be_bytes()[1..]);
        ((beats * 480.0) as u32, bytes)
    }

    /// Un petit morceau : un piano électrique, une batterie, deux tempos.
    fn song() -> Vec<u8> {
        let conductor = track(vec![tempo(0.0, 100.0), tempo(4.0, 150.0)]);
        let mut piano = vec![name("Clavier"), (0, vec![0xC0, 4])];
        piano.extend(note(0, 0.0, 1.0, 60, 127));
        piano.extend(note(0, 0.0, 1.0, 64, 100));
        piano.extend(note(0, 6.0, 4.0, 67, 64));
        let mut drums = vec![(0, vec![0xC9, 25])];
        for beat in 0..8 {
            drums.extend(note(9, f64::from(beat), 0.25, 36 + 6 * (beat % 2), 127));
        }
        file(&[conductor, track(piano), track(drums)])
    }

    #[test]
    fn a_file_is_read_into_parts_and_tempos() {
        let song = read_midi(&song()).unwrap();
        assert_eq!(song.tempos, [(0.0, 100.0), (4.0, 150.0)]);
        let [piano, drums] = &song.parts[..] else {
            panic!("deux parties : {:?}", song.parts.len());
        };
        assert_eq!(
            (piano.name.as_str(), piano.channel, piano.program),
            ("Clavier", 0, 4)
        );
        assert!(!piano.is_drums() && drums.is_drums());
        assert_eq!(drums.program, 25);
        let read: Vec<_> = piano
            .notes
            .iter()
            .map(|n| (n.start, n.length, n.note))
            .collect();
        assert_eq!(read, [(0.0, 1.0, 60), (0.0, 1.0, 64), (6.0, 4.0, 67)]);
        assert_eq!(piano.notes[0].velocity, 1.0);
        assert_eq!(drums.notes.len(), 8);
    }

    #[test]
    fn running_status_and_notes_ended_by_a_silent_strike_are_read() {
        // Deux notes sans répéter l'octet d'état, finies par une vélocité 0.
        let data = [
            0, 0x90, 60, 100, // do
            0x83, 0x60, 60, 0, // 480 tics plus tard : fin du do
            0, 62, 100, // ré
            0x83, 0x60, 62, 0, // fin du ré
        ];
        let mut chunk = b"MTrk".to_vec();
        chunk.extend((data.len() as u32).to_be_bytes());
        chunk.extend(data);
        let song = read_midi(&file(&[chunk])).unwrap();
        let notes: Vec<_> = song.parts[0]
            .notes
            .iter()
            .map(|n| (n.start, n.length, n.note))
            .collect();
        assert_eq!(notes, [(0.0, 1.0, 60), (1.0, 1.0, 62)]);
    }

    #[test]
    fn what_is_not_a_midi_file_is_refused_and_a_cut_one_keeps_its_start() {
        assert!(read_midi(b"RIFF....WAVE").is_err());
        assert!(read_midi(b"MThd").is_err());
        assert!(patch_from_midi(&file(&[track(vec![name("Vide")])])).is_err());
        // Coupé au milieu de la dernière piste : les notes lues restent.
        let whole = song();
        let cut = &whole[..whole.len() - 20];
        let song = read_midi(cut).unwrap();
        assert_eq!(song.parts.len(), 2);
        assert!((1..8).contains(&song.parts[1].notes.len()));
        // Des octets quelconques ne font jamais paniquer.
        for seed in 0..200u32 {
            let mut noise = whole.clone();
            for (index, byte) in noise.iter_mut().enumerate().skip(14) {
                let hash = (index as u32 ^ seed).wrapping_mul(2_654_435_761) >> 13;
                if hash % 7 == 0 {
                    *byte = hash as u8;
                }
            }
            let _ = patch_from_midi(&noise);
        }
    }

    fn kinds(patch: &Patch, kind: ModuleKind) -> Vec<&Node> {
        patch.nodes().iter().filter(|n| n.kind == kind).collect()
    }

    #[test]
    fn a_song_becomes_patterns_instruments_and_a_tempo_program() {
        let import = patch_from_midi(&song()).unwrap();
        assert_eq!((import.parts, import.bars), (2, 3));
        assert!(import.tempo_changes && !import.truncated);
        let patch = &import.patch;
        let patterns = kinds(patch, ModuleKind::Pattern);
        assert_eq!(patterns.len(), 2);
        assert_eq!(patterns[0].label.as_deref(), Some("Clavier"));
        assert_eq!(patterns[1].label.as_deref(), Some("Batterie"));
        // L'accord prend la vélocité la plus forte ; la note longue dure deux
        // fois son pas, jusque dans la mesure suivante.
        assert_eq!(
            patterns[0].program(),
            "<\n[[c4,e4] ~@3]\n[~ g4:d2:v0.5]\n~\n>"
        );
        // La batterie en numéros, sur la même longueur.
        let bar = "[36 ~@3 42 ~@3 36 ~@3 42 ~@3]";
        assert_eq!(patterns[1].program(), format!("<\n{bar}!2\n~\n>"));
        assert_eq!(patterns[1].pattern().notes.len(), 8);
        for pattern in &patterns {
            assert_eq!(pattern.pattern().cycles, 3);
        }
        let instrument = kinds(patch, ModuleKind::Instrument)[0];
        assert_eq!(instrument.param("program"), Some(4.0));
        // La batterie TR-808 est la cinquième du module.
        assert_eq!(kinds(patch, ModuleKind::DrumKit)[0].param("kit"), Some(4.0));
        // Par partie : trois câbles du motif, un vers le VCA, un vers le
        // mixeur ; puis du mixeur au vu-mètre, et du vu-mètre à la sortie.
        assert_eq!(patch.cables().len(), 12);
        assert_eq!(patch.tempo(), 100.0);
        let tempo = kinds(patch, ModuleKind::Tempo)[0];
        assert_eq!(tempo.program(), "100@4t 150@8t");
        assert_eq!(tempo.param("bpm"), Some(100.0));
        // Le patch s'écrit et se relit.
        assert_eq!(&Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn triplets_keep_their_place_and_a_single_tempo_needs_no_module() {
        let mut flute = vec![(0, vec![0xC0, 73])];
        for third in 0..3 {
            flute.extend(note(0, f64::from(third) / 3.0, 1.0 / 3.0, 72, 127));
        }
        let import =
            patch_from_midi(&file(&[track(vec![tempo(0.0, 90.0)]), track(flute)])).unwrap();
        assert!(!import.tempo_changes);
        assert_eq!(import.patch.tempo(), 90.0);
        assert!(kinds(&import.patch, ModuleKind::Tempo).is_empty());
        let pattern = kinds(&import.patch, ModuleKind::Pattern)[0];
        assert_eq!(pattern.program(), "[c5 c5 c5 ~@9]");
        assert_eq!(pattern.label.as_deref(), Some(INSTRUMENTS[73]));
    }

    #[test]
    fn a_very_long_song_is_split_into_sections_and_keeps_every_note() {
        // Trois cents mesures de croches : plus que ce que tient un motif.
        let mut bass = Vec::new();
        for eighth in 0..300 * 8 {
            bass.extend(note(
                1,
                f64::from(eighth) / 2.0,
                0.5,
                36 + (eighth % 5) as u8,
                90,
            ));
        }
        let import = patch_from_midi(&file(&[track(bass)])).unwrap();
        assert!(!import.truncated);
        assert_eq!((import.bars, import.sections), (300, 2));
        let patch = &import.patch;
        assert_eq!(patch.form_text(), "partie1@150 partie2@150");
        let node = kinds(patch, ModuleKind::Pattern)[0];
        assert!(
            node.program().starts_with("partie1:\n"),
            "{}",
            node.program()
        );
        assert!(node.program().contains("\npartie2:\n"));
        // Déroulé sur la forme, le motif joue tout le morceau.
        let pattern = node.pattern_in(&patch.form());
        assert_eq!(pattern.cycles, 300);
        assert_eq!(pattern.notes.len(), 300 * 8);
        let last = pattern.notes.last().unwrap();
        assert_eq!((last.start, last.note), (1199.5, 36 + 4));
        assert_eq!(&Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn a_dense_song_is_split_where_the_fewest_notes_are_held() {
        // Vingt mesures de triples croches : plus de notes qu'un motif n'en
        // tient. Une note longue enjambe le milieu ; la coupe l'évite.
        let mut lead = Vec::new();
        for step in 0..20 * 32 * 8 {
            let start = f64::from(step) / 64.0;
            if (start / 4.0).fract() < 0.999 {
                lead.extend(note(0, start, 1.0 / 64.0, 60 + (step % 12) as u8, 80));
            }
        }
        lead.extend(note(1, 38.0, 4.0, 40, 100));
        let import = patch_from_midi(&file(&[track(lead)])).unwrap();
        assert!(import.sections >= 2, "{}", import.sections);
        let form = import.patch.form();
        assert_eq!(form.bars(), 20);
        // La barre de la mesure 11 (temps 40) est tenue par la note longue.
        assert!(form.parts.iter().all(|part| part.start != 10));
        let long = kinds(&import.patch, ModuleKind::Pattern)[1].pattern_in(&form);
        assert_eq!(long.notes.len(), 1);
        assert_eq!(long.notes[0].length, 4.0);
    }

    fn control(channel: u8, beats: f64, number: u8, value: u8) -> (u32, Vec<u8>) {
        (
            (beats * 480.0).round() as u32,
            vec![0xB0 | channel, number, value],
        )
    }

    fn bend(channel: u8, beats: f64, value: u16) -> (u32, Vec<u8>) {
        let bytes = vec![0xE0 | channel, (value & 127) as u8, (value >> 7) as u8];
        ((beats * 480.0).round() as u32, bytes)
    }

    fn meta(beats: f64, kind: u8, data: &[u8]) -> (u32, Vec<u8>) {
        let mut bytes = vec![0xFF, kind];
        bytes.extend(variable(data.len() as u32));
        bytes.extend(data);
        ((beats * 480.0).round() as u32, bytes)
    }

    /// Câbles de `patch`, par les noms de leurs prises.
    fn wired(patch: &Patch, from: &Node, to: &Node) -> Vec<(String, String)> {
        let cables = patch.cables().iter();
        cables
            .filter(|cable| cable.from.node == from.id && cable.to.node == to.id)
            .map(|cable| (cable.from.port.clone(), cable.to.port.clone()))
            .collect()
    }

    /// Le VCA par où sort une partie : le seul module que son instrument
    /// alimente.
    fn fader<'a>(patch: &'a Patch, sound: &Node) -> &'a Node {
        let fed: Vec<&Node> = kinds(patch, ModuleKind::Vca)
            .into_iter()
            .filter(|vca| wired(patch, sound, vca) == [("out".to_owned(), "in".to_owned())])
            .collect();
        let cables = patch.cables().iter();
        assert_eq!(cables.filter(|c| c.from.node == sound.id).count(), 1);
        assert_eq!(fed.len(), 1);
        fed[0]
    }

    /// Les vu-mètres devant la sortie, celui de gauche d'abord, et ce qui
    /// les relie à elle.
    fn meters(patch: &Patch) -> Vec<&Node> {
        let output = kinds(patch, ModuleKind::Output)[0];
        let meters = kinds(patch, ModuleKind::Meter);
        let ports = ["in", "right"];
        assert!((1..=2).contains(&meters.len()));
        for (meter, port) in meters.iter().zip(ports) {
            assert_eq!(
                wired(patch, meter, output),
                [("out".to_owned(), port.to_owned())]
            );
        }
        // Rien d'autre n'arrive à la sortie.
        let cables = patch.cables().iter();
        assert_eq!(
            cables.filter(|c| c.to.node == output.id).count(),
            meters.len()
        );
        meters
    }

    /// Le mixeur devant chaque vu-mètre : rien d'autre n'y arrive.
    fn mixers(patch: &Patch) -> Vec<&Node> {
        let before = |meter: &&Node| {
            let cables = patch.cables().iter();
            let fed: Vec<_> = cables.filter(|c| c.to.node == meter.id).collect();
            assert_eq!(fed.len(), 1);
            let mixer = patch.node(fed[0].from.node).unwrap();
            assert_eq!(mixer.kind, ModuleKind::Mixer);
            assert_eq!(
                wired(patch, mixer, meter),
                [("out".to_owned(), "in".to_owned())]
            );
            mixer
        };
        meters(patch).iter().map(before).collect()
    }

    #[test]
    fn a_mixer_and_a_meter_stand_before_each_cabled_input_of_the_output() {
        // Sans placement ni réverbération : l'entrée gauche seule, un seul
        // vu-mètre, sans nom.
        let import = patch_from_midi(&file(&[track(note(0, 0.0, 4.0, 60, 100).to_vec())])).unwrap();
        let mono = meters(&import.patch);
        assert_eq!(mono.len(), 1);
        assert_eq!(mono[0].label, None);
        // La partie arrive sur la première entrée du mixeur, par son VCA.
        let patch = &import.patch;
        let mixer = mixers(patch)[0];
        assert_eq!(mixer.label, None);
        let fader = kinds(patch, ModuleKind::Vca)[0];
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(wired(patch, fader, mixer), [pair("out", "in1")]);
        assert_eq!(patch.mixer_input_name(mixer.id, 0), fader.label);
        // Une partie placée : les deux entrées, un vu-mètre chacune.
        let mut placed = vec![control(0, 0.0, 10, 0)];
        placed.extend(note(0, 0.0, 4.0, 60, 100));
        let import = patch_from_midi(&file(&[track(placed)])).unwrap();
        let patch = &import.patch;
        let stereo = meters(patch);
        let labels: Vec<_> = stereo.iter().map(|m| m.label.as_deref()).collect();
        assert_eq!(labels, [Some("Gauche"), Some("Droite")]);
        // Chaque canal a son mixeur, où le panoramique arrive sous le nom
        // de la partie.
        let pan = kinds(patch, ModuleKind::Pan)[0];
        let mixed = mixers(patch);
        let labels: Vec<_> = mixed.iter().map(|m| m.label.as_deref()).collect();
        assert_eq!(labels, [Some("Mixeur gauche"), Some("Mixeur droit")]);
        assert_eq!(wired(patch, pan, mixed[0]), [pair("out", "in1")]);
        assert_eq!(wired(patch, pan, mixed[1]), [pair("right", "in1")]);
        assert_eq!(pan.label, kinds(patch, ModuleKind::Vca)[0].label);
        assert!(pan.label.is_some());
        // Les mixeurs sont l'un sous l'autre, devant leurs vu-mètres.
        assert!(mixed[0].position[1] < mixed[1].position[1]);
        for (mixer, meter) in mixed.iter().zip(&stereo) {
            assert!(mixer.position[0] < meter.position[0]);
            assert_eq!(mixer.position[1], meter.position[1]);
        }
        assert_eq!(&Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn every_part_goes_out_through_a_vca_of_its_own() {
        let mut lead = vec![(0, vec![0xFF, 0x03, 4, b'L', b'e', b'a', b'd'])];
        lead.extend(note(0, 0.0, 4.0, 60, 100));
        let mut long = vec![(0, {
            let mut name = vec![0xFF, 0x03, 30];
            name.extend([b'x'; 30]);
            name
        })];
        long.extend(note(9, 0.0, 1.0, 36, 100));
        let import = patch_from_midi(&file(&[track(lead), track(long)])).unwrap();
        let patch = &import.patch;
        let mixer = mixers(patch)[0];
        let piano = fader(patch, kinds(patch, ModuleKind::Instrument)[0]);
        let drums = fader(patch, kinds(patch, ModuleKind::DrumKit)[0]);
        // À plein niveau, au nom de la partie, raccourci s'il est long.
        assert_eq!(piano.param("gain"), Some(1.0));
        assert_eq!(piano.label.as_deref(), Some("Lead"));
        assert_eq!(
            drums.label.as_deref(),
            Some("x".repeat(FADER_NAME).as_str())
        );
        assert_eq!(kinds(patch, ModuleKind::Vca).len(), 2);
        // Chacune a son entrée sur le mixeur, à son nom, et son niveau.
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(wired(patch, piano, mixer), [pair("out", "in1")]);
        assert_eq!(wired(patch, drums, mixer), [pair("out", "in2")]);
        assert_eq!(patch.mixer_input_name(mixer.id, 0).as_deref(), Some("Lead"));
        let face = patch.mixer_face(mixer.id).unwrap();
        assert_eq!((face.knobs, face.jacks), (2, 3));
    }

    #[test]
    fn a_mixer_that_is_full_hands_over_to_another() {
        // Plus de parties qu'un mixeur n'a d'entrées : seize canaux, trois
        // instruments chacun.
        let mut tracks = Vec::new();
        for channel in 0..16u8 {
            let mut events = Vec::new();
            for (rank, program) in [0u8, 24, 40].into_iter().enumerate() {
                let start = rank as f64 * 4.0;
                let change = vec![0xC0 | channel, program + channel];
                events.push(((start * 480.0) as u32, change));
                events.extend(note(channel, start, 2.0, 60, 100));
            }
            events.sort_by_key(|(tick, _)| *tick);
            tracks.push(track(events));
        }
        let import = patch_from_midi(&file(&tracks)).unwrap();
        let patch = &import.patch;
        let faders = kinds(patch, ModuleKind::Vca).len();
        assert!(faders > MIXER_SLOTS, "{faders} parties");
        // Tous devant le même vu-mètre, et chaque partie sur une entrée.
        let meter = meters(patch)[0];
        let mixers = kinds(patch, ModuleKind::Mixer);
        assert_eq!(mixers.len(), faders.div_ceil(MIXER_SLOTS));
        let mut inputs = 0;
        for mixer in &mixers {
            assert_eq!(wired(patch, mixer, meter).len(), 1);
            let cables = patch.cables().iter();
            inputs += cables.filter(|c| c.to.node == mixer.id).count();
        }
        assert_eq!(inputs, faders);
        // L'un sous l'autre, sans se recouvrir.
        assert!(mixers[1].position[1] - mixers[0].position[1] > 600.0);
        assert_eq!(&Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn volume_expression_and_pan_set_the_level_and_place_of_a_channel() {
        let mut strings = vec![
            control(0, 0.0, 7, 50),
            control(0, 0.0, 11, 127),
            control(0, 0.0, 10, 127),
        ];
        strings.extend(note(0, 0.0, 4.0, 60, 100));
        let mut flute = vec![(0, vec![0xC1, 73])];
        flute.extend(note(1, 0.0, 4.0, 72, 100));
        let song = read_midi(&file(&[track(strings.clone()), track(flute.clone())])).unwrap();
        assert_eq!(song.mixes[0].level, [(0.0, 0.25)]);
        assert_eq!(song.mixes[0].pan, [(0.0, 1.0)]);
        assert_eq!(song.mixes[1], MidiMix::default());

        let import = patch_from_midi(&file(&[track(strings), track(flute)])).unwrap();
        let patch = &import.patch;
        let instruments = kinds(patch, ModuleKind::Instrument);
        // Deux parties : chacune à 1/√2, et le volume 50 au quart de cela.
        let base = 1.0 / 2f32.sqrt();
        assert!((instruments[0].param("level").unwrap() - base * 0.25).abs() < 1e-3);
        assert!((instruments[1].param("level").unwrap() - base).abs() < 1e-3);
        assert!(kinds(patch, ModuleKind::Curve).is_empty());
        // Le canal placé sort par un panoramique, tout à droite ; l'autre va
        // aux deux canaux de la sortie, par leurs mixeurs.
        let pan = kinds(patch, ModuleKind::Pan)[0];
        assert_eq!(pan.param("pan"), Some(1.0));
        let [left, right] = mixers(patch)[..] else {
            panic!("deux mixeurs");
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let faders = [0, 1].map(|index| fader(patch, instruments[index]));
        assert_eq!(wired(patch, faders[0], pan), [pair("out", "in")]);
        assert_eq!(wired(patch, pan, left), [pair("out", "in1")]);
        assert_eq!(wired(patch, pan, right), [pair("right", "in1")]);
        for mixer in [left, right] {
            assert_eq!(wired(patch, faders[1], mixer), [pair("out", "in2")]);
        }
        assert_eq!(&Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    /// Texte du motif de la première partie, et la façon dont ses sorties
    /// sont branchées sur `kind`.
    fn marked(events: Vec<(u32, Vec<u8>)>) -> (MidiImport, String) {
        let import = patch_from_midi(&file(&[track(events)])).unwrap();
        let text = kinds(&import.patch, ModuleKind::Pattern)[0]
            .program()
            .to_owned();
        (import, text)
    }

    #[test]
    fn a_moving_controller_is_written_on_the_notes_it_moves() {
        // L'expression descend d'un coup au temps 4 ; le pitch bend monte
        // d'un ton entier (étendue par défaut) au milieu de la première
        // note ; le panoramique passe à droite à la troisième.
        let mut events = vec![control(0, 0.0, 11, 127), control(0, 4.0, 11, 64)];
        events.push(bend(0, 1.0, 16383));
        events.push(bend(0, 2.0, 8192));
        events.extend([control(0, 0.0, 10, 64), control(0, 4.0, 10, 127)]);
        events.extend(note(0, 0.0, 2.0, 60, 127));
        events.extend(note(0, 2.0, 2.0, 62, 127));
        events.extend(note(0, 4.0, 4.0, 64, 127));
        let (import, text) = marked(events);
        assert_eq!(text, "<\n[c4:b(0 2) d4]\ne4:vol0.25:pan1\n>");
        let patch = &import.patch;
        assert!(kinds(patch, ModuleKind::Curve).is_empty());
        // Le niveau de l'instrument est le plus fort ; « Volume » le baisse
        // sur le VCA de la partie, « Panoramique » y place les notes.
        let pattern = kinds(patch, ModuleKind::Pattern)[0];
        let instrument = kinds(patch, ModuleKind::Instrument)[0];
        assert_eq!(instrument.param("level"), Some(1.0));
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        let fader = fader(patch, instrument);
        assert_eq!(wired(patch, pattern, fader), [pair("volume", "cv")]);
        let pan = kinds(patch, ModuleKind::Pan)[0];
        assert_eq!(wired(patch, pattern, pan), [pair("pan", "pan")]);
        // Et le motif joue ce qui est écrit.
        let played = pattern.pattern();
        let expression = played.notes[0].expression.as_ref().expect("une variation");
        let bend = expression.bend.as_ref().expect("un bend");
        assert_eq!([bend.at(0.5), bend.at(1.5)], [0.0, 2.0]);
        assert_eq!(&Patch::from_json(&patch.to_json()).unwrap(), patch);
    }

    #[test]
    fn the_wheel_and_the_pressure_give_a_vibrato() {
        let mut events = vec![control(0, 0.0, 1, 127)];
        // La pression du canal, sur la seconde note, à mi-course, avec ses
        // réglages de vitesse et de retard.
        events.push(control(0, 4.0, 1, 0));
        events.push((4 * 480, vec![0xD0, 64]));
        events.extend([control(0, 4.0, 76, 127), control(0, 4.0, 78, 127)]);
        events.extend(note(0, 0.0, 4.0, 60, 127));
        events.extend(note(0, 4.0, 4.0, 62, 127));
        let (_, text) = marked(events);
        assert_eq!(text, "<\nc4:vib0.5\nd4:vib(0.25,10.9,2)\n>");
    }

    #[test]
    fn a_wobbling_pitch_bend_is_written_as_a_vibrato() {
        // Au tempo de 120 : 6 oscillations par seconde de 0,5 demi-ton, à
        // partir d'une demi-seconde, pendant quatre temps.
        let mut events = Vec::new();
        for step in 0..150 {
            let seconds = 0.5 + f64::from(step) * 0.01;
            let phase = (seconds - 0.5) * 6.0 * std::f64::consts::TAU;
            let value = 8192.0 + 2048.0 * phase.sin();
            events.push(bend(0, seconds * 2.0, value.round() as u16));
        }
        events.push(bend(0, 4.0, 8192));
        events.extend(note(0, 0.0, 4.0, 60, 127));
        let (_, text) = marked(events);
        assert_eq!(text, "c4:vib(0.5,6,0.5)");
    }

    #[test]
    fn a_bend_that_never_moves_tunes_the_instrument() {
        let mut events = vec![bend(0, 0.0, 12288)];
        events.extend(note(0, 0.0, 4.0, 60, 127));
        let (import, text) = marked(events);
        assert_eq!(text, "c4");
        let instrument = kinds(&import.patch, ModuleKind::Instrument)[0];
        assert_eq!(instrument.param("tune"), Some(1.0));
    }

    #[test]
    fn the_sustain_pedal_holds_the_notes_released_under_it() {
        let mut piano = vec![control(0, 0.5, 64, 127), control(0, 4.0, 64, 0)];
        // Relâchée sous la pédale : tenue jusqu'à ce qu'elle remonte.
        piano.extend(note(0, 0.0, 1.0, 60, 100));
        // Rejouée sous la pédale : la première s'arrête à la seconde.
        piano.extend(note(0, 1.0, 0.5, 64, 100));
        piano.extend(note(0, 2.0, 0.5, 64, 100));
        // Après la pédale : sa longueur.
        piano.extend(note(0, 5.0, 1.0, 67, 100));
        let song = read_midi(&file(&[track(piano)])).unwrap();
        let notes: Vec<_> = song.parts[0]
            .notes
            .iter()
            .map(|n| (n.start, n.length, n.note))
            .collect();
        assert_eq!(
            notes,
            [
                (0.0, 4.0, 60),
                (1.0, 1.0, 64),
                (2.0, 2.0, 64),
                (5.0, 1.0, 67)
            ]
        );
    }

    #[test]
    fn a_channel_that_changes_instrument_gives_a_part_for_each() {
        let mut winds = vec![name("Bois"), (0, vec![0xC0, 73])];
        winds.extend(note(0, 0.0, 2.0, 72, 100));
        winds.push((4 * 480, vec![0xC0, 71]));
        winds.extend(note(0, 4.0, 2.0, 60, 100));
        winds.push((8 * 480, vec![0xC0, 73]));
        winds.extend(note(0, 8.0, 2.0, 74, 100));
        let import = patch_from_midi(&file(&[track(winds)])).unwrap();
        assert_eq!(import.parts, 2);
        let patch = &import.patch;
        let patterns = kinds(patch, ModuleKind::Pattern);
        let flute = format!("Bois · {}", INSTRUMENTS[73]);
        let clarinet = format!("Bois · {}", INSTRUMENTS[71]);
        assert_eq!(patterns[0].label.as_deref(), Some(flute.as_str()));
        assert_eq!(patterns[1].label.as_deref(), Some(clarinet.as_str()));
        assert_eq!(patterns[0].pattern().notes.len(), 2);
        assert_eq!(patterns[1].pattern().notes.len(), 1);
        let programs: Vec<_> = kinds(patch, ModuleKind::Instrument)
            .iter()
            .map(|node| node.param("program"))
            .collect();
        assert_eq!(programs, [Some(73.0), Some(71.0)]);
    }

    #[test]
    fn the_time_signature_of_the_file_becomes_that_of_the_song() {
        // Une valse : 3/4, puis un passage en 4/4 qui n'est pas repris.
        let conductor = track(vec![
            meta(0.0, 0x58, &[3, 2, 24, 8]),
            meta(12.0, 0x58, &[4, 2, 24, 8]),
        ]);
        let mut waltz = Vec::new();
        for beat in 0..12 {
            waltz.extend(note(0, f64::from(beat), 1.0, 60 + (beat % 3) as u8, 127));
        }
        let import = patch_from_midi(&file(&[conductor, track(waltz)])).unwrap();
        assert!(import.signature_changes);
        let patch = &import.patch;
        assert_eq!(patch.time_signature().to_string(), "3/4");
        assert_eq!(import.bars, 4);
        let node = kinds(patch, ModuleKind::Pattern)[0];
        assert_eq!(node.program(), "<\n[c4 c#4 d4]!4\n>");
        // Dans le morceau, la mesure du motif dure trois temps.
        let pattern = node.pattern_in(&patch.form());
        assert_eq!(pattern.length(), 12.0);
        let starts: Vec<f64> = pattern.notes.iter().map(|n| n.start).collect();
        assert_eq!(starts[..4], [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(pattern.notes[3].note, 60);
        // Du 6/8 : six croches par mesure de trois temps.
        let conductor = track(vec![meta(0.0, 0x58, &[6, 3, 36, 8])]);
        let mut jig = Vec::new();
        for eighth in 0..12 {
            jig.extend(note(0, f64::from(eighth) / 2.0, 0.5, 60, 100));
        }
        let import = patch_from_midi(&file(&[conductor, track(jig)])).unwrap();
        assert_eq!(import.patch.time_signature().to_string(), "6/8");
        assert_eq!(import.bars, 2);
    }

    #[test]
    fn markers_become_the_sections_of_the_song() {
        let conductor = track(vec![
            meta(4.0, 0x06, b"Verse 1"),
            meta(12.0, 0x06, b"Chorus!"),
            meta(20.0, 0x06, b"Verse 1"),
        ]);
        let mut lead = Vec::new();
        for bar in [0, 1, 2, 3, 4, 5] {
            lead.extend(note(0, f64::from(bar) * 4.0, 1.0, 60 + bar as u8, 127));
        }
        let mut bass = Vec::new();
        bass.extend(note(1, 12.0, 4.0, 36, 127));
        let import = patch_from_midi(&file(&[conductor, track(lead), track(bass)])).unwrap();
        assert_eq!((import.bars, import.sections), (6, 4));
        let patch = &import.patch;
        assert_eq!(patch.form_text(), "début@1 Verse_1@2 Chorus@2 Verse_1_2@1");
        let patterns = kinds(patch, ModuleKind::Pattern);
        assert_eq!(
            patterns[0].program(),
            "début:\n[c4 ~@3]\nVerse_1:\n<\n[c#4 ~@3]\n[d4 ~@3]\n>\n\
             Chorus:\n<\n[d#4 ~@3]\n[e4 ~@3]\n>\nVerse_1_2:\n[f4 ~@3]"
        );
        // La basse ne joue qu'au refrain : elle n'écrit que lui.
        assert_eq!(patterns[1].program(), "Chorus:\n<\nc2\n~\n>");
        let form = patch.form();
        assert_eq!(patterns[0].pattern_in(&form).notes.len(), 6);
        let bass = patterns[1].pattern_in(&form);
        assert_eq!((bass.notes.len(), bass.notes[0].start), (1, 12.0));
    }

    #[test]
    fn passages_that_come_back_are_written_once_as_phrases() {
        // Quatre mesures jouées trois fois, une mesure à part après chacune ;
        // une seconde piste les double, plus tard.
        let riff = [
            60u8, 64, 67, 72, 71, 67, 64, 62, 60, 65, 69, 72, 67, 65, 64, 62,
        ];
        let passage = |channel: u8, start: f64| {
            let riff = riff.iter().enumerate();
            riff.flat_map(move |(step, &pitch)| note(channel, start + step as f64, 1.0, pitch, 127))
        };
        let mut theme = vec![name("Thème")];
        for (pass, start) in [0.0, 20.0, 40.0].into_iter().enumerate() {
            theme.extend(passage(0, start));
            theme.extend(note(0, start + 16.0, 4.0, 48 + pass as u8, 127));
        }
        let mut second = vec![name("Doublure")];
        second.extend(passage(1, 40.0));
        let import = patch_from_midi(&file(&[track(theme), track(second)])).unwrap();
        assert_eq!(import.phrases, 1);
        let patch = &import.patch;
        // La phrase porte le nom de la première partie qui la joue.
        let phrases = kinds(patch, ModuleKind::Phrases);
        assert_eq!(
            phrases[0].program(),
            "Thème_1:\n<\n[c4 e4 g4 c5]\n[b4 g4 e4 d4]\n[c4 f4 a4 c5]\n[g4 f4 e4 d4]\n>"
        );
        let patterns = kinds(patch, ModuleKind::Pattern);
        assert_eq!(
            patterns[0].program(),
            "<\n$Thème_1\nc3\n$Thème_1\nc#3\n$Thème_1\nd3\n>"
        );
        assert_eq!(patterns[1].program(), "<\n~@10\n$Thème_1\n~\n>");
        // Les motifs jouent toujours toutes les notes, à leur place.
        let form = patch.form();
        let played = patterns[0].pattern_in(&form);
        assert_eq!((played.cycles, played.notes.len()), (15, 51));
        let at = |beats: f64| {
            let mut notes = played.notes.iter();
            notes.find(|n| (n.start - beats).abs() < 1e-6).unwrap().note
        };
        assert_eq!((at(20.0), at(35.0), at(36.0), at(55.0)), (60, 62, 49, 62));
        let doubled = patterns[1].pattern_in(&form);
        assert_eq!(doubled.notes.len(), 16);
        assert!((doubled.notes[0].start - 40.0).abs() < 1e-6);
        // Rien ne revient : pas de module « Phrases ».
        let import = patch_from_midi(&song()).unwrap();
        assert_eq!(import.phrases, 0);
        assert!(kinds(&import.patch, ModuleKind::Phrases).is_empty());
    }

    #[test]
    fn the_reverb_send_of_a_channel_feeds_a_shared_reverb() {
        let mut wet = vec![control(0, 0.0, 91, 127)];
        wet.extend(note(0, 0.0, 4.0, 60, 100));
        let mut half = vec![control(1, 0.0, 91, 64)];
        half.extend(note(1, 0.0, 4.0, 64, 100));
        let mut dry = Vec::new();
        dry.extend(note(2, 0.0, 4.0, 67, 100));
        let import = patch_from_midi(&file(&[track(wet), track(half), track(dry)])).unwrap();
        let patch = &import.patch;
        let reverb = kinds(patch, ModuleKind::Reverb)[0];
        assert_eq!(reverb.param("mix"), Some(1.0));
        let instruments = kinds(patch, ModuleKind::Instrument);
        let faders = [0, 1, 2].map(|index| fader(patch, instruments[index]));
        let vcas = kinds(patch, ModuleKind::Vca);
        let sends: Vec<_> = vcas
            .into_iter()
            .filter(|vca| faders.iter().all(|fader| fader.id != vca.id))
            .collect();
        let [shared, own] = &sends[..] else {
            panic!("deux envois : {}", sends.len());
        };
        assert_eq!(shared.param("gain"), Some(REVERB_SEND));
        assert!((own.param("gain").unwrap() - 64.0 / 127.0).abs() < 1e-3);
        // L'envoi part d'après le VCA de la partie : le baisser baisse aussi
        // sa réverbération.
        assert_eq!(wired(patch, faders[0], shared).len(), 1);
        assert_eq!(wired(patch, faders[1], own).len(), 1);
        assert_eq!(wired(patch, own, shared).len(), 1);
        assert!(wired(patch, faders[2], shared).is_empty());
        // La réverbération est stéréo : les instruments vont aux deux canaux.
        let [left, right] = mixers(patch)[..] else {
            panic!("deux mixeurs");
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(wired(patch, reverb, left), [pair("out", "in1")]);
        assert_eq!(wired(patch, reverb, right), [pair("right", "in1")]);
        for mixer in [left, right] {
            assert_eq!(wired(patch, faders[2], mixer).len(), 1);
        }
    }

    #[test]
    fn the_soft_pedal_lowers_the_notes_struck_under_it() {
        let mut piano = vec![control(0, 2.0, 67, 127), control(0, 4.0, 67, 0)];
        for start in [0.0, 2.0, 4.0] {
            piano.extend(note(0, start, 1.0, 60, 100));
        }
        let song = read_midi(&file(&[track(piano)])).unwrap();
        let velocities: Vec<_> = song.parts[0]
            .notes
            .iter()
            .map(|n| (n.velocity * 127.0).round())
            .collect();
        assert_eq!(velocities, [100.0, 70.0, 100.0]);
    }

    #[test]
    fn the_sostenuto_pedal_holds_only_the_keys_down_when_pressed() {
        let mut piano = vec![control(0, 0.5, 66, 127), control(0, 4.0, 66, 0)];
        piano.extend(note(0, 0.0, 1.0, 60, 100));
        // Jouée pédale déjà enfoncée : elle n'est pas tenue.
        piano.extend(note(0, 2.0, 1.0, 64, 100));
        let song = read_midi(&file(&[track(piano)])).unwrap();
        let lengths: Vec<_> = song.parts[0].notes.iter().map(|n| n.length).collect();
        assert_eq!(lengths, [4.0, 1.0]);
    }

    #[test]
    fn a_portamento_is_written_as_a_glide_from_the_note_before() {
        // À 120, réglé à fond : deux secondes, soit quatre temps.
        let mut events = vec![control(0, 0.0, 5, 127), control(0, 3.0, 65, 127)];
        events.extend(note(0, 0.0, 4.0, 60, 127));
        events.extend(note(0, 4.0, 8.0, 67, 127));
        let (_, text) = marked(events);
        assert_eq!(
            text,
            "<
c4
g4:d2:b(-7..0 0)
~
>"
        );

        // Le contrôleur 84 nomme la note de départ, sans la pédale.
        let mut events = vec![control(0, 0.0, 5, 64), control(0, 0.0, 84, 72)];
        events.extend(note(0, 0.0, 4.0, 60, 127));
        events.extend(note(0, 4.0, 4.0, 62, 127));
        let song = read_midi(&file(&[track(events)])).unwrap();
        let glides = &song.mixes[0].glides;
        assert_eq!(glides.len(), 1, "{glides:?}");
        assert_eq!((glides[0].note, glides[0].from), (60, 12.0));
        assert!((glides[0].seconds - 0.508).abs() < 0.001);
        // Sans durée réglée, rien ne glisse.
        let mut events = vec![control(0, 0.0, 65, 127)];
        events.extend(note(0, 0.0, 4.0, 60, 127));
        events.extend(note(0, 4.0, 4.0, 62, 127));
        assert_eq!(marked(events).1, "<\nc4\nd4\n>");
    }

    #[test]
    fn the_chorus_send_of_a_channel_feeds_a_shared_chorus() {
        let mut both = vec![control(0, 0.0, 91, 127), control(0, 0.0, 93, 64)];
        both.extend(note(0, 0.0, 4.0, 60, 100));
        let import = patch_from_midi(&file(&[track(both)])).unwrap();
        let patch = &import.patch;
        let chorus = kinds(patch, ModuleKind::Chorus)[0];
        assert_eq!(chorus.param("mix"), Some(1.0));
        assert_eq!(kinds(patch, ModuleKind::Reverb).len(), 1);
        let fader = fader(patch, kinds(patch, ModuleKind::Instrument)[0]);
        let vca = |label: &str| {
            let vcas = kinds(patch, ModuleKind::Vca).into_iter();
            let mut found = vcas.filter(|vca| vca.label.as_deref() == Some(label));
            found.next().expect(label)
        };
        let shared = vca("Envoi chorus");
        assert_eq!(shared.param("gain"), Some(CHORUS_SEND));
        // Le canal dose son envoi par un VCA à part.
        let own = kinds(patch, ModuleKind::Vca)
            .into_iter()
            .find(|vca| wired(patch, vca, shared).len() == 1)
            .expect("un envoi à part");
        assert!((own.param("gain").unwrap() - 64.0 / 127.0).abs() < 1e-3);
        assert_eq!(wired(patch, fader, own).len(), 1);
        assert_eq!(wired(patch, shared, chorus).len(), 1);
        assert_eq!(wired(patch, fader, vca("Envoi réverbération")).len(), 1);
    }
}
