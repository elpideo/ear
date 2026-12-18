//! Lecture d'un fichier MIDI standard (`.mid`) et sa traduction en patch :
//! un module « Motif » par piste, branché sur un « Instrument » ou une
//! « Batterie MIDI », et les changements de tempo en programme d'un module
//! « Tempo ».

use crate::pattern::{MAX_NOTES, WriteOptions, parse_pattern, write_pattern_with};
use crate::program::BEATS_PER_BAR;
use crate::{ClipNote, INSTRUMENTS, MAX_CYCLES, ModuleKind, Patch, PortRef, TEMPO_RANGE};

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

/// Partie d'un fichier MIDI : les notes d'un canal d'une piste.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiPart {
    /// Nom de la piste ; vide si elle n'en a pas.
    pub name: String,
    /// Canal MIDI, de 0 à 15.
    pub channel: u8,
    /// Instrument choisi sur le canal quand la première note commence.
    pub program: u8,
    /// Notes triées par début, en temps depuis le début du morceau.
    pub notes: Vec<ClipNote>,
}

impl MidiPart {
    /// La partie joue des percussions : chaque note en est une.
    pub fn is_drums(&self) -> bool {
        self.channel == DRUM_CHANNEL
    }
}

/// Contenu d'un fichier MIDI.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiSong {
    pub parts: Vec<MidiPart>,
    /// Tempos, triés : le temps où chacun commence, et sa valeur en
    /// battements par minute. Vide : le fichier n'en donne pas.
    pub tempos: Vec<(f64, f32)>,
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

/// Canal d'une piste en cours de lecture.
#[derive(Default)]
struct Channel {
    program: u8,
    /// Instrument à la première note ; `None` avant elle.
    first_program: Option<u8>,
    /// Notes tenues : note, tic de début, vélocité.
    open: Vec<(u8, u64, u8)>,
    /// Notes finies : tics de début et de fin, note, vélocité.
    notes: Vec<(u64, u64, u8, u8)>,
}

impl Channel {
    fn release(&mut self, note: u8, tick: u64) {
        if let Some(index) = self.open.iter().position(|&(held, ..)| held == note) {
            let (note, start, velocity) = self.open.remove(index);
            self.notes
                .push((start, tick.max(start + 1), note, velocity));
        }
    }
}

