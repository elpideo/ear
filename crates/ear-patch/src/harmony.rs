//! Tonalité et grille d'accords d'un morceau.
//!
//! La tonalité dit dans quelle gamme le morceau est écrit : « Do majeur »,
//! « La mineur ». La grille dit quel accord sonne à chaque mesure :
//!
//! ```text
//! C Am F G             // avant la première section : pour les autres
//! A: C Am F G7
//! B, pont:             // une même grille pour deux sections
//!   F G [Em Am] Dm7@2
//! fin: C _ _ ~
//! ```
//!
//! - un accord par mesure : `C Am F G` en dure quatre ;
//! - `[Em Am]` : deux accords dans une mesure ; `| F G | C |` : la même
//!   chose, écrite avec des barres de mesure ;
//! - `Dm7@2` : l'accord tient deux mesures ; `_` ou `%` : l'accord d'avant
//!   tient une mesure de plus ;
//! - `C!4` : quatre fois de suite ; `!` seul : une fois de plus ;
//! - `~` ou `-` : pas d'accord ;
//! - `//` : commentaire jusqu'à la fin de la ligne.
//!
//! Un accord s'écrit par son nom, à l'anglaise (`C`, `F#m7`, `Bb`) ou à la
//! française (`Do`, `Fa#m7`, `Sib`), ou par son degré dans la tonalité, en
//! chiffres romains : `I IV V` sont majeurs, `ii vi` mineurs, `bVII` est
//! abaissé d'un demi-ton. Écrite en degrés, la grille suit la tonalité.
//! Après le nom : `m`, `7`, `maj7`, `m7`, `dim`, `aug`, `sus2`, `sus4`, `6`,
//! `9`, `add9`… et `/E` pour la note de basse.
//!
//! Comme un motif (voir [`crate::pattern`]), la grille d'une section repart
//! du début à chaque passage et tourne jusqu'à sa fin. Là où elle ne dit
//! rien, l'accord est celui de la tonalité.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::form::{FormPart, MAX_SONG_BARS};
use crate::pattern::{DEFAULT_OCTAVE, pattern_sections};
use crate::program::ProgramError;

/// Demi-tons des sept notes naturelles, de do à si.
const NATURALS: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Noms des sept notes naturelles, à l'anglaise et à la française.
const LETTERS: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
const FRENCH: [&str; 7] = ["Do", "Ré", "Mi", "Fa", "Sol", "La", "Si"];
/// Rang, parmi les notes naturelles, de la tonique de chaque tonalité
/// majeure puis mineure : ré bémol majeur, mais do dièse mineur.
const MAJOR_TONICS: [usize; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
const MINOR_TONICS: [usize; 12] = [0, 0, 1, 2, 2, 3, 3, 4, 4, 5, 6, 6];
/// Chiffres romains des sept degrés.
const ROMANS: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
/// Plus grande imbrication de crochets dans une grille.
const MAX_DEPTH: usize = 8;
/// Plus grand nombre d'accords d'une grille.
const MAX_CHORDS: usize = 4096;
/// Marge sur une position, en temps.
const NEAR: f64 = 1e-9;

/// Mode d'une tonalité.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    #[default]
    Major,
    Minor,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Major, Mode::Minor];

    /// Demi-tons des sept degrés de la gamme, depuis la tonique : la gamme
    /// majeure, ou la gamme mineure naturelle.
    pub fn scale(self) -> [u8; 7] {
        match self {
            Mode::Major => [0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => [0, 2, 3, 5, 7, 8, 10],
        }
    }

    /// Nom du mode, en français.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Major => "majeur",
            Mode::Minor => "mineur",
        }
    }
}

/// Tonalité du morceau : sa tonique et son mode. Do majeur d'office.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Key {
    /// Tonique, en demi-tons depuis do (0 à 11).
    tonic: u8,
    mode: Mode,
}

/// Écrit la note de rang `letter` parmi les notes naturelles, qui sonne
/// `pitch` demi-tons au-dessus de do, avec les noms `names` ; `None` s'il y
/// faut plus d'une altération.
fn spell(names: &[&str; 7], letter: usize, pitch: u8) -> Option<String> {
    let offset = (i32::from(pitch) - i32::from(NATURALS[letter])).rem_euclid(12);
    let accidental = match offset {
        0 => "",
        1 => "#",
        11 => "b",
        _ => return None,
    };
    Some(format!("{}{accidental}", names[letter]))
}

impl Key {
    /// Tonalité de tonique `tonic`, en demi-tons depuis do.
    pub fn new(tonic: u8, mode: Mode) -> Self {
        Self {
            tonic: tonic % 12,
            mode,
        }
    }

    /// Tonique, en demi-tons depuis do (0 à 11).
    pub fn tonic(&self) -> u8 {
        self.tonic
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Rang de la tonique parmi les notes naturelles.
    fn letter(&self) -> usize {
        let tonics = match self.mode {
            Mode::Major => MAJOR_TONICS,
            Mode::Minor => MINOR_TONICS,
        };
        tonics[usize::from(self.tonic)]
    }

    /// Nom de la tonalité, en français : « Do majeur », « Fa# mineur ».
    pub fn name(&self) -> String {
        let tonic = spell(&FRENCH, self.letter(), self.tonic).unwrap_or_default();
        format!("{tonic} {}", self.mode.name())
    }

    /// La même tonalité, `semitones` demi-tons plus haut.
    pub fn transposed(&self, semitones: i32) -> Self {
        let tonic = (i32::from(self.tonic) + semitones).rem_euclid(12);
        Self::new(tonic as u8, self.mode)
    }

    /// Hauteur, en demi-tons depuis do, de la note du degré `degree` (de 0
    /// pour la tonique à 6), haussée de `alter` demi-tons, et son nom.
    fn degree(&self, degree: usize, alter: i32) -> (u8, String) {
        let natural = i32::from(self.tonic) + i32::from(self.mode.scale()[degree]);
        let pitch = (natural + alter).rem_euclid(12) as u8;
        let letter = (self.letter() + degree) % 7;
        (pitch, note_name(letter, pitch, alter < 0))
    }

    /// Note MIDI du degré `degree` de la gamme (1 pour la tonique, jusqu'à
    /// 7), dans l'octave de la tonique, celle-ci dans l'octave 3.
    pub fn note(&self, degree: u8) -> i32 {
        let degree = usize::from(degree.clamp(1, 7)) - 1;
        root_note(self.tonic) + i32::from(self.mode.scale()[degree])
    }

    /// Accord de la tonalité : celui du premier degré.
    pub fn chord(&self) -> Chord {
        let quality = match self.mode {
            Mode::Major => "",
            Mode::Minor => "m",
        };
        let (root, name) = self.degree(0, 0);
        Chord::build(root, &name, quality, None, *self)
            .expect("la qualité d'un accord parfait est connue")
    }
}

/// Note MIDI de la hauteur `pitch` (en demi-tons depuis do) dans l'octave
/// où se rangent les fondamentales.
fn root_note(pitch: u8) -> i32 {
    (DEFAULT_OCTAVE + 1) * 12 + i32::from(pitch)
}

/// Nom à l'anglaise de la note de rang `letter` qui sonne `pitch` ; s'il y
/// faut plus d'une altération, le nom courant de cette hauteur, avec un bémol
/// si `flat`.
fn note_name(letter: usize, pitch: u8, flat: bool) -> String {
    const SHARPS: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    const FLATS: [&str; 12] = [
        "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
    ];
    spell(&LETTERS, letter, pitch).unwrap_or_else(|| {
        let names = if flat { FLATS } else { SHARPS };
        names[usize::from(pitch % 12)].to_owned()
    })
}

impl std::fmt::Display for Key {
    /// La tonalité comme on l'écrit dans un fichier : `C`, `F#m`, `Bb`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tonic = spell(&LETTERS, self.letter(), self.tonic).unwrap_or_default();
        let minor = if self.mode == Mode::Minor { "m" } else { "" };
        write!(f, "{tonic}{minor}")
    }
}

