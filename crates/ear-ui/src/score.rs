//! Les extraits de partition de la page « Solfège » : une notation courte,
//! lue ici puis gravée par [`crate::engrave`]. Comme elle nomme chaque note,
//! un test compare ce qu'un dessin montre à ce que joue son exemple.
//!
//! Une ligne par portée, des mots séparés par des espaces :
//!
//! - `c#5:8` une note (nom, puis figure : 1 ronde, 2 blanche, 4 noire, 8
//!   croche, 16, 32), `.` la pointe, `~` la lie à la suivante ;
//!   `c4+e4+g4:2` un accord, `r:4` un silence, `s:2` une place vide,
//!   `d5:g` une petite note (`d5:g/` barrée) ;
//! - après la figure : `!acc !marc !stac !wedge !ten !ferm !fermb !tr !mord
//!   !lmord !turn !trem !arp !gliss !vib` (signe de la note), `@mf`
//!   (nuance), `=c4` (nom écrit dessous), `*3` (doigté), `?` (altération
//!   de rappel, entre parenthèses) ;
//! - `treble` `bass` `key:b1` `3/4` `C` ; `|` `|.` `|:` `:|` les barres ;
//! - `[ … ]` des notes liées par une barre, `( … )` sous une liaison ;
//! - `3{ … }` triolet, `6{ … }` sextolet, `cresc{` `dim{` soufflets,
//!   `8va{` à l'octave, `1.{` `2.{` première et seconde fois ;
//! - `multi:7` sept mesures de silence, `tempo:75`, `#9` numéro de mesure,
//!   `ped` `*` la pédale, `segno` `coda`, `^mot` et `_mot` (au-dessus et
//!   au-dessous ; `_` y vaut une espace), `>mot` et `tocoda` à la fin de la
//!   mesure ;
//! - `&` une seconde voix sur la même portée.

use std::collections::{BTreeSet, HashMap};

use crate::engrave::{Accidental, Clef, Figure, Sketch};

/// Durée d'une ronde, en unités : un temps en vaut 48, et les triolets comme
/// les sextolets tombent juste.
pub(crate) const WHOLE: u32 = 192;

/// Une note nommée, comme dans un Motif.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Pitch {
    /// Rang de la lettre : 0 pour do (c), 6 pour si (b).
    letter: u8,
    alter: i8,
    octave: i8,
}

const LETTERS: [char; 7] = ['c', 'd', 'e', 'f', 'g', 'a', 'b'];
#[cfg(test)]
const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

impl Pitch {
    fn parse(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let first = chars.next()?;
        let letter = LETTERS.iter().position(|&l| l == first)? as u8;
        let rest = chars.as_str();
        let octave = rest.chars().last()?.to_digit(10)? as i8;
        let signs = &rest[..rest.len() - 1];
        let alter = match signs {
            "" => 0,
            "#" => 1,
            "##" => 2,
            "b" => -1,
            "bb" => -2,
            _ => return None,
        };
        Some(Self {
            letter,
            alter,
            octave,
        })
    }

    /// Numéro MIDI : 60 pour c4.
    #[cfg(test)]
    pub(crate) fn midi(self) -> u8 {
        let note = (i32::from(self.octave) + 1) * 12
            + SEMITONES[usize::from(self.letter)]
            + i32::from(self.alter);
        note.clamp(0, 127) as u8
    }

    /// Degré sur la portée de `clef`, depuis sa ligne du bas.
    fn step(self, clef: Clef) -> i32 {
        let degree = i32::from(self.octave) * 7 + i32::from(self.letter);
        // Mi 4 en clé de sol, sol 2 en clé de fa.
        degree - if clef == Clef::Treble { 30 } else { 18 }
    }
}

/// Une note, un accord ou un silence.
#[derive(Clone, Debug)]
pub(crate) struct Note {
    /// Début, en unités depuis le début de l'extrait.
    pub at: u32,
    pub length: u32,
    /// Vide pour un silence.
    pub pitches: Vec<Pitch>,
    /// Petites notes qui la précèdent, barrées ou non.
    pub graces: Vec<(Pitch, bool)>,
    figure: Figure,
    dotted: bool,
    /// Silence qui ne se dessine pas.
    hidden: bool,
    /// Liée à la suivante : celle-ci ne se rejoue pas.
    pub tied: bool,
    pub marks: Vec<&'static str>,
    pub dynamic: Option<&'static str>,
    label: Option<&'static str>,
    finger: Option<&'static str>,
    courtesy: bool,
    /// Octaves ajoutées par un « 8va ».
    pub octave: i8,
    beam: Option<usize>,
}

