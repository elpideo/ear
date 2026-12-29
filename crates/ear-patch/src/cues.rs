//! Départs d'un motif qui attend qu'on le lance.
//!
//! Un « Motif » ou des « Percussions » dont le réglage « À la demande »
//! est coché ne jouent rien d'eux-mêmes. Un départ les lance au début d'une
//! mesure, ou d'une division plus fine (voir [`crate::Node::cue_grain`]) ;
//! ils jouent leur texte une fois, et ne le reprennent que si le départ est
//! encore donné à ce moment-là. Le départ vient du réglage « Départ » (une
//! coche, un câble, une macro), ou des endroits notés ici, qui se posent
//! dans la frise :
//!
//! ```text
//! 1 5-12 17 20.3 21.2.3-21.4
//! ```
//!
//! - `1` : un départ à la mesure 1 ; le texte joue une fois ;
//! - `5-12` : le départ est donné de la mesure 5 à la mesure 12 comprise ;
//!   le texte reprend tant que sa fin tombe dans ces mesures ;
//! - `20.3` : le troisième temps de la mesure 20 ;
//! - `21.2.3` : le troisième quart du deuxième temps de la mesure 21.

use crate::form::MAX_SONG_BARS;
use crate::program::ProgramError;

/// Texte qu'un départ lance quand il est donné dans les mesures de `start`
/// à `end` non comprise, comptées de zéro : pour un motif écrit par
/// sections, celui de la section qui s'y joue.
#[derive(Clone, Debug, PartialEq)]
pub struct CueText {
    pub start: u64,
    pub end: u64,
    /// Place du texte dans les notes du module, et sa longueur, en temps.
    pub offset: f64,
    pub length: f64,
}

/// Un texte lancé par un départ : où il commence dans le morceau, sa place
/// dans les notes du module et sa longueur, en temps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CueRun {
    pub start: f64,
    pub offset: f64,
    pub length: f64,
}

/// Un endroit du morceau : la mesure, comptée de zéro, puis les quarts de
/// temps depuis son début.
type Place = (u64, u64);

/// Quarts de temps dans un temps.
const QUARTERS: u64 = 4;
/// Marge sur une position, en temps.
const NEAR: f64 = 1e-9;

/// Endroits où le départ d'un motif est donné.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cues {
    /// Suites, du début compris à la fin non comprise. Triées.
    zones: Vec<(Place, Place)>,
}

/// L'endroit `beats`, en temps, dans un morceau aux mesures de `bar` temps.
fn place(beats: f64, bar: f64) -> Place {
    let bars = (beats.max(0.0) / bar + NEAR).floor();
    let quarters = ((beats.max(0.0) - bars * bar) * QUARTERS as f64).round();
    (bars as u64, quarters.max(0.0) as u64)
}

/// L'endroit `place`, en temps.
fn beats((bars, quarters): Place, bar: f64) -> f64 {
    bars as f64 * bar + quarters as f64 / QUARTERS as f64
}

/// Unité dans laquelle un endroit s'écrit.
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Bar,
    Beat,
    Quarter,
}

/// Écrit l'unité `unit` qui commence à `place`, comptée de 1.
fn word((bar, quarters): Place, unit: Unit) -> String {
    let (beat, quarter) = (quarters / QUARTERS + 1, quarters % QUARTERS + 1);
    match unit {
        Unit::Bar => format!("{}", bar + 1),
        Unit::Beat => format!("{}.{beat}", bar + 1),
        Unit::Quarter => format!("{}.{beat}.{quarter}", bar + 1),
    }
}

