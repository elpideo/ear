//! Départ d'un module qui l'attend (motif, percussions, piano roll,
//! séquenceur ; voir [`ear_patch::Cues`]) : rien ne joue avant qu'il soit
//! donné ; il prend effet au début d'une mesure, ou d'une division plus
//! fine selon la granularité du module ; le texte joue une fois, et
//! ne reprend que si le départ est encore donné à sa fin. Pour un motif écrit
//! par sections, le texte est celui de la section où le départ est donné.

use ear_patch::{CueText, Playhead};

/// Écart entre deux positions de lecture au-delà duquel la lecture a sauté
/// (boucle, placement), en temps.
const JUMP: f64 = 0.5;
/// Marge autour d'un début de mesure, en temps.
const NEAR: f64 = 1e-9;
/// Retard toléré sur un début de mesure quand la lecture y arrive d'un saut,
/// en temps : elle n'y tombe pas à l'échantillon près.
const LATE: f64 = 0.01;

/// Un texte en cours : où il a commencé dans le morceau, sa place dans les
/// notes du module et sa longueur, en temps.
#[derive(Clone, Copy, Debug)]
struct Run {
    start: f64,
    offset: f64,
    length: f64,
    /// Lancé par un départ donné d'avance, et non par un départ tenu : il
    /// va à son bout sans qu'on l'ait arrêté.
    scheduled: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Cue {
    /// Le module attend son départ ; sinon, il tourne en boucle.
    enabled: bool,
    /// Mesures où le départ est donné d'avance, en temps : du début compris
    /// à la fin non comprise, triées.
    zones: Vec<(f64, f64)>,
    /// Texte lancé selon l'endroit du départ : début et fin de l'endroit
    /// dans le morceau, place et longueur du texte, en temps. Ailleurs, et
    /// quand il n'y en a pas : tout le module.
    texts: Vec<(f64, f64, f64, f64)>,
    /// Longueur d'une mesure, en temps.
    bar: f64,
    /// Division où un départ prend effet, en temps : la mesure, ou plus
    /// fin. La grille repart à chaque mesure.
    grain: f64,
    /// Le réglage « Départ » est à « Oui » (coche, câble, macro).
    live: bool,
    /// Le départ est tenu d'ailleurs : par le groupe de la piste, ou par son
    /// bouton de la « Box ».
    launch: bool,
    /// Ce départ vient d'être lâché : le texte s'arrête au prochain début
    /// de mesure, sans aller à son bout, sauf si un autre départ y est donné.
    halt: bool,
    /// Le module vient de se mettre à attendre son départ en pleine lecture :
    /// ce qu'il jouait en boucle continue jusque-là.
    seamless: bool,
    /// Il l'a été depuis le dernier début de mesure : un départ bref compte
    /// pour la mesure qui vient.
    pending: bool,
    /// Le texte en cours.
    run: Option<Run>,
    /// Position de lecture à l'échantillon précédent ; `None` à l'arrêt.
    previous: Option<f64>,
}

impl Default for Cue {
    fn default() -> Self {
        Self {
            enabled: false,
            zones: Vec::new(),
            texts: Vec::new(),
            bar: 4.0,
            grain: 4.0,
            live: false,
            launch: false,
            halt: false,
            seamless: false,
            pending: false,
            run: None,
            previous: None,
        }
    }
}

impl Cue {
    /// Règle l'attente du départ ; `zones` : les endroits où il est donné
    /// d'avance, en temps ; `texts` : le texte lancé selon la mesure ;
    /// `grain` : la division où un départ prend effet, en temps. Alloue : à
    /// appeler hors du thread audio.
    pub fn set(
        &mut self,
        enabled: bool,
        zones: &[(f64, f64)],
        texts: &[CueText],
        bar: f64,
        grain: f64,
    ) {
        self.enabled = enabled;
        self.bar = bar.max(f64::EPSILON);
        self.grain = grain.clamp(1.0 / 64.0, self.bar);
        let beats = |bars: u64| bars as f64 * self.bar;
        self.zones = zones.to_vec();
        self.texts = texts
            .iter()
            .map(|text| (beats(text.start), beats(text.end), text.offset, text.length))
            .collect();
    }

    /// Le texte que lance un départ donné à `at`, dans un module long de
    /// `length` temps.
    fn start(&self, at: f64, length: f64) -> Run {
        let here =
            |&&(start, end, ..): &&(f64, f64, f64, f64)| start <= at + NEAR && at + NEAR < end;
        let (offset, length) = match self.texts.iter().find(here) {
            Some(&(_, _, offset, length)) => (offset, length),
            None => (0.0, length),
        };
        Run {
            start: at,
            offset,
            length: length.max(LATE),
            scheduled: !self.held() && !self.pending,
        }
    }