impl Note {
    fn has(&self, mark: &str) -> bool {
        self.marks.contains(&mark)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Bar {
    Single,
    Final,
    Open,
    Close,
}

#[derive(Clone, Debug)]
enum Element {
    Bar(Bar),
    Time(u8, u8),
    Common,
    Word(&'static str, bool),
    Tempo(&'static str),
    Number(&'static str),
    /// Plusieurs mesures de silence.
    Multi(u32),
    Pedal(bool),
    Segno,
    Coda,
    /// Renvoi à la coda, et mot, à la fin de la mesure.
    ToCoda,
    Closing(&'static str),
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum Span {
    Slur,
    Tuplet(u8),
    Cresc,
    Dim,
    Octave,
    Volta(&'static str),
}

#[derive(Clone, Debug)]
pub(crate) struct Staff {
    clef: Clef,
    /// Armure : ses altérations et leur nombre.
    key: Option<(Accidental, usize)>,
    pub voices: Vec<Vec<Note>>,
    elements: Vec<(u32, Element)>,
    /// Ce qui couvre plusieurs notes : voix, première et dernière.
    spans: Vec<(Span, usize, usize, usize)>,
}

#[derive(Clone, Debug)]
pub(crate) struct Score {
    pub staves: Vec<Staff>,
}

/// Durée d'une mesure chiffrée `count`/`unit`.
fn bar_length(count: u8, unit: u8) -> u32 {
    u32::from(count) * WHOLE / u32::from(unit)
}

impl Score {
    /// Lit la notation ; chaque mesure doit durer ce que dit son chiffrage
    /// (quatre temps sans chiffrage).
    pub(crate) fn parse(text: &'static str) -> Result<Self, String> {
        let staves = text
            .split('\n')
            .enumerate()
            .map(|(index, line)| {
                let clef = if index == 0 { Clef::Treble } else { Clef::Bass };
                parse_staff(line, clef)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { staves })
    }

    /// Durée de l'extrait, en unités.
    pub(crate) fn length(&self) -> u32 {
        let ends = self.staves.iter().flat_map(|staff| {
            let notes = staff.voices.iter().flatten().map(|n| n.at + n.length);
            let rests = staff.elements.iter().map(|(at, element)| match element {
                Element::Multi(bars) => at + bars * WHOLE,
                _ => *at,
            });
            notes.chain(rests)
        });
        ends.max().unwrap_or(0)
    }
}

fn parse_staff(line: &'static str, clef: Clef) -> Result<Staff, String> {
    let mut staff = Staff {
        clef,
        key: None,
        voices: vec![Vec::new()],
        elements: Vec::new(),
        spans: Vec::new(),
    };
    let (mut at, mut measure, mut bar) = (0, 0, WHOLE);
    let mut beam: Option<usize> = None;
    let mut beams = 0;
    let mut graces = Vec::new();
    // Ouverts : ce qui couvre, et le rang de sa première note.
    let mut open: Vec<(Span, usize)> = Vec::new();
    let mut slur = None;
    let check = |at: u32, measure: u32, bar: u32| {
        if at == measure || at - measure == bar {
            Ok(())
        } else {
            Err(format!(
                "mesure de {} au lieu de {bar} : {line}",
                at - measure
            ))
        }
    };
    for word in line.split_whitespace() {
        let voice = staff.voices.len() - 1;
        let count = staff.voices[voice].len();
        let span = match word {
            "3{" => Some(Span::Tuplet(3)),
            "6{" => Some(Span::Tuplet(6)),
            "cresc{" => Some(Span::Cresc),
            "dim{" => Some(Span::Dim),
            "8va{" => Some(Span::Octave),
            "1.{" => Some(Span::Volta("1.")),
            "2.{" => Some(Span::Volta("2.")),
            _ => None,
        };
        if let Some(span) = span {
            open.push((span, count));
            continue;
        }
        let element = match word {
            "treble" => {
                staff.clef = Clef::Treble;
                continue;
            }
            "bass" => {
                staff.clef = Clef::Bass;
                continue;
            }
            "key:b1" => {
                staff.key = Some((Accidental::Flat, 1));
                continue;
            }
            "}" => {
                let (span, from) = open.pop().ok_or("« } » de trop")?;
                staff
                    .spans
                    .push((span, voice, from, count.saturating_sub(1)));
                continue;
            }
            "(" => {
                slur = Some(count);
                continue;
            }
            ")" => {
                let from = slur.take().ok_or("« ) » de trop")?;
                staff
                    .spans
                    .push((Span::Slur, voice, from, count.saturating_sub(1)));
                continue;
            }
            "[" => {
                beam = Some(beams);
                beams += 1;
                continue;
            }
            "]" => {
                beam = None;
                continue;
            }
            "&" => {
                check(at, measure, bar)?;
                staff.voices.push(Vec::new());
                (at, measure) = (0, 0);
                continue;
            }
            "|" | "|." | "|:" | ":|" => {
                check(at, measure, bar)?;
                measure = at;
                Element::Bar(match word {
                    "|" => Bar::Single,
                    "|." => Bar::Final,
                    "|:" => Bar::Open,
                    _ => Bar::Close,
                })
            }
            "3/4" => {
                bar = bar_length(3, 4);
                Element::Time(3, 4)
            }
            "2/4" => {
                bar = bar_length(2, 4);
                Element::Time(2, 4)
            }
            "6/8" => {
                bar = bar_length(6, 8);
                Element::Time(6, 8)
            }
            "4/4" => {
                bar = bar_length(4, 4);
                Element::Time(4, 4)
            }
            "C" => {
                bar = WHOLE;
                Element::Common
            }
            "ped" => Element::Pedal(true),
            "*" => Element::Pedal(false),
            "segno" => Element::Segno,
            "coda" => Element::Coda,
            "tocoda" => Element::ToCoda,
            _ => {
                if let Some(text) = word.strip_prefix('^') {
                    Element::Word(text, true)
                } else if let Some(text) = word.strip_prefix('_') {
                    Element::Word(text, false)
                } else if let Some(text) = word.strip_prefix('>') {
                    Element::Closing(text)
                } else if let Some(text) = word.strip_prefix('#') {
                    Element::Number(text)
                } else if let Some(text) = word.strip_prefix("tempo:") {
                    Element::Tempo(text)
                } else if let Some(text) = word.strip_prefix("multi:") {
                    let bars: u32 = text.parse().map_err(|_| format!("« {word} » ?"))?;
                    staff.elements.push((at, Element::Multi(bars)));
                    at += bars * bar;
                    measure = at;
                    continue;
                } else {
                    let mut note =
                        parse_note(word).ok_or_else(|| format!("« {word} » : mot inconnu"))?;
                    if note.length == 0 {
                        let slashed = word.ends_with('/');
                        graces.extend(note.pitches.iter().map(|&pitch| (pitch, slashed)));
                        continue;
                    }
                    for (span, _) in &open {
                        match span {
                            Span::Tuplet(3) => note.length = note.length * 2 / 3,
                            Span::Tuplet(_) => note.length = note.length * 4 / 6,
                            Span::Octave => note.octave = 1,
                            _ => {}
                        }
                    }
                    note.at = at;
                    note.beam = beam;
                    note.graces = std::mem::take(&mut graces);
                    at += note.length;
                    staff.voices[voice].push(note);
                    continue;
                }
            }
        };
        staff.elements.push((at, element));
    }
    check(at, measure, bar)?;
    if !open.is_empty() || slur.is_some() {
        return Err(format!("signe resté ouvert : {line}"));
    }
    Ok(staff)
}

/// Lit `c5:4.~!acc@p` ; une petite note dure 0.
fn parse_note(word: &'static str) -> Option<Note> {
    let (name, rest) = word.split_once(':')?;
    let pitches = match name {
        "r" | "s" => Vec::new(),
        _ => name.split('+').map(Pitch::parse).collect::<Option<_>>()?,
    };
    let mut note = Note {
        at: 0,
        length: 0,
        pitches,
        graces: Vec::new(),
        figure: Figure::Eighth,
        dotted: false,
        hidden: name == "s",
        tied: false,
        marks: Vec::new(),
        dynamic: None,
        label: None,
        finger: None,
        courtesy: false,
        octave: 0,
        beam: None,
    };
    if rest == "g" || rest == "g/" {
        return Some(note);
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let (value, mut rest) = rest.split_at(digits);
    let value: u32 = value.parse().ok()?;
    note.figure = match value {
        1 => Figure::Whole,
        2 => Figure::Half,
        4 => Figure::Quarter,
        8 => Figure::Eighth,
        16 => Figure::Sixteenth,
        32 => Figure::ThirtySecond,
        _ => return None,
    };
    note.length = WHOLE / value;
    while let Some(first) = rest.chars().next() {
        let after = &rest[1..];
        let end = after.find(['!', '@', '=', '*', '?']).unwrap_or(after.len());
        let (text, next) = after.split_at(end);
        match first {
            '.' => {
                note.dotted = true;
                note.length = note.length * 3 / 2;
                rest = after;
                continue;
            }
            '~' => {
                note.tied = true;
                rest = after;
                continue;
            }
            '?' => note.courtesy = true,
            '!' => note.marks.push(text),
            '@' => note.dynamic = Some(text),
            '=' => note.label = Some(text),
            '*' => note.finger = Some(text),
            _ => return None,
        }
        rest = next;
    }
    Some(note)
}

// ---------------------------------------------------------------- Gravure

/// Où chaque instant de l'extrait se place.
struct Layout {
    /// Abscisse des notes de chaque instant.
    notes: HashMap<u32, f32>,
    /// Abscisse de la barre de mesure de chaque instant qui en a une.
    bars: HashMap<u32, f32>,
    /// Abscisse du chiffrage de chaque instant qui en a un.
    times: HashMap<u32, f32>,
    width: f32,
}

/// Abscisse de la clé.
fn clef_x(score: &Score) -> f32 {
    if score.staves.len() > 1 { 4.0 } else { 2.8 }
}

fn accidental_width(note: &Note) -> f32 {
    let altered = note.pitches.iter().any(|p| p.alter != 0);
    let double = note.pitches.iter().any(|p| p.alter == -2);
    match () {
        () if note.courtesy => 3.2,
        () if double => 2.8,
        () if note.has("arp") => 2.0,
        () if altered => 1.5,
        // Un bécarre peut s'écrire : sa place est comptée par `natural`.
        () => 0.0,
    }
}

fn layout(score: &Score) -> Layout {
    let end = score.length();
    let mut times = BTreeSet::new();
    let naturals = naturals(score);
    for staff in &score.staves {
        times.extend(staff.voices.iter().flatten().map(|n| n.at));
        for (at, element) in &staff.elements {
            if matches!(
                element,
                Element::Bar(_) | Element::Time(..) | Element::Common | Element::Multi(_)
            ) {
                times.insert(*at);
            }
        }
    }
    let mut layout = Layout {
        notes: HashMap::new(),
        bars: HashMap::new(),
        times: HashMap::new(),
        width: 0.0,
    };
    let key = score.staves.iter().filter_map(|s| s.key).map(|k| k.1).max();
    let mut x = clef_x(score) + 2.0 + key.map_or(0.0, |count| count as f32 * 1.2 + 0.4);
    let times: Vec<u32> = times.into_iter().collect();
    let tempo = score.staves.iter().flat_map(|s| &s.elements);
    let tempo = tempo
        .filter(|(_, e)| matches!(e, Element::Tempo(_)))
        .count()
        > 0;
    // La marque de tempo ne couvre pas ce qui commence l'extrait.
    if tempo && !times.is_empty() {
        x += 6.0;
    }
    for (index, &at) in times.iter().enumerate() {
        let here = || {
            score
                .staves
                .iter()
                .flat_map(|staff| &staff.elements)
                .filter(move |(when, _)| *when == at)
                .map(|(_, element)| element)
        };
        if let Some(bar) = here().find_map(|e| match e {
            Element::Bar(bar) => Some(*bar),
            _ => None,
        }) {
            let width = match bar {
                Bar::Open | Bar::Close => 2.6,
                _ => 1.4,
            };
            layout.bars.insert(at, x + width / 2.0);
            x += width;
        }
        if here().any(|e| matches!(e, Element::Time(..) | Element::Common)) {
            layout.times.insert(at, x + 1.0);
            x += 2.6;
        }
        let notes: Vec<&Note> = score
            .staves
            .iter()
            .flat_map(|staff| staff.voices.iter().flatten())
            .filter(|note| note.at == at)
            .collect();
        let multi = here().any(|e| matches!(e, Element::Multi(_)));
        if multi {
            layout.notes.insert(at, x + 4.5);
            x += 9.0;
            continue;
        }
        if notes.is_empty() {
            continue;
        }
        let before = notes
            .iter()
            .map(|note| {
                let natural = if naturals.contains(&(at, note.pitches.len())) {
                    1.5
                } else {
                    0.0
                };
                accidental_width(note).max(natural) + note.graces.len() as f32 * 1.7
            })
            .fold(0.0, f32::max);
        x += before;
        layout.notes.insert(at, x + 0.9);
        let next = times.get(index + 1).copied().unwrap_or(end);
        let shortest = notes.iter().map(|n| n.length).min().unwrap_or(WHOLE);
        let span = next.saturating_sub(at).min(shortest).max(6);
        let mut body = 2.0 + 1.2 * (span as f32 / 24.0).sqrt();
        if notes.iter().any(|n| n.dotted) {
            body += 0.6;
        }
        if notes.iter().any(|n| n.label.is_some()) {
            body = body.max(3.0);
        }
        // Les nuances et les gros signes veulent leur place.
        if notes.iter().any(|n| n.dynamic.is_some() || n.has("turn")) {
            body = body.max(3.6);
        }
        if notes.iter().any(|n| n.dynamic.is_some()) {
            body = body.max(4.6);
        }
        x += body;
    }
    if let Some(bar) = score
        .staves
        .iter()
        .flat_map(|staff| &staff.elements)
        .find_map(|(at, e)| (*at == end && matches!(e, Element::Bar(_))).then_some(*at))
    {
        x = layout.bars.get(&bar).map_or(x, |&at| at + 0.6);
    }
    let least = if tempo { 14.0 } else { 11.0 };
    layout.width = (x + 1.2).max(least);
    layout
}

/// Altérations à écrire devant les notes, portée par portée : pour chaque
/// voix et chaque note, une par hauteur.
fn signs(staff: &Staff) -> Vec<Vec<Vec<Option<Accidental>>>> {
    let bars: Vec<u32> = staff
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Bar(_)))
        .map(|(at, _)| *at)
        .collect();
    let keyed = |letter: u8| match staff.key {
        // Le premier bémol de l'armure : le si.
        Some((Accidental::Flat, _)) if letter == 6 => -1,
        _ => 0,
    };
    let mut order: Vec<(u32, usize, usize)> = staff
        .voices
        .iter()
        .enumerate()
        .flat_map(|(v, voice)| {
            voice
                .iter()
                .enumerate()
                .map(move |(n, note)| (note.at, v, n))
        })
        .collect();
    order.sort_unstable();
    let mut found: Vec<Vec<Vec<Option<Accidental>>>> = staff
        .voices
        .iter()
        .map(|voice| voice.iter().map(|n| vec![None; n.pitches.len()]).collect())
        .collect();
    let mut state: HashMap<(u8, i8), i8> = HashMap::new();
    let mut measure = 0;
    for (at, voice, index) in order {
        let current = bars.iter().filter(|&&bar| bar <= at).count();
        if current != measure {
            measure = current;
            state.clear();
        }
        let note = &staff.voices[voice][index];
        // La suite d'une liaison ne redit pas son altération.
        let tied = index > 0 && staff.voices[voice][index - 1].tied;
        for (rank, pitch) in note.pitches.iter().enumerate() {
            let place = (pitch.letter, pitch.octave);
            let written = *state.get(&place).unwrap_or(&keyed(pitch.letter));
            state.insert(place, pitch.alter);
            if tied || (pitch.alter == written && !note.courtesy) {
                continue;
            }
            found[voice][index][rank] = Some(match pitch.alter {
                2 => Accidental::DoubleSharp,
                1 => Accidental::Sharp,
                -1 => Accidental::Flat,
                -2 => Accidental::DoubleFlat,
                _ => Accidental::Natural,
            });
        }
    }
    found
}

/// Notes devant qui un signe s'écrit sans que leur nom en porte un : des
/// bécarres. (Début, nombre de hauteurs.)
fn naturals(score: &Score) -> Vec<(u32, usize)> {
    let mut found = Vec::new();
    for staff in &score.staves {
        for (voice, signs) in staff.voices.iter().zip(signs(staff)) {
            for (note, signs) in voice.iter().zip(signs) {
                if signs.contains(&Some(Accidental::Natural)) {
                    found.push((note.at, note.pitches.len()));
                }
            }
        }
    }
    found
}

/// Ce qu'une note occupe, une fois placée.
#[derive(Clone, Default)]
struct Drawn {
    x: f32,
    low: i32,
    high: i32,
    up: bool,
    /// Degrés extrêmes, hampe comprise.
    top: f32,
    bottom: f32,
}

/// Taille de l'extrait, en interlignes.
pub(crate) fn size(score: &Score) -> (f32, f32) {
    let height = if score.staves.len() > 1 { 21.0 } else { 13.5 };
    (layout(score).width, height)
}

pub(crate) fn draw(score: &Score, s: &mut Sketch) {
    let layout = layout(score);
    let grand = score.staves.len() > 1;
    for (index, staff) in score.staves.iter().enumerate() {
        s.on(index as u8);
        // La mesure de tempo seule se passe de portée vide.
        s.staff();
        s.clef(staff.clef, clef_x(score));
        if let Some((accidental, count)) = staff.key {
            s.key(staff.clef, accidental, count, clef_x(score) + 2.4);
        }
        draw_staff(staff, &layout, s);
    }
    if grand {
        s.brace(1.4);
    }
}

fn draw_staff(staff: &Staff, layout: &Layout, s: &mut Sketch) {
    let signs = signs(staff);
    let two = staff.voices.len() > 1;
    let mut placed: Vec<Vec<Drawn>> = Vec::new();
    for (v, voice) in staff.voices.iter().enumerate() {
        // Les hampes d'abord : une barre les tourne toutes du même côté.
        let mut drawn: Vec<Drawn> = voice
            .iter()
            .map(|note| {
                let steps = note.pitches.iter().map(|p| p.step(staff.clef));
                let low = steps.clone().min().unwrap_or(4);
                let high = steps.max().unwrap_or(4);
                Drawn {
                    x: layout.notes[&note.at],
                    low,
                    high,
                    up: if two { v == 0 } else { low + high < 8 },
                    ..Drawn::default()
                }
            })
            .collect();
        let groups: BTreeSet<usize> = voice.iter().filter_map(|n| n.beam).collect();
        for &group in &groups {
            let members: Vec<usize> = (0..voice.len())
                .filter(|&i| voice[i].beam == Some(group))
                .collect();
            let middle: i32 = members.iter().map(|&i| drawn[i].low + drawn[i].high).sum();
            let up = if two {
                v == 0
            } else {
                middle < 8 * members.len() as i32
            };
            for &i in &members {
                drawn[i].up = up;
            }
        }
        for (note, place) in voice.iter().zip(&mut drawn) {
            let stem = if note.figure == Figure::Whole {
                0.0
            } else {
                7.0
            };
            place.top = place.high as f32 + if place.up { stem } else { 0.0 };
            place.bottom = place.low as f32 - if place.up { 0.0 } else { stem };
        }
        for ((note, place), signs) in voice.iter().zip(&drawn).zip(&signs[v]) {
            if note.hidden {
                continue;
            }
            if note.pitches.is_empty() {
                s.rest(note.figure, place.x);
                continue;
            }
            let steps: Vec<i32> = note.pitches.iter().map(|p| p.step(staff.clef)).collect();
            for (rank, sign) in signs.iter().enumerate() {
                if let Some(sign) = *sign {
                    let step = steps[rank];
                    if note.courtesy {
                        s.label(place.x - 3.4, step as f32, "(");
                        s.accidental(sign, place.x - 2.4, step);
                        s.label(place.x - 1.3, step as f32, ")");
                    } else {
                        // Deux bémols prennent plus de place qu'un signe.
                        let back = if sign == Accidental::DoubleFlat {
                            2.2
                        } else {
                            1.6
                        };
                        s.accidental(sign, place.x - back, step);
                    }
                }
            }
            s.heads(place.x, &steps, note.figure, place.up);
            if note.dotted {
                for &step in &steps {
                    s.dot(place.x, step);
                }
            }
            if note.beam.is_none() && note.figure != Figure::Whole {
                s.stem(place.x, &steps, note.figure, place.up);
            }
        }
        for &group in &groups {
            let members: Vec<(f32, i32, i32, usize)> = voice
                .iter()
                .zip(&drawn)
                .filter(|(note, _)| note.beam == Some(group))
                .map(|(note, place)| (place.x, place.low, place.high, note.figure.flags()))
                .collect();
            let up = voice
                .iter()
                .zip(&drawn)
                .find(|(note, _)| note.beam == Some(group))
                .is_some_and(|(_, place)| place.up);
            s.beam(&members, up, 1.0);
        }
        for (index, note) in voice.iter().enumerate() {
            decorate(note, &drawn[index], drawn.get(index + 1), s);
            if note.tied
                && let Some(next) = drawn.get(index + 1)
            {
                let up = !drawn[index].up;
                let lift = if up { 1.2 } else { -1.2 };
                for pitch in &note.pitches {
                    let step = pitch.step(staff.clef) as f32 + lift;
                    let from = s.at(drawn[index].x + 0.5, step);
                    let to = s.at(next.x - 0.5, step);
                    s.slur(from, to, up);
                }
            }
        }
        placed.push(drawn);
    }
    for &(span, voice, from, to) in &staff.spans {
        let notes = &placed[voice][from..=to];
        let (first, last) = (&notes[0], &notes[notes.len() - 1]);
        let top = notes.iter().map(|n| n.top).fold(8.0, f32::max);
        match span {
            Span::Slur => {
                let top = notes.iter().map(|n| n.top).fold(f32::MIN, f32::max) + 1.6;
                s.slur(s.at(first.x, top), s.at(last.x, top), true);
            }
            Span::Tuplet(number) => s.tuplet(first.x - 0.6, last.x + 0.6, top + 2.0, number),
            Span::Cresc | Span::Dim => {
                let dynamic = staff.voices[voice][from].dynamic.is_some();
                let start = first.x + if dynamic { 2.2 } else { -0.5 };
                let marked = staff.voices[voice][to].dynamic.is_some();
                let end = last.x + if marked { -2.0 } else { 1.0 };
                s.hairpin(start, end, -5.0, span == Span::Cresc);
            }
            Span::Octave => {
                let step = top.max(10.0) + 2.0;
                s.word(first.x, step, "8va");
                s.dashes(first.x + 1.8, last.x + 1.2, step);
            }
            Span::Volta(number) => {
                s.volta(first.x - 1.4, last.x + 1.6, 13.5);
                s.label(first.x - 0.2, 12.2, number);
            }
        }
    }
    // Ce qui se pose à un instant, note ou non.
    let end_of = |at: u32| layout.bars.get(&at).copied().unwrap_or(layout.width - 1.5);
    for (at, element) in &staff.elements {
        let column = layout.notes.get(at).copied();
        match element {
            Element::Bar(bar) => {
                let x = layout.bars[at];
                match bar {
                    Bar::Single => s.bar(x),
                    Bar::Final => s.final_bar(x),
                    Bar::Open => s.repeat(x - 0.8, true),
                    Bar::Close => s.repeat(x + 0.8, false),
                }
            }
            Element::Time(count, unit) => s.time(layout.times[at], *count, *unit),
            Element::Common => s.text(s.at(layout.times[at], 4.0), "C", 3.4, false, true),
            Element::Word(text, above) => {
                let text = text.replace('_', " ");
                // Sans note à cet instant, le mot finit la mesure.
                let x = column.map_or(end_of(*at) - 4.0, |x| x + 0.5);
                let x = x.max(text.chars().count() as f32 * 0.42 + 0.6);
                s.word(x, if *above { 12.8 } else { -6.0 }, &text);
            }
            Element::Tempo(text) => {
                s.tempo_note(5.0, 9);
                s.text(s.at(8.2, 10.5), &format!("= {text}"), 2.0, false, false);
            }
            Element::Number(text) => {
                let x = layout.bars.get(at).map_or(1.5, |bar| bar + 0.8);
                s.label(x, 11.0, text);
            }
            Element::ToCoda => s.coda(end_of(*at) - 1.6, 12.6),
            Element::Closing(text) => {
                s.word(end_of(*at) - 4.5, -5.0, &text.replace('_', " "));
            }
            Element::Multi(bars) => {
                let x = column.unwrap_or_default();
                s.multi_rest(x - 3.5, x + 3.5);
                s.text(s.at(x, 9.6), &bars.to_string(), 2.2, false, true);
            }
            Element::Pedal(down) => {
                if *down {
                    s.word(column.unwrap_or(5.0) + 0.5, -5.5, "Ped.");
                } else {
                    s.text(s.at(end_of(*at), -5.5), "*", 3.0, false, true);
                }
            }
            Element::Segno => s.segno(column.unwrap_or(end_of(*at)), 12.6),
            Element::Coda => s.coda(column.unwrap_or(end_of(*at) - 1.0), 12.6),
        }
    }
}

/// Les signes d'une note ; `next` : la suivante de sa voix.
fn decorate(note: &Note, place: &Drawn, next: Option<&Drawn>, s: &mut Sketch) {
    let x = place.x;
    // Du côté de la tête, à l'opposé de la hampe.
    let head = |distance: f32| {
        if place.up {
            place.low as f32 - distance
        } else {
            place.high as f32 + distance
        }
    };
    let above = |distance: f32| place.top.max(8.0) + distance;
    let below = |distance: f32| place.bottom.min(0.0) - distance;
    for &mark in &note.marks {
        match mark {
            "acc" => s.accent(x, head(3.5)),
            "marc" => s.marcato(x, place.top + 2.5),
            "stac" => s.staccato(x, head(2.2)),
            "wedge" => s.wedge(x, head(2.5)),
            "ten" => s.tenuto(x, head(2.2)),
            "ferm" => s.fermata(x, above(2.0), false),
            "fermb" => s.fermata(x, below(3.0), true),
            "tr" => s.text(s.at(x, above(3.0)), "tr", 2.4, true, true),
            "mord" => s.mordent(x, above(3.0), false),
            "lmord" => s.mordent(x, above(3.0), true),
            "turn" => s.turn(x, above(3.0)),
            "trem" => s.tremolo(x, if place.up { place.high } else { place.low }, place.up),
            "arp" => s.arpeggio(x - 2.0, place.low as f32 - 0.5, place.high as f32 + 0.5),
            "gliss" => {
                if let Some(next) = next {
                    let rise = (next.low - place.low).signum() as f32 * 0.5;
                    let from = s.at(x + 1.2, place.low as f32 + rise);
                    let to = s.at(next.x - 1.2, next.low as f32 - rise);
                    s.glissando(from, to);
                }
            }
            "vib" => {
                let end = next.map_or(x + 3.0, |next| next.x - 1.2);
                s.wavy(x - 0.5, end, above(2.0));
            }
            _ => {}
        }
    }
    let mut graces = Vec::new();
    for (rank, (pitch, slashed)) in note.graces.iter().enumerate() {
        let at = x - 1.7 * (note.graces.len() - rank) as f32 - 0.3;
        let clef_step = pitch.step(Clef::Treble);
        graces.push((at, clef_step, *slashed));
    }
    match graces.as_slice() {
        [] => {}
        [(at, step, slashed)] => s.grace(*at, *step, *slashed),
        _ => {
            let notes: Vec<(f32, i32, i32, usize)> =
                graces.iter().map(|g| (g.0, g.1, g.1, 2)).collect();
            for g in &graces {
                s.small_head(g.0, g.1);
            }
            s.beam(&notes, true, 0.62);
        }
    }
    if let Some(dynamic) = note.dynamic {
        s.dynamic(x, below(4.5).max(-7.0), dynamic);
    }
    if let Some(label) = note.label {
        // Au-dessus de la portée pour une note qui y est déjà.
        let step = if place.low > 8 { above(3.0) } else { -6.5 };
        s.label(x, step, label);
    }
    if let Some(finger) = note.finger {
        s.label(x, above(2.5), finger);
    }
}