impl Cues {
    /// Lit des départs : des mesures comptées de 1 (`3`), des temps
    /// (`3.2`) ou des quarts de temps (`3.2.4`), seuls ou en suites
    /// (`5-12`, `3.2-3.4`), séparés par des espaces ou des virgules.
    pub fn parse(text: &str) -> Result<Self, ProgramError> {
        let mut cues = Self::default();
        let mut offset = 0;
        for word in text.split_inclusive(|c: char| c.is_whitespace() || c == ',') {
            let at = offset;
            offset += word.len();
            let word = word.trim_end_matches(|c: char| c.is_whitespace() || c == ',');
            if word.is_empty() {
                continue;
            }
            let span = at..at + word.len();
            let error = |message: &str| ProgramError {
                span: span.clone(),
                message: message.to_owned(),
            };
            // Début et fin de l'unité écrite : la mesure, le temps ou le
            // quart de temps.
            let unit = |text: &str| -> Result<(Place, Place), ProgramError> {
                let wrong = || {
                    error(
                        "un départ est une mesure (« 3 »), un temps (« 3.2 »), un quart de \
                         temps (« 3.2.4 ») ou une suite (« 5-12 »)",
                    )
                };
                let mut parts = text.split('.').map(|part| part.parse::<u64>().ok());
                let numbers = [
                    parts.next().flatten(),
                    parts.next().flatten(),
                    parts.next().flatten(),
                ];
                if parts.next().is_some()
                    || text.split('.').count() != numbers.iter().flatten().count()
                {
                    return Err(wrong());
                }
                let Some(bar) = numbers[0] else {
                    return Err(wrong());
                };
                if !(1..=MAX_SONG_BARS).contains(&bar) {
                    return Err(error(&format!(
                        "une mesure se compte de 1 à {MAX_SONG_BARS}"
                    )));
                }
                let bar = bar - 1;
                match (numbers[1], numbers[2]) {
                    (None, _) => Ok(((bar, 0), (bar + 1, 0))),
                    (Some(beat), _) if !(1..=64).contains(&beat) => {
                        Err(error("un temps se compte à partir de 1"))
                    }
                    (Some(beat), None) => {
                        let start = (beat - 1) * QUARTERS;
                        Ok(((bar, start), (bar, start + QUARTERS)))
                    }
                    (Some(_), Some(quarter)) if !(1..=QUARTERS).contains(&quarter) => {
                        Err(error("un quart de temps se compte de 1 à 4"))
                    }
                    (Some(beat), Some(quarter)) => {
                        let start = (beat - 1) * QUARTERS + quarter - 1;
                        Ok(((bar, start), (bar, start + 1)))
                    }
                }
            };
            let (first, last) = match word.split_once('-') {
                Some((first, last)) => (unit(first)?.0, unit(last)?.1),
                None => unit(word)?,
            };
            if last <= first {
                return Err(error("la suite finit avant de commencer"));
            }
            cues.add(first, last);
        }
        Ok(cues)
    }

