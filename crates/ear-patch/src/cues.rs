//! Départs d'un motif qui attend qu'on le lance.
//!
//! Un « Motif » ou des « Percussions » dont le réglage « Attend le départ »
//! est coché ne jouent rien d'eux-mêmes. Un départ les lance au début d'une
//! mesure ; ils jouent leur texte une fois, et ne le reprennent que si le
//! départ est encore donné à ce moment-là. Le départ vient du réglage
//! « Départ » (une coche, un câble, une macro), ou des mesures notées ici,
//! qui se posent dans la frise :
//!
//! ```text
//! 1 5-12 17
//! ```
//!
//! - `1` : un départ à la mesure 1 ; le texte joue une fois ;
//! - `5-12` : le départ est donné de la mesure 5 à la mesure 12 comprise ;
//!   le texte reprend tant que sa fin tombe dans ces mesures.

use crate::form::MAX_SONG_BARS;
use crate::program::ProgramError;

/// Mesures où le départ d'un motif est donné.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cues {
    /// Suites de mesures, comptées de zéro : de la première comprise à la
    /// dernière non comprise. Triées, sans recouvrement ni contact.
    zones: Vec<(u64, u64)>,
}

impl Cues {
    /// Lit des départs : des mesures comptées de 1, seules (`3`) ou en
    /// suites (`5-12`), séparées par des espaces ou des virgules.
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
            let bar = |text: &str| match text.parse::<u64>() {
                Ok(bar) if (1..=MAX_SONG_BARS).contains(&bar) => Ok(bar - 1),
                Ok(_) => Err(error(&format!(
                    "une mesure se compte de 1 à {MAX_SONG_BARS}"
                ))),
                Err(_) => Err(error(
                    "un départ est une mesure (« 3 ») ou une suite de mesures (« 5-12 »)",
                )),
            };
            let (first, last) = match word.split_once('-') {
                Some((first, last)) => (bar(first)?, bar(last)?),
                None => (bar(word)?, bar(word)?),
            };
            if last < first {
                return Err(error("la suite finit avant de commencer"));
            }
            cues.add(first, last + 1);
        }
        Ok(cues)
    }

    /// Texte de ces départs, tel que [`Cues::parse`] le relit.
    pub fn write(&self) -> String {
        let words: Vec<String> = self
            .zones
            .iter()
            .map(|&(start, end)| match end - start {
                1 => format!("{}", start + 1),
                _ => format!("{}-{end}", start + 1),
            })
            .collect();
        words.join(" ")
    }

    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
    }

    /// Suites de mesures où le départ est donné, comptées de zéro : de la
    /// première comprise à la dernière non comprise.
    pub fn zones(&self) -> &[(u64, u64)] {
        &self.zones
    }

    /// Suite qui contient la mesure `bar`, comptée de zéro.
    pub fn zone_at(&self, bar: u64) -> Option<(u64, u64)> {
        let zones = self.zones.iter().copied();
        zones
            .into_iter()
            .find(|&(start, end)| (start..end).contains(&bar))
    }

    /// Donne le départ de la mesure `start` à la mesure `end` non comprise :
    /// les suites qu'elle touche se fondent avec elle.
    fn add(&mut self, start: u64, end: u64) {
        let (mut start, mut end) = (start, end.min(MAX_SONG_BARS));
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

    /// Un clic sur la mesure `bar` : il y pose un départ, ou retire la suite
    /// qui s'y trouve.
    pub fn toggle(&mut self, bar: u64) {
        match self.zone_at(bar) {
            Some(zone) => self.zones.retain(|other| *other != zone),
            None => self.add(bar, bar + 1),
        }
    }

    /// Un glisser de la mesure `from` à la mesure `to`, dans un sens ou dans
    /// l'autre : le départ est donné sur toutes ces mesures.
    pub fn stretch(&mut self, from: u64, to: u64) {
        self.add(from.min(to), from.max(to) + 1);
    }

    /// Mesures où un texte long de `cycles` mesures commence, avec ces seuls
    /// départs, jusqu'à la mesure `until` non comprise : il part au début
    /// d'une suite, ou dès qu'il est libre, et reprend tant que sa fin tombe
    /// dans une suite.
    pub fn runs(&self, cycles: u64, until: u64) -> Vec<u64> {
        let cycles = cycles.max(1);
        let mut runs = Vec::new();
        let mut free = 0;
        for &(start, end) in &self.zones {
            let mut at = start.max(free);
            while at < end.min(until) {
                runs.push(at);
                at += cycles;
                free = at;
            }
        }
        runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_are_read_and_written_as_bars_counted_from_one() {
        let cues = Cues::parse("17, 1  5-12").unwrap();
        assert_eq!(cues.zones(), [(0, 1), (4, 12), (16, 17)]);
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
        cues.toggle(4);
        cues.stretch(11, 8);
        assert_eq!(cues.write(), "5 9-12");
        // Un clic dans une suite la retire entière.
        cues.toggle(9);
        assert_eq!(cues.write(), "5");
        cues.stretch(4, 6);
        assert_eq!(cues.write(), "5-7");
    }

    #[test]
    fn a_text_starts_on_a_cue_and_repeats_while_the_cue_lasts() {
        let cues = Cues::parse("1 5-12 17").unwrap();
        // Deux mesures : une fois à la mesure 1, puis de 5 à 12 tant que la
        // fin du texte y tombe, puis une fois à la mesure 17.
        assert_eq!(cues.runs(2, 100), [0, 4, 6, 8, 10, 16]);
        // Trois mesures : la dernière reprise déborde, et la suivante attend.
        assert_eq!(cues.runs(3, 100), [0, 4, 7, 10, 16]);
        assert_eq!(Cues::parse("1-4 6").unwrap().runs(4, 100), [0, 5]);
        assert_eq!(Cues::parse("1-3 4").unwrap().runs(5, 100), [0]);
        assert_eq!(cues.runs(2, 6), [0, 4]);
    }
}