impl std::str::FromStr for Key {
    type Err = String;

    /// Lit `C`, `F#m`, `Bb`, ou en toutes lettres « la mineur », « Sib
    /// majeur ».
    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("tonalité « {text} » : attendue comme C, F#m ou « la mineur »");
        let text = text.trim();
        for (tonic, length) in roots(text) {
            let mode = match text[length..].trim().to_lowercase().as_str() {
                "" | "maj" | "major" | "majeur" => Mode::Major,
                "m" | "min" | "minor" | "mineur" => Mode::Minor,
                _ => continue,
            };
            return Ok(Self::new(tonic.pitch, mode));
        }
        Err(wrong())
    }
}

impl TryFrom<String> for Key {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Key> for String {
    fn from(key: Key) -> String {
        key.to_string()
    }
}

/// Note lue en tête d'un mot : sa hauteur, et son nom à l'anglaise.
struct Root {
    /// Demi-tons depuis do (0 à 11).
    pitch: u8,
    name: String,
}

/// Altération écrite à `text` : demi-tons, et longueur en octets.
fn accidental(text: &str) -> (i32, usize) {
    match text.chars().next() {
        Some('#') => (1, 1),
        Some('♯') => (1, '♯'.len_utf8()),
        Some('b') => (-1, 1),
        Some('♭') => (-1, '♭'.len_utf8()),
        _ => (0, 0),
    }
}

/// Les façons de lire une note en tête de `text`, à la française puis à
/// l'anglaise, chacune avec sa longueur en octets : « Fa » ou « F », la suite
/// du mot dit laquelle est la bonne.
fn roots(text: &str) -> Vec<(Root, usize)> {
    let mut found = Vec::new();
    let mut read = |letter: usize, length: usize| {
        let (shift, extra) = accidental(&text[length..]);
        let pitch = (i32::from(NATURALS[letter]) + shift).rem_euclid(12) as u8;
        let sign = ["b", "", "#"][(shift + 1) as usize];
        let name = format!("{}{sign}", LETTERS[letter]);
        found.push((Root { pitch, name }, length + extra));
    };
    let lower = text.to_lowercase();
    for (letter, name) in ["do", "ré", "mi", "fa", "sol", "la", "si"]
        .into_iter()
        .enumerate()
    {
        // « Re » se lit comme « Ré ».
        let plain = name.replace('é', "e");
        for name in [name, plain.as_str()] {
            // Les minuscules gardent ici leur longueur en octets.
            if lower.starts_with(name) && text.is_char_boundary(name.len()) {
                read(letter, name.len());
                break;
            }
        }
    }
    let first = text.chars().next().map(|c| c.to_ascii_uppercase());
    if let Some(letter) = LETTERS
        .iter()
        .position(|name| first.is_some_and(|c| name.starts_with(c)))
    {
        read(letter, 1);
    }
    found
}

/// Degré écrit en chiffres romains en tête de `text` : son rang (de 0 à 6),
/// s'il est écrit en minuscules, et sa longueur en octets. Le plus long
/// l'emporte : « VII » avant « VI » et « V ».
fn roman(text: &str) -> Option<(usize, bool, usize)> {
    let length = text
        .find(|c: char| !matches!(c, 'i' | 'v' | 'I' | 'V'))
        .unwrap_or(text.len());
    let word = &text[..length];
    let lower = word.chars().all(|c| c.is_ascii_lowercase());
    if !lower && !word.chars().all(|c| c.is_ascii_uppercase()) {
        return None;
    }
    let degree = ROMANS
        .iter()
        .position(|name| name.eq_ignore_ascii_case(word))?;
    Some((degree, lower, length))
}

/// Degré de la tonalité écrit en tête de `text`, comme dans un motif :
/// `V`, `bVII`, `#iv`. Son rang (de 0 à 6), ses demi-tons en plus ou en
/// moins, s'il est écrit en minuscules, et sa longueur en octets.
pub(crate) fn key_degree(text: &str) -> Option<(usize, i32, bool, usize)> {
    let (alter, prefix) = accidental(text);
    let (degree, lower, length) = roman(&text[prefix..])?;
    Some((degree, alter, lower, prefix + length))
}

/// Notes d'une qualité d'accord au-dessus de la fondamentale : pour chacune,
/// son degré (3 pour la tierce, 9 pour la neuvième) et ses demi-tons.
type Tones = &'static [(u8, u8)];

/// Qualités d'accord : le nom retenu, ses autres écritures, ses notes.
const QUALITIES: &[(&str, &[&str], Tones)] = &[
    ("", &["M", "maj", "Maj"], &[(3, 4), (5, 7)]),
    ("m", &["min", "-"], &[(3, 3), (5, 7)]),
    ("dim", &["°", "o"], &[(3, 3), (5, 6)]),
    ("aug", &["+"], &[(3, 4), (5, 8)]),
    ("5", &[], &[(5, 7)]),
    ("sus2", &[], &[(2, 2), (5, 7)]),
    ("sus4", &["sus"], &[(4, 5), (5, 7)]),
    ("6", &[], &[(3, 4), (5, 7), (6, 9)]),
    ("m6", &["min6", "-6"], &[(3, 3), (5, 7), (6, 9)]),
    ("7", &[], &[(3, 4), (5, 7), (7, 10)]),
    (
        "maj7",
        &["M7", "Maj7", "Δ", "Δ7"],
        &[(3, 4), (5, 7), (7, 11)],
    ),
    ("m7", &["min7", "-7"], &[(3, 3), (5, 7), (7, 10)]),
    (
        "mM7",
        &["mmaj7", "mMaj7", "m(maj7)", "minmaj7", "-Δ"],
        &[(3, 3), (5, 7), (7, 11)],
    ),
    ("dim7", &["°7", "o7"], &[(3, 3), (5, 6), (7, 9)]),
    (
        "m7b5",
        &["ø", "ø7", "m7(b5)", "-7b5"],
        &[(3, 3), (5, 6), (7, 10)],
    ),
    ("7sus4", &["7sus"], &[(4, 5), (5, 7), (7, 10)]),
    ("7b5", &[], &[(3, 4), (5, 6), (7, 10)]),
    ("7#5", &["+7", "aug7"], &[(3, 4), (5, 8), (7, 10)]),
    ("add9", &[], &[(3, 4), (5, 7), (9, 14)]),
    ("madd9", &[], &[(3, 3), (5, 7), (9, 14)]),
    ("69", &["6/9"], &[(3, 4), (5, 7), (6, 9), (9, 14)]),
    ("m69", &["m6/9"], &[(3, 3), (5, 7), (6, 9), (9, 14)]),
    ("9", &[], &[(3, 4), (5, 7), (7, 10), (9, 14)]),
    (
        "maj9",
        &["M9", "Maj9", "Δ9"],
        &[(3, 4), (5, 7), (7, 11), (9, 14)],
    ),
    ("m9", &["min9", "-9"], &[(3, 3), (5, 7), (7, 10), (9, 14)]),
    ("7b9", &[], &[(3, 4), (5, 7), (7, 10), (9, 13)]),
    ("7#9", &[], &[(3, 4), (5, 7), (7, 10), (9, 15)]),
    ("11", &[], &[(3, 4), (5, 7), (7, 10), (9, 14), (11, 17)]),
    (
        "m11",
        &["min11", "-11"],
        &[(3, 3), (5, 7), (7, 10), (9, 14), (11, 17)],
    ),
    ("13", &[], &[(3, 4), (5, 7), (7, 10), (9, 14), (13, 21)]),
];

/// Qualité écrite `text` : son nom retenu et ses notes.
fn quality(text: &str) -> Option<(&'static str, Tones)> {
    QUALITIES
        .iter()
        .find(|(name, others, _)| *name == text || others.contains(&text))
        .map(|&(name, _, tones)| (name, tones))
}

/// Un accord de la grille.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    /// Son nom, à l'anglaise : `Am7`, `G/B`.
    name: String,
    /// Fondamentale, en demi-tons depuis do (0 à 11).
    root: u8,
    /// Ses notes, en demi-tons au-dessus de la fondamentale, celle-ci
    /// comprise, de la plus grave à la plus aiguë.
    tones: Vec<u8>,
    /// Demi-tons de chacun de ses sept degrés au-dessus de la fondamentale :
    /// ses notes, et entre elles celles de la tonalité.
    steps: [u8; 7],
    /// Note de basse (`/E`), en demi-tons depuis do.
    bass: Option<u8>,
}

