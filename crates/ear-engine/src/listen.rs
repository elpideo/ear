//! Entrée audio et transcripteur.
//!
//! Le son du micro arrive par une file sans verrou : le fil de l'entrée
//! audio la remplit ([`InputFeed`]), le moteur la vide ([`InputTap`]) au
//! rythme de la sortie. Le transcripteur cherche la hauteur de ce qu'il
//! entend (méthode YIN) et en tire des notes.

use std::f32::consts::TAU;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::dsp::{Context, REFERENCE_NOTE};

/// Place de la file : plus d'une demi-seconde à 48 kHz.
const INPUT_CAPACITY: usize = 1 << 15;
/// Au-delà de cette avance, l'entrée a pris trop d'avance sur la sortie
/// (horloges différentes) : le surplus est jeté.
const MAX_BACKLOG: usize = 4096;
/// Avance gardée après avoir jeté le surplus.
const KEPT_BACKLOG: usize = 1024;

/// Côté entrée audio de la file : il donne le son reçu au moteur.
pub struct InputFeed {
    producer: Producer<f32>,
    sample_rate: f32,
}

/// Côté moteur de la file.
pub struct InputTap {
    consumer: Consumer<f32>,
}

/// Crée la file qui mène le son d'une entrée audio à un moteur qui tourne à
/// `sample_rate` : l'entrée doit lui donner des échantillons à cette
/// fréquence.
pub fn audio_input(sample_rate: f32) -> (InputFeed, InputTap) {
    let (producer, consumer) = RingBuffer::new(INPUT_CAPACITY);
    (
        InputFeed {
            producer,
            sample_rate,
        },
        InputTap { consumer },
    )
}

impl InputFeed {
    /// Fréquence attendue par le moteur.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Ajoute un échantillon ; perdu si le moteur ne suit plus.
    pub fn push(&mut self, sample: f32) {
        let _ = self.producer.push(sample);
    }
}

impl InputTap {
    /// Remplit `out` avec le son reçu ; ce qui manque est du silence.
    pub(crate) fn read(&mut self, out: &mut [f32]) {
        let waiting = self.consumer.slots();
        if waiting > MAX_BACKLOG
            && let Ok(chunk) = self.consumer.read_chunk(waiting - KEPT_BACKLOG)
        {
            chunk.commit_all();
        }
        let count = out.len().min(self.consumer.slots());
        if let Ok(chunk) = self.consumer.read_chunk(count) {
            let (first, second) = chunk.as_slices();
            out[..first.len()].copy_from_slice(first);
            out[first.len()..count].copy_from_slice(second);
            chunk.commit_all();
        }
        out[count..].fill(0.0);
    }
}