    /// Division où un départ prend effet, en temps.
    pub fn grain(&self) -> f64 {
        self.grain
    }

    /// Dernière division commencée à `beats` : la grille repart à chaque
    /// mesure.
    fn line(&self, beats: f64) -> f64 {
        let bar = (beats / self.bar + NEAR).floor() * self.bar;
        bar + ((beats - bar) / self.grain + NEAR).floor() * self.grain
    }

    /// Première division après `beats`, sans dépasser la barre de mesure.
    fn next_line(&self, beats: f64) -> f64 {
        let bar = ((beats / self.bar + NEAR).floor() + 1.0) * self.bar;
        (self.line(beats) + self.grain).min(bar)
    }

    /// Le réglage « Départ ».
    pub fn set_live(&mut self, live: bool) {
        self.live = live;
        self.pending |= live;
    }

    /// Tient le départ d'ailleurs que du réglage « Départ » : le groupe de
    /// la piste, ou son bouton de la « Box ».
    pub fn set_launch(&mut self, launch: bool) {
        self.launch = launch;
        self.pending |= launch;
    }

    /// Un départ est tenu.
    fn held(&self) -> bool {
        self.live || self.launch
    }

    /// Retire le départ à la main : un départ pas encore parti est annulé,
    /// alors qu'un départ bref venu d'un câble compte quand même.
    pub fn cancel(&mut self) {
        self.live = false;
        self.pending = self.launch;
    }

    /// Ce que l'interface montre de ce départ.
    pub fn playhead(&self) -> Playhead {
        let Some(beats) = self.previous else {
            return match self.held() || self.pending {
                true => Playhead::Armed,
                false => Playhead::Silent,
            };
        };
        if let Some(run) = self.run.filter(|run| beats - run.start < run.length) {
            let end = run.start + run.length;
            let zoned = self
                .zones
                .iter()
                .any(|&(s, e)| s <= end + NEAR && end + NEAR < e);
            // Un départ bref d'un câble compte encore si la fin tombe avant
            // la prochaine division.
            let lingers = self.pending && self.next_line(beats) >= end - NEAR;
            let again = zoned || lingers;
            return Playhead::Playing {
                progress: ((beats - run.start) / run.length).clamp(0.0, 1.0) as f32,
                ending: !run.scheduled && !self.held() && !again,
            };
        }
        let next = self.next_line(beats);
        let zone = self
            .zones
            .iter()
            .map(|&(start, _)| start)
            .find(|&s| s > beats);
        let start = match self.given(next) {
            true => Some(zone.map_or(next, |zone| zone.min(next))),
            false => zone,
        };
        match start {
            Some(start) if start - beats <= self.bar + NEAR => {
                Playhead::Coming((start - beats) as f32)
            }
            _ => Playhead::Silent,
        }
    }

    /// Le module attend son départ.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Reprend le texte en cours d'un module recompilé. À appeler une fois
    /// l'attente et les départs réglés.
    pub fn adopt(&mut self, old: &Self) {
        let waits = self.enabled && !old.enabled;
        let released = old.launch && !self.launch;
        self.pending = match released {
            true => self.live,
            false => old.pending || self.held(),
        };
        self.halt = old.halt || released || waits;
        self.seamless = waits;
        self.run = old.run;
        self.previous = old.previous;
    }

    pub fn reset(&mut self) {
        self.pending = self.held();
        self.halt = false;
        self.seamless = false;
        self.run = None;
        self.previous = None;
    }

    fn given(&self, beats: f64) -> bool {
        let zones = self.zones.iter();
        self.held()
            || self.pending
            || zones
                .clone()
                .any(|&(s, e)| s <= beats + NEAR && beats + NEAR < e)
    }