    /// Texte de ces départs, tel que [`Cues::parse`] le relit.
    pub fn write(&self) -> String {
        let words: Vec<String> = self
            .zones
            .iter()
            .map(|&(start, end)| {
                let (bar, at) = start;
                // Une seule unité s'écrit d'un mot.
                if at == 0 && end == (bar + 1, 0) {
                    return word(start, Unit::Bar);
                }
                if at % QUARTERS == 0 && end == (bar, at + QUARTERS) {
                    return word(start, Unit::Beat);
                }
                if end == (bar, at + 1) {
                    return word(start, Unit::Quarter);
                }
                // Sinon, de l'unité la plus large qui commence là à la
                // dernière qui finit à la fin.
                let first = match at {
                    0 => Unit::Bar,
                    at if at % QUARTERS == 0 => Unit::Beat,
                    _ => Unit::Quarter,
                };
                let last = match end {
                    (bar, 0) => word((bar.saturating_sub(1), 0), Unit::Bar),
                    // Un temps entamé avant le début ne se nomme pas : son
                    // dernier quart, lui, est tout entier dans la suite.
                    (bar, to) if to % QUARTERS == 0 && (bar, to - QUARTERS) >= start => {
                        word((bar, to - QUARTERS), Unit::Beat)
                    }
                    (bar, to) => word((bar, to - 1), Unit::Quarter),
                };
                format!("{}-{last}", word(start, first))
            })
            .collect();
        words.join(" ")
    }

    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
    }

    /// Suites où le départ est donné, en temps, dans un morceau aux mesures
    /// de `bar` temps : du début compris à la fin non comprise, triées,
    /// celles qui se touchent réunies.
    pub fn spans(&self, bar: f64) -> Vec<(f64, f64)> {
        let limit = MAX_SONG_BARS as f64 * bar;
        let mut spans: Vec<(f64, f64)> = self
            .zones
            .iter()
            .map(|&(start, end)| (beats(start, bar), beats(end, bar).min(limit)))
            .filter(|(start, end)| end > start)
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::with_capacity(spans.len());
        for (start, end) in spans {
            match merged.last_mut() {
                Some(last) if start <= last.1 + NEAR => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        merged
    }

    /// Suite qui contient l'instant `at`, en temps.
    pub fn span_at(&self, at: f64, bar: f64) -> Option<(f64, f64)> {
        let spans = self.spans(bar);
        spans
            .into_iter()
            .find(|&(start, end)| start <= at + NEAR && at + NEAR < end)
    }

    /// Donne le départ de `start` à `end` non compris : les suites qu'il
    /// touche se fondent avec lui.
    fn add(&mut self, start: Place, end: Place) {
        let (mut start, mut end) = (start, end.min((MAX_SONG_BARS, 0)));
        if end <= start {
            return;
        }
        self.zones.retain(|&(other_start, other_end)| {
            let apart = other_end < start || end < other_start;
            if !apart {
                start = start.min(other_start);
                end = end.max(other_end);
            }
            apart
        });
        let at = self.zones.partition_point(|&(other, _)| other < start);
        self.zones.insert(at, (start, end));
    }

    /// Ces départs et ceux de `other`, réunis.
    pub fn union(&self, other: &Cues) -> Cues {
        let mut all = self.clone();
        for &(start, end) in &other.zones {
            all.add(start, end);
        }
        all
    }

    /// Ces départs, récrits pour des mesures de `bar` temps : les suites
    /// qui se touchent réunies.
    fn tidy(&mut self, bar: f64) {
        let spans = self.spans(bar);
        self.zones = spans
            .into_iter()
            .map(|(start, end)| (place(start, bar), place(end, bar)))
            .collect();
    }

    /// Un clic sur la case qui va de `from` à `to`, en temps : il y pose un
    /// départ, ou retire la suite qui s'y trouve.
    pub fn toggle(&mut self, from: f64, to: f64, bar: f64) {
        self.tidy(bar);
        match self.span_at(from, bar) {
            Some((start, _)) => {
                let start = place(start, bar);
                self.zones.retain(|zone| zone.0 != start);
            }
            None => self.add(place(from, bar), place(to, bar)),
        }
        self.tidy(bar);
    }

    /// Un glisser de `from` à `to`, en temps : le départ est donné sur
    /// tout ce qui les sépare.
    pub fn stretch(&mut self, from: f64, to: f64, bar: f64) {
        self.add(place(from.min(to), bar), place(from.max(to), bar));
        self.tidy(bar);
    }

    /// Textes lancés par ces seuls départs, jusqu'à la mesure `until` non
    /// comprise, dans un morceau dont les mesures durent `bar` temps. Un
    /// texte part au début d'une suite, ou dès que le précédent finit, et
    /// reprend tant que sa fin tombe dans une suite. `texts` : le texte lancé
    /// selon la mesure ; ailleurs, c'est tout le module, long de `length`
    /// temps.
    pub fn runs(&self, texts: &[CueText], length: f64, bar: f64, until: u64) -> Vec<CueRun> {
        let mut runs = Vec::new();
        let mut free = 0.0f64;
        for (start, end) in self.spans(bar) {
            let mut at = start.max(free);
            let end = end.min(until as f64 * bar);
            while at < end - 1e-9 {
                let (offset, length) = text_at(texts, at, bar).unwrap_or((0.0, length));
                let length = length.max(1e-3);
                runs.push(CueRun {
                    start: at,
                    offset,
                    length,
                });
                at += length;
                free = at;
            }
        }
        runs
    }
}

/// Place et longueur du texte lancé par un départ donné à `beats`.
fn text_at(texts: &[CueText], beats: f64, bar: f64) -> Option<(f64, f64)> {
    let at = (beats / bar + 1e-9).floor() as u64;
    let text = texts
        .iter()
        .find(|text| (text.start..text.end).contains(&at))?;
    Some((text.offset, text.length))
}

/// Où en est un module qui attend un départ ou tourne en boucle : ce que le
/// moteur publie et que montre le bandeau de départ du module.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Playhead {
    /// Il ne joue pas, et aucun départ n'est à moins d'une mesure.
    #[default]
    Silent,
    /// Son départ est donné, la lecture à l'arrêt.
    Armed,
    /// Il part dans tant de temps.
    Coming(f32),
    /// Il joue : la part déjà jouée, de 0 à 1, et s'il se taira à la fin
    /// parce qu'on a retiré le départ.
    Playing { progress: f32, ending: bool },
}