impl Chord {
    /// Lit un accord écrit par son nom (`C`, `Fa#m7`, `G/B`) ou par son
    /// degré dans la tonalité `key` (`IV`, `ii7`, `bVII`).
    pub fn parse(text: &str, key: Key) -> Result<Chord, String> {
        let unknown = || format!("« {text} » : accord inconnu");
        // Le degré : en minuscules, l'accord est mineur.
        if let Some((degree, alter, lower, length)) = key_degree(text) {
            let (root, name) = key.degree(degree, alter);
            let written = &text[length..];
            return Self::with_bass(root, &name, written, lower, key).ok_or_else(unknown);
        }
        roots(text)
            .into_iter()
            .find_map(|(root, length)| {
                Self::with_bass(root.pitch, &root.name, &text[length..], false, key)
            })
            .ok_or_else(unknown)
    }

    /// Accord de fondamentale `root`, nommée `name`, dont la suite du mot
    /// est `written` : sa qualité, puis sa basse derrière une barre. `minor` :
    /// il est écrit par un degré en minuscules, qui le rend mineur.
    fn with_bass(root: u8, name: &str, written: &str, minor: bool, key: Key) -> Option<Chord> {
        let quality = |written: &str| match written {
            _ if !minor => written.to_owned(),
            "" => "m".to_owned(),
            _ if written.starts_with(|c: char| c.is_ascii_digit()) => format!("m{written}"),
            _ if written.starts_with("maj") || written.starts_with("M7") => "mM7".to_owned(),
            _ => written.to_owned(),
        };
        // « 6/9 » est une qualité, pas une basse.
        if let Some(chord) = Self::build(root, name, &quality(written), None, key) {
            return Some(chord);
        }
        let (written, bass) = written.rsplit_once('/')?;
        let bass = match key_degree(bass) {
            Some((degree, alter, _, length)) if length == bass.len() => key.degree(degree, alter),
            _ => roots(bass)
                .into_iter()
                .find(|(_, length)| *length == bass.len())
                .map(|(root, _)| (root.pitch, root.name))?,
        };
        Self::build(root, name, &quality(written), Some(bass), key)
    }

    /// Accord de fondamentale `root`, nommée `name`, de qualité `written`
    /// et de basse `bass` (sa hauteur et son nom), dans la tonalité `key`.
    fn build(
        root: u8,
        name: &str,
        written: &str,
        bass: Option<(u8, String)>,
        key: Key,
    ) -> Option<Chord> {
        let (quality, notes) = quality(written)?;
        let mut tones: Vec<u8> = std::iter::once(0)
            .chain(notes.iter().map(|&(_, semitones)| semitones))
            .collect();
        tones.sort_unstable();
        // Les degrés que l'accord donne : une neuvième est aussi sa seconde.
        let mut steps = [None; 7];
        steps[0] = Some(0);
        for &(degree, semitones) in notes {
            let rank = usize::from(degree - 1) % 7;
            steps[rank].get_or_insert(semitones % 12);
        }
        let mut name = format!("{name}{quality}");
        if let Some((_, bass)) = &bass {
            name = format!("{name}/{bass}");
        }
        Some(Chord {
            name,
            root,
            tones,
            steps: fill_steps(steps, root, quality.starts_with('m'), key),
            bass: bass.map(|(pitch, _)| pitch),
        })
    }

    /// Nom de l'accord, à l'anglaise : `Am7`, `G/B`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Ce que chaque degré de la tonalité `key` (de 0 pour la tonique à 6)
    /// devient sur l'accord : `Some` s'il porte le nom d'une de ses notes,
    /// avec les demi-tons dont elle le hausse ; `None` s'il n'en est pas
    /// une. En la mineur, sur un accord de mi, le sol devient sol dièse
    /// (`Some(1)`) et le la, voisin lui aussi, reste hors de l'accord.
    pub(crate) fn spelled(&self, key: Key) -> [Option<i32>; 7] {
        let mut spelled = [None; 7];
        let letter = self.name.chars().next();
        let root = LETTERS
            .iter()
            .position(|name| name.chars().next() == letter);
        let Some(root) = root else {
            return spelled;
        };
        for &tone in &self.tones {
            // Le degré de l'accord dit le nom de la note : sa tierce est
            // deux noms au-dessus de sa fondamentale.
            let Some(rank) = self.steps.iter().position(|&step| step == tone % 12) else {
                continue;
            };
            let degree = (root + rank + 7 - key.letter()) % 7;
            let natural = i32::from(key.tonic) + i32::from(key.mode.scale()[degree]);
            let pitch = i32::from(self.root) + i32::from(tone);
            let alter = (pitch - natural + 6).rem_euclid(12) - 6;
            if alter.abs() <= 1 {
                spelled[degree] = Some(alter);
            }
        }
        spelled
    }

    /// Fondamentale, en demi-tons depuis do (0 à 11).
    pub fn root(&self) -> u8 {
        self.root
    }

