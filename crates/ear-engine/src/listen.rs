//! Entrée audio et transcripteur.
//!
//! Le son du micro arrive par une file sans verrou : le fil de l'entrée
//! audio la remplit ([`InputFeed`]), le moteur la vide ([`InputTap`]) au
//! rythme de la sortie. Le transcripteur cherche la hauteur de ce qu'il
//! entend (méthode YIN) et en tire des notes.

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
/// Écart, en demi-tons, à partir duquel une hauteur quitte la note tenue :
/// un peu de vibrato ne la fait pas changer.
const NOTE_HYSTERESIS: f32 = 0.75;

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
    /// Note entendue en dernier, et nombre d'analyses où elle s'est
    /// maintenue.
    candidate: Option<u8>,
    count: usize,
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
            candidate: None,
            count: 0,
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
        }
    }

    /// Analyse les derniers échantillons et fait évoluer la note jouée.
    fn listen(&mut self) {
        let heard = self.analyse();
        let detected = heard.map(|(note, _)| match self.note {
            Some(playing) if (note - f32::from(playing)).abs() < NOTE_HYSTERESIS => playing,
            _ => note.round().clamp(0.0, 127.0) as u8,
        });
        if detected == self.candidate {
            self.count += 1;
        } else {
            self.candidate = detected;
            self.count = 1;
        }
        let needed = ((self.hold * self.rate / HOP as f32).ceil() as usize).max(1);
        if self.count < needed || self.candidate == self.note {
            return;
        }
        match self.candidate {
            Some(note) => {
                self.chained = self.note.is_some();
                self.pitch = (f32::from(note) - REFERENCE_NOTE) / 12.0;
                let level = heard.map_or(self.threshold, |(_, level)| level);
                let loudness = ((level - self.threshold) / (-6.0 - self.threshold)).clamp(0.0, 1.0);
                self.velocity = 0.3 + 0.7 * loudness;
            }
            None => self.chained = false,
        }
        self.note = self.candidate;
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
        let mut lag = (shortest..MAX_LAG).find(|&lag| self.difference[lag] < YIN_THRESHOLD)?;
        while lag + 1 < MAX_LAG && self.difference[lag + 1] < self.difference[lag] {
            lag += 1;
        }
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
    use std::f32::consts::TAU;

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
