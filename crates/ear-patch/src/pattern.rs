//! Langage des motifs du module « Motif » : une suite de notes écrite dans
//! la mini-notation de Strudel. Un cycle dure une mesure de quatre temps.
//!
//! ```text
//! c3 e3 g3 ~           // quatre pas égaux dans le cycle, le dernier muet
//! c3 [e3 g3] a3*2      // un pas partagé en deux, un pas joué deux fois
//! <c3 eb3> g3          // c3 au premier cycle, eb3 au suivant
//! [c3,e3,g3] ~ c4@2    // un accord, un silence, une note longue de deux pas
//! c2(3,8)              // rythme euclidien : 3 coups répartis sur 8 pas
//! ```
//!
//! - une note : `c3`, `eb4`, `f#2` (`#` ou `s` pour dièse, `b` pour bémol ;
//!   sans octave, l'octave 3), ou un numéro de note MIDI (`60`) ;
//! - `~` ou `-` : un silence ;
//! - les pas d'une suite se partagent le cycle à parts égales ;
//! - `[ … ]` : une suite jouée dans un seul pas ;
//! - `< … >` : un élément par cycle, à tour de rôle ;
//! - `a, b` (dans `[ ]`, `< >` ou au premier niveau) : joués ensemble ;
//! - `*2` : deux fois plus vite ; `/2` : deux fois plus lent ;
//! - `!3` : répète le pas trois fois ; `!` seul : une fois de plus ;
//! - `@3` : le pas compte pour trois ; `_` : le pas d'avant s'allonge
//!   d'un pas ;
//! - `(3,8)` ou `(3,8,2)` : rythme euclidien, avec une rotation ;
//! - `//` : commentaire jusqu'à la fin de la ligne.
//!
//! Le motif boucle sur le plus petit nombre de cycles au bout duquel il se
//! répète.

use std::ops::Range;

use crate::ClipNote;
use crate::program::{BEATS_PER_BAR, ProgramError};

/// Nombre maximal de cycles avant que le motif ne se répète.
pub const MAX_CYCLES: u64 = 256;
/// Nombre maximal de notes dans la boucle.
pub const MAX_NOTES: usize = 4096;
/// Octave d'une note écrite sans octave, comme dans Strudel.
pub const DEFAULT_OCTAVE: i32 = 3;
/// Plus grand facteur de `*`, `/` et `@`, et plus grand nombre de pas d'un
/// rythme euclidien ou d'une répétition.
const MAX_FACTOR: u64 = 64;
/// Profondeur maximale des groupes imbriqués.
const MAX_DEPTH: usize = 32;
/// Travail maximal du calcul des notes : un motif plus dense est refusé.
const MAX_WORK: usize = 1_000_000;
const EPSILON: f64 = 1e-9;

/// Note d'un motif, en temps (noires) depuis le début de la boucle.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternNote {
    pub start: f64,
    pub length: f64,
    /// Note MIDI.
    pub note: u8,
    /// Place de la note dans le texte, en octets.
    pub span: Range<usize>,
}

/// Motif déroulé : ses notes sur toute la boucle.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    /// Notes triées par début.
    pub notes: Vec<PatternNote>,
    /// Longueur de la boucle, en cycles (mesures).
    pub cycles: u64,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            notes: Vec::new(),
            cycles: 1,
        }
    }
}

impl Pattern {
    /// Longueur de la boucle, en temps.
    pub fn length(&self) -> f64 {
        self.cycles as f64 * f64::from(BEATS_PER_BAR)
    }

    /// Plus grand nombre de notes jouées en même temps (au moins 1).
    pub fn voices(&self) -> usize {
        let mut edges: Vec<(f64, i32)> = self
            .notes
            .iter()
            .flat_map(|n| [(n.start, 1), (n.start + n.length, -1)])
            .collect();
        // À temps égal, une fin passe avant un début.
        edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut current = 0;
        let mut most = 1;
        for (_, step) in edges {
            current += step;
            most = most.max(current);
        }
        most as usize
    }