    /// Note de basse, en demi-tons depuis do : la fondamentale, sauf pour un
    /// accord écrit avec sa basse (`C/E`).
    pub fn bass(&self) -> u8 {
        self.bass.unwrap_or(self.root)
    }

    /// Note MIDI du degré `degree` de l'accord, compté depuis sa
    /// fondamentale (1), elle-même dans l'octave 3 : 3 pour sa tierce, 5
    /// pour sa quinte, 8 pour l'octave, 9 pour la neuvième. Entre les notes
    /// de l'accord, les degrés sont ceux de la tonalité.
    pub fn degree(&self, degree: u8) -> i32 {
        let rank = usize::from(degree.max(1)) - 1;
        root_note(self.root) + i32::from(self.steps[rank % 7]) + 12 * (rank / 7) as i32
    }

    /// Notes MIDI de l'accord entier, de la plus grave à la plus aiguë,
    /// depuis sa fondamentale dans l'octave 3. Écrit avec sa basse, il part
    /// d'elle : `C/E` est renversé, `C/D` reçoit un ré dessous.
    pub fn notes(&self) -> Vec<i32> {
        let root = root_note(self.root);
        let mut notes: Vec<i32> = self
            .tones
            .iter()
            .map(|&tone| root + i32::from(tone))
            .collect();
        let Some(bass) = self.bass else {
            return notes;
        };
        match notes
            .iter()
            .position(|note| note.rem_euclid(12) == i32::from(bass))
        {
            // Les notes sous la basse passent une octave plus haut.
            Some(at) => {
                for note in &mut notes[..at] {
                    *note += 12;
                }
                notes.rotate_left(at);
            }
            None => {
                let below = (root - i32::from(bass)).rem_euclid(12);
                notes.insert(0, root - if below == 0 { 12 } else { below });
            }
        }
        notes
    }
}

/// Complète les degrés qu'un accord ne donne pas : entre deux de ses notes,
/// ceux de la tonalité `key` s'ils y tiennent juste, sinon ceux de la gamme
/// mineure (accord `minor`) ou majeure bâtie sur sa fondamentale `root`.
fn fill_steps(steps: [Option<u8>; 7], root: u8, minor: bool, key: Key) -> [u8; 7] {
    let fallback = if minor { Mode::Minor } else { Mode::Major }.scale();
    // Les notes de la tonalité, en demi-tons au-dessus de la fondamentale.
    let mut scale = key
        .mode
        .scale()
        .map(|step| (key.tonic + step + 12 - root) % 12);
    scale.sort_unstable();
    let mut filled = [0; 7];
    let mut from = 0;
    while from < 7 {
        // `from` est donné ; `to` est le prochain degré donné, ou l'octave.
        let to = (from + 1..7)
            .find(|&rank| steps[rank].is_some())
            .unwrap_or(7);
        let low = steps[from].unwrap_or(0);
        let high = steps.get(to).copied().flatten().unwrap_or(12);
        filled[from] = low;
        let missing = to - from - 1;
        let between: Vec<u8> = scale
            .iter()
            .copied()
            .filter(|&step| low < step && step < high)
            .collect();
        for (rank, slot) in (from + 1..to).enumerate() {
            let step = fallback[slot];
            filled[slot] = match between.len() == missing {
                true => between[rank],
                // Au besoin, à égale distance des deux notes qui l'entourent.
                false if low < step && step < high => step,
                false => low + (high - low) * (rank as u8 + 1) / (missing as u8 + 1),
            };
        }
        from = to;
    }
    filled
}

/// Un accord de la grille déroulée, à sa place dans le morceau.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordSpan {
    /// Début et fin, en temps depuis le début du morceau.
    pub start: f64,
    pub end: f64,
    /// `None` : pas d'accord (`~`).
    pub chord: Option<Chord>,
    /// Place du mot dans le texte de la grille, en octets.
    pub span: Range<usize>,
}

/// Élément lu dans une grille : un accord (ou son absence), ou un groupe
/// entre crochets, dont les éléments se partagent la place selon leur poids.
#[derive(Clone, Debug)]
enum Item {
    Chord(Option<Chord>, Range<usize>),
    Group(Vec<(Item, u64)>),
}

/// Grille d'une section, lue : sa longueur en mesures, et ses accords avec
/// leur début et leur fin, en mesures.
#[derive(Clone, Debug, Default, PartialEq)]
struct Block {
    bars: u64,
    chords: Vec<ChordSpan>,
}

/// Lecteur du texte d'une grille, commentaires retirés.
struct Reader<'a> {
    code: &'a str,
    /// Place du début de `code` dans le texte complet.
    offset: usize,
    position: usize,
    key: Key,
    count: usize,
    /// La mesure en cours de lecture commence par « % » ou « _ » : elle
    /// reprend celle d'avant.
    resumes: bool,
}

impl<'a> Reader<'a> {
    fn error<T>(&self, span: Range<usize>, message: impl Into<String>) -> Result<T, ProgramError> {
        Err(ProgramError {
            span: span.start + self.offset..span.end + self.offset,
            message: message.into(),
        })
    }

    fn rest(&self) -> &'a str {
        &self.code[self.position..]
    }

    fn skip(&mut self) {
        let rest = self.rest();
        self.position += rest.len() - rest.trim_start().len();
    }

    /// Nombre écrit derrière `@` ou `!`, de 1 à `MAX_SONG_BARS` ; `None`
    /// s'il n'y en a pas.
    fn number(&mut self) -> Result<Option<u64>, ProgramError> {
        let at = self.position;
        let rest = self.rest();
        let length = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if length == 0 {
            return Ok(None);
        }
        self.position += length;
        match rest[..length].parse::<u64>() {
            Ok(value) if (1..=MAX_SONG_BARS).contains(&value) => Ok(Some(value)),
            _ => self.error(
                at - 1..self.position,
                format!("nombre attendu de 1 à {MAX_SONG_BARS}"),
            ),
        }
    }

    /// Éléments jusqu'à `close` (ou la fin du texte), avec leur poids. Une
    /// barre de mesure arrête la suite : `bars` dit si elle est admise ici.
    fn items(
        &mut self,
        close: Option<char>,
        bars: bool,
        depth: usize,
    ) -> Result<Vec<(Item, u64)>, ProgramError> {
        let mut items: Vec<(Item, u64)> = Vec::new();
        loop {
            self.skip();
            let at = self.position;
            let Some(first) = self.rest().chars().next() else {
                if close.is_some() {
                    return self.error(at..at, "« ] » manquant");
                }
                break;
            };
            let item = match first {
                ']' if close.is_some() => {
                    self.position += 1;
                    break;
                }
                ']' => return self.error(at..at + 1, "« ] » en trop"),
                '|' if bars => break,
                '|' => {
                    return self.error(
                        at..at + 1,
                        "une barre de mesure ne s'écrit pas entre crochets",
                    );
                }
                '_' | '%' if bars && items.is_empty() && !self.resumes => {
                    self.position += 1;
                    self.resumes = true;
                    continue;
                }
                '!' if self.rest()[1..].starts_with(|c: char| !c.is_ascii_digit())
                    || self.rest().len() == 1 =>
                {
                    self.position += 1;
                    let Some(last) = items.last().cloned() else {
                        return self.error(
                            at..at + 1,
                            "« ! » répète l'accord d'avant : il n'y en a pas",
                        );
                    };
                    items.push(last);
                    continue;
                }
                '_' | '%' => {
                    self.position += 1;
                    let Some(last) = items.last_mut() else {
                        return self.error(
                            at..at + 1,
                            format!("« {first} » prolonge l'accord d'avant : il n'y en a pas"),
                        );
                    };
                    last.1 += 1;
                    continue;
                }
                '[' => {
                    self.position += 1;
                    if depth == MAX_DEPTH {
                        return self.error(at..at + 1, "trop de crochets imbriqués");
                    }
                    Item::Group(self.items(Some(']'), false, depth + 1)?)
                }
                '@' | '!' => {
                    return self.error(
                        at..at + 1,
                        format!("« {first} » suit un accord : il n'y en a pas"),
                    );
                }
                _ => {
                    let rest = self.rest();
                    let length = rest
                        .find(|c: char| c.is_whitespace() || "[]|@!".contains(c))
                        .unwrap_or(rest.len());
                    let word = &rest[..length];
                    let span = at..at + length;
                    self.position += length;
                    let chord = match word {
                        "~" | "-" => None,
                        _ => match Chord::parse(word, self.key) {
                            Ok(chord) => Some(chord),
                            Err(message) => return self.error(span, message),
                        },
                    };
                    Item::Chord(chord, span.start + self.offset..span.end + self.offset)
                }
            };
            let (mut weight, mut times) = (1, 1);
            while let Some(mark @ ('@' | '!')) = self.rest().chars().next() {
                self.position += 1;
                match (mark, self.number()?) {
                    ('@', Some(value)) => weight = value,
                    ('@', None) => {
                        let span = self.position - 1..self.position;
                        return self.error(span, "longueur attendue après @");
                    }
                    (_, Some(value)) => times = value,
                    // `!` seul : une fois de plus.
                    (_, None) => times += 1,
                }
            }
            self.count += times as usize;
            if self.count > MAX_CHORDS {
                return self.error(at..self.position, "grille trop longue");
            }
            items.extend(std::iter::repeat_n((item, weight), times as usize));
        }
        Ok(items)
    }
}