/// Lit une piste. Une piste coupée avant sa fin garde ce qui a été lu.
fn read_track(data: &[u8], tempos: &mut Vec<(u64, u32)>) -> (String, [Channel; 16]) {
    let mut reader = Reader { bytes: data, at: 0 };
    let mut channels: [Channel; 16] = std::array::from_fn(|_| Channel::default());
    let mut name = String::new();
    let mut tick = 0u64;
    let mut status = 0u8;
    let mut read = || -> Option<()> {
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
                        (0x51, &[a, b, c]) => {
                            tempos.push((tick, u32::from_be_bytes([0, a, b, c])));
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
                    let channel = &mut channels[usize::from(status & 15)];
                    match status & 0xF0 {
                        0x80 => {
                            reader.byte()?;
                            channel.release(first & 127, tick);
                        }
                        0x90 => {
                            let note = first & 127;
                            let velocity = reader.byte()? & 127;
                            // Une note rejouée finit d'abord.
                            channel.release(note, tick);
                            if velocity > 0 {
                                channel.first_program.get_or_insert(channel.program);
                                channel.open.push((note, tick, velocity));
                            }
                        }
                        0xC0 => channel.program = first & 127,
                        0xD0 => {}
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
    for channel in &mut channels {
        for (note, start, velocity) in std::mem::take(&mut channel.open) {
            channel
                .notes
                .push((start, tick.max(start + 1), note, velocity));
        }
    }
    (name, channels)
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
    let mut tempos = Vec::new();
    let mut parts = Vec::new();
    while let (Some(id), Some(length)) = (reader.take(4), reader.u32()) {
        // Une dernière piste coupée : ce qui en reste.
        let rest = &bytes[reader.at..];
        let data = reader.take(length as usize).unwrap_or(rest);
        if id != b"MTrk" {
            continue;
        }
        let (mut name, channels) = read_track(data, &mut tempos);
        // Une piste à plusieurs canaux (format 0) : son nom n'en désigne
        // aucun, chaque partie prendra celui de son instrument.
        if channels.iter().filter(|c| !c.notes.is_empty()).count() > 1 {
            name.clear();
        }
        for (index, channel) in channels.into_iter().enumerate() {
            if channel.notes.is_empty() {
                continue;
            }
            let mut notes: Vec<ClipNote> = channel
                .notes
                .iter()
                .map(|&(start, end, note, velocity)| ClipNote {
                    start: (start as f64 / division) as f32,
                    length: ((end - start) as f64 / division) as f32,
                    note,
                    velocity: f32::from(velocity) / 127.0,
                    controls: [0.0; 3],
                })
                .collect();
            notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
            parts.push(MidiPart {
                name: name.clone(),
                channel: index as u8,
                program: channel.first_program.unwrap_or(0),
                notes,
            });
        }
        if reader.at >= bytes.len() {
            break;
        }
    }
    tempos.sort_by_key(|&(tick, _)| tick);
    let mut changes: Vec<(f64, f32)> = Vec::new();
    for (tick, micros) in tempos {
        if micros == 0 {
            continue;
        }
        let change = (
            tick as f64 / division,
            (6e9 / f64::from(micros)).round() as f32 / 100.0,
        );
        match changes.last_mut() {
            // Deux tempos au même instant : le dernier écrit l'emporte.
            Some(last) if last.0 == change.0 => *last = change,
            Some(last) if last.1 == change.1 => {}
            _ => changes.push(change),
        }
    }
    Ok(MidiSong {
        parts,
        tempos: changes,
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
    /// Longueur du morceau importé, en mesures de quatre temps.
    pub bars: u64,
    /// Le morceau était plus long : la fin n'est pas importée.
    pub truncated: bool,
    /// Le tempo change en cours de morceau : un module « Tempo » le suit.
    pub tempo_changes: bool,
}

/// Texte de Motif d'une partie sur `bars` mesures.
fn part_text(part: &MidiPart, bars: u64) -> String {
    let options = WriteOptions {
        steps_per_beat: grid_for(&part.notes),
        bars: Some(bars),
        loose_chords: true,
        numbers: part.is_drums(),
        lines: true,
    };
    write_pattern_with(&part.notes, options)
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
    // Quatre par ligne : une mesure de tempos se lit d'un coup d'œil.
    segments
        .chunks(4)
        .map(|line| line.join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Traduit un fichier MIDI en patch : pour chaque partie, un « Motif » qui
/// joue un « Instrument » (ou une « Batterie MIDI » pour le canal 10), tous
/// vers une même « Sortie ». Les motifs ont tous la longueur du morceau, pour
/// boucler ensemble.
pub fn patch_from_midi(bytes: &[u8]) -> Result<MidiImport, String> {
    let song = read_midi(bytes)?;
    let beats_per_bar = f64::from(BEATS_PER_BAR);
    let end = song
        .parts
        .iter()
        .flat_map(|part| &part.notes)
        .map(|note| f64::from(note.start + note.length))
        .fold(0.0, f64::max);
    if end <= 0.0 {
        return Err("le fichier ne contient aucune note".to_owned());
    }
    let whole = ((end - 1e-3) / beats_per_bar).floor() as u64 + 1;
    let mut bars = whole.min(MAX_CYCLES);
    // Un motif a un nombre de notes limité : le morceau s'arrête avant.
    for part in &song.parts {
        if let Some(note) = part.notes.get(MAX_NOTES - 1) {
            bars = bars.min((f64::from(note.start) / beats_per_bar) as u64);
        }
    }
    let mut bars = bars.max(1);
    let texts = loop {
        let texts: Vec<String> = song.parts.iter().map(|p| part_text(p, bars)).collect();
        if bars == 1 || texts.iter().all(|text| parse_pattern(text, 0).is_ok()) {
            break texts;
        }
        bars /= 2;
    };

    const ROW: f32 = 230.0;
    let mut patch = Patch::new();
    let played: Vec<(&MidiPart, &String)> = song
        .parts
        .iter()
        .zip(&texts)
        .filter(|(_, text)| text.as_str() != "~" && parse_pattern(text, 0).is_ok())
        .collect();
    if played.is_empty() {
        return Err("le fichier ne contient aucune note lisible".to_owned());
    }
    let middle = (played.len() - 1) as f32 * ROW / 2.0;
    let output = patch.add_node(ModuleKind::Output, [900.0, middle]);
    // Plusieurs instruments ensemble : chacun moins fort.
    let level = (1.0 / (played.len() as f32).sqrt()).clamp(0.3, 1.0);
    let failed = |error: crate::PatchError| error.to_string();
    for (row, (part, text)) in played.iter().enumerate() {
        let y = row as f32 * ROW;
        let pattern = patch.add_node(ModuleKind::Pattern, [0.0, y]);
        patch
            .set_program(pattern, (*text).clone())
            .map_err(failed)?;
        // Un champ court : le texte y défile.
        patch
            .set_program_size(pattern, Some([300.0, 64.0]))
            .map_err(failed)?;
        let sound = if part.is_drums() {
            let drums = patch.add_node(ModuleKind::DrumKit, [460.0, y]);
            let kit = DRUM_PROGRAMS.iter().position(|&p| p == part.program);
            patch
                .set_param(drums, "kit", kit.unwrap_or(0) as f32)
                .map_err(failed)?;
            drums
        } else {
            let instrument = patch.add_node(ModuleKind::Instrument, [460.0, y]);
            patch
                .set_param(instrument, "program", f32::from(part.program))
                .map_err(failed)?;
            instrument
        };
        patch.set_param(sound, "level", level).map_err(failed)?;
        let instrument = INSTRUMENTS.get(usize::from(part.program)).copied();
        let name = match (part.name.as_str(), part.is_drums()) {
            ("", true) => "Batterie".to_owned(),
            ("", false) => instrument.unwrap_or("Piste").to_owned(),
            (name, _) => name.chars().take(40).collect(),
        };
        patch.set_label(pattern, Some(name)).map_err(failed)?;
        for port in ["pitch", "gate", "velocity"] {
            patch
                .connect(PortRef::new(pattern, port), PortRef::new(sound, port))
                .map_err(failed)?;
        }
        patch
            .connect(PortRef::new(sound, "out"), PortRef::new(output, "in"))
            .map_err(failed)?;
    }

    let beats = bars as f64 * beats_per_bar;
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
        truncated: bars < whole,
        tempo_changes,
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
        // Trois câbles par motif, et un vers la sortie.
        assert_eq!(patch.cables().len(), 8);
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
    fn a_very_long_song_is_cut_to_what_a_pattern_can_hold() {
        // Trois cents mesures de croches : plus que la limite d'un motif.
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
        assert!(import.truncated);
        assert_eq!(import.bars, MAX_CYCLES);
        let pattern = kinds(&import.patch, ModuleKind::Pattern)[0].pattern();
        assert_eq!(pattern.cycles, MAX_CYCLES);
        assert_eq!(pattern.notes.len(), MAX_CYCLES as usize * 8);
    }
}