    /// Notes à donner au lecteur du piano roll.
    pub fn clip_notes(&self) -> Vec<ClipNote> {
        self.notes
            .iter()
            .map(|n| ClipNote {
                start: n.start as f32,
                length: n.length as f32,
                note: n.note,
            })
            .collect()
    }

    /// Place dans le texte des notes jouées à `position` (en temps depuis le
    /// début de la boucle).
    pub fn playing(&self, position: f64) -> Vec<Range<usize>> {
        let position = position.rem_euclid(self.length());
        self.notes
            .iter()
            .filter(|n| n.start <= position + EPSILON && position < n.start + n.length - EPSILON)
            .map(|n| n.span.clone())
            .collect()
    }
}

/// Lit un motif et le déroule. Un texte vide (ou fait de commentaires)
/// donne un motif muet d'un cycle.
pub fn parse_pattern(text: &str) -> Result<Pattern, ProgramError> {
    let mut parser = Parser {
        text,
        position: 0,
        depth: 0,
    };
    let term = parser.layers(None, false)?;
    let whole = || {
        let start = text.len() - text.trim_start().len();
        start..text.trim_end().len().max(start)
    };
    let cycles = term.period();
    if cycles > MAX_CYCLES {
        return Err(ProgramError {
            span: whole(),
            message: format!(
                "motif trop long : il ne se répète qu'au bout de plus de {MAX_CYCLES} cycles"
            ),
        });
    }
    let mut events = Vec::new();
    let mut work = 0;
    if !term.query(0.0, cycles as f64, &mut events, &mut work) {
        return Err(ProgramError {
            span: whole(),
            message: format!("motif trop dense : plus de {MAX_NOTES} notes par boucle"),
        });
    }
    let beats = f64::from(BEATS_PER_BAR);
    let mut notes: Vec<PatternNote> = events
        .into_iter()
        .map(|e| PatternNote {
            start: e.start * beats,
            length: (e.end.min(cycles as f64) - e.start) * beats,
            note: e.note,
            span: e.span,
        })
        .filter(|n| n.length > EPSILON)
        .collect();
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
    Ok(Pattern { notes, cycles })
}

/// Note trouvée en parcourant le motif, en cycles.
#[derive(Clone, Debug)]
struct Event {
    start: f64,
    end: f64,
    note: u8,
    span: Range<usize>,
}

/// Motif lu, avant d'être déroulé. Le temps de chaque élément se compte en
/// cycles ; son parent le place et le comprime.
#[derive(Clone, Debug)]
enum Term {
    Note(u8, Range<usize>),
    Rest,
    /// Pas joués l'un après l'autre dans le cycle, avec leur poids.
    Sequence(Vec<(Term, f64)>),
    /// Un élément par cycle, à tour de rôle.
    Alternation(Vec<Term>),
    /// Éléments joués ensemble.
    Stack(Vec<Term>),
    /// Temps accéléré par `numerator / denominator`.
    Speed(Box<Term>, u64, u64),
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Plus petit commun multiple, plafonné juste au-dessus de [`MAX_CYCLES`].
fn lcm(a: u64, b: u64) -> u64 {
    (a / gcd(a, b)).saturating_mul(b).min(MAX_CYCLES + 1)
}

impl Term {
    /// Nombre de cycles au bout duquel l'élément se répète.
    fn period(&self) -> u64 {
        match self {
            Term::Note(..) | Term::Rest => 1,
            Term::Sequence(steps) => steps.iter().map(|(t, _)| t.period()).fold(1, lcm),
            Term::Stack(terms) => terms.iter().map(Term::period).fold(1, lcm),
            Term::Alternation(terms) => {
                let inner = terms.iter().map(Term::period).fold(1, lcm);
                (terms.len() as u64)
                    .saturating_mul(inner)
                    .min(MAX_CYCLES + 1)
            }
            // L'élément accéléré par a/b se répète au bout de p de ses
            // cycles : il faut P cycles avec P·a/b multiple de p.
            Term::Speed(term, numerator, denominator) => {
                let p = term.period().saturating_mul(*denominator);
                (p / gcd(p, *numerator)).min(MAX_CYCLES + 1)
            }
        }
    }