/// Fréquence visée pour l'analyse : le son est d'abord ramené à peu près
/// là, en moyennant des échantillons voisins.
const ANALYSIS_RATE: f32 = 24_000.0;
/// Échantillons analysés à chaque fois, à la fréquence d'analyse.
const WINDOW: usize = 1024;
/// Plus grande période cherchée : la note la plus grave entendue est vers
/// 45 Hz (fa grave de la basse).
const MAX_LAG: usize = WINDOW / 2;
/// Échantillons entre deux analyses, à la fréquence d'analyse : une
/// dizaine de millisecondes.
const HOP: usize = 256;
/// Fréquence la plus aiguë cherchée.
const MAX_FREQUENCY: f32 = 2_000.0;
/// Seuil de l'algorithme YIN : en dessous, la période trouvée est franche
/// et le son a une hauteur.
const YIN_THRESHOLD: f32 = 0.15;
/// Marge au-dessus du creux le plus profond : un creux plus haut que cela
/// n'est pas la période, mais un harmonique fort (l'octave au-dessus, quand
/// une note de piano s'éteint).
const DEEPEST_MARGIN: f32 = 0.08;
/// Seuil pour la note déjà tenue : tant qu'un creux aussi net reste près de
/// sa période, c'est elle qu'on entend, même voilée.
const HELD_THRESHOLD: f32 = 0.3;
/// Seuil, plus large encore, quand la période trouvée est bien plus longue
/// que celle de la note tenue : une voix qui craque se dédouble (un cycle
/// sur deux diffère) sans tomber d'une octave.
const SPLIT_THRESHOLD: f32 = 0.5;
/// Demi-tons, de part et d'autre de la note tenue, où l'on cherche ce creux.
const HELD_REACH: f32 = 1.5;
/// Écart, en demi-tons, à partir duquel une hauteur quitte la note tenue :
/// un peu de vibrato ne la fait pas changer.
const NOTE_HYSTERESIS: f32 = 0.9;
/// Analyses gardées en mémoire : assez pour la plus longue tenue.
const HISTORY: usize = 64;
/// Écart, en demi-tons, entre la plus haute et la plus basse des hauteurs
/// d'une tenue : au-delà, la hauteur glisse encore et n'est pas une note.
const STEADY_SPREAD: f32 = 0.8;
/// Nombre de hauteurs posées sur lesquelles se règle le diapason de ce qu'on
/// écoute : une voix chante rarement au la 440, mais elle garde son écart.
const TUNING_MEMORY: f32 = 1000.0;
/// En dessous de cet accord entre les hauteurs posées (0 : elles tombent
/// n'importe où entre deux notes, 1 : toutes au même endroit), on n'entend
/// pas de diapason et on garde le précédent.
const TUNING_AGREEMENT: f32 = 0.5;
/// Une hauteur entendue tant de dB sous la note tenue n'est pas une autre
/// note : c'est une consonne, ou la note qui s'éteint en glissant.
const FADING: f32 = 6.0;
/// Vitesse, en dB par seconde, à laquelle on oublie le niveau qu'a eu la
/// note tenue : une note qui s'éteint doucement laisse la place à la suivante.
const FORGETTING: f32 = 30.0;

/// Transcripteur : écoute un son et sort la hauteur, le gate et la vélocité
/// des notes qu'il y entend, une à la fois.
#[derive(Clone, Debug)]
pub(crate) struct Transcriber {
    /// Niveau, en dB, sous lequel le son est tenu pour du silence.
    pub threshold: f32,
    /// Temps, en secondes, qu'une hauteur (ou le silence) doit tenir pour
    /// être pris en compte.
    pub hold: f32,
    /// Échantillons moyennés en un échantillon d'analyse.
    decimation: usize,
    /// Fréquence d'analyse.
    rate: f32,
    /// Somme en cours des échantillons à moyenner, et leur nombre.
    sum: f32,
    summed: usize,
    /// Derniers échantillons d'analyse, en anneau.
    ring: [f32; WINDOW],
    /// Prochaine case écrite de l'anneau.
    head: usize,
    /// Échantillons d'analyse reçus depuis la dernière analyse.
    since: usize,
    /// Copie de l'anneau, du plus ancien au plus récent, et fonction de
    /// différence de YIN : préparées ici pour ne rien allouer.
    frame: [f32; WINDOW],
    difference: [f32; MAX_LAG + 1],
    /// Hauteur et niveau des dernières analyses (`None` : rien d'entendu),
    /// en anneau, et prochaine case écrite.
    recent: [Option<(f32, f32)>; HISTORY],
    cursor: usize,
    /// Diapason de ce qu'on écoute : moyenne, sur le cercle du demi-ton, de
    /// l'écart des hauteurs posées à la note juste, et leur nombre.
    tuning: [f32; 2],
    tuned: f32,
    /// Écart du diapason entendu au la 440, en demi-tons.
    shift: f32,
    /// Niveau, en dB, de la note tenue tant qu'elle sonne à sa hauteur, et
    /// diapason auquel elle a été lue : il ne change pas sous une note tenue.
    held_level: f32,
    held_shift: f32,
    /// Note jouée.
    note: Option<u8>,
    /// Hauteur, en octaves depuis le do central, et vélocité de la dernière
    /// note.
    pitch: f32,
    velocity: f32,
    /// Une note vient d'en remplacer une autre : le gate retombe un
    /// échantillon pour redéclencher les enveloppes.
    chained: bool,
    /// Case de la note entendue dans la banque de mesures.
    slot: Option<usize>,
}