    /// Texte qui joue à `beats` avec les seuls départs donnés d'avance,
    /// comme [`ear_patch::Cues::runs`].
    fn run_at(&self, beats: f64, length: f64) -> Option<Run> {
        let mut free = 0.0f64;
        for &(start, end) in &self.zones {
            let mut at = start.max(free);
            while at < end - NEAR {
                if beats < at {
                    return None;
                }
                let run = self.start(at, length);
                if beats < at + run.length {
                    return Some(run);
                }
                at += run.length;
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
            self.pending = self.held();
            self.halt = false;
            self.seamless = false;
            return None;
        }
        let line = self.line(beats);
        let followed = self.previous.filter(|&p| beats >= p && beats - p < JUMP);
        match followed {
            // La lecture avance. À la fin du texte, il reprend si le départ
            // est encore donné ; sinon, il attend un début de mesure.
            Some(previous) => {
                if let Some(end) = self.run.map(|run| run.start + run.length)
                    && beats >= end - NEAR
                {
                    self.run = self.given(end).then(|| self.start(end, length));
                    if self.run.is_some() {
                        self.pending = self.held();
                    }
                }
                if previous < line - NEAR {
                    // Un départ lâché depuis la dernière mesure : le texte
                    // s'arrête ici.
                    if std::mem::take(&mut self.halt) && !self.given(line) {
                        self.run = None;
                    }
                    if self.run.is_none() && self.given(line) {
                        self.run = Some(self.start(line, length));
                    }
                    self.pending = self.held();
                }
                // Un départ posé d'avance entre deux divisions (la
                // granularité a changé depuis) prend effet là où il est.
                if self.run.is_none() {
                    let next = self
                        .zones
                        .partition_point(|&(start, _)| start < previous + NEAR);
                    if let Some(&(start, _)) = self.zones.get(next)
                        && start <= beats + NEAR
                    {
                        self.run = Some(self.start(start, length));
                    }
                }
            }
            // Elle commence, ou elle a sauté : ce qui joue là d'après les
            // départs donnés d'avance, ou un départ donné à l'instant sur un
            // début de mesure.
            None => {
                self.run = self.run_at(beats, length);
                if self.run.is_none() && (self.held() || self.pending) && beats - line < LATE {
                    self.run = Some(self.start(line, length));
                    self.pending = self.held();
                }
                // Il tournait en boucle : son tour en cours continue.
                if self.run.is_none() && self.seamless && length > 0.0 {
                    self.run = Some(Run {
                        start: (beats / length).floor() * length,
                        offset: 0.0,
                        length,
                        scheduled: false,
                    });
                }
                self.seamless = false;
            }
        }
        self.previous = Some(beats);
        if self.held()
            && let Some(run) = &mut self.run
        {
            run.scheduled = false;
        }
        let run = self.run?;
        let at = beats - run.start;
        (at < run.length).then_some(run.offset + at.max(0.0))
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
        let zones: Vec<(f64, f64)> = zones
            .iter()
            .map(|&(start, end)| (start as f64 * 4.0, end as f64 * 4.0))
            .collect();
        cue.set(true, &zones, &[], 4.0, 4.0);
        cue
    }

    #[test]
    fn a_cue_takes_effect_on_the_grain_of_the_module() {
        // Au temps : un départ donné entre deux temps part au suivant, pas
        // à la mesure.
        let mut cue = Cue::default();
        cue.set(true, &[], &[], 4.0, 1.0);
        assert_eq!(play(&mut cue, 0.0, 1.3, 0.5), None);
        cue.set_live(true);
        assert_eq!(play(&mut cue, 1.31, 1.99, 0.5), None);
        let at = play(&mut cue, 2.0, 2.2, 0.5).unwrap();
        assert!((at - 0.2).abs() < 1e-6, "{at}");
        // Lâché, il se tait au temps suivant, sans attendre la mesure.
        cue.set_live(false);
        cue.halt = true;
        assert_eq!(play(&mut cue, 2.21, 3.5, 2.0), None);

        // Par deux temps dans une mesure à trois : la grille repart à
        // chaque mesure, aux temps 0, 2, 3, 5, 6…
        let mut cue = Cue::default();
        cue.set(true, &[], &[], 3.0, 2.0);
        let lines = [0.5, 2.5, 3.5, 5.5].map(|beats| cue.line(beats));
        assert_eq!(lines, [0.0, 2.0, 3.0, 5.0]);

        // Un départ posé au quart de temps, sur un module revenu à la
        // mesure : il part où il est posé.
        let mut cue = Cue::default();
        cue.set(true, &[(4.5, 5.0)], &[], 4.0, 4.0);
        assert_eq!(play(&mut cue, 0.0, 4.49, 1.0), None);
        let at = play(&mut cue, 4.5, 4.7, 1.0).unwrap();
        assert!((at - 0.2).abs() < 1e-6, "{at}");
        assert_eq!(play(&mut cue, 4.71, 8.5, 1.0), None);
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
    fn a_cue_starts_the_text_of_the_section_it_is_given_in() {
        // Mesures 1 à 4 : un texte de deux mesures, rangé à 4 temps ; mesures
        // 5 à 8 : un texte de deux temps, rangé à 12.
        let text = |start, end, offset, length| CueText {
            start,
            end,
            offset,
            length,
        };
        let texts = [text(0, 4, 4.0, 8.0), text(4, 8, 12.0, 2.0)];
        let mut cue = Cue::default();
        cue.set(true, &[(12.0, 16.0), (24.0, 28.0)], &texts, 4.0, 4.0);
        assert_eq!(play(&mut cue, 0.0, 11.9, 99.0), None);
        // Le premier déborde sur la mesure 5, sans y reprendre.
        let at = play(&mut cue, 11.91, 13.0, 99.0).unwrap();
        assert!((at - 5.0).abs() < 1e-6);
        assert_eq!(play(&mut cue, 13.01, 23.5, 99.0), None);
        // Le second, plus court que la mesure, y tourne tant que le départ
        // est donné, puis se tait.
        let at = play(&mut cue, 23.51, 27.5, 99.0).unwrap();
        assert!((at - 13.5).abs() < 1e-6);
        assert_eq!(play(&mut cue, 27.51, 28.5, 99.0), None);
        // Un saut tombe au même endroit.
        assert_eq!(cue.position(27.0, true, 99.0), Some(13.0));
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

    #[test]
    fn a_held_launch_repeats_the_text_and_stops_on_the_next_bar_once_released() {
        // Le bouton de la « Box » : un texte de deux mesures.
        let mut cue = cued(&[]);
        assert_eq!(play(&mut cue, 0.0, 1.0, 8.0), None);
        cue.set_launch(true);
        // Il part au début de la mesure suivante, et reprend tant qu'on le
        // tient.
        assert_eq!(play(&mut cue, 1.01, 3.9, 8.0), None);
        assert_eq!(play(&mut cue, 3.91, 4.0, 8.0), Some(0.0));
        let at = play(&mut cue, 4.01, 13.0, 8.0).unwrap();
        assert!((at - 1.0).abs() < 1e-6, "{at}");
        // Lâché au milieu d'une mesure (le module est recompilé) : il finit
        // la mesure, pas le texte.
        let mut released = cued(&[]);
        released.adopt(&cue);
        let at = play(&mut released, 13.01, 15.9, 8.0).unwrap();
        assert!((at - 3.9).abs() < 1e-6, "{at}");
        assert_eq!(play(&mut released, 15.91, 30.0, 8.0), None);
        assert!(!released.running());

        // Repris avant la mesure suivante : rien ne s'arrête.
        let mut cue = cued(&[]);
        cue.set_launch(true);
        play(&mut cue, 0.0, 1.0, 8.0);
        let mut released = cued(&[]);
        released.adopt(&cue);
        let mut again = cued(&[]);
        again.set_launch(true);
        again.adopt(&released);
        let at = play(&mut again, 1.01, 6.0, 8.0).unwrap();
        assert!((at - 6.0).abs() < 1e-6, "{at}");
    }

    #[test]
    fn the_playhead_follows_a_cue_from_its_start_to_its_end() {
        let mut cue = cued(&[]);
        play(&mut cue, 0.0, 1.0, 4.0);
        assert_eq!(cue.playhead(), Playhead::Silent);
        // Donné en cours de mesure : il part à la suivante.
        cue.set_live(true);
        play(&mut cue, 1.01, 2.0, 4.0);
        assert_eq!(cue.playhead(), Playhead::Coming(2.0));
        play(&mut cue, 2.01, 5.0, 4.0);
        let playing = |ending| Playhead::Playing {
            progress: 0.25,
            ending,
        };
        assert_eq!(cue.playhead(), playing(false));
        // Retiré à la main : il va au bout, et le dit.
        cue.cancel();
        play(&mut cue, 5.01, 5.0 + 0.01, 4.0);
        assert!(matches!(
            cue.playhead(),
            Playhead::Playing { ending: true, .. }
        ));
        play(&mut cue, 5.02, 9.0, 4.0);
        assert_eq!(cue.playhead(), Playhead::Silent);

        // Posé d'avance : annoncé une mesure avant, et jamais « à finir ».
        let mut cue = cued(&[(2, 3)]);
        play(&mut cue, 0.0, 3.0, 4.0);
        assert_eq!(cue.playhead(), Playhead::Silent);
        play(&mut cue, 3.01, 5.0, 4.0);
        assert_eq!(cue.playhead(), Playhead::Coming(3.0));
        play(&mut cue, 5.01, 9.0, 4.0);
        assert_eq!(cue.playhead(), playing(false));

        // Annulé à la main avant de partir : rien ne joue.
        let mut cue = cued(&[]);
        play(&mut cue, 0.0, 1.0, 4.0);
        cue.set_live(true);
        cue.cancel();
        assert_eq!(play(&mut cue, 1.01, 9.0, 4.0), None);
        assert_eq!(cue.playhead(), Playhead::Silent);
    }

    #[test]
    fn a_looping_module_told_to_wait_stops_on_the_next_bar() {
        // Il tournait en boucle : sa position était celle de la lecture.
        let mut looping = Cue::default();
        assert_eq!(looping.position(9.0, true, 8.0), Some(9.0));
        let mut waiting = cued(&[]);
        waiting.adopt(&looping);
        // Son tour continue jusqu'à la fin de la mesure, puis il se tait.
        let at = play(&mut waiting, 9.01, 11.9, 8.0).unwrap();
        assert!((at - 3.9).abs() < 1e-6, "{at}");
        assert_eq!(play(&mut waiting, 11.91, 20.0, 8.0), None);
    }
}
