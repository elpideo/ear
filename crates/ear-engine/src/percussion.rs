//! Module « Percussions » : une boîte à rythmes de synthèse, jouée par un
//! motif. Chaque percussion a sa propre voix, qu'un nouveau coup relance ;
//! les coups résonnent au-delà de leur pas.

use std::f32::consts::{PI, TAU};

use ear_patch::{ClipNote, DRUMS, Playhead};

use crate::cue::Cue;
use crate::dsp::{ClockReader, Context, MAX_BLOCK, MAX_INPUTS, Smoothed};
use crate::effects::{Module, white};

/// Rangs des percussions dans [`DRUMS`].
const BD: usize = 0;
const SD: usize = 1;
const RIM: usize = 2;
const CP: usize = 3;
const HH: usize = 4;
const OH: usize = 5;
const LT: usize = 6;
const HT: usize = 8;
const CR: usize = 9;
const RD: usize = 10;
const CB: usize = 11;
const SH: usize = 12;

/// Transposition (en demi-tons) et résonance de chaque variante.
const VARIANTS: [(f32, f32); ear_patch::DRUM_VARIANTS as usize] = [
    (0.0, 1.0),
    (-2.0, 1.3),
    (3.0, 0.7),
    (-5.0, 1.8),
    (5.0, 0.45),
    (-8.0, 1.0),
    (8.0, 1.2),
    (1.0, 2.5),
];

/// Un saut de la position plus grand que ceci (en temps) est un changement
/// de place (boucle, retour au début), pas de la lecture.
const JUMP: f64 = 0.25;
/// Après un saut, un coup commencé depuis moins que ceci (en temps) joue
/// encore : la boucle ne retombe pas toujours juste sur son début.
const LATE: f64 = 0.02;

/// Timbre d'une percussion.
#[derive(Copy, Clone, Debug)]
struct Timbre {
    gain: f32,
    /// Fréquence du corps, ou coupure du filtre pour un son de bruit.
    frequency: f32,
    /// Chute de hauteur à l'attaque, en part de la fréquence, et sa durée.
    sweep: f32,
    sweep_time: f32,
    /// Temps de retombée du corps et du bruit, en secondes.
    body: f32,
    noise: f32,
    /// Part du bruit.
    mix: f32,
}

#[rustfmt::skip]
fn timbre(kit: usize, drum: usize) -> Timbre {
    let t = |gain, frequency, sweep, sweep_time, body, noise, mix| Timbre {
        gain, frequency, sweep, sweep_time, body, noise, mix,
    };
    let modern = kit > 0;
    match drum {
        BD if modern => t(0.95, 52.0, 4.0, 0.020, 0.14, 0.002, 0.5),
        BD => t(0.95, 48.0, 1.6, 0.030, 0.28, 0.002, 0.2),
        SD if modern => t(0.75, 195.0, 0.6, 0.012, 0.05, 0.085, 0.75),
        SD => t(0.75, 175.0, 0.2, 0.015, 0.06, 0.060, 0.5),
        RIM => t(0.6, if modern { 520.0 } else { 480.0 }, 0.0, 0.01, 0.010, 0.004, 0.3),
        CP => t(1.6, if modern { 1_250.0 } else { 1_050.0 }, 0.0, 0.01, 0.1, if modern { 0.07 } else { 0.1 }, 1.0),
        HH => t(0.5, 7_500.0, 0.0, 0.01, 0.02, if modern { 0.022 } else { 0.030 }, if modern { 0.6 } else { 0.3 }),
        OH => t(0.5, 7_000.0, 0.0, 0.01, 0.02, if modern { 0.14 } else { 0.18 }, if modern { 0.6 } else { 0.3 }),
        LT..=HT => {
            let frequency = [82.0, 120.0, 168.0][drum - LT];
            let (sweep, body) = if modern { (0.9, 0.12) } else { (0.35, 0.18) };
            t(0.8, frequency, sweep, 0.03, body, 0.006, 0.12)
        }
        CR => t(0.5, 4_500.0, 0.0, 0.01, 0.02, if modern { 0.5 } else { 0.4 }, 0.7),
        RD => t(0.4, 6_000.0, 0.0, 0.01, 0.02, 0.35, 0.2),
        CB => t(0.5, 540.0, 0.0, 0.01, 0.10, 0.01, 0.0),
        SH => t(0.45, 6_000.0, 0.0, 0.01, 0.02, 0.035, 1.0),
        _ => t(0.5, 8_500.0, 0.0, 0.01, 0.02, 0.07, 0.5),
    }
}

