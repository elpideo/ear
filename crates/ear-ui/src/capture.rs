//! Prise au clavier : les notes jouées pendant la lecture sont notées, puis
//! écrites en texte de Motif.

use ear_patch::{
    ClipNote, NodeId, TimeSignature, WRITE_STEPS_PER_BEAT, WriteOptions, write_pattern_with,
};

/// Temps, en secondes, que met le transcripteur à analyser ce qu'il entend,
/// en plus de sa tenue.
pub(crate) const ANALYSIS: f64 = 0.04;

/// Prise en cours, lancée depuis le module « Clavier » `node`.
#[derive(Clone, Debug)]
pub(crate) struct Take {
    pub node: NodeId,
    /// Chiffrage du morceau quand la prise est lancée : ses mesures.
    signature: TimeSignature,
    /// Horloge de la prise, une fois la lecture lancée : position en temps
    /// depuis le début de la mesure où elle a commencé, et dernière position
    /// de lecture vue.
    clock: Option<(f64, f64)>,
    /// Touches tenues à l'image précédente, un bit par note MIDI.
    held: u128,
    /// Notes en cours : note et début.
    open: Vec<(u8, f64)>,
    notes: Vec<ClipNote>,
    /// Prise d'un transcripteur : le retard, en temps, de ce qu'il entend.
    /// Ses notes sont alors rapprochées de la grille (voir [`settle`]).
    lag: Option<f64>,
}

impl Take {
    pub fn new(node: NodeId, signature: TimeSignature) -> Self {
        Self {
            node,
            signature,
            clock: None,
            held: 0,
            open: Vec::new(),
            notes: Vec::new(),
            lag: None,
        }
    }

    /// La prise est celle d'un transcripteur, qui entend avec `lag` temps de
    /// retard.
    pub fn listens(&mut self, lag: f64) {
        self.lag = Some(lag);
    }

    /// La prise attend que la lecture soit lancée.
    pub fn is_waiting(&self) -> bool {
        self.clock.is_none()
    }

    /// Relève les touches tenues (`held`) à la position de lecture `beats`
    /// (`None` à l'arrêt : la prise attend). `playback_loop` est la boucle
    /// de lecture, pour suivre le temps quand elle reboucle : la prise, elle,
    /// continue d'avancer.
    pub fn update(&mut self, held: u128, beats: Option<f64>, playback_loop: Option<(f64, f64)>) {
        let Some(beats) = beats else {
            return;
        };
        let position = match self.clock {
            None => {
                let bar = self.signature.bar();
                let origin = (beats / bar).floor() * bar;
                beats - origin
            }
            Some((position, last)) => {
                let step = if beats >= last {
                    beats - last
                } else {
                    // Retour en arrière : la boucle a repris au départ, ou la
                    // lecture a été relancée.
                    playback_loop.map_or(0.0, |(start, end)| {
                        ((end - last) + (beats - start)).max(0.0)
                    })
                };
                position + step
            }
        };
        self.clock = Some((position, beats));
        let pressed = held & !self.held;
        let released = self.held & !held;
        for note in 0..128u8 {
            let bit = 1u128 << note;
            if released & bit != 0 {
                self.close(note, position);
            }
            if pressed & bit != 0 {
                self.open.push((note, position));
            }
        }
        self.held = held;
    }

    fn close(&mut self, note: u8, position: f64) {
        if let Some(index) = self.open.iter().position(|&(n, _)| n == note) {
            let (_, start) = self.open.remove(index);
            self.notes.push(ClipNote {
                start: start as f32,
                length: (position - start) as f32,
                note,
                velocity: 1.0,
                controls: [0.0; 3],
            });
        }
    }

    /// Arrête la prise : le texte du motif joué, ou `None` si aucune note
    /// n'a été jouée.
    pub fn finish(mut self) -> Option<String> {
        let position = self.clock.map_or(0.0, |(position, _)| position);
        while let Some(&(note, _)) = self.open.first() {
            self.close(note, position);
        }
        let options = WriteOptions {
            signature: self.signature,
            ..WriteOptions::default()
        };
        if let Some(lag) = self.lag {
            let step = 1.0 / f64::from(WRITE_STEPS_PER_BEAT);
            self.notes = settle(&self.notes, step, lag);
        }
        (!self.notes.is_empty()).then(|| write_pattern_with(&self.notes, options))
    }
}

