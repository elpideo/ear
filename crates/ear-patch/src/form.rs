//! Forme d'un morceau : ses sections, dans l'ordre où elles se jouent.
//!
//! ```text
//! intro@4 A@8 A B@8 A!2 fin@2
//! ```
//!
//! - `A` : une section, nommée librement (lettres, chiffres, `_`, `'`) ;
//! - `@8` : sa longueur, en mesures du morceau. Donnée une fois, elle
//!   vaut pour les autres passages de la section ; sans longueur nulle part,
//!   [`DEFAULT_SECTION_BARS`] mesures ;
//! - `!2` : la section jouée deux fois de suite ; `!` seul : une fois de
//!   plus ;
//! - `//` : commentaire jusqu'à la fin de la ligne.
//!
//! Un module « Motif » ou « Percussions » dit ce qu'il joue dans chaque
//! section (voir [`crate::pattern`]) : la forme les met bout à bout.

use std::ops::Range;

use crate::program::ProgramError;

/// Longueur d'une section qui n'en a reçu aucune, en mesures.
pub const DEFAULT_SECTION_BARS: u64 = 4;
/// Plus grande longueur d'un morceau, en mesures.
pub const MAX_SONG_BARS: u64 = 1024;
/// Plus grand nombre de passages d'un morceau.
const MAX_PARTS: usize = 512;

/// Chiffrage de mesure : `count` temps par mesure, chacun valant une
/// fraction `unit` de ronde. 3/4 : trois noires ; 6/8 : six croches.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TimeSignature {
    pub count: u8,
    pub unit: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self { count: 4, unit: 4 }
    }
}

impl TimeSignature {
    /// Valeurs de note admises au dénominateur.
    pub const UNITS: [u8; 5] = [1, 2, 4, 8, 16];
    /// Plus grand nombre de temps d'une mesure.
    pub const MAX_COUNT: u8 = 32;
    /// Chiffrages proposés d'emblée.
    pub const COMMON: [(u8, u8); 9] = [
        (2, 4),
        (3, 4),
        (4, 4),
        (5, 4),
        (6, 4),
        (6, 8),
        (7, 8),
        (9, 8),
        (12, 8),
    ];

    /// Chiffrage `count`/`unit`, s'il existe.
    pub fn new(count: u8, unit: u8) -> Option<Self> {
        let valid = (1..=Self::MAX_COUNT).contains(&count) && Self::UNITS.contains(&unit);
        valid.then_some(Self { count, unit })
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Longueur d'une mesure, en temps du tempo (noires) : 4 en 4/4, 3 en
    /// 3/4 comme en 6/8, 3,5 en 7/8.
    pub fn bar(&self) -> f64 {
        f64::from(self.count) * 4.0 / f64::from(self.unit)
    }
}

impl std::fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.count, self.unit)
    }
}

impl std::str::FromStr for TimeSignature {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("chiffrage « {text} » : attendu comme 3/4 ou 6/8");
        let (count, unit) = text.trim().split_once('/').ok_or_else(wrong)?;
        let count = count.trim().parse().map_err(|_| wrong())?;
        let unit = unit.trim().parse().map_err(|_| wrong())?;
        Self::new(count, unit).ok_or_else(wrong)
    }
}

/// Passage d'une section dans le morceau.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormPart {
    pub name: String,
    /// Mesure où le passage commence, comptée à partir de 0.
    pub start: u64,
    /// Longueur, en mesures.
    pub bars: u64,
    /// Place du passage dans le texte, en octets.
    pub span: Range<usize>,
}

/// Forme déroulée : les passages, dans l'ordre. Vide : le morceau n'a pas de
/// forme, et chaque motif tourne en boucle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Form {
    pub parts: Vec<FormPart>,
    /// Chiffrage du morceau : la longueur de ses mesures.
    pub signature: TimeSignature,
    /// Phrases que les motifs du morceau appellent par leur nom.
    pub phrases: crate::Phrases,
    /// Tonalité du morceau, et sa grille d'accords déroulée sur la forme.
    pub harmony: crate::Harmony,
}

impl Form {
    /// Longueur d'une mesure, en temps.
    pub fn bar(&self) -> f64 {
        self.signature.bar()
    }

    /// Longueur du morceau, en temps.
    pub fn beats(&self) -> f64 {
        self.bars() as f64 * self.bar()
    }

    /// Début et fin du passage `part`, en temps depuis le début du morceau.
    pub fn span(&self, part: &FormPart) -> (f64, f64) {
        let bar = self.bar();
        (
            part.start as f64 * bar,
            (part.start + part.bars) as f64 * bar,
        )
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Longueur du morceau, en mesures.
    pub fn bars(&self) -> u64 {
        self.parts.last().map_or(0, |part| part.start + part.bars)
    }

    /// Noms des sections, sans doublon, dans l'ordre de leur premier passage.
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        for part in &self.parts {
            if !names.contains(&part.name.as_str()) {
                names.push(&part.name);
            }
        }
        names
    }

    /// Passage qui contient la mesure `bar` (comptée à partir de 0), et son
    /// rang.
    pub fn part_at(&self, bar: u64) -> Option<(usize, &FormPart)> {
        self.parts
            .iter()
            .enumerate()
            .find(|(_, part)| (part.start..part.start + part.bars).contains(&bar))
    }
}

/// Un caractère de nom de section.
pub(crate) fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