/// Filtre du second ordre : passe-bande et passe-haut.
#[derive(Copy, Clone, Debug, Default)]
struct Filter {
    g: f32,
    k: f32,
    ic1: f32,
    ic2: f32,
}

impl Filter {
    fn new(frequency: f32, q: f32, sample_rate: f32) -> Self {
        Self {
            g: (PI * (frequency / sample_rate).min(0.45)).tan(),
            k: 1.0 / q,
            ic1: 0.0,
            ic2: 0.0,
        }
    }

    /// Passe-bande (de gain 1 au centre) et passe-haut.
    fn next(&mut self, input: f32) -> (f32, f32) {
        let v3 = input - self.ic2;
        let v1 = (self.ic1 + self.g * v3) / (1.0 + self.g * (self.g + self.k));
        let v2 = self.ic2 + self.g * v1;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v1 * self.k, input - self.k * v1 - v2)
    }
}

/// Décroissance exponentielle.
#[derive(Copy, Clone, Debug, Default)]
struct Decay {
    value: f32,
    factor: f32,
}

impl Decay {
    fn new(time: f32, sample_rate: f32) -> Self {
        Self {
            value: 1.0,
            factor: (-1.0 / (time.max(1e-4) * sample_rate)).exp(),
        }
    }

    fn next(&mut self) -> f32 {
        let value = self.value;
        self.value *= self.factor;
        value
    }
}

/// Voix d'une percussion : le dernier coup reçu.
#[derive(Clone, Debug)]
struct Hit {
    sounding: bool,
    gain: f32,
    mix: f32,
    frequency: f32,
    sweep_depth: f32,
    sweep: Decay,
    body: Decay,
    noise: Decay,
    filter: Filter,
    phases: [f32; 6],
    /// Temps depuis le coup, en secondes.
    time: f32,
    /// Charleston étouffé : son gain retombe en quelques millisecondes.
    choke: Decay,
    /// Ce qui restait du coup d'avant, fondu pour ne pas claquer.
    residue: Decay,
    last: f32,
}

impl Hit {
    fn silent() -> Self {
        Self {
            sounding: false,
            gain: 0.0,
            mix: 0.0,
            frequency: 0.0,
            sweep_depth: 0.0,
            sweep: Decay::default(),
            body: Decay::default(),
            noise: Decay::default(),
            filter: Filter::default(),
            phases: [0.0; 6],
            time: 0.0,
            choke: Decay::default(),
            residue: Decay::default(),
            last: 0.0,
        }
    }

    /// Avance l'oscillateur `index` et rend sa phase, de 0 à 1.
    fn phase(&mut self, index: usize, frequency: f32, sample_rate: f32) -> f32 {
        let phase = self.phases[index];
        self.phases[index] = (phase + frequency / sample_rate).fract();
        phase
    }

    fn sine(&mut self, index: usize, frequency: f32, sample_rate: f32) -> f32 {
        (self.phase(index, frequency, sample_rate) * TAU).sin()
    }

    fn square(&mut self, index: usize, frequency: f32, sample_rate: f32) -> f32 {
        if self.phase(index, frequency, sample_rate) < 0.5 {
            1.0
        } else {
            -1.0
        }
    }

    /// Six carrés désaccordés : le métal des cymbales. `tune` les transpose.
    fn metal(&mut self, tune: f32, sample_rate: f32) -> f32 {
        const PARTIALS: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
        let mut sum = 0.0;
        for (index, partial) in PARTIALS.into_iter().enumerate() {
            sum += self.square(index, partial * 1.7 * tune, sample_rate);
        }
        sum / 3.0
    }

