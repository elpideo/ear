//! Lecture d'un programme (voir [`ear_patch::parse_program`]) : la valeur
//! du segment courant, et l'avance dans le temps, en secondes ou en temps.

use ear_patch::{Segment, Unit};

#[derive(Clone, Debug)]
pub(crate) struct Timeline {
    segments: Vec<Segment>,
    /// Valeur avant le premier segment : départ d'une première rampe.
    pub start: f32,
    /// Le programme recommence quand il est fini.
    pub looping: bool,
    /// Segment courant.
    index: usize,
    /// Avancée dans le segment courant, dans son unité.
    position: f64,
    /// Le programme est fini (sans boucle) : la valeur reste la dernière.
    done: bool,
    /// Fin de chaque segment, en temps depuis le début du programme, quand
    /// toutes les durées sont écrites en temps ou en mesures : la place dans
    /// le programme se déduit alors de la position de lecture. Vide sinon.
    ends: Vec<f64>,
}

impl Timeline {
    pub fn new(segments: Vec<Segment>) -> Self {
        let mut ends = Vec::new();
        if segments.iter().all(|segment| segment.unit == Unit::Beats) {
            let mut end = 0.0;
            for segment in &segments {
                end += f64::from(segment.length);
                ends.push(end);
            }
        }
        Self {
            ends,
            segments,
            start: 0.0,
            looping: true,
            index: 0,
            position: 0.0,
            done: false,
        }
    }

    /// Revient au début du programme.
    pub fn restart(&mut self) {
        self.index = 0;
        self.position = 0.0;
        self.done = false;
    }

    /// Le programme se place d'après la position de lecture : toutes ses
    /// durées sont en temps ou en mesures.
    pub fn follows_beats(&self) -> bool {
        !self.ends.is_empty()
    }

    /// Place le programme là où il en est à `beats` temps du début du
    /// morceau ; sans effet si [`Timeline::follows_beats`] ne tient pas. En
    /// boucle, le programme se répète tout au long du morceau.
    pub fn locate(&mut self, beats: f64) {
        let Some(&total) = self.ends.last() else {
            return;
        };
        // Une position à un cheveu de la fin d'un segment est déjà dans le
        // suivant : les positions s'additionnent bloc après bloc.
        let mut beats = beats.max(0.0) + 1e-9;
        if beats >= total {
            if !self.looping || total <= 0.0 {
                self.index = self.segments.len() - 1;
                self.position = f64::from(self.segments[self.index].length);
                self.done = true;
                return;
            }
            beats %= total;
        }
        let index = self.ends.partition_point(|&end| end <= beats);
        let index = index.min(self.segments.len() - 1);
        let start = match index {
            0 => 0.0,
            _ => self.ends[index - 1],
        };
        self.index = index;
        self.position = (beats - start).max(0.0);
        self.done = false;
    }

    /// Reprend l'avancée d'une autre lecture du même nœud ; le programme a pu
    /// changer, l'avancée est ramenée dans ses bornes.
    pub fn adopt(&mut self, old: &Timeline) {
        self.index = old.index;
        self.position = old.position;
        self.done = old.done;
        if self.index >= self.segments.len() {
            self.restart();
        }
    }

    /// Segment courant ; `None` sans programme.
    pub fn index(&self) -> Option<usize> {
        (!self.segments.is_empty()).then(|| self.index.min(self.segments.len() - 1))
    }

    /// Part du programme déjà passée, de 0 à 1, au tempo de `rate` temps
    /// par seconde ; `None` sans programme.
    pub fn progress(&self, rate: f64) -> Option<f32> {
        let index = self.index()?;
        let seconds = |segment: &Segment, length: f64| match segment.unit {
            Unit::Seconds => length,
            Unit::Beats => length / rate,
        };
        let turn = |segments: &[Segment]| -> f64 {
            let lengths = segments.iter().map(|s| seconds(s, f64::from(s.length)));
            lengths.sum()
        };
        let total = turn(&self.segments);
        let done = turn(&self.segments[..index]) + seconds(&self.segments[index], self.position);
        (total > 0.0 && total.is_finite()).then(|| (done / total).clamp(0.0, 1.0) as f32)
    }

    /// Valeur au début du programme ; `start` sans programme.
    pub fn initial_value(&self) -> f32 {
        match self.segments.first() {
            Some(first) if first.ramp => first.from.unwrap_or(self.start),
            Some(first) => first.to,
            None => self.start,
        }
    }