/// Pose `items` entre `start` et `start + width`, en mesures, à parts
/// proportionnelles à leur poids.
fn place(items: &[(Item, u64)], start: f64, width: f64, out: &mut Vec<ChordSpan>) {
    let total: u64 = items.iter().map(|(_, weight)| weight).sum();
    let mut before = 0;
    for (item, weight) in items {
        let from = start + width * before as f64 / total as f64;
        before += weight;
        let to = start + width * before as f64 / total as f64;
        match item {
            Item::Group(inner) => place(inner, from, to - from, out),
            Item::Chord(chord, span) => out.push(ChordSpan {
                start: from,
                end: to,
                chord: chord.clone(),
                span: span.clone(),
            }),
        }
    }
}

/// Lit la grille écrite dans `text[span]`, sans en-tête de section.
fn read_block(text: &str, span: Range<usize>, key: Key) -> Result<Block, ProgramError> {
    // Les commentaires deviennent des blancs : les places ne bougent pas.
    let mut code = String::with_capacity(span.len());
    for line in text[span.clone()].split_inclusive('\n') {
        let kept = line.find("//").unwrap_or(line.len());
        code.push_str(&line[..kept]);
        code.extend(
            line[kept..]
                .bytes()
                .map(|byte| if byte == b'\n' { '\n' } else { ' ' }),
        );
    }
    let mut reader = Reader {
        code: &code,
        offset: span.start,
        position: 0,
        key,
        count: 0,
        resumes: false,
    };
    // Mesures, avec leur longueur : sans barre, chaque élément en est une.
    let mut steps: Vec<(Item, u64)> = Vec::new();
    if code.contains('|') {
        loop {
            let from = reader.position;
            reader.resumes = false;
            let bar = reader.items(None, true, 0)?;
            let ended = reader.rest().is_empty();
            let resumes = reader.resumes || !ended;
            match (bar.len(), steps.last_mut()) {
                // « % » ne reprend qu'une mesure entière.
                (1.., _) if reader.resumes => {
                    return reader.error(
                        from..reader.position,
                        "« % » reprend la mesure d'avant : il s'écrit seul dans la sienne",
                    );
                }
                (1.., _) => steps.push((Item::Group(bar), 1)),
                // Une mesure vide entre deux barres, ou « % », prolonge celle
                // d'avant.
                (0, Some(last)) if resumes => last.1 += 1,
                (0, None) if reader.resumes => {
                    return reader.error(
                        from..reader.position,
                        "« % » reprend la mesure d'avant : il n'y en a pas",
                    );
                }
                (0, _) => {}
            }
            if ended {
                break;
            }
            reader.position += 1;
        }
    } else {
        steps = reader.items(None, false, 0)?;
    }
    let bars: u64 = steps.iter().map(|(_, weight)| weight).sum();
    if bars > MAX_SONG_BARS {
        return Err(ProgramError {
            span,
            message: format!("grille trop longue : plus de {MAX_SONG_BARS} mesures"),
        });
    }
    let mut chords = Vec::new();
    place(&steps, 0.0, bars as f64, &mut chords);
    Ok(Block { bars, chords })
}

/// Grille lue : ce qui précède la première section, puis chaque section.
struct Grid {
    common: Block,
    blocks: Vec<(Vec<String>, Block)>,
}

fn read_grid(text: &str, key: Key) -> Result<Grid, ProgramError> {
    let sections = pattern_sections(text);
    let common = read_block(text, sections.common.clone(), key)?;
    let mut blocks: Vec<(Vec<String>, Block)> = Vec::with_capacity(sections.blocks.len());
    for block in &sections.blocks {
        let twice = |name: &String| blocks.iter().any(|(names, _)| names.contains(name));
        if let Some(name) = block.names.iter().find(|name| twice(name)) {
            return Err(ProgramError {
                span: block.header.clone(),
                message: format!("la section « {name} » est écrite deux fois"),
            });
        }
        let read = read_block(text, block.body.clone(), key)?;
        blocks.push((block.names.clone(), read));
    }
    Ok(Grid { common, blocks })
}

/// Vérifie que `text` se lit comme une grille d'accords.
pub fn check_chords(text: &str) -> Result<(), ProgramError> {
    read_grid(text, Key::default()).map(|_| ())
}

fn gcd(a: u64, b: u64) -> u64 {
    match b {
        0 => a,
        _ => gcd(b, a % b),
    }
}

/// Tonalité et grille d'un morceau, celle-ci déroulée sur sa forme.
#[derive(Clone, Debug, PartialEq)]
pub struct Harmony {
    key: Key,
    /// Accord de la tonalité : celui des endroits où la grille ne dit rien.
    tonic: Chord,
    /// Accords dans l'ordre, sans chevauchement.
    spans: Vec<ChordSpan>,
    /// Ce que couvre la grille déroulée, en temps : elle reprend ensuite.
    /// Nul sans grille.
    length: f64,
    /// Longueur d'une mesure, en temps.
    bar: f64,
}