    /// Échantillon suivant de la percussion `drum` ; `white` est du bruit
    /// blanc.
    fn next(&mut self, drum: usize, tune: f32, white: f32, sample_rate: f32) -> f32 {
        let sweep = 1.0 + self.sweep_depth * self.sweep.next();
        let frequency = self.frequency * sweep;
        let body = self.body.next();
        let noise = self.noise.next();
        let mix = self.mix;
        let out = match drum {
            BD | LT..=HT => {
                let tone = (self.sine(0, frequency, sample_rate) * 1.4).tanh() * 1.1;
                tone * body + white * noise * mix
            }
            SD => {
                let low = self.sine(0, frequency, sample_rate);
                let high = self.sine(1, frequency * 1.8, sample_rate);
                let (_, hiss) = self.filter.next(white);
                (low * 0.6 + high * 0.4) * body * (1.0 - mix * 0.5) + hiss * noise * mix
            }
            RIM => {
                let low = self.sine(0, frequency, sample_rate);
                let high = self.sine(1, frequency * 3.5, sample_rate);
                (low * 0.5 + high * 0.7) * body + white * noise * mix
            }
            CP => {
                // Trois claquements à 10 ms d'écart, puis la salle.
                let envelope = if self.time < 0.03 {
                    (-(self.time % 0.01) / 0.003).exp()
                } else {
                    noise
                };
                self.filter.next(white).0 * envelope
            }
            CB => {
                let low = self.square(0, frequency, sample_rate);
                let high = self.square(1, frequency * 1.48, sample_rate);
                let attack = 0.5 * (-self.time / 0.008).exp();
                self.filter.next(low * 0.5 + high * 0.5).0 * (attack + 0.6 * body)
            }
            SH => {
                let attack = (self.time / 0.012).min(1.0);
                self.filter.next(white).1 * attack * noise
            }
            // Charlestons, cymbales, tambourin : métal et bruit, sans graves.
            _ => {
                let metal = self.metal(tune, sample_rate);
                let (_, bright) = self.filter.next(metal * (1.0 - mix) + white * mix);
                bright * noise
            }
        };
        self.time += 1.0 / sample_rate;
        let out = out * self.gain * self.choke.next();
        let quiet = body.max(noise) * self.choke.value < 1e-4;
        if quiet && self.time > 0.05 {
            self.sounding = false;
        }
        out
    }
}

/// Coup écrit dans le motif.
#[derive(Copy, Clone, Debug)]
struct Beat {
    /// Début, en temps depuis le début de la boucle.
    start: f64,
    drum: usize,
    velocity: f32,
    variant: usize,
    decay: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct Percussion {
    beats: Vec<Beat>,
    /// Longueur de la boucle, en temps.
    length: f64,
    hits: [Hit; DRUMS.len()],
    /// Transposition du dernier coup de chaque percussion.
    tunes: [f32; DRUMS.len()],
    kit: usize,
    level: Smoothed,
    /// Accord, en demi-tons, et résonance : lus à chaque coup.
    tune: f32,
    decay: f32,
    /// Position à l'échantillon précédent ; `None` à l'arrêt.
    previous: Option<f64>,
    pub(crate) clock: ClockReader,
    /// Départ qu'attend le module, s'il en attend un.
    pub(crate) cue: Cue,
    noise: u32,
    sample_rate: f32,
    /// Rang dans la banque de mesures, où publier la position de lecture.
    slot: Option<usize>,
    /// Où le module en est, au dernier bloc.
    pub(crate) playhead: Playhead,
}

const NOISE_SEED: u32 = 0x9E37_79B9;

impl Percussion {
    pub fn new(slot: Option<usize>) -> Self {
        Self {
            beats: Vec::new(),
            length: 4.0,
            hits: std::array::from_fn(|_| Hit::silent()),
            tunes: [1.0; DRUMS.len()],
            kit: 0,
            level: Smoothed::new(0.8),
            tune: 0.0,
            decay: 1.0,
            previous: None,
            clock: ClockReader::default(),
            cue: Cue::default(),
            noise: NOISE_SEED,
            sample_rate: 48_000.0,
            slot,
            playhead: Playhead::Silent,
        }
    }

    /// Donne les coups à jouer, sur une boucle de `length` temps. Alloue : à
    /// appeler hors du thread audio.
    pub fn set_pattern(&mut self, notes: &[ClipNote], length: f64) {
        self.length = length.max(f64::EPSILON);
        self.beats = notes
            .iter()
            .filter_map(|note| {
                let [variant, decay, _] = note.controls;
                Some(Beat {
                    start: f64::from(note.start),
                    drum: DRUMS.iter().position(|drum| drum.note == note.note)?,
                    velocity: note.velocity,
                    variant: (variant as usize).min(VARIANTS.len() - 1),
                    decay,
                })
            })
            .collect();
    }

    /// Nombre de fois où `beat` a commencé jusqu'à la position `at`.
    fn count(&self, beat: &Beat, at: f64) -> f64 {
        ((at - beat.start) / self.length + 1e-9).floor()
    }

    /// Déclenche les coups commencés entre la position d'avant et `at`.
    fn advance(&mut self, at: f64) {
        let from = match self.previous {
            Some(previous) if (at - previous).abs() < JUMP => previous,
            _ => at - LATE,
        };
        if at <= from {
            // Un léger recul de l'hôte ne rejoue rien.
            return;
        }
        self.previous = Some(at);
        for index in 0..self.beats.len() {
            let beat = self.beats[index];
            if self.count(&beat, at) > self.count(&beat, from) {
                self.strike(&beat);
            }
        }
    }

