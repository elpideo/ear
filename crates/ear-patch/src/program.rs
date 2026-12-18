//! Langage des programmes : une suite de valeurs dans le temps, écrite à la
//! manière de la mini-notation de Strudel. Il sert au programme du module
//! « Tempo » (des tempos) et au module « Courbe » (n'importe quelle valeur).
//!
//! ```text
//! // 20 s à 60, 10 s à 120, puis descente vers 40 en 5 s
//! 60@20s 120@10s >40@5s
//! [60@4t 120@4t]!8      // un groupe joué huit fois
//! 90..140@2m            // part de 90 et monte à 140 en deux mesures
//! ```
//!
//! - `60` : une valeur tenue, une mesure par défaut ;
//! - `@20s`, `@8t` (ou `@8b`), `@2m` : durée en secondes, en temps ou en
//!   mesures du morceau ; sans unité, en mesures ;
//! - `>40` : rampe depuis la valeur précédente jusqu'à 40 ;
//! - `90..140` : saute à 90 puis monte à 140 pendant la durée ;
//! - `[ … ]` : groupe ; `!3` répète trois fois ce qui précède, `!` seul une
//!   fois de plus ;
//! - `//` : commentaire jusqu'à la fin de la ligne.

use std::fmt;
use std::ops::Range;

/// Temps par mesure.
pub const BEATS_PER_BAR: f32 = 4.0;

/// Nombre maximal de segments une fois les répétitions déroulées.
pub const MAX_SEGMENTS: usize = 4096;

/// Durée maximale d'un segment, en secondes (ou en temps).
pub const MAX_LENGTH: f32 = 3600.0;

/// Unité de durée d'un segment.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Unit {
    Seconds,
    /// Temps (noires), au tempo joué.
    Beats,
}

/// Segment d'un programme : pendant `length` (en `unit`), la valeur vaut
/// `to`, ou y mène depuis `from` (ou depuis la valeur précédente) si
/// `ramp`.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub from: Option<f32>,
    pub to: f32,
    pub ramp: bool,
    pub length: f32,
    pub unit: Unit,
    /// Place du segment dans le texte, en octets.
    pub span: Range<usize>,
}

/// Erreur de lecture d'un programme, avec sa place dans le texte.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramError {
    pub span: Range<usize>,
    pub message: String,
}

impl fmt::Display for ProgramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for ProgramError {}

/// Lit un programme. Chaque valeur doit tenir dans `range`. Un texte vide
/// (ou fait de commentaires) donne un programme vide.
pub fn parse_program(text: &str, range: Range<f32>) -> Result<Vec<Segment>, ProgramError> {
    parse_program_in(text, range, f64::from(BEATS_PER_BAR))
}

/// Comme [`parse_program`], dans un morceau dont les mesures durent `bar`
/// temps : c'est la longueur de `@2m`, et d'une valeur sans durée.
pub fn parse_program_in(
    text: &str,
    range: Range<f32>,
    bar: f64,
) -> Result<Vec<Segment>, ProgramError> {
    let mut parser = Parser {
        text,
        position: 0,
        range,
        bar: bar as f32,
    };
    let segments = parser.items(None)?;
    Ok(segments)
}