    /// Ajoute à `out` les notes qui commencent dans `[begin, end)`. Renvoie
    /// `false` si le motif est trop dense.
    fn query(&self, begin: f64, end: f64, out: &mut Vec<Event>, work: &mut usize) -> bool {
        let cycles = (begin.floor() as i64)..(end.ceil() as i64);
        match self {
            Term::Rest => true,
            Term::Note(note, span) => {
                for cycle in cycles {
                    let at = cycle as f64;
                    if at >= begin - EPSILON && at < end - EPSILON {
                        if out.len() >= MAX_NOTES {
                            return false;
                        }
                        out.push(Event {
                            start: at,
                            end: at + 1.0,
                            note: *note,
                            span: span.clone(),
                        });
                    }
                }
                true
            }
            Term::Sequence(steps) => {
                let total: f64 = steps.iter().map(|(_, w)| w).sum();
                for cycle in cycles {
                    let c = cycle as f64;
                    let mut offset = 0.0;
                    for (term, weight) in steps {
                        *work += 1;
                        if *work > MAX_WORK {
                            return false;
                        }
                        let width = weight / total;
                        let start = c + offset / total;
                        offset += weight;
                        let stop = start + width;
                        let (lo, hi) = (begin.max(start), end.min(stop));
                        if hi - lo <= EPSILON {
                            continue;
                        }
                        let from = out.len();
                        let inner = (c + (lo - start) / width, c + (hi - start) / width);
                        if !term.query(inner.0, inner.1, out, work) {
                            return false;
                        }
                        for event in &mut out[from..] {
                            event.start = start + (event.start - c) * width;
                            event.end = (start + (event.end - c) * width).min(stop);
                        }
                    }
                }
                true
            }
            Term::Alternation(terms) => {
                let count = terms.len() as i64;
                for cycle in cycles {
                    *work += 1;
                    if *work > MAX_WORK {
                        return false;
                    }
                    let c = cycle as f64;
                    let (lo, hi) = (begin.max(c), end.min(c + 1.0));
                    if hi - lo <= EPSILON {
                        continue;
                    }
                    // Chaque élément ne voit passer que ses propres cycles.
                    let own = cycle.div_euclid(count) as f64;
                    let term = &terms[cycle.rem_euclid(count) as usize];
                    let from = out.len();
                    if !term.query(own + lo - c, own + hi - c, out, work) {
                        return false;
                    }
                    for event in &mut out[from..] {
                        event.start += c - own;
                        event.end += c - own;
                    }
                }
                true
            }
            Term::Stack(terms) => terms.iter().all(|t| t.query(begin, end, out, work)),
            Term::Speed(term, numerator, denominator) => {
                let factor = *numerator as f64 / *denominator as f64;
                let from = out.len();
                if !term.query(begin * factor, end * factor, out, work) {
                    return false;
                }
                for event in &mut out[from..] {
                    event.start /= factor;
                    event.end /= factor;
                }
                true
            }
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    position: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.position..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Passe les blancs et les commentaires.
    fn skip(&mut self) {
        loop {
            let rest = self.rest();
            let trimmed = rest.trim_start();
            self.position += rest.len() - trimmed.len();
            if trimmed.starts_with("//") {
                self.position += trimmed.find('\n').unwrap_or(trimmed.len());
            } else {
                break;
            }
        }
    }

    /// Mot à la position courante, pour situer une erreur.
    fn word(&self) -> Range<usize> {
        let rest = self.rest();
        let first = rest.chars().next().map_or(0, char::len_utf8);
        let length = rest
            .find(|c: char| c.is_whitespace() || "[]<>,".contains(c))
            .unwrap_or(rest.len())
            .max(first);
        self.position..self.position + length
    }

    fn error(&self, span: Range<usize>, message: impl Into<String>) -> ProgramError {
        ProgramError {
            span,
            message: message.into(),
        }
    }

    /// Ce qu'on trouve à la position courante, pour un message d'erreur.
    fn found(&self) -> String {
        match self.peek() {
            None => "fin du texte".to_owned(),
            Some(_) => format!("« {} »", &self.text[self.word()]),
        }
    }

    /// Couches séparées par des virgules, jusqu'à `close` (ou la fin du
    /// texte) ; chacune est une suite, ou une alternance si `alternate`.
    fn layers(&mut self, close: Option<char>, alternate: bool) -> Result<Term, ProgramError> {
        let mut layers = Vec::new();
        loop {
            let steps = self.steps(close)?;
            layers.push(if alternate {
                Term::Alternation(steps.into_iter().map(|(term, _)| term).collect())
            } else {
                Term::Sequence(steps)
            });
            self.skip();
            match self.peek() {
                Some(',') => self.position += 1,
                found if found == close => {
                    if close.is_some() {
                        self.position += 1;
                    }
                    break;
                }
                Some(c) => {
                    let wanted = close.map_or("la fin".to_owned(), |c| format!("« {c} »"));
                    let span = self.position..self.position + c.len_utf8();
                    return Err(self.error(span, format!("« {c} » en trop, au lieu de {wanted}")));
                }
                None => {
                    let close = close.unwrap_or(']');
                    let span = self.text.len()..self.text.len();
                    return Err(self.error(span, format!("« {close} » manquant")));
                }
            }
        }
        Ok(if layers.len() == 1 {
            layers.pop().unwrap_or(Term::Rest)
        } else {
            Term::Stack(layers)
        })
    }

    /// Pas d'une suite, jusqu'à une virgule ou une fermeture.
    fn steps(&mut self, close: Option<char>) -> Result<Vec<(Term, f64)>, ProgramError> {
        let mut steps: Vec<(Term, f64)> = Vec::new();
        loop {
            self.skip();
            let at = self.position;
            match self.peek() {
                None | Some(',' | ']' | '>') => break,
                Some(c) if Some(c) == close => break,
                Some('_') => {
                    self.position += 1;
                    let Some(last) = steps.last_mut() else {
                        return Err(self
                            .error(at..at + 1, "« _ » allonge le pas d'avant : il n'y en a pas"));
                    };
                    last.1 += 1.0;
                }
                Some('!')
                    if self.rest()[1..].starts_with(|c: char| !c.is_ascii_digit())
                        || self.rest().len() == 1 =>
                {
                    self.position += 1;
                    let Some(last) = steps.last().cloned() else {
                        return Err(
                            self.error(at..at + 1, "« ! » répète le pas d'avant : il n'y en a pas")
                        );
                    };
                    steps.push(last);
                }
                Some(_) => {
                    let (term, weight, count) = self.step()?;
                    if steps.len() + count > MAX_NOTES {
                        return Err(self.error(at..self.position, "trop de pas"));
                    }
                    steps.extend(std::iter::repeat_n((term, weight), count));
                }
            }
        }
        if steps.is_empty() {
            steps.push((Term::Rest, 1.0));
        }
        Ok(steps)
    }

    /// Un pas et ses modificateurs : élément, poids, nombre de répétitions.
    fn step(&mut self) -> Result<(Term, f64, usize), ProgramError> {
        let mut term = self.term()?;
        let mut weight = 1.0;
        let mut count = 1;
        loop {
            let at = self.position;
            match self.peek() {
                Some('*') => {
                    self.position += 1;
                    let (numerator, denominator) = self.ratio()?;
                    term = Term::Speed(Box::new(term), numerator, denominator);
                }
                Some('/') if !self.rest().starts_with("//") => {
                    self.position += 1;
                    let (numerator, denominator) = self.ratio()?;
                    term = Term::Speed(Box::new(term), denominator, numerator);
                }
                Some('!') => {
                    self.position += 1;
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        let times = self.integer(1, MAX_FACTOR)?;
                        count *= times as usize;
                    } else {
                        count += 1;
                    }
                }
                Some('@') => {
                    self.position += 1;
                    let (numerator, denominator) = self.ratio()?;
                    weight = numerator as f64 / denominator as f64;
                }
                Some('(') => {
                    self.position += 1;
                    term = self.euclid(term, at)?;
                }
                Some('?') => {
                    return Err(self.error(at..at + 1, "« ? » (hasard) n'est pas pris en charge"));
                }
                _ => break,
            }
        }
        Ok((term, weight, count))
    }

    /// Note, silence ou groupe.
    fn term(&mut self) -> Result<Term, ProgramError> {
        let at = self.position;
        match self.peek() {
            Some('[') => {
                self.position += 1;
                self.nested(|parser| parser.layers(Some(']'), false))
            }
            Some('<') => {
                self.position += 1;
                self.nested(|parser| parser.layers(Some('>'), true))
            }
            Some('~' | '-') => {
                self.position += 1;
                Ok(Term::Rest)
            }
            Some(c) if c.is_ascii_digit() => {
                let note = self.integer(0, 127)?;
                Ok(Term::Note(note as u8, at..self.position))
            }
            Some(c) if c.is_ascii_alphabetic() => self.note(),
            _ => Err(self.error(self.word(), format!("{} au lieu d'une note", self.found()))),
        }
    }

    fn nested(
        &mut self,
        inner: impl FnOnce(&mut Self) -> Result<Term, ProgramError>,
    ) -> Result<Term, ProgramError> {
        let at = self.position - 1;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error(at..at + 1, "trop de groupes imbriqués"));
        }
        let term = inner(self);
        self.depth -= 1;
        term
    }