// Les positions d'une grille sont des nombres finis : l'égalité est totale.
impl Eq for Harmony {}

impl std::hash::Hash for Harmony {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
        for span in &self.spans {
            span.start.to_bits().hash(state);
            span.end.to_bits().hash(state);
            span.chord.as_ref().map(Chord::name).hash(state);
        }
    }
}

impl Default for Harmony {
    fn default() -> Self {
        Self::new(Key::default(), "", &[], f64::from(crate::BEATS_PER_BAR))
    }
}

impl Harmony {
    /// Déroule la grille `text` sur les passages `parts` d'un morceau en
    /// `key`, aux mesures de `bar` temps. Sans passage, le morceau n'a pas
    /// de forme : la grille tourne en boucle sur ce qui précède sa première
    /// section, ou à défaut sur celle-ci. Une grille illisible est laissée
    /// de côté : elle est vérifiée quand elle est donnée.
    pub fn new(key: Key, text: &str, parts: &[FormPart], bar: f64) -> Self {
        let grid = read_grid(text, key).unwrap_or(Grid {
            common: Block::default(),
            blocks: Vec::new(),
        });
        let mut spans = Vec::new();
        // Pose un tour de `block` à `start` (en mesures), jusqu'à `end`.
        let mut lay = |block: &Block, start: f64, end: f64| {
            for chord in &block.chords {
                let from = (start + chord.start) * bar;
                let to = ((start + chord.end).min(end)) * bar;
                if to - from > NEAR {
                    spans.push(ChordSpan {
                        start: from,
                        end: to,
                        ..chord.clone()
                    });
                }
            }
        };
        let mut bars = 0;
        if parts.is_empty() {
            let first = grid.blocks.first().map(|(_, block)| block);
            let block = Some(&grid.common).filter(|block| block.bars > 0).or(first);
            if let Some(block) = block {
                bars = block.bars;
                lay(block, 0.0, bars as f64);
            }
        } else if grid.common.bars > 0 || !grid.blocks.is_empty() {
            for part in parts {
                let written = grid
                    .blocks
                    .iter()
                    .find(|(names, _)| names.contains(&part.name));
                let block = written.map_or(&grid.common, |(_, block)| block);
                let end = part.start + part.bars;
                // La grille de la section tourne jusqu'à la fin du passage.
                let mut turn = part.start;
                while block.bars > 0 && turn < end {
                    lay(block, turn as f64, end as f64);
                    turn += block.bars;
                }
                bars = end;
            }
        }
        Self {
            key,
            tonic: key.chord(),
            spans,
            length: bars as f64 * bar,
            bar,
        }
    }

    /// Tonalité du morceau.
    pub fn key(&self) -> Key {
        self.key
    }

    /// Accords de la grille déroulée, dans l'ordre.
    pub fn spans(&self) -> &[ChordSpan] {
        &self.spans
    }

    /// Le morceau a une grille.
    pub fn has_grid(&self) -> bool {
        self.length > 0.0
    }

    /// Nombre de mesures au bout duquel la grille reprend ; 0 sans grille.
    pub fn bars(&self) -> u64 {
        (self.length / self.bar).round() as u64
    }

    /// Grille qui redit, mesure par mesure, les accords des `bars` mesures
    /// commençant à `start` temps du début du morceau : de quoi les rejouer
    /// ailleurs, depuis le début. Vide sans grille.
    pub fn excerpt(&self, start: f64, bars: u64) -> String {
        if !self.has_grid() {
            return String::new();
        }
        // Assez fin pour les moitiés, les tiers, les quarts et les seizièmes
        // d'une mesure.
        const SLOTS: u64 = 48;
        let slot = self.bar / SLOTS as f64;
        let mut words = Vec::new();
        for bar in 0..bars {
            let from = start + bar as f64 * self.bar;
            let mut runs: Vec<(&str, u64)> = Vec::new();
            for rank in 0..SLOTS {
                let at = from + (rank as f64 + 0.5) * slot;
                let name = self.chord_at(at).map_or("~", Chord::name);
                match runs.last_mut() {
                    Some((last, count)) if *last == name => *count += 1,
                    _ => runs.push((name, 1)),
                }
            }
            let unit = runs
                .iter()
                .fold(SLOTS, |unit, (_, count)| gcd(unit, *count));
            let items: Vec<String> = runs
                .iter()
                .map(|(name, count)| match count / unit {
                    1 => (*name).to_owned(),
                    weight => format!("{name}@{weight}"),
                })
                .collect();
            words.push(match items.as_slice() {
                [only] => only.split('@').next().unwrap_or(only).to_owned(),
                items => format!("[{}]", items.join(" ")),
            });
        }
        words.join(" ")
    }