impl Transcriber {
    pub fn new(slot: Option<usize>) -> Self {
        let mut transcriber = Self {
            threshold: -45.0,
            hold: 0.06,
            decimation: 2,
            rate: 24_000.0,
            sum: 0.0,
            summed: 0,
            ring: [0.0; WINDOW],
            head: 0,
            since: 0,
            frame: [0.0; WINDOW],
            difference: [0.0; MAX_LAG + 1],
            recent: [None; HISTORY],
            cursor: 0,
            tuning: [0.0; 2],
            tuned: 0.0,
            shift: 0.0,
            held_level: 0.0,
            held_shift: 0.0,
            note: None,
            pitch: 0.0,
            velocity: 1.0,
            chained: false,
            slot,
        };
        transcriber.prepare(48_000.0);
        transcriber
    }

    pub fn prepare(&mut self, sample_rate: f32) {
        self.decimation = ((sample_rate / ANALYSIS_RATE).round() as usize).max(1);
        self.rate = sample_rate / self.decimation as f32;
    }

    /// Reprend l'écoute du transcripteur qui occupait ce nœud.
    pub fn adopt(&mut self, old: &Transcriber) {
        let (threshold, hold, slot) = (self.threshold, self.hold, self.slot);
        self.clone_from(old);
        self.threshold = threshold;
        self.hold = hold;
        self.slot = slot;
    }

    pub fn reset(&mut self) {
        let fresh = Self {
            threshold: self.threshold,
            hold: self.hold,
            decimation: self.decimation,
            rate: self.rate,
            slot: self.slot,
            ..Self::new(self.slot)
        };
        *self = fresh;
    }

    pub fn process(
        &mut self,
        ctx: &Context,
        input: &[f32],
        clock: Option<&[f32]>,
        pitch: &mut [f32],
        gate: &mut [f32],
        velocity: &mut [f32],
    ) {
        for (i, &x) in input.iter().enumerate() {
            self.sum += x;
            self.summed += 1;
            if self.summed >= self.decimation {
                self.ring[self.head] = self.sum / self.summed as f32;
                self.head = (self.head + 1) % WINDOW;
                self.sum = 0.0;
                self.summed = 0;
                self.since += 1;
                if self.since >= HOP {
                    self.since = 0;
                    self.listen();
                }
            }
            gate[i] = if self.note.is_some() && !self.chained {
                1.0
            } else {
                0.0
            };
            self.chained = false;
            pitch[i] = self.pitch;
            velocity[i] = self.velocity;
        }
        if let (Some(slot), Some(meters)) = (self.slot, ctx.meters) {
            meters.set_heard(slot, self.note);
            // Le temps de l'horloge branchée, pour caler ce qu'on enregistre.
            let position = clock.and_then(|clock| clock.last().copied());
            let position = position.filter(|_| ctx.transport.playing);
            meters.set_heard_position(slot, position.map(f64::from));
        }
    }