/// Rapproche de la grille les notes d'une voix entendue, une à la fois :
/// elles sont avancées de `lag`, le retard de l'écoute ; une note plus
/// courte qu'un demi-pas est une hésitation, qui rejoint la note qu'elle
/// touche (la suivante d'abord : une voix cherche sa note en l'attaquant) ou
/// disparaît ; une note reprise après une coupure aussi courte est tenue ;
/// puis débuts et fins se posent sur le pas le plus proche, sans se
/// chevaucher.
fn settle(notes: &[ClipNote], step: f64, lag: f64) -> Vec<ClipNote> {
    let brief = step / 2.0;
    // Début, fin, note.
    let mut heard: Vec<(f64, f64, u8)> = notes
        .iter()
        .map(|n| {
            let start = (f64::from(n.start) - lag).max(0.0);
            let end = (f64::from(n.start) + f64::from(n.length) - lag).max(start);
            (start, end, n.note)
        })
        .collect();
    heard.sort_by(|a, b| a.0.total_cmp(&b.0));
    let join = |heard: &mut Vec<(f64, f64, u8)>| {
        let mut i = 1;
        while i < heard.len() {
            if heard[i].2 == heard[i - 1].2 && heard[i].0 - heard[i - 1].1 < brief {
                heard[i - 1].1 = heard[i].1.max(heard[i - 1].1);
                heard.remove(i);
            } else {
                i += 1;
            }
        }
    };
    join(&mut heard);
    let mut i = 0;
    while i < heard.len() {
        let (start, end, _) = heard[i];
        if end - start >= brief {
            i += 1;
            continue;
        }
        if heard.get(i + 1).is_some_and(|next| next.0 - end < brief) {
            heard[i + 1].0 = start;
        } else if i > 0 && start - heard[i - 1].1 < brief {
            heard[i - 1].1 = end;
        }
        heard.remove(i);
    }
    join(&mut heard);
    let snap = |beats: f64| (beats / step).round() * step;
    let mut settled: Vec<(f64, f64, u8)> = Vec::new();
    for (start, end, note) in heard {
        let at = snap(start);
        let until = snap(end).max(at + step);
        match settled.last_mut() {
            // Deux notes sur le même pas : la plus longue le garde.
            Some(last) if last.0 >= at => {
                if until - at > last.1 - last.0 {
                    *last = (last.0, until.max(last.0 + step), note);
                }
            }
            Some(last) => {
                last.1 = last.1.min(at);
                settled.push((at, until, note));
            }
            None => settled.push((at, until, note)),
        }
    }
    settled
        .into_iter()
        .map(|(start, end, note)| ClipNote {
            start: start as f32,
            length: (end - start) as f32,
            note,
            velocity: 1.0,
            controls: [0.0; 3],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const C4: u128 = 1 << 60;
    const E4: u128 = 1 << 64;

    #[test]
    fn a_take_starts_with_playback_and_counts_from_its_bar() {
        let mut take = Take::new(NodeId(1), TimeSignature::default());
        // À l'arrêt, elle attend.
        take.update(C4, None, None);
        assert!(take.is_waiting());
        // Lancée au temps 5 : la mesure commence au temps 4.
        take.update(0, Some(5.0), None);
        take.update(C4, Some(5.0), None);
        take.update(C4 | E4, Some(6.0), None);
        take.update(E4, Some(6.5), None);
        take.update(0, Some(7.0), None);
        // Do de 1 à 2,5, mi de 2 à 3 : ils se chevauchent, deux couches.
        assert_eq!(
            take.finish().as_deref(),
            Some("[~@2 c4@3 ~@3],\n[~@2 e4 ~]")
        );
    }

    #[test]
    fn what_a_transcriber_hears_is_brought_back_to_the_grid() {
        const D4: u128 = 1 << 62;
        let mut take = Take::new(NodeId(1), TimeSignature::default());
        // Il entend avec 0,2 temps de retard.
        take.listens(0.2);
        let heard = [
            (0.0, 0),
            // Un do chanté du temps 1 au temps 3 : la voix l'attaque par un
            // ré, puis craque un instant.
            (1.2, D4),
            (1.28, C4),
            (2.17, 0),
            (2.22, C4),
            (3.2, 0),
            // Un bruit, loin de toute note.
            (3.6, E4),
            (3.65, 0),
            (4.0, 0),
        ];
        for (beats, held) in heard {
            take.update(held, Some(beats), None);
        }
        assert_eq!(take.finish().as_deref(), Some("[~ c4@2 ~]"));

        // Deux notes un peu en avance ou en retard se posent sur leur double
        // croche, sans se chevaucher ni laisser de trou entre elles.
        let mut take = Take::new(NodeId(1), TimeSignature::default());
        take.listens(0.0);
        for (beats, held) in [(0.0, 0), (0.95, C4), (2.08, E4), (2.9, 0), (4.0, 0)] {
            take.update(held, Some(beats), None);
        }
        assert_eq!(take.finish().as_deref(), Some("[~ c4 e4 ~]"));
    }

    #[test]
    fn a_take_goes_on_across_the_playback_loop() {
        let mut take = Take::new(NodeId(1), TimeSignature::default());
        let looping = Some((0.0, 4.0));
        take.update(0, Some(0.0), looping);
        take.update(C4, Some(3.0), looping);
        // La boucle reprend au temps 0 : la prise continue en mesure 2.
        take.update(0, Some(1.0), looping);
        take.update(E4, Some(2.0), looping);
        take.update(0, Some(3.0), looping);
        assert_eq!(take.finish().as_deref(), Some("<[~@3 c4:d2] [~@2 e4 ~]>"));
    }

    #[test]
    fn an_empty_take_gives_nothing_and_held_notes_end_with_it() {
        let mut take = Take::new(NodeId(1), TimeSignature::default());
        take.update(0, Some(0.0), None);
        take.update(0, Some(2.0), None);
        assert_eq!(take.clone().finish(), None);
        take.update(C4, Some(2.0), None);
        take.update(C4, Some(4.0), None);
        assert_eq!(take.finish().as_deref(), Some("[~ c4]"));
    }
}