    /// Accord qui sonne à `beats` temps du début du morceau : celui de la
    /// grille, qui reprend après sa fin, ou celui de la tonalité là où elle
    /// ne dit rien. `None` où elle écrit qu'il n'y en a pas (`~`).
    pub fn chord_at(&self, beats: f64) -> Option<&Chord> {
        if self.length <= 0.0 {
            return Some(&self.tonic);
        }
        let at = beats.rem_euclid(self.length);
        let after = self.spans.partition_point(|span| span.start <= at + NEAR);
        match after.checked_sub(1).map(|rank| &self.spans[rank]) {
            Some(span) if at < span.end - NEAR => span.chord.as_ref(),
            _ => Some(&self.tonic),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_form;

    fn key(text: &str) -> Key {
        text.parse().unwrap()
    }

    fn chord(text: &str) -> Chord {
        Chord::parse(text, Key::default()).unwrap()
    }

    #[test]
    fn a_chord_names_its_notes_among_the_degrees_of_the_key() {
        // En la mineur, mi septième : mi, sol dièse, si, ré.
        let e7 = Chord::parse("E7", key("Am")).unwrap();
        assert_eq!(
            e7.spelled(key("Am")),
            [None, Some(0), None, Some(0), Some(0), None, Some(1)]
        );
        // En do majeur, si bémol : si bémol, ré, fa.
        assert_eq!(
            chord("Bb").spelled(Key::default()),
            [None, Some(0), None, Some(0), None, None, Some(-1)]
        );
        // Écrit en degrés, il porte les mêmes noms.
        assert_eq!(
            chord("bVII").spelled(Key::default()),
            chord("Bb").spelled(Key::default())
        );
        assert_eq!(
            chord("C").spelled(Key::default()),
            [Some(0), None, Some(0), None, Some(0), None, None]
        );
    }

    #[test]
    fn a_key_is_read_written_and_named() {
        assert_eq!(key("C"), Key::default());
        assert_eq!(key("Am"), Key::new(9, Mode::Minor));
        assert_eq!(key("F#m").to_string(), "F#m");
        assert_eq!(key("bb"), Key::new(10, Mode::Major));
        assert_eq!(key("la mineur"), key("Am"));
        assert_eq!(key("Sib majeur").to_string(), "Bb");
        assert_eq!(key("Ré"), Key::new(2, Mode::Major));
        assert_eq!(key("re min"), Key::new(2, Mode::Minor));
        // Fa et F se lisent tous deux ; la suite du mot dit lequel.
        assert_eq!(key("Fa"), key("F"));
        assert_eq!(key("F minor"), key("Fam"));
        assert!("H".parse::<Key>().is_err());
        assert!("C7".parse::<Key>().is_err());
        assert!("".parse::<Key>().is_err());

        // Ré bémol majeur, mais do dièse mineur.
        assert_eq!(Key::new(1, Mode::Major).to_string(), "Db");
        assert_eq!(Key::new(1, Mode::Minor).to_string(), "C#m");
        assert_eq!(Key::default().name(), "Do majeur");
        assert_eq!(key("F#m").name(), "Fa# mineur");
        assert_eq!(key("Bb").name(), "Sib majeur");
        for tonic in 0..12 {
            for mode in Mode::ALL {
                let key = Key::new(tonic, mode);
                assert_eq!(key.to_string().parse(), Ok(key));
                assert_eq!(key.name().parse(), Ok(key));
            }
        }
        assert_eq!(key("A").transposed(5), key("D"));
        assert_eq!(key("Cm").transposed(-1), key("Bm"));
        let json = serde_json::to_string(&key("Ebm")).unwrap();
        assert_eq!(json, "\"Ebm\"");
        assert_eq!(serde_json::from_str::<Key>(&json).unwrap(), key("Ebm"));
    }

    #[test]
    fn the_degrees_of_a_key_are_its_scale() {
        let notes = |key: Key| (1..=7).map(|degree| key.note(degree)).collect::<Vec<_>>();
        assert_eq!(notes(Key::default()), [48, 50, 52, 53, 55, 57, 59]);
        assert_eq!(notes(key("Am")), [57, 59, 60, 62, 64, 65, 67]);
        assert_eq!(key("D").chord().name(), "D");
        assert_eq!(key("F#m").chord().name(), "F#m");
    }

    #[test]
    fn a_chord_is_read_by_its_name() {
        assert_eq!(chord("C").notes(), [48, 52, 55]);
        assert_eq!(chord("Am").notes(), [57, 60, 64]);
        assert_eq!(chord("G7").notes(), [55, 59, 62, 65]);
        assert_eq!(chord("F#m7").notes(), [54, 57, 61, 64]);
        assert_eq!(chord("Bbmaj7").notes(), [58, 62, 65, 69]);
        assert_eq!(chord("Dsus4").notes(), [50, 55, 57]);
        assert_eq!(chord("C9").notes(), [48, 52, 55, 58, 62]);
        assert_eq!(chord("C6/9").name(), "C69");
        assert_eq!(chord("Bdim").notes(), chord("B°").notes());
        // D'autres écritures de la même qualité, et son nom retenu.
        for (written, name) in [
            ("CM7", "Cmaj7"),
            ("C-7", "Cm7"),
            ("Cmin", "Cm"),
            ("C+", "Caug"),
            ("Cø", "Cm7b5"),
            ("Csus", "Csus4"),
            ("c", "C"),
            ("am", "Am"),
        ] {
            assert_eq!(chord(written).name(), name, "{written}");
        }
        // À la française.
        assert_eq!(chord("Do"), chord("C"));
        assert_eq!(chord("Lam7"), chord("Am7"));
        assert_eq!(chord("Sib"), chord("Bb"));
        assert_eq!(chord("Fa#m"), chord("F#m"));
        assert_eq!(chord("Rém"), chord("Dm"));
        assert_eq!(chord("sol7"), chord("G7"));
        // « Fadd9 » est un fa, « Dom7 » un do mineur.
        assert_eq!(chord("Fadd9").root(), 5);
        assert_eq!(chord("Dom7"), chord("Cm7"));
        assert_eq!(chord("Faadd9"), chord("Fadd9"));
        for wrong in ["H", "Cx", "C/", "C/H", "VIII", "Iv", "7"] {
            assert!(Chord::parse(wrong, Key::default()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_chord_is_read_by_its_degree_in_the_key() {
        let name = |text: &str, key: &str| Chord::parse(text, self::key(key)).unwrap().name;
        assert_eq!(name("I", "C"), "C");
        assert_eq!(name("vi", "C"), "Am");
        assert_eq!(name("V7", "C"), "G7");
        assert_eq!(name("ii7", "C"), "Dm7");
        assert_eq!(name("bVII", "C"), "Bb");
        assert_eq!(name("#iv°", "C"), "F#dim");
        assert_eq!(name("Imaj7", "F"), "Fmaj7");
        assert_eq!(name("IV", "F"), "Bb");
        assert_eq!(name("vii°", "D"), "C#dim");
        assert_eq!(name("iii", "E"), "G#m");
        // En mineur, les degrés sont ceux de la gamme mineure naturelle.
        assert_eq!(name("i", "Am"), "Am");
        assert_eq!(name("III", "Am"), "C");
        assert_eq!(name("VII", "Am"), "G");
        assert_eq!(name("V7", "Am"), "E7");
        assert_eq!(name("iv", "Cm"), "Fm");
        assert_eq!(name("VI", "Cm"), "Ab");
        assert_eq!(name("I/V", "C"), "C/G");
        assert_eq!(name("vi/I", "C"), "Am/C");
        assert_eq!(name("ii7/V", "C"), "Dm7/G");
    }

    #[test]
    fn a_bass_inverts_the_chord_or_goes_under_it() {
        assert_eq!(chord("C/E").notes(), [52, 55, 60]);
        assert_eq!(chord("C/G").notes(), [55, 60, 64]);
        assert_eq!(chord("C/D").notes(), [38, 48, 52, 55]);
        assert_eq!(chord("Am/G").notes(), [55, 57, 60, 64]);
        assert_eq!(chord("C/E").bass(), 4);
        assert_eq!(chord("C").bass(), 0);
        assert_eq!(chord("Do/Mi"), chord("C/E"));
    }

    #[test]
    fn the_degrees_of_a_chord_are_its_notes_and_those_of_the_key() {
        let degrees = |text: &str, key: &str| {
            let chord = Chord::parse(text, self::key(key)).unwrap();
            (1..=8)
                .map(|degree| chord.degree(degree))
                .collect::<Vec<_>>()
        };
        // En do majeur : les notes blanches, depuis la fondamentale.
        assert_eq!(degrees("C", "C"), [48, 50, 52, 53, 55, 57, 59, 60]);
        assert_eq!(degrees("Am", "C"), [57, 59, 60, 62, 64, 65, 67, 69]);
        assert_eq!(degrees("G7", "C"), [55, 57, 59, 60, 62, 64, 65, 67]);
        assert_eq!(degrees("Dm", "C"), [50, 52, 53, 55, 57, 59, 60, 62]);
        // Hors de la tonalité, deux de ses notes se disputent la seconde :
        // c'est celle de la gamme de mi majeur.
        assert_eq!(degrees("E7", "C"), [52, 54, 56, 57, 59, 60, 62, 64]);
        // Une quarte suspendue est le quatrième degré, la tierce vient de la
        // tonalité.
        assert_eq!(degrees("Gsus4", "C"), [55, 57, 59, 60, 62, 64, 65, 67]);
        // La neuvième est aussi la seconde.
        assert_eq!(chord("C7b9").degree(2), 49);
        assert_eq!(chord("C").degree(10), 64);
    }

    fn spans(harmony: &Harmony) -> Vec<(f64, f64, String)> {
        harmony
            .spans()
            .iter()
            .map(|span| {
                let name = span.chord.as_ref().map_or("~", Chord::name).to_owned();
                (span.start, span.end, name)
            })
            .collect()
    }

    fn song(chords: &str, form: &str) -> Harmony {
        check_chords(chords).unwrap();
        let form = parse_form(form).unwrap();
        Harmony::new(Key::default(), chords, &form.parts, 4.0)
    }

    #[test]
    fn a_grid_without_a_form_loops() {
        let harmony = song("C Am [F G] C@2 _ ~", "");
        let span = |start, end, name: &str| (start, end, name.to_owned());
        assert_eq!(
            spans(&harmony),
            [
                span(0.0, 4.0, "C"),
                span(4.0, 8.0, "Am"),
                span(8.0, 10.0, "F"),
                span(10.0, 12.0, "G"),
                span(12.0, 24.0, "C"),
                span(24.0, 28.0, "~"),
            ]
        );
        assert_eq!(harmony.bars(), 7);
        assert!(harmony.has_grid());
        let name = |beats| harmony.chord_at(beats).map(Chord::name);
        assert_eq!(name(0.0), Some("C"));
        assert_eq!(name(9.9), Some("F"));
        assert_eq!(name(10.0), Some("G"));
        assert_eq!(name(26.0), None);
        // Après sa fin, elle reprend.
        assert_eq!(name(28.0 + 5.0), Some("Am"));
        assert_eq!(name(-1.0), None);
        // Les places sont celles du texte.
        assert_eq!(&"C Am [F G] C@2 _ ~"[harmony.spans()[2].span.clone()], "F");

        // Sans texte avant la première section, la première section.
        assert_eq!(spans(&song("A: F G\nB: C", "")), spans(&song("F G", "")));
        // Répétitions, et mesures vides de commentaires.
        assert_eq!(song("C!3 G! // et la fin\n F", "").bars(), 6);
        assert_eq!(spans(&song("C ! G", "")), spans(&song("C!2 G", "")));
    }

    #[test]
    fn an_excerpt_says_again_the_chords_of_a_few_bars() {
        let harmony = song("Dm\nA: C [G@3 Am]\nB: F ~ [C Em G]", "A@2 B@3 A@2");
        assert_eq!(harmony.excerpt(0.0, 2), "C [G@3 Am]");
        assert_eq!(harmony.excerpt(8.0, 3), "F ~ [C Em G]");
        // À cheval sur deux sections, et au-delà de la fin : la grille reprend.
        assert_eq!(harmony.excerpt(16.0, 3), "[C Em G] C [G@3 Am]");
        assert_eq!(harmony.excerpt(24.0, 2), "[G@3 Am] C");
        // Rejoué depuis le début, l'extrait donne les mêmes accords.
        let again = song(&harmony.excerpt(8.0, 3), "");
        for beat in 0..12 {
            let at = f64::from(beat) + 0.5;
            assert_eq!(
                again.chord_at(at).map(Chord::name),
                harmony.chord_at(8.0 + at).map(Chord::name)
            );
        }
        // Là où la grille ne dit rien, l'accord de la tonalité ; et rien
        // sans grille.
        assert_eq!(song("A: F", "A@1 B@1").excerpt(0.0, 2), "F C");
        assert_eq!(song("", "A@2").excerpt(0.0, 2), "");
    }

    #[test]
    fn bar_lines_say_what_a_bar_holds() {
        assert_eq!(
            spans(&song("| C | Am | F G | C |", "")),
            spans(&song("C Am [F G] C", ""))
        );
        // Sans barre au début ni à la fin, et une mesure reprise.
        assert_eq!(
            spans(&song("C | % | F G", "")),
            spans(&song("C@2 [F G]", ""))
        );
        assert_eq!(spans(&song("| C | | G |", "")), spans(&song("C@2 G", "")));
        assert_eq!(spans(&song("| C _ _ G |", "")), spans(&song("[C@3 G]", "")));
    }

    #[test]
    fn a_grid_follows_the_form() {
        let harmony = song("Dm\nA: C G\nB, pont: F", "A@4 B@1 solo@2 A@1 pont@1");
        let span = |start, end, name: &str| (start, end, name.to_owned());
        assert_eq!(
            spans(&harmony),
            [
                // La grille de A tourne sur ses quatre mesures.
                span(0.0, 4.0, "C"),
                span(4.0, 8.0, "G"),
                span(8.0, 12.0, "C"),
                span(12.0, 16.0, "G"),
                span(16.0, 20.0, "F"),
                // Une section sans grille : ce qui précède la première.
                span(20.0, 24.0, "Dm"),
                span(24.0, 28.0, "Dm"),
                // Un passage plus court coupe la grille.
                span(28.0, 32.0, "C"),
                span(32.0, 36.0, "F"),
            ]
        );
        assert_eq!(harmony.bars(), 9);
        // Sans rien avant la première section, l'accord de la tonalité.
        let partial = song("A: G", "A@1 B@1");
        assert_eq!(partial.chord_at(0.0).map(Chord::name), Some("G"));
        assert_eq!(partial.chord_at(4.0).map(Chord::name), Some("C"));
        // Une mesure de trois temps.
        let form = parse_form("A@2").unwrap();
        let waltz = Harmony::new(key("Am"), "i V7", &form.parts, 3.0);
        assert_eq!(spans(&waltz), [span(0.0, 3.0, "Am"), span(3.0, 6.0, "E7")]);
    }

    #[test]
    fn without_a_grid_the_chord_is_that_of_the_key() {
        let harmony = Harmony::new(key("Gm"), "  // rien\n", &[], 4.0);
        assert!(!harmony.has_grid());
        assert_eq!(harmony.bars(), 0);
        assert_eq!(harmony.chord_at(17.0).map(Chord::name), Some("Gm"));
        assert_eq!(Harmony::default().chord_at(0.0).map(Chord::name), Some("C"));
        // Une grille illisible est laissée de côté.
        assert!(!Harmony::new(Key::default(), "C [", &[], 4.0).has_grid());
    }

    #[test]
    fn mistakes_are_pointed_at() {
        let error = |text: &str| check_chords(text).unwrap_err();
        assert_eq!(error("C Hm G").span, 2..4);
        assert!(error("C Hm G").message.contains("accord inconnu"));
        assert_eq!(error("C [F G").span, 6..6);
        assert_eq!(error("C ] G").span, 2..3);
        assert_eq!(error("_ C").span, 0..1);
        assert_eq!(error("C@0").span, 1..3);
        assert_eq!(error("C@").span, 1..2);
        assert_eq!(error("[C | G]").span, 3..4);
        assert!(error("C | % G").message.contains("seul"));
        assert!(error("| % | C").message.contains("il n'y en a pas"));
        assert_eq!(error("! C").span, 0..1);
        assert_eq!(error("C // do\nA: F\nA: G").span, 13..15);
        assert!(error("C@1024 G").message.contains("trop longue"));
        assert!(error("[[[[[[[[[C]]]]]]]]]").message.contains("imbriqués"));
    }
}
