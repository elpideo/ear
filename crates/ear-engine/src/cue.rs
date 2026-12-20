//! Départ d'un « Motif » ou de « Percussions » qui l'attendent (voir
//! [`ear_patch::Cues`]) : rien ne joue avant qu'il soit donné ; il prend
//! effet au début d'une mesure, le texte joue une fois, et ne reprend que si
//! le départ est encore donné à sa fin.

/// Écart entre deux positions de lecture au-delà duquel la lecture a sauté
/// (boucle, placement), en temps.
const JUMP: f64 = 0.5;
/// Marge autour d'un début de mesure, en temps.
const NEAR: f64 = 1e-9;
/// Retard toléré sur un début de mesure quand la lecture y arrive d'un saut,
/// en temps : elle n'y tombe pas à l'échantillon près.
const LATE: f64 = 0.01;

#[derive(Clone, Debug)]
pub(crate) struct Cue {
    /// Le module attend son départ ; sinon, il tourne en boucle.
    enabled: bool,
    /// Mesures où le départ est donné d'avance, en temps : du début compris
    /// à la fin non comprise, triées.
    zones: Vec<(f64, f64)>,
    /// Longueur d'une mesure, en temps.
    bar: f64,
    /// Le réglage « Départ » est à « Oui » (coche, câble, macro).
    live: bool,
    /// Il l'a été depuis le dernier début de mesure : un départ bref compte
    /// pour la mesure qui vient.
    pending: bool,
    /// Position de lecture où le texte en cours a commencé.
    run: Option<f64>,
    /// Position de lecture à l'échantillon précédent ; `None` à l'arrêt.
    previous: Option<f64>,
}

impl Default for Cue {
    fn default() -> Self {
        Self {
            enabled: false,
            zones: Vec::new(),
            bar: 4.0,
            live: false,
            pending: false,
            run: None,
            previous: None,
        }
    }
}

impl Cue {
    /// Règle l'attente du départ ; `zones` : les mesures où il est donné
    /// d'avance, comptées de zéro. Alloue : à appeler hors du thread audio.
    pub fn set(&mut self, enabled: bool, zones: &[(u64, u64)], bar: f64) {
        self.enabled = enabled;
        self.bar = bar.max(f64::EPSILON);
        self.zones = zones
            .iter()
            .map(|&(start, end)| (start as f64 * self.bar, end as f64 * self.bar))
            .collect();
    }

    /// Le réglage « Départ ».
    pub fn set_live(&mut self, live: bool) {
        self.live = live;
        self.pending |= live;
    }

    /// Reprend le texte en cours d'un module recompilé.
    pub fn adopt(&mut self, old: &Self) {
        self.pending = old.pending;
        self.run = old.run;
        self.previous = old.previous;
    }

    pub fn reset(&mut self) {
        self.pending = self.live;
        self.run = None;
        self.previous = None;
    }

    fn given(&self, beats: f64) -> bool {
        let zones = self.zones.iter();
        self.live
            || self.pending
            || zones
                .clone()
                .any(|&(s, e)| s <= beats + NEAR && beats + NEAR < e)
    }

    /// Début du texte qui joue à `beats` avec les seuls départs donnés
    /// d'avance, comme [`ear_patch::Cues::runs`].
    fn run_at(&self, beats: f64, length: f64) -> Option<f64> {
        let mut free = 0.0f64;
        for &(start, end) in &self.zones {
            let mut at = start.max(free);
            while at < end - NEAR {
                if beats < at {
                    return None;
                }
                if beats < at + length {
                    return Some(at);
                }
                at += length;
                free = at;
            }
        }
        None
    }

    /// Place dans le texte, long de `length` temps, quand la lecture est à
    /// `beats` : `None` s'il se tait. Un module qui n'attend pas de départ
    /// reçoit `beats` tel quel. À appeler à chaque échantillon.
    pub fn position(&mut self, beats: f64, playing: bool, length: f64) -> Option<f64> {
        if !self.enabled {
            return Some(beats);
        }
        if !playing {
            self.run = None;
            self.previous = None;
            self.pending = self.live;
            return None;
        }
        let line = (beats / self.bar + NEAR).floor() * self.bar;
        let followed = self.previous.filter(|&p| beats >= p && beats - p < JUMP);
        match followed {
            // La lecture avance : tout se décide aux débuts de mesure.
            Some(previous) => {
                if previous < line - NEAR {
                    if self.run.is_some_and(|start| line >= start + length - NEAR) {
                        self.run = None;
                    }
                    if self.run.is_none() && self.given(line) {
                        self.run = Some(line);
                    }
                    self.pending = self.live;
                }
            }
            // Elle commence, ou elle a sauté : ce qui joue là d'après les
            // départs donnés d'avance, ou un départ donné à l'instant sur un
            // début de mesure.
            None => {
                self.run = self.run_at(beats, length);
                if self.run.is_none() && (self.live || self.pending) && beats - line < LATE {
                    self.run = Some(line);
                    self.pending = self.live;
                }
            }
        }
        self.previous = Some(beats);
        let at = beats - self.run?;
        (at < length).then_some(at.max(0.0))
    }