impl Playhead {
    /// Ce qui tourne en boucle, à `at` temps d'une boucle de `length` temps ;
    /// `None` à l'arrêt.
    pub fn turning(at: Option<f64>, length: f64) -> Self {
        match at {
            Some(at) if length > 0.0 => Playhead::Playing {
                progress: (at.rem_euclid(length) / length) as f32,
                ending: false,
            },
            _ => Playhead::Silent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_are_read_and_written_as_bars_counted_from_one() {
        let cues = Cues::parse("17, 1  5-12").unwrap();
        assert_eq!(cues.spans(4.0), [(0.0, 4.0), (16.0, 48.0), (64.0, 68.0)]);
        assert_eq!(cues.write(), "1 5-12 17");
        assert_eq!(Cues::parse(&cues.write()).unwrap(), cues);
        assert!(Cues::parse("").unwrap().is_empty());
        // Des suites qui se touchent n'en font qu'une.
        assert_eq!(Cues::parse("3-4 5 2-3").unwrap().write(), "2-5");
        for (text, span) in [("1 x", 2..3), ("0", 0..1), ("4-2", 0..3), ("1 2000", 2..6)] {
            assert_eq!(Cues::parse(text).unwrap_err().span, span, "{text}");
        }
    }

    #[test]
    fn a_click_sets_or_removes_a_cue_and_a_drag_stretches_it() {
        let mut cues = Cues::default();
        cues.toggle(16.0, 20.0, 4.0);
        cues.stretch(48.0, 32.0, 4.0);
        assert_eq!(cues.write(), "5 9-12");
        // Un clic dans une suite la retire entière.
        cues.toggle(36.0, 40.0, 4.0);
        assert_eq!(cues.write(), "5");
        cues.stretch(16.0, 28.0, 4.0);
        assert_eq!(cues.write(), "5-7");
    }

    #[test]
    fn cues_are_set_down_to_a_quarter_of_a_beat() {
        // Le troisième temps de la mesure 2, puis du dernier quart du
        // premier temps de la mesure 3 à la fin de son deuxième temps.
        let cues = Cues::parse("2.3 3.1.4-3.2").unwrap();
        assert_eq!(cues.spans(4.0), [(6.0, 7.0), (8.75, 10.0)]);
        assert_eq!(cues.write(), "2.3 3.1.4-3.2");
        for text in [
            "1",
            "2.1",
            "2.1.1",
            "2.4.4",
            "1-2.2",
            "2.3-4",
            "1.2.2-1.2.3",
            "3.2-3.4",
        ] {
            assert_eq!(Cues::parse(text).unwrap().write(), text);
        }
        // En trois temps, les mesures sont plus courtes.
        assert_eq!(
            Cues::parse("2 3.2").unwrap().spans(3.0),
            [(3.0, 6.0), (7.0, 8.0)]
        );
        // Un clic à la division : un demi-temps, puis son voisin, qui s'y
        // joint ; un clic dessus retire le tout.
        let mut cues = Cues::default();
        cues.toggle(4.5, 5.0, 4.0);
        assert_eq!(cues.write(), "2.1.3-2.1.4");
        cues.toggle(5.0, 5.5, 4.0);
        assert_eq!(cues.write(), "2.1.3-2.2.2");
        cues.toggle(5.25, 5.5, 4.0);
        assert!(cues.is_empty());
        // La fin d'une mesure rejoint la suivante.
        let mut cues = Cues::parse("1.4 2").unwrap();
        cues.stretch(3.0, 3.5, 4.0);
        assert_eq!(cues.write(), "1.4-2");
        for text in ["1.0", "1.2.5", "1.2.3.4", "1.", ".2", "2.1-1"] {
            assert!(Cues::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_text_starts_on_a_cue_and_repeats_while_the_cue_lasts() {
        let cues = Cues::parse("1 5-12 17").unwrap();
        // Deux mesures : une fois à la mesure 1, puis de 5 à 12 tant que la
        // fin du texte y tombe, puis une fois à la mesure 17.
        assert_eq!(bars(&cues, 2, 100), [0, 4, 6, 8, 10, 16]);
        // Trois mesures : la dernière reprise déborde, et la suivante attend.
        assert_eq!(bars(&cues, 3, 100), [0, 4, 7, 10, 16]);
        assert_eq!(bars(&Cues::parse("1-4 6").unwrap(), 4, 100), [0, 5]);
        assert_eq!(bars(&Cues::parse("1-3 4").unwrap(), 5, 100), [0]);
        assert_eq!(bars(&cues, 2, 6), [0, 4]);
    }

    /// Mesures où un texte de `cycles` mesures de quatre temps commence.
    fn bars(cues: &Cues, cycles: u64, until: u64) -> Vec<u64> {
        let runs = cues.runs(&[], cycles as f64 * 4.0, 4.0, until);
        runs.iter().map(|run| (run.start / 4.0) as u64).collect()
    }

    #[test]
    fn a_cue_starts_the_text_of_the_bar_it_is_given_in() {
        // Deux textes : un de deux mesures aux mesures 1 à 4, un d'une
        // demi-mesure ensuite.
        let texts = [
            CueText {
                start: 0,
                end: 4,
                offset: 4.0,
                length: 8.0,
            },
            CueText {
                start: 4,
                end: 8,
                offset: 12.0,
                length: 2.0,
            },
        ];
        let runs = Cues::parse("4 6").unwrap().runs(&texts, 4.0, 4.0, 100);
        let seen: Vec<_> = runs.iter().map(|r| (r.start, r.offset, r.length)).collect();
        // Le premier déborde sur la mesure 5 ; le second tourne dans sa
        // mesure tant que le départ y est donné.
        assert_eq!(
            seen,
            [(12.0, 4.0, 8.0), (20.0, 12.0, 2.0), (22.0, 12.0, 2.0)]
        );
    }
}