    /// Analyse les derniers échantillons et fait évoluer la note jouée.
    ///
    /// Une note commence quand la hauteur s'est posée : pendant la tenue,
    /// elle a presque toujours été entendue, sans glisser. La note est la
    /// médiane de ces hauteurs, ramenée au demi-ton du diapason entendu.
    fn listen(&mut self) {
        let heard = self.analyse();
        self.recent[self.cursor] = heard;
        self.cursor = (self.cursor + 1) % HISTORY;
        let needed = ((self.hold * self.rate / HOP as f32).ceil() as usize).clamp(1, HISTORY);
        let mut pitches = [0.0f32; HISTORY];
        let mut voiced = 0;
        let mut loudness = 0.0;
        for back in 1..=needed {
            if let Some((note, level)) = self.recent[(self.cursor + HISTORY - back) % HISTORY] {
                pitches[voiced] = note;
                voiced += 1;
                loudness += level;
            }
        }
        if voiced == 0 {
            // Le silence a tenu : la note s'arrête.
            self.note = None;
            self.chained = false;
            return;
        }
        // Un trou isolé dans la tenue ne compte pas.
        if voiced * 4 < needed * 3 {
            return;
        }
        let loudness = loudness / voiced as f32;
        let pitches = &mut pitches[..voiced];
        pitches.sort_unstable_by(f32::total_cmp);
        if pitches[voiced - 1] - pitches[0] > STEADY_SPREAD {
            return;
        }
        let median = pitches[voiced / 2];
        if let Some(playing) = self.note {
            self.held_level -= FORGETTING * HOP as f32 / self.rate;
            // Trop faible à côté de la note tenue pour en être une autre.
            if loudness < self.held_level - FADING {
                return;
            }
            if (median - self.held_shift - f32::from(playing)).abs() < NOTE_HYSTERESIS {
                self.held_level = self.held_level.max(loudness);
                self.tune(median);
                return;
            }
        }
        self.tune(median);
        let note = (median - self.shift).round().clamp(0.0, 127.0) as u8;
        if self.note == Some(note) {
            return;
        }
        self.chained = self.note.is_some();
        self.pitch = (f32::from(note) - REFERENCE_NOTE) / 12.0;
        let level = heard.map_or(self.threshold, |(_, level)| level);
        let strength = ((level - self.threshold) / (-6.0 - self.threshold)).clamp(0.0, 1.0);
        self.velocity = 0.3 + 0.7 * strength;
        self.held_level = loudness;
        self.held_shift = self.shift;
        self.note = Some(note);
    }

    /// Fait entrer une hauteur posée dans le diapason entendu.
    fn tune(&mut self, pitch: f32) {
        self.tuned = (self.tuned + 1.0).min(TUNING_MEMORY);
        let turn = TAU * pitch.fract();
        let share = 1.0 / self.tuned;
        self.tuning[0] += share * (turn.cos() - self.tuning[0]);
        self.tuning[1] += share * (turn.sin() - self.tuning[1]);
        // L'écart se lit sur un cercle : on en prend la valeur la plus
        // proche de la précédente, pour qu'une voix posée à mi-chemin de
        // deux notes ne fasse pas sauter toutes les notes d'un demi-ton.
        if self.tuning[0].hypot(self.tuning[1]) < TUNING_AGREEMENT {
            return;
        }
        let raw = self.tuning[1].atan2(self.tuning[0]) / TAU;
        self.shift = raw + (self.shift - raw).round();
    }

    /// Creux le plus net près de la période de la note tenue, et sa
    /// profondeur.
    fn held_lag(&self, shortest: usize) -> Option<(usize, f32)> {
        let note = f32::from(self.note?);
        let period = self.rate / (440.0 * ((note - 69.0) / 12.0).exp2());
        let reach = (HELD_REACH / 12.0).exp2();
        let first = ((period / reach).floor() as usize).max(shortest);
        let last = ((period * reach).ceil() as usize).min(MAX_LAG - 1);
        let lag =
            (first..=last).min_by(|&a, &b| self.difference[a].total_cmp(&self.difference[b]))?;
        Some((lag, self.difference[lag]))
    }