    /// Le texte joue.
    #[cfg(test)]
    fn running(&self) -> bool {
        self.run.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Avance de `from` à `to` temps par pas d'un centième, et rend la
    /// dernière place dans un texte de `length` temps.
    fn play(cue: &mut Cue, from: f64, to: f64, length: f64) -> Option<f64> {
        let steps = ((to - from) * 100.0).round() as usize;
        let mut last = None;
        for step in 0..=steps {
            last = cue.position(from + step as f64 / 100.0, true, length);
        }
        last
    }

    fn cued(zones: &[(u64, u64)]) -> Cue {
        let mut cue = Cue::default();
        cue.set(true, zones, 4.0);
        cue
    }

    #[test]
    fn without_waiting_the_position_is_untouched() {
        let mut cue = Cue::default();
        assert_eq!(cue.position(13.5, true, 8.0), Some(13.5));
        assert_eq!(cue.position(13.5, false, 8.0), Some(13.5));
    }

    #[test]
    fn a_cue_set_in_advance_plays_the_text_once() {
        // Un départ à la troisième mesure, pour un texte de deux mesures.
        let mut cue = cued(&[(2, 3)]);
        assert_eq!(play(&mut cue, 0.0, 7.9, 8.0), None);
        assert_eq!(play(&mut cue, 7.91, 8.0, 8.0), Some(0.0));
        let at = play(&mut cue, 8.01, 15.9, 8.0).unwrap();
        assert!((at - 7.9).abs() < 1e-6);
        // À sa fin, le départ n'est plus donné : il se tait.
        assert_eq!(play(&mut cue, 15.91, 30.0, 8.0), None);
        assert!(!cue.running());
    }

    #[test]
    fn the_text_repeats_while_the_cue_lasts_at_its_end() {
        // Départ donné sur les mesures 1 à 3 ; le texte en fait deux : il
        // joue aux mesures 1 et 3, et la seconde fois va au bout.
        let mut cue = cued(&[(0, 3)]);
        assert_eq!(play(&mut cue, 0.0, 0.0, 8.0), Some(0.0));
        let at = play(&mut cue, 0.01, 9.0, 8.0).unwrap();
        assert!((at - 1.0).abs() < 1e-6);
        let at = play(&mut cue, 9.01, 15.5, 8.0).unwrap();
        assert!((at - 7.5).abs() < 1e-6);
        assert_eq!(play(&mut cue, 15.51, 17.0, 8.0), None);
    }

    #[test]
    fn a_live_cue_waits_for_the_next_bar_and_loops_while_it_is_held() {
        let mut cue = cued(&[]);
        assert_eq!(play(&mut cue, 0.0, 1.0, 4.0), None);
        // Donné au milieu de la mesure : rien avant la suivante.
        cue.set_live(true);
        assert_eq!(play(&mut cue, 1.01, 3.9, 4.0), None);
        let at = play(&mut cue, 3.91, 5.0, 4.0).unwrap();
        assert!((at - 1.0).abs() < 1e-6);
        // Toujours tenu à la fin : il reprend. Relâché : il finit, puis se
        // tait.
        let at = play(&mut cue, 5.01, 9.0, 4.0).unwrap();
        assert!((at - 1.0).abs() < 1e-6);
        cue.set_live(false);
        let at = play(&mut cue, 9.01, 11.9, 4.0).unwrap();
        assert!((at - 3.9).abs() < 1e-6);
        assert_eq!(play(&mut cue, 11.91, 20.0, 4.0), None);
        // Un départ bref, relâché avant la mesure : il compte quand même, une
        // fois.
        cue.set_live(true);
        cue.set_live(false);
        assert_eq!(play(&mut cue, 20.01, 23.9, 4.0), None);
        assert!(play(&mut cue, 23.91, 25.0, 4.0).is_some());
        assert_eq!(play(&mut cue, 25.01, 29.0, 4.0), None);
    }

    #[test]
    fn a_jump_lands_where_the_cues_set_in_advance_say() {
        let mut cue = cued(&[(2, 3), (8, 12)]);
        // Au milieu du texte lancé à la troisième mesure.
        assert_eq!(cue.position(13.0, true, 8.0), Some(5.0));
        // Avant tout départ, puis dans la seconde reprise de la suite.
        assert_eq!(cue.position(2.0, true, 8.0), None);
        assert_eq!(cue.position(41.0, true, 8.0), Some(1.0));
        // À l'arrêt, tout s'oublie ; un départ tenu lance la lecture sur son
        // premier temps.
        assert_eq!(cue.position(41.0, false, 8.0), None);
        let mut held = cued(&[]);
        held.set_live(true);
        assert_eq!(held.position(0.0, true, 8.0), Some(0.0));
    }
}