/// Lit une forme. Un texte vide (ou fait de commentaires) donne une forme
/// vide.
pub fn parse_form(text: &str) -> Result<Form, ProgramError> {
    let error = |span: Range<usize>, message: String| Err(ProgramError { span, message });
    // Passages lus : nom, longueur écrite, répétitions, place.
    let mut read: Vec<(String, Option<u64>, u64, Range<usize>)> = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let code = line.find("//").map_or(line, |at| &line[..at]);
        let mut at = 0;
        while at < code.len() {
            let rest = &code[at..];
            let Some(first) = rest.chars().next() else {
                break;
            };
            if first.is_whitespace() {
                at += first.len_utf8();
                continue;
            }
            let start = offset + at;
            let name_len: usize = rest
                .chars()
                .take_while(|&c| is_name_char(c))
                .map(char::len_utf8)
                .sum();
            if name_len == 0 {
                return error(
                    start..start + first.len_utf8(),
                    format!("« {first} » inattendu : un nom de section, puis @ et sa longueur"),
                );
            }
            let name = rest[..name_len].to_owned();
            at += name_len;
            let (mut bars, mut repeats) = (None, 1);
            // `@8` et `!2`, dans un ordre ou dans l'autre.
            while let Some(mark @ ('@' | '!')) = code[at..].chars().next() {
                let digits: usize = code[at + 1..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .count();
                let number = &code[at + 1..at + 1 + digits];
                let span = offset + at..offset + at + 1 + digits;
                at += 1 + digits;
                let value = match (mark, number.parse::<u64>()) {
                    // `!` seul : une fois de plus.
                    ('!', Err(_)) if number.is_empty() => 2,
                    (_, Ok(value)) if (1..=MAX_SONG_BARS).contains(&value) => value,
                    ('@', _) => {
                        return error(
                            span,
                            format!("longueur attendue après @ : de 1 à {MAX_SONG_BARS} mesures"),
                        );
                    }
                    _ => return error(span, "nombre de fois attendu après !".to_owned()),
                };
                if mark == '@' {
                    bars = Some(value);
                } else {
                    repeats = value;
                }
            }
            read.push((name, bars, repeats, start..offset + at));
        }
        offset += line.len();
    }
    let mut form = Form::default();
    let mut start = 0;
    for (name, bars, repeats, span) in &read {
        // Sans longueur, celle que la section reçoit ailleurs.
        let given = read
            .iter()
            .find_map(|(other, bars, ..)| bars.filter(|_| other == name));
        let bars = bars.or(given).unwrap_or(DEFAULT_SECTION_BARS);
        for _ in 0..*repeats {
            if form.parts.len() == MAX_PARTS || start + bars > MAX_SONG_BARS {
                return error(
                    span.clone(),
                    format!("morceau trop long : plus de {MAX_SONG_BARS} mesures"),
                );
            }
            form.parts.push(FormPart {
                name: name.clone(),
                start,
                bars,
                span: span.clone(),
            });
            start += bars;
        }
    }
    Ok(form)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(text: &str) -> Vec<(String, u64, u64)> {
        let form = parse_form(text).unwrap();
        form.parts
            .into_iter()
            .map(|part| (part.name, part.start, part.bars))
            .collect()
    }

    #[test]
    fn sections_follow_one_another_at_their_length() {
        let part = |name: &str, start, bars| (name.to_owned(), start, bars);
        assert_eq!(
            parts("intro@2 A@8 A B A!2 // et la fin\nfin@1"),
            [
                part("intro", 0, 2),
                part("A", 2, 8),
                part("A", 10, 8),
                // Sans longueur nulle part : quatre mesures.
                part("B", 18, 4),
                part("A", 22, 8),
                part("A", 30, 8),
                part("fin", 38, 1),
            ]
        );
        // La longueur peut venir d'un passage écrit plus loin, et changer
        // d'un passage à l'autre.
        assert_eq!(
            parts("couplet refrain@4!2 couplet@6"),
            [
                part("couplet", 0, 6),
                part("refrain", 6, 4),
                part("refrain", 10, 4),
                part("couplet", 14, 6),
            ]
        );
        assert_eq!(
            parts("A! B@2"),
            [part("A", 0, 4), part("A", 4, 4), part("B", 8, 2)]
        );
    }

    #[test]
    fn a_form_knows_its_length_its_names_and_the_part_of_a_bar() {
        let form = parse_form("A@8 B@4 A").unwrap();
        assert_eq!(form.bars(), 20);
        assert_eq!(form.names(), ["A", "B"]);
        assert_eq!(form.part_at(0).unwrap().0, 0);
        assert_eq!(form.part_at(11).unwrap().1.name, "B");
        assert_eq!(form.part_at(19).unwrap().0, 2);
        assert_eq!(form.part_at(20), None);
        assert_eq!(form.span(&form.parts[1]), (32.0, 48.0));
        // En 6/8, une mesure dure trois temps.
        let mut waltz = form.clone();
        waltz.signature = "6/8".parse().unwrap();
        assert_eq!(waltz.span(&waltz.parts[1]), (24.0, 36.0));
        assert_eq!("7/8".parse::<TimeSignature>().unwrap().bar(), 3.5);
        assert_eq!(TimeSignature::default().to_string(), "4/4");
        assert!("4/3".parse::<TimeSignature>().is_err());
        assert!("0/4".parse::<TimeSignature>().is_err());
        assert_eq!(&"A@8 B@4 A"[form.parts[1].span.clone()], "B@4");

        let empty = parse_form("  // rien\n").unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.bars(), 0);
    }

    #[test]
    fn mistakes_are_pointed_at() {
        let error = |text: &str| parse_form(text).unwrap_err();
        assert_eq!(error("A [B]").span, 2..3);
        assert_eq!(error("A@").span, 1..2);
        assert_eq!(error("A@0").span, 1..3);
        assert_eq!(error("A B!0").span, 3..5);
        assert!(error("A@1024 B").message.contains("trop long"));
        assert!(error("A@4!999").message.contains("trop long"));
    }
}