    fn strike(&mut self, beat: &Beat) {
        let sample_rate = self.sample_rate;
        let (shift, ring) = VARIANTS[beat.variant];
        let tune = ((self.tune + shift) / 12.0).exp2();
        let ring = (ring * beat.decay * self.decay).clamp(0.02, 20.0);
        let t = timbre(self.kit, beat.drum);
        let frequency = t.frequency * tune;
        let hit = &mut self.hits[beat.drum];
        *hit = Hit {
            sounding: true,
            gain: t.gain * beat.velocity,
            mix: t.mix,
            frequency,
            sweep_depth: t.sweep,
            sweep: Decay::new(t.sweep_time, sample_rate),
            body: Decay::new(t.body * ring, sample_rate),
            noise: Decay::new(
                // Le clic d'une peau reste bref.
                match beat.drum {
                    BD | RIM | LT..=HT => t.noise,
                    _ => t.noise * ring,
                },
                sample_rate,
            ),
            filter: match beat.drum {
                SD => Filter::new(1_800.0 * tune, 0.7, sample_rate),
                CB => Filter::new(frequency * 1.3, 0.8, sample_rate),
                CP => Filter::new(frequency, 1.4, sample_rate),
                _ => Filter::new(frequency, 0.8, sample_rate),
            },
            phases: [0.0; 6],
            time: 0.0,
            choke: Decay {
                value: 1.0,
                factor: 1.0,
            },
            residue: Decay {
                value: hit.last,
                factor: (-1.0 / (0.002 * sample_rate)).exp(),
            },
            last: hit.last,
        };
        self.tunes[beat.drum] = tune;
        // Un même charleston : le fermé étouffe l'ouvert.
        if beat.drum == HH {
            self.hits[OH].choke.factor = (-1.0 / (0.006 * sample_rate)).exp();
        }
    }

