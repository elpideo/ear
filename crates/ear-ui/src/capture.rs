//! Prise au clavier : les notes jouées pendant la lecture sont notées, puis
//! écrites en texte de Motif.

use ear_patch::{ClipNote, NodeId, TimeSignature, WriteOptions, write_pattern_with};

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
        }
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
        (!self.notes.is_empty()).then(|| write_pattern_with(&self.notes, options))
    }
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