    /// Nom de note : lettre, altérations, octave.
    fn note(&mut self) -> Result<Term, ProgramError> {
        let span = self.word();
        let text = self.text;
        let word = &text[span.clone()];
        let unknown = || ProgramError {
            span: span.clone(),
            message: format!("« {word} » : note inconnue"),
        };
        let mut chars = word.char_indices().peekable();
        let semitone = match chars.next().map(|(_, c)| c.to_ascii_lowercase()) {
            Some('c') => 0,
            Some('d') => 2,
            Some('e') => 4,
            Some('f') => 5,
            Some('g') => 7,
            Some('a') => 9,
            Some('b') => 11,
            _ => return Err(unknown()),
        };
        let mut shift = 0;
        while let Some(&(_, c)) = chars.peek() {
            match c {
                '#' | 's' => shift += 1,
                'b' => shift -= 1,
                _ => break,
            }
            chars.next();
        }
        // L'octave, puis les modificateurs (`*`, `!`, `(`…) qui suivent.
        let digits_at = chars.peek().map_or(word.len(), |&(i, _)| i);
        let digits = word[digits_at..]
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(word.len() - digits_at);
        let end = digits_at + digits;
        if word[end..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '#') {
            return Err(unknown());
        }
        let octave = match digits {
            0 => DEFAULT_OCTAVE,
            _ => word[digits_at..end].parse().map_err(|_| unknown())?,
        };
        let midi = (octave + 1) * 12 + semitone + shift;
        let span = span.start..span.start + end;
        if !(0..=127).contains(&midi) {
            let name = &text[span.clone()];
            return Err(self.error(span, format!("« {name} » sort des notes MIDI (0 à 127)")));
        }
        self.position = span.end;
        Ok(Term::Note(midi as u8, span))
    }