    fn mix(&mut self) -> f32 {
        let mut sum = 0.0;
        for (drum, hit) in self.hits.iter_mut().enumerate() {
            if !hit.sounding {
                hit.last = 0.0;
                continue;
            }
            let white = white(&mut self.noise);
            let fresh = hit.next(drum, self.tunes[drum], white, self.sample_rate);
            hit.last = fresh + hit.residue.next();
            sum += hit.last;
        }
        sum * self.level.next()
    }
}

impl Module for Percussion {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.kit = value.round() as usize,
            1 => self.level.set(value),
            2 => self.tune = value,
            3 => self.decay = value,
            7 => self.cue.set_live(value >= 0.5),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.level);
    }

    fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        // Les filtres et les retombées dépendent de la fréquence.
        self.hits.fill_with(Hit::silent);
    }

    fn adopt(&mut self, old: &Self) {
        // Le texte a pu changer : les coups en cours finissent de résonner.
        self.hits.clone_from(&old.hits);
        self.tunes = old.tunes;
        self.previous = old.previous;
        self.clock = old.clock.clone();
        self.cue.adopt(&old.cue);
        self.noise = old.noise;
        self.level.adopt(&old.level);
    }

    fn reset(&mut self) {
        self.hits.fill_with(Hit::silent);
        self.previous = None;
        self.cue.reset();
        self.noise = NOISE_SEED;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let transport = ctx.transport;
        let step = transport.tempo / 60.0 / f64::from(ctx.sample_rate);
        let mut position;
        let mut at = None;
        for (i, out) in out.iter_mut().enumerate() {
            position = if connected[0] {
                self.clock.beats(inputs[0][i], transport.playing)
            } else {
                transport.beats + step * i as f64
            };
            // Des percussions qui attendent leur départ se taisent jusque-là.
            at = self.cue.position(position, transport.playing, self.length);
            match at {
                Some(at) if transport.playing => self.advance(at),
                _ => self.previous = None,
            }
            *out = self.mix();
        }
        self.playhead = match self.cue.enabled() {
            true => self.cue.playhead(),
            false => Playhead::turning(at.filter(|_| transport.playing), self.length),
        };
        if let (Some(slot), Some(meters)) = (self.slot, ctx.meters) {
            let position = at.map(|at| at.rem_euclid(self.length));
            meters.set_pattern_position(slot, position.filter(|_| transport.playing));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Voice;
    use crate::engine::Transport;

    const SR: f32 = 48_000.0;

    fn drums(text: &str) -> Percussion {
        let pattern = ear_patch::parse_percussion(text, 0).unwrap();
        let mut drums = Percussion::new(None);
        drums.set_pattern(&pattern.clip_notes(), pattern.length());
        drums.prepare(SR);
        drums.smoothed(&mut |s| {
            s.prepare(SR);
            s.snap();
        });
        drums
    }

    /// Joue `beats` temps à 120 depuis `from`.
    fn play(drums: &mut Percussion, from: f64, beats: f64) -> Vec<f32> {
        let voice = Voice::default();
        let inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        let mut transport = Transport {
            playing: true,
            tempo: 120.0,
            beats: from,
        };
        let count = (beats * 24_000.0) as usize / MAX_BLOCK;
        let mut result = Vec::new();
        for _ in 0..count {
            let mut out = [0.0; MAX_BLOCK];
            let ctx = Context {
                sample_rate: SR,
                voice: &voice,
                transport: &transport,
                meters: None,
            };
            drums.process(&ctx, &inputs, [false; MAX_INPUTS], &mut out);
            result.extend(out);
            transport.beats += MAX_BLOCK as f64 / 24_000.0;
        }
        result
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn every_drum_sounds_then_dies_away_in_both_kits() {
        for drum in DRUMS {
            for kit in 0..ear_patch::DRUM_KITS.len() {
                for variant in 0..ear_patch::DRUM_VARIANTS {
                    let mut drums = drums(&format!("<{}:{variant} ~!15>", drum.id));
                    drums.set_param(0, kit as f32);
                    // Les variantes ne changent que la hauteur et la durée :
                    // une seule est écoutée jusqu'au bout.
                    let whole = variant == 0;
                    let out = play(&mut drums, 0.0, if whole { 11.0 } else { 0.3 });
                    let name = format!("{}:{variant} {}", drum.id, ear_patch::DRUM_KITS[kit]);
                    let loud = peak(&out[..4_800]);
                    assert!((0.15..1.2).contains(&loud), "{name} : {loud}");
                    assert!(out.iter().all(|x| x.is_finite()), "{name}");
                    if whole {
                        assert_eq!(peak(&out[out.len() - 480..]), 0.0, "{name}");
                        assert!(drums.hits.iter().all(|hit| !hit.sounding), "{name}");
                    }
                }
            }
        }
    }

    #[test]
    fn each_hit_is_struck_once_and_in_time() {
        // Compte les relances de la grosse caisse : sa phase repart de zéro.
        let mut drums = drums("bd*3 [~ bd]");
        let mut struck = Vec::new();
        let mut at = 0.0;
        let mut time = f32::INFINITY;
        while at < 399.9 {
            drums.advance(at);
            if drums.hits[BD].time < time && drums.hits[BD].sounding {
                struck.push(at);
            }
            drums.mix();
            time = drums.hits[BD].time;
            at += 120.0 / 60.0 / 480.0;
        }
        assert_eq!(struck.len(), 400);
        for (index, at) in struck.iter().enumerate() {
            let wanted = (index / 4 * 4) as f64 + [0.0, 2.0 / 3.0, 4.0 / 3.0, 3.0][index % 4];
            assert!(
                (at - wanted).abs() < 0.005,
                "{index} : {at} au lieu de {wanted}"
            );
        }
    }

    #[test]
    fn a_jump_back_plays_the_first_beat_again() {
        let mut drums = drums("<bd ~ ~ ~>");
        assert!(peak(&play(&mut drums, 0.0, 1.0)) > 0.3);
        play(&mut drums, 1.0, 7.0);
        // La boucle retombe un peu après son début.
        assert!(peak(&play(&mut drums, 0.001, 0.5)) > 0.3);
        // Un saut au milieu d'un pas ne joue pas son coup en retard.
        let mut late = self::drums("<bd ~ ~ ~>");
        assert_eq!(peak(&play(&mut late, 1.0, 1.0)), 0.0);
    }

    #[test]
    fn the_closed_hat_chokes_the_open_one() {
        let tail = |text: &str| {
            let out = play(&mut drums(text), 0.0, 1.5);
            // Après le second pas (un temps : 24 000 échantillons).
            peak(&out[16_000..20_000])
        };
        // Pas de 1/3 de temps : le fermé tombe à 8 000.
        let open = tail("[oh:d3 ~ ~] ~ ~ ~");
        let choked = tail("[oh:d3 hh ~] ~ ~ ~");
        assert!(choked < open * 0.2, "{choked} contre {open}");
    }

    #[test]
    fn velocity_and_decay_shape_a_hit() {
        let hit = |text: &str| play(&mut drums(text), 0.0, 3.0);
        let (soft, loud) = (hit("bd:v0.5"), hit("bd"));
        assert!((peak(&soft) / peak(&loud) - 0.5).abs() < 0.05);
        let tail = |out: &[f32]| peak(&out[24_000..]);
        assert!(tail(&hit("bd:d0.3")) < tail(&loud) * 0.1);
    }
}