/// Écrit des segments simples (durées en secondes) dans le langage.
pub fn write_program(steps: &[(f32, f32, bool)]) -> String {
    steps
        .iter()
        .map(|&(seconds, value, ramp)| {
            let ramp = if ramp { ">" } else { "" };
            format!("{ramp}{value}@{seconds}s")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Relit le programme d'un nœud : un texte, ou en version 8 une liste de
/// segments `{seconds, bpm, ramp}`, réécrite en texte.
pub(crate) fn deserialize<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Step {
        seconds: f32,
        bpm: f32,
        #[serde(default)]
        ramp: bool,
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Text(String),
        Steps(Vec<Step>),
    }

    Ok(match Stored::deserialize(deserializer)? {
        Stored::Text(text) => text,
        Stored::Steps(steps) => {
            let steps: Vec<_> = steps.iter().map(|s| (s.seconds, s.bpm, s.ramp)).collect();
            write_program(&steps)
        }
    })
}

struct Parser<'a> {
    text: &'a str,
    position: usize,
    range: Range<f32>,
    /// Longueur d'une mesure, en temps.
    bar: f32,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        &self.text[self.position..]
    }

    fn error<T>(&self, span: Range<usize>, message: impl Into<String>) -> Result<T, ProgramError> {
        Err(ProgramError {
            span,
            message: message.into(),
        })
    }

    /// Saute les blancs et les commentaires.
    fn skip(&mut self) {
        loop {
            let rest = self.rest();
            let trimmed = rest.trim_start();
            self.position += rest.len() - trimmed.len();
            if self.rest().starts_with("//") {
                let end = self.rest().find('\n').unwrap_or(self.rest().len());
                self.position += end;
            } else {
                return;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn accept(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.position += c.len_utf8();
            true
        } else {
            false
        }
    }

    /// Un nombre, signe compris ; s'arrête avant `..`.
    fn number(&mut self, wanted: &str) -> Result<f32, ProgramError> {
        let start = self.position;
        let bytes = self.rest().as_bytes();
        let mut end = 0;
        if bytes.first() == Some(&b'-') {
            end += 1;
        }
        let mut dot = false;
        while end < bytes.len() {
            match bytes[end] {
                b'0'..=b'9' => end += 1,
                b'.' if !dot && bytes.get(end + 1) != Some(&b'.') => {
                    dot = true;
                    end += 1;
                }
                _ => break,
            }
        }
        let token = &self.rest()[..end];
        match token.parse::<f32>() {
            Ok(value) if value.is_finite() => {
                self.position += end;
                Ok(value)
            }
            _ => {
                let word = self.rest().split_whitespace().next().map_or(0, str::len);
                let found = self.found();
                self.error(
                    start..start + word.max(1),
                    format!("{found} au lieu d'{wanted}"),
                )
            }
        }
    }

    /// Ce qui suit, pour un message d'erreur.
    fn found(&self) -> String {
        match self.rest().split_whitespace().next() {
            Some(word) => format!("« {word} »"),
            None => "la fin du texte".to_owned(),
        }
    }

    fn value(&mut self) -> Result<f32, ProgramError> {
        let start = self.position;
        let value = self.number("une valeur")?;
        if !self.range.contains(&value) && value != self.range.end {
            return self.error(
                start..self.position,
                format!(
                    "{value} sort de la plage permise ({} à {})",
                    self.range.start, self.range.end
                ),
            );
        }
        Ok(value)
    }

    /// Suite d'éléments, jusqu'à la fin du texte ou au crochet fermant
    /// d'un groupe ouvert en `open`.
    fn items(&mut self, open: Option<usize>) -> Result<Vec<Segment>, ProgramError> {
        let mut segments = Vec::new();
        loop {
            self.skip();
            match self.peek() {
                None => {
                    if let Some(open) = open {
                        return self.error(open..open + 1, "« [ » sans « ] »");
                    }
                    return Ok(segments);
                }
                Some(']') => {
                    if open.is_some() {
                        self.position += 1;
                        return Ok(segments);
                    }
                    return self.error(self.position..self.position + 1, "« ] » sans « [ »");
                }
                Some('[') => {
                    let at = self.position;
                    self.position += 1;
                    let group = self.items(Some(at))?;
                    let times = self.repeat()?;
                    for _ in 0..times {
                        self.extend(&mut segments, &group, at)?;
                    }
                }
                Some(_) => {
                    let at = self.position;
                    let segment = self.event()?;
                    let times = self.repeat()?;
                    for _ in 0..times {
                        self.extend(&mut segments, std::slice::from_ref(&segment), at)?;
                    }
                }
            }
        }
    }

    fn extend(
        &self,
        segments: &mut Vec<Segment>,
        more: &[Segment],
        at: usize,
    ) -> Result<(), ProgramError> {
        if segments.len() + more.len() > MAX_SEGMENTS {
            return self.error(
                at..self.position,
                format!("plus de {MAX_SEGMENTS} segments une fois les répétitions déroulées"),
            );
        }
        segments.extend_from_slice(more);
        Ok(())
    }

    /// `!n` après un élément : nombre de fois qu'il est joué (1 sans `!`).
    fn repeat(&mut self) -> Result<usize, ProgramError> {
        if !self.accept('!') {
            return Ok(1);
        }
        if !self.peek().is_some_and(|c| c.is_ascii_digit()) {
            return Ok(2);
        }
        let start = self.position;
        let count = self.number("un nombre de répétitions")?;
        if count < 1.0 || count.fract() != 0.0 {
            return self.error(
                start..self.position,
                "un nombre entier de répétitions attendu",
            );
        }
        Ok(count as usize)
    }

    /// `valeur`, `>valeur` ou `départ..valeur`, suivi d'une durée.
    fn event(&mut self) -> Result<Segment, ProgramError> {
        let start = self.position;
        let glide = self.accept('>');
        let first = self.value()?;
        let (from, to, ramp) = if glide {
            (None, first, true)
        } else if self.rest().starts_with("..") {
            self.position += 2;
            (Some(first), self.value()?, true)
        } else {
            (None, first, false)
        };
        let (length, unit) = self.duration()?;
        if !self
            .peek()
            .is_none_or(|c| c.is_whitespace() || "[]!/".contains(c))
        {
            let found = self.found();
            return self.error(
                self.position..self.position + 1,
                format!(
                    "{found} : une valeur s'écrit « 60 », « 60@20s », « >40@5s » ou « 90..140@2m »"
                ),
            );
        }
        Ok(Segment {
            from,
            to,
            ramp,
            length,
            unit,
            span: start..self.position,
        })
    }

    /// `@durée` et son unité ; une mesure sans `@`.
    fn duration(&mut self) -> Result<(f32, Unit), ProgramError> {
        if !self.accept('@') {
            return Ok((self.bar, Unit::Beats));
        }
        let start = self.position;
        let amount = self.number("une durée")?;
        let (length, unit) = match self.peek() {
            Some('s') => (amount, Unit::Seconds),
            Some('t' | 'b') => (amount, Unit::Beats),
            Some('m') => (amount * self.bar, Unit::Beats),
            _ => {
                // Sans unité : en mesures.
                if !(amount > 0.0 && amount * self.bar <= MAX_LENGTH) {
                    return self.error(start..self.position, "une durée positive attendue");
                }
                return Ok((amount * self.bar, Unit::Beats));
            }
        };
        self.position += 1;
        if !(length > 0.0 && length <= MAX_LENGTH) {
            return self.error(
                start..self.position,
                format!("une durée positive d'au plus {MAX_LENGTH} attendue"),
            );
        }
        Ok((length, unit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPO: Range<f32> = 20.0..300.0;

    fn parse(text: &str) -> Vec<Segment> {
        parse_program(text, TEMPO).unwrap()
    }

    #[test]
    fn values_durations_and_ramps() {
        let segments = parse("60@20s 120@10s >40@5s 90..140@2m 100 80@8t");
        let summary: Vec<_> = segments
            .iter()
            .map(|s| (s.from, s.to, s.ramp, s.length, s.unit))
            .collect();
        assert_eq!(
            summary,
            [
                (None, 60.0, false, 20.0, Unit::Seconds),
                (None, 120.0, false, 10.0, Unit::Seconds),
                (None, 40.0, true, 5.0, Unit::Seconds),
                (Some(90.0), 140.0, true, 8.0, Unit::Beats),
                (None, 100.0, false, 4.0, Unit::Beats),
                (None, 80.0, false, 8.0, Unit::Beats),
            ]
        );
        assert_eq!(&"60@20s 120@10s >40@5s"[segments[2].span.clone()], ">40@5s");
    }

    #[test]
    fn groups_repeat_and_comments_are_skipped() {
        let text = "// intro\n[60@4t 120@4t]!3 // trois fois\n90! 70";
        let values: Vec<f32> = parse(text).iter().map(|s| s.to).collect();
        assert_eq!(
            values,
            [60.0, 120.0, 60.0, 120.0, 60.0, 120.0, 90.0, 90.0, 70.0]
        );
        assert!(parse("  // rien\n").is_empty());
    }

    #[test]
    fn mistakes_are_pointed_at() {
        let error = |text: &str| parse_program(text, TEMPO).unwrap_err();
        let out_of_range = error("60 500@2s");
        assert_eq!(out_of_range.span, 3..6);
        assert!(
            out_of_range.message.contains("plage"),
            "{}",
            out_of_range.message
        );
        assert!(error("[60 120").message.contains("« ] »"));
        assert!(error("60@0s").message.contains("durée"));
        assert!(error("60x").message.contains("60@20s"));
        assert!(error("[60]!100000").message.contains("segments"));
        // Une valeur négative est permise si la plage la permet.
        assert_eq!(
            parse_program("-1..1@1s", -1.0..1.0).unwrap()[0].from,
            Some(-1.0)
        );
    }

    #[test]
    fn simple_steps_are_written_back() {
        let text = write_program(&[(20.0, 60.0, false), (5.0, 40.0, true)]);
        assert_eq!(text, "60@20s >40@5s");
        assert_eq!(parse(&text).len(), 2);
    }
}