    /// Entier entre `min` et `max`.
    fn integer(&mut self, min: u64, max: u64) -> Result<u64, ProgramError> {
        let at = self.position;
        let length = self
            .rest()
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(self.rest().len());
        if length == 0 {
            return Err(self.error(self.word(), format!("{} au lieu d'un nombre", self.found())));
        }
        self.position += length;
        let value = self.text[at..self.position]
            .parse::<u64>()
            .unwrap_or(u64::MAX);
        if !(min..=max).contains(&value) {
            return Err(self.error(
                at..self.position,
                format!("{value} : hors de {min} à {max}"),
            ));
        }
        Ok(value)
    }

    /// Nombre positif, entier ou décimal, rendu en fraction.
    fn ratio(&mut self) -> Result<(u64, u64), ProgramError> {
        let at = self.position;
        let length = self
            .rest()
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(self.rest().len());
        let text = &self.text[at..at + length];
        let span = at..at + length.max(1);
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        let digits = format!("{whole}{fraction}");
        let parsed = (!digits.is_empty() && fraction.len() <= 3)
            .then(|| digits.parse::<u64>().ok())
            .flatten();
        let Some(numerator) = parsed else {
            let found = if text.is_empty() {
                self.found()
            } else {
                format!("« {text} »")
            };
            return Err(self.error(span, format!("{found} au lieu d'un nombre")));
        };
        let denominator = 10u64.pow(fraction.len() as u32);
        let divisor = gcd(numerator, denominator).max(1);
        let (numerator, denominator) = (numerator / divisor, denominator / divisor);
        if numerator == 0 || numerator > MAX_FACTOR || denominator > MAX_FACTOR {
            return Err(self.error(
                span,
                format!("{text} : hors de 1/{MAX_FACTOR} à {MAX_FACTOR}"),
            ));
        }
        self.position += length;
        Ok((numerator, denominator))
    }