    /// Valeur courante ; `start` sans programme.
    pub fn value(&self) -> f32 {
        let Some(index) = self.index() else {
            return self.start;
        };
        let segment = &self.segments[index];
        if self.done || !segment.ramp {
            return segment.to;
        }
        let previous = match index {
            0 => self.start,
            _ => self.segments[index - 1].to,
        };
        let from = segment.from.unwrap_or(previous);
        let progress = (self.position / f64::from(segment.length)).clamp(0.0, 1.0) as f32;
        from + (segment.to - from) * progress
    }

    /// Rattrape une absence de `seconds` secondes et `beats` temps, aussi
    /// longue soit-elle : les tours entiers d'un programme en boucle sont
    /// sautés d'un coup.
    pub fn skip(&mut self, seconds: f64, beats: f64) {
        if seconds <= 0.0 {
            return;
        }
        let rate = beats / seconds;
        let turn: f64 = self
            .segments
            .iter()
            .map(|segment| match segment.unit {
                Unit::Seconds => f64::from(segment.length),
                Unit::Beats => f64::from(segment.length) / rate,
            })
            .sum();
        let seconds = if self.looping && turn > 0.0 && turn.is_finite() {
            seconds % turn
        } else {
            seconds
        };
        self.advance(seconds, seconds * rate);
    }

    /// Avance de `seconds` secondes, pendant lesquelles passent `beats`
    /// temps. Un segment fini laisse la place au suivant, qui prend le reste
    /// du temps.
    pub fn advance(&mut self, mut seconds: f64, mut beats: f64) {
        if self.segments.is_empty() || self.done {
            return;
        }
        // Chaque tour finit un segment ou épuise le temps ; les durées sont
        // positives, le nombre de tours est donc borné par celui des
        // segments franchis.
        for _ in 0..=self.segments.len() * 2 {
            let segment = &self.segments[self.index];
            let step = match segment.unit {
                Unit::Seconds => seconds,
                Unit::Beats => beats,
            };
            let left = f64::from(segment.length) - self.position;
            if step < left - 1e-9 {
                self.position += step;
                return;
            }
            // Fin du segment : le reste du temps va au suivant.
            let used = if step > 0.0 {
                (left / step).clamp(0.0, 1.0)
            } else {
                1.0
            };
            seconds *= 1.0 - used;
            beats *= 1.0 - used;
            self.position = 0.0;
            self.index += 1;
            if self.index == self.segments.len() {
                if !self.looping {
                    self.index -= 1;
                    self.done = true;
                    return;
                }
                self.index = 0;
            }
            if seconds <= 0.0 && beats <= 0.0 {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ear_patch::parse_program;

    fn timeline(text: &str) -> Timeline {
        let mut timeline = Timeline::new(parse_program(text, 0.0..1000.0).unwrap());
        timeline.start = 100.0;
        timeline
    }

    #[test]
    fn jumps_ramps_and_loops() {
        let mut t = timeline("60@1s >40@2s 10..20@4t");
        assert_eq!(t.value(), 60.0);
        t.advance(1.0, 0.0);
        assert_eq!((t.index(), t.value()), (Some(1), 60.0), "début de la rampe");
        t.advance(1.0, 0.0);
        assert_eq!(t.value(), 50.0, "à mi-rampe");
        t.advance(1.0, 0.0);
        assert_eq!((t.index(), t.value()), (Some(2), 10.0));
        // Ce segment se compte en temps : les secondes seules n'avancent pas.
        t.advance(5.0, 2.0);
        assert_eq!(t.value(), 15.0);
        t.advance(0.0, 2.5);
        assert_eq!(t.index(), Some(0), "en boucle");
    }

    #[test]
    fn the_rest_of_a_step_goes_to_the_next_segment() {
        let mut t = timeline("60@1s 70@1s 80@1s");
        t.advance(2.5, 0.0);
        assert_eq!(t.value(), 80.0);
        t.looping = false;
        t.advance(10.0, 0.0);
        assert_eq!(t.value(), 80.0, "fini, il garde la dernière valeur");
    }

    #[test]
    fn a_long_absence_is_caught_up_at_once() {
        // Tour de 3 s : 1 s, puis 4 temps à 2 temps par seconde.
        let mut t = timeline("60@1s 70@4t");
        t.advance(0.5, 1.0);
        t.skip(3_000.0, 6_000.0);
        assert_eq!(t.index(), Some(0));
        t.skip(3_001.0, 6_002.0);
        assert_eq!(t.index(), Some(1));
        t.looping = false;
        t.skip(3_000.0, 6_000.0);
        assert_eq!(t.value(), 70.0, "fini");
    }

    #[test]
    fn a_first_ramp_starts_from_the_start_value() {
        let mut t = timeline(">200@2s");
        t.advance(1.0, 0.0);
        assert_eq!(t.value(), 150.0);
    }
}