    /// Hauteur entendue, en note MIDI (fractionnaire), et niveau en dB ;
    /// `None` pour un silence ou un son sans hauteur franche.
    fn analyse(&mut self) -> Option<(f32, f32)> {
        for (k, sample) in self.frame.iter_mut().enumerate() {
            *sample = self.ring[(self.head + k) % WINDOW];
        }
        // Niveau efficace, sans la composante continue.
        let mean = self.frame.iter().sum::<f32>() / WINDOW as f32;
        let power = self
            .frame
            .iter()
            .map(|x| (x - mean) * (x - mean))
            .sum::<f32>()
            / WINDOW as f32;
        let level = 10.0 * power.max(1e-12).log10();
        if level < self.threshold {
            return None;
        }
        // Fonction de différence, puis sa forme normalisée par la moyenne
        // cumulée (YIN).
        let width = WINDOW - MAX_LAG;
        self.difference[0] = 1.0;
        let mut running = 0.0;
        for lag in 1..=MAX_LAG {
            let mut sum = 0.0;
            for j in 0..width {
                let delta = self.frame[j] - self.frame[j + lag];
                sum += delta * delta;
            }
            running += sum;
            self.difference[lag] = if running > 0.0 {
                sum * lag as f32 / running
            } else {
                1.0
            };
        }
        let shortest = ((self.rate / MAX_FREQUENCY) as usize).max(2);
        let deepest = self.difference[shortest..MAX_LAG]
            .iter()
            .fold(f32::INFINITY, |min, &x| min.min(x));
        let clear = YIN_THRESHOLD.min(deepest + DEEPEST_MARGIN);
        let first = (shortest..MAX_LAG)
            .find(|&lag| self.difference[lag] < clear)
            .map(|mut lag| {
                while lag + 1 < MAX_LAG && self.difference[lag + 1] < self.difference[lag] {
                    lag += 1;
                }
                lag
            });
        let lag = match (first, self.held_lag(shortest)) {
            (Some(lag), Some((held, depth)))
                if lag as f32 > 1.5 * held as f32 && depth < SPLIT_THRESHOLD =>
            {
                held
            }
            (Some(lag), _) => lag,
            // Plus de creux franc, mais la note tenue est encore là.
            (None, Some((held, depth))) if depth < HELD_THRESHOLD => held,
            (None, _) => return None,
        };
        // Le creux tombe entre deux échantillons : une parabole le précise.
        let (before, at, after) = (
            self.difference[lag - 1],
            self.difference[lag],
            self.difference[lag + 1],
        );
        let curve = before - 2.0 * at + after;
        let shift = if curve.abs() > f32::EPSILON {
            ((before - after) / (2.0 * curve)).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let frequency = self.rate / (lag as f32 + shift);
        let note = 69.0 + 12.0 * (frequency / 440.0).log2();
        note.is_finite().then_some((note, level))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Voice;
    use crate::engine::Transport;
    use crate::meters::MeterBank;

    const SR: f32 = 48_000.0;

    /// Fait écouter `signal` au transcripteur ; renvoie, pour chaque
    /// échantillon, la hauteur, le gate et la vélocité.
    fn listen(transcriber: &mut Transcriber, signal: &[f32]) -> Vec<(f32, f32, f32)> {
        let meters = MeterBank::default();
        let ctx = Context {
            sample_rate: SR,
            voice: &Voice::default(),
            transport: &Transport::default(),
            meters: Some(&meters),
        };
        let mut result = Vec::new();
        for block in signal.chunks(64) {
            let mut pitch = [0.0; 64];
            let mut gate = [0.0; 64];
            let mut velocity = [0.0; 64];
            let n = block.len();
            transcriber.process(
                &ctx,
                block,
                None,
                &mut pitch[..n],
                &mut gate[..n],
                &mut velocity[..n],
            );
            result.extend((0..n).map(|i| (pitch[i], gate[i], velocity[i])));
        }
        result
    }

    /// Son de `seconds` secondes à `frequency` Hz, avec des harmoniques,
    /// comme une voix ou un instrument.
    fn tone(frequency: f32, seconds: f32, level: f32) -> Vec<f32> {
        (0..(SR * seconds) as usize)
            .map(|i| {
                let phase = TAU * frequency * i as f32 / SR;
                level * (phase.sin() + 0.5 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin())
            })
            .collect()
    }

    fn pitch_of(note: f32) -> f32 {
        (note - REFERENCE_NOTE) / 12.0
    }

    #[test]
    fn a_sung_note_becomes_a_note_with_its_pitch() {
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        // La 220 Hz (note 57), puis mi 329,6 Hz (note 64), puis silence.
        let mut signal = tone(220.0, 0.4, 0.3);
        signal.extend(tone(329.63, 0.4, 0.3));
        signal.extend(vec![0.0; (SR * 0.3) as usize]);
        let out = listen(&mut transcriber, &signal);
        let at = |seconds: f32| out[(SR * seconds) as usize];

        let (pitch, gate, velocity) = at(0.3);
        assert_eq!(gate, 1.0);
        assert!((pitch - pitch_of(57.0)).abs() < 1e-4, "{pitch}");
        assert!(velocity > 0.3);
        let (pitch, gate, _) = at(0.7);
        assert_eq!(gate, 1.0);
        assert!((pitch - pitch_of(64.0)).abs() < 1e-4, "{pitch}");
        // Le passage d'une note à l'autre redéclenche les enveloppes.
        let first = (SR * 0.2) as usize;
        let change = (first..out.len())
            .find(|&i| out[i].0 != out[i - 1].0)
            .unwrap();
        assert_eq!(out[change].1, 0.0);
        // Silence : la note s'arrête, la hauteur reste.
        let (pitch, gate, _) = at(1.05);
        assert_eq!(gate, 0.0);
        assert!((pitch - pitch_of(64.0)).abs() < 1e-4);
    }

    /// Notes distinctes entendues tant que le gate est ouvert, dans l'ordre.
    fn notes_heard(out: &[(f32, f32, f32)]) -> Vec<i32> {
        let mut notes: Vec<i32> = Vec::new();
        for &(pitch, gate, _) in out {
            let note = (pitch * 12.0 + REFERENCE_NOTE).round() as i32;
            if gate > 0.0 && notes.last() != Some(&note) {
                notes.push(note);
            }
        }
        notes
    }

    #[test]
    fn a_strong_second_harmonic_does_not_lift_the_note_an_octave() {
        // Do 261,6 Hz (note 60) dont la fondamentale s'efface devant son
        // octave, comme une note de piano qui s'éteint.
        let signal: Vec<f32> = (0..(SR * 0.6) as usize)
            .map(|i| {
                let phase = TAU * 261.63 * i as f32 / SR;
                let fading = 1.0 - 0.88 * (i as f32 / (SR * 0.6));
                0.3 * (fading * phase.sin() + (2.0 * phase).sin())
            })
            .collect();
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        assert_eq!(notes_heard(&listen(&mut transcriber, &signal)), [60]);
    }

    #[test]
    fn a_voice_that_cracks_or_wavers_keeps_its_note() {
        // Une voix vers 121 Hz, entre la dièse et si (46,5), qui flotte d'un
        // tiers de demi-ton ; à mi-chemin elle craque : un cycle sur deux
        // faiblit, ce qui double sa période sans la faire tomber d'une octave.
        let mut phase = 0.0f32;
        let signal: Vec<f32> = (0..(SR * 1.6) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                let note = 46.6 + 0.3 * (TAU * 1.5 * t).sin();
                let frequency = 440.0 * ((note - 69.0) / 12.0).exp2();
                phase += frequency / SR;
                let cracked = (0.7..1.0).contains(&t) && (phase as usize) % 2 == 1;
                let level = if cracked { 0.12 } else { 0.3 };
                let turn = TAU * phase;
                level * (turn.sin() + 0.5 * (2.0 * turn).sin() + 0.3 * (3.0 * turn).sin())
            })
            .collect();
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        let notes = notes_heard(&listen(&mut transcriber, &signal));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0] == 46 || notes[0] == 47, "{notes:?}");
    }

    /// Une voix à trois harmoniques qui chante ces notes, une demi-seconde
    /// chacune, séparées d'un court silence.
    fn sung(notes: &[f32]) -> Vec<f32> {
        let mut signal = Vec::new();
        for &note in notes {
            let frequency = 440.0 * ((note - 69.0) / 12.0).exp2();
            signal.extend((0..(SR * 0.5) as usize).map(|i| {
                let turn = TAU * frequency * i as f32 / SR;
                0.3 * (turn.sin() + 0.5 * (2.0 * turn).sin() + 0.3 * (3.0 * turn).sin())
            }));
            signal.extend(vec![0.0; (SR * 0.15) as usize]);
        }
        signal
    }

    #[test]
    fn a_voice_between_two_notes_keeps_its_intervals() {
        // Trois notes à un ton d'écart, chantées presque un quart de ton trop
        // haut : lues au la 440, elles donneraient une tierce puis un
        // demi-ton.
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        let notes = notes_heard(&listen(&mut transcriber, &sung(&[57.45, 59.55, 61.45])));
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert_eq!(
            [notes[1] - notes[0], notes[2] - notes[1]],
            [2, 2],
            "{notes:?}"
        );
        // Un instrument accordé garde ses notes.
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        assert_eq!(
            notes_heard(&listen(&mut transcriber, &sung(&[57.0, 59.0, 61.0]))),
            [57, 59, 61]
        );
    }

    #[test]
    fn a_note_that_dies_away_sliding_is_not_another_note() {
        // Un la (57) tenu, dont la fin retombe de deux tons en s'éteignant,
        // comme une voix qui relâche sa note.
        let mut phase = 0.0f32;
        let signal: Vec<f32> = (0..(SR * 0.75) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                let (note, level) = if t < 0.5 { (57.0, 0.3) } else { (53.0, 0.05) };
                phase += 440.0 * ((note - 69.0) / 12.0f32).exp2() / SR;
                let turn = TAU * phase;
                level * (turn.sin() + 0.5 * (2.0 * turn).sin())
            })
            .collect();
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        assert_eq!(notes_heard(&listen(&mut transcriber, &signal)), [57]);
        // À pleine voix, la même descente est bien une autre note.
        let mut phase = 0.0f32;
        let signal: Vec<f32> = (0..(SR * 0.75) as usize)
            .map(|i| {
                let note = if (i as f32) < SR * 0.5 { 57.0 } else { 53.0 };
                phase += 440.0 * ((note - 69.0) / 12.0f32).exp2() / SR;
                let turn = TAU * phase;
                0.3 * (turn.sin() + 0.5 * (2.0 * turn).sin())
            })
            .collect();
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        assert_eq!(notes_heard(&listen(&mut transcriber, &signal)), [57, 53]);
    }

    #[test]
    fn a_quiet_or_pitchless_sound_plays_nothing() {
        let mut transcriber = Transcriber::new(None);
        transcriber.prepare(SR);
        // Sous le seuil (-45 dB).
        let out = listen(&mut transcriber, &tone(220.0, 0.4, 0.002));
        assert!(out.iter().all(|&(_, gate, _)| gate == 0.0));
        // Bruit : aucune hauteur franche.
        let mut state = 1u32;
        let noise: Vec<f32> = (0..(SR * 0.4) as usize)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect();
        let out = listen(&mut transcriber, &noise);
        assert!(out.iter().all(|&(_, gate, _)| gate == 0.0));
    }

    #[test]
    fn the_tap_hands_over_what_the_feed_received_and_drops_a_late_backlog() {
        let (mut feed, mut tap) = audio_input(SR);
        for i in 0..100 {
            feed.push(i as f32);
        }
        let mut out = [9.0; 64];
        tap.read(&mut out);
        assert_eq!(out[63], 63.0);
        tap.read(&mut out);
        assert_eq!(&out[..36], (64..100).map(|i| i as f32).collect::<Vec<_>>());
        assert!(
            out[36..].iter().all(|&x| x == 0.0),
            "le manque est du silence"
        );

        // Trop d'avance : seule la fin est gardée.
        for i in 0..(MAX_BACKLOG + 10) {
            feed.push(i as f32);
        }
        tap.read(&mut out);
        assert_eq!(out[0], (MAX_BACKLOG + 10 - KEPT_BACKLOG) as f32);
    }
}