    /// Rythme euclidien `(coups,pas[,rotation])`, la parenthèse ouvrante
    /// déjà lue : `term` joué sur `coups` des `pas`, répartis au mieux.
    fn euclid(&mut self, term: Term, at: usize) -> Result<Term, ProgramError> {
        let mut numbers = Vec::new();
        loop {
            self.skip();
            numbers.push(self.integer(0, MAX_FACTOR)?);
            self.skip();
            match self.peek() {
                Some(',') if numbers.len() < 3 => self.position += 1,
                Some(')') if numbers.len() >= 2 => {
                    self.position += 1;
                    break;
                }
                _ => {
                    let wanted = if numbers.len() < 2 {
                        "« , »"
                    } else {
                        "« ) »"
                    };
                    return Err(
                        self.error(self.word(), format!("{} au lieu de {wanted}", self.found()))
                    );
                }
            }
        }
        let (pulses, steps) = (numbers[0], numbers[1]);
        if steps == 0 || pulses > steps {
            let span = at..self.position;
            return Err(self.error(
                span,
                "rythme euclidien : il faut au moins un pas, et pas plus de coups que de pas",
            ));
        }
        let rotation = numbers.get(2).copied().unwrap_or(0);
        let steps = (0..steps)
            .map(|i| {
                let i = (i + rotation) % steps;
                let on = (i * pulses) % steps < pulses;
                (if on { term.clone() } else { Term::Rest }, 1.0)
            })
            .collect();
        Ok(Term::Sequence(steps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (début, durée, note) de chaque note, en temps.
    fn notes(text: &str) -> Vec<(f64, f64, u8)> {
        let pattern = parse_pattern(text).unwrap();
        pattern
            .notes
            .iter()
            .map(|n| (n.start, n.length, n.note))
            .collect()
    }

    #[test]
    fn steps_share_the_cycle() {
        assert_eq!(
            notes("c3 e3 g3 ~"),
            [(0.0, 1.0, 48), (1.0, 1.0, 52), (2.0, 1.0, 55)]
        );
        assert_eq!(
            notes("c4 [d4 e4]"),
            [(0.0, 2.0, 60), (2.0, 1.0, 62), (3.0, 1.0, 64)]
        );
        // Noms de notes : altérations, octave par défaut, numéros MIDI.
        assert_eq!(
            notes("f#2 eb a 60"),
            [
                (0.0, 1.0, 42),
                (1.0, 1.0, 51),
                (2.0, 1.0, 57),
                (3.0, 1.0, 60)
            ]
        );
        assert_eq!(notes("Bb3 cs4"), [(0.0, 2.0, 58), (2.0, 2.0, 61)]);
    }

    #[test]
    fn alternation_takes_one_element_per_cycle() {
        let pattern = parse_pattern("c3 <e3 g3>").unwrap();
        assert_eq!(pattern.cycles, 2);
        assert_eq!(
            notes("c3 <e3 g3>"),
            [
                (0.0, 2.0, 48),
                (2.0, 2.0, 52),
                (4.0, 2.0, 48),
                (6.0, 2.0, 55)
            ]
        );
        // Une alternance dans une alternance avance à son propre rythme.
        let melody: Vec<u8> = notes("<c3 <e3 g3>>").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 52, 48, 55]);
        // Accélérée, elle avance à chaque répétition.
        let melody: Vec<u8> = notes("<c3 e3>*2").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 52]);
    }

    #[test]
    fn speed_repeat_weight_and_elongation() {
        assert_eq!(
            notes("c3*2 e3"),
            [(0.0, 1.0, 48), (1.0, 1.0, 48), (2.0, 2.0, 52)]
        );
        assert_eq!(
            notes("c3!3 e3"),
            [
                (0.0, 1.0, 48),
                (1.0, 1.0, 48),
                (2.0, 1.0, 48),
                (3.0, 1.0, 52)
            ]
        );
        let melody: Vec<u8> = notes("c3 ! e3").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 48, 52]);
        assert_eq!(notes("c3@3 e3"), [(0.0, 3.0, 48), (3.0, 1.0, 52)]);
        assert_eq!(notes("c3 _ _ e3"), [(0.0, 3.0, 48), (3.0, 1.0, 52)]);
        // Ralentie de moitié, une note ne joue qu'un cycle sur deux, coupée
        // à la fin de son pas.
        let pattern = parse_pattern("c3/2 e3").unwrap();
        assert_eq!(pattern.cycles, 2);
        assert_eq!(
            notes("c3/2 e3"),
            [(0.0, 2.0, 48), (2.0, 2.0, 52), (6.0, 2.0, 52)]
        );
        // Un facteur décimal : trois notes sur deux cycles.
        let pattern = parse_pattern("c3*1.5").unwrap();
        assert_eq!(pattern.cycles, 2);
        assert_eq!(pattern.notes.len(), 3);
    }

    #[test]
    fn chords_and_euclidean_rhythms() {
        let pattern = parse_pattern("[c3,e3,g3] ~").unwrap();
        assert_eq!(pattern.voices(), 3);
        assert_eq!(
            notes("[c3,e3,g3] ~"),
            [(0.0, 2.0, 48), (0.0, 2.0, 52), (0.0, 2.0, 55)]
        );
        // Deux couches au premier niveau.
        assert_eq!(notes("c2, e3 g3").len(), 3);
        let hits: Vec<f64> = notes("c2(3,8)").iter().map(|n| n.0).collect();
        assert_eq!(hits, [0.0, 1.5, 3.0]);
        let hits: Vec<f64> = notes("c2(3,8,2)").iter().map(|n| n.0).collect();
        assert_eq!(hits, [0.5, 2.0, 3.0]);
    }

    #[test]
    fn comments_and_empty_text() {
        assert_eq!(
            notes("c3 // la tonique\ne3"),
            [(0.0, 2.0, 48), (2.0, 2.0, 52)]
        );
        let empty = parse_pattern("  // rien\n").unwrap();
        assert!(empty.notes.is_empty());
        assert_eq!(empty.cycles, 1);
    }

    #[test]
    fn the_playing_notes_are_found_in_the_text() {
        let text = "c3 [e3 g3]";
        let pattern = parse_pattern(text).unwrap();
        assert_eq!(pattern.playing(0.5), vec![0..2]);
        assert_eq!(pattern.playing(3.5), vec![7..9]);
        assert_eq!(pattern.playing(4.5), vec![0..2], "la boucle recommence");
        let words: Vec<&str> = pattern
            .notes
            .iter()
            .map(|n| &text[n.span.clone()])
            .collect();
        assert_eq!(words, ["c3", "e3", "g3"]);
    }

    #[test]
    fn mistakes_are_pointed_at() {
        let error = |text: &str| parse_pattern(text).unwrap_err();
        let e = error("c3 h3");
        assert_eq!(
            (e.span, e.message.as_str()),
            (3..5, "« h3 » : note inconnue")
        );
        let e = error("c3 [e3 g3");
        assert_eq!(e.message, "« ] » manquant");
        let e = error("c3 e3]");
        assert_eq!(e.span, 5..6);
        let e = error("c3*x");
        assert_eq!(e.message, "« x » au lieu d'un nombre");
        let e = error("c10");
        assert_eq!(e.message, "« c10 » sort des notes MIDI (0 à 127)");
        let e = error("c3(5,4)");
        assert!(e.message.starts_with("rythme euclidien"));
        assert!(error("c3*64*64*64").message.starts_with("motif trop dense"));
        assert!(
            error("<c d e f g a b>/64")
                .message
                .starts_with("motif trop long")
        );
        assert!(error("_ c3").message.contains("pas d'avant"));
    }
}
