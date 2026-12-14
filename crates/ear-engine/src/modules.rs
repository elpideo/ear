//! Chorus, phaser, compresseur, oscillateurs à table d'ondes et additif,
//! bruit filtré.
//!
//! Comme dans [`crate::effects`], tout l'état est explicite et alloué à la
//! compilation du graphe : rien ici n'alloue pendant le traitement.

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use ear_patch::HARMONICS;

use crate::dsp::{Context, MAX_BLOCK, MAX_INPUTS, Smoothed, midi_to_hz};
use crate::effects::{MAX_SAMPLE_RATE, Module, noise_seed, white};

/// Chorus stéréo : deux lectures d'une même ligne à retard, modulées en
/// quadrature.
#[derive(Clone, Debug)]
pub(crate) struct Chorus {
    rate: f32,
    depth: Smoothed,
    mix: Smoothed,
    buffer: Vec<f32>,
    write: usize,
    phase: f32,
}

impl Chorus {
    /// Retard moyen, en secondes.
    const CENTER: f32 = 0.012;
    /// Excursion maximale autour du retard moyen, en secondes.
    const SWING: f32 = 0.006;

    pub fn new() -> Self {
        let longest = (Self::CENTER + Self::SWING) * MAX_SAMPLE_RATE;
        Self {
            rate: 0.8,
            depth: Smoothed::new(0.5),
            mix: Smoothed::new(0.5),
            buffer: vec![0.0; longest as usize + 4],
            write: 0,
            phase: 0.0,
        }
    }

    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let len = self.buffer.len();
        let whole = delay as usize;
        let fraction = delay - whole as f32;
        let newer = self.buffer[(self.write + len - whole) % len];
        let older = self.buffer[(self.write + len - whole - 1) % len];
        newer + (older - newer) * fraction
    }
}

impl Module for Chorus {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.rate = value,
            1 => self.depth.set(value),
            2 => self.mix.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.depth);
        f(&mut self.mix);
    }

    fn adopt(&mut self, old: &Self) {
        self.buffer.copy_from_slice(&old.buffer);
        self.write = old.write;
        self.phase = old.phase;
        self.depth.adopt(&old.depth);
        self.mix.adopt(&old.mix);
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let mut right = [0.0; MAX_BLOCK];
        let right = &mut right[..out.len()];
        self.process_stereo(ctx, inputs, connected, out, right);
    }

    fn process_stereo(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let len = self.buffer.len();
        let step = self.rate / ctx.sample_rate;
        for ((left, right), &x) in left.iter_mut().zip(right.iter_mut()).zip(&inputs[0]) {
            self.buffer[self.write] = x;
            let swing = Self::SWING * self.depth.next();
            let delay = |phase: f32| {
                let seconds = Self::CENTER + swing * (TAU * phase).sin();
                (seconds * ctx.sample_rate).clamp(1.0, (len - 3) as f32)
            };
            let wet_left = self.read(delay(self.phase));
            let wet_right = self.read(delay(self.phase + 0.25));
            let mix = self.mix.next();
            *left = x * (1.0 - mix) + wet_left * mix;
            *right = x * (1.0 - mix) + wet_right * mix;
            self.write = (self.write + 1) % len;
            self.phase = (self.phase + step).fract();
        }
    }
}

/// Phaser : quatre passe-tout du premier ordre balayés par un LFO, mélangés
/// au signal d'origine.
#[derive(Clone, Debug)]
pub(crate) struct Phaser {
    rate: f32,
    depth: Smoothed,
    feedback: Smoothed,
    mix: Smoothed,
    stages: [f32; 4],
    last: f32,
    phase: f32,
}

impl Phaser {
    pub fn new() -> Self {
        Self {
            rate: 0.4,
            depth: Smoothed::new(0.7),
            feedback: Smoothed::new(0.5),
            mix: Smoothed::new(0.5),
            stages: [0.0; 4],
            last: 0.0,
            phase: 0.0,
        }
    }
}

impl Module for Phaser {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.rate = value,
            1 => self.depth.set(value),
            2 => self.feedback.set(value),
            3 => self.mix.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.depth);
        f(&mut self.feedback);
        f(&mut self.mix);
    }

    fn adopt(&mut self, old: &Self) {
        self.stages = old.stages;
        self.last = old.last;
        self.phase = old.phase;
        self.depth.adopt(&old.depth);
        self.feedback.adopt(&old.feedback);
        self.mix.adopt(&old.mix);
    }

    fn reset(&mut self) {
        self.stages = [0.0; 4];
        self.last = 0.0;
        self.phase = 0.0;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let step = self.rate / ctx.sample_rate;
        for (out, &x) in out.iter_mut().zip(&inputs[0]) {
            // Le balayage couvre jusqu'à quatre octaves autour de 800 Hz.
            let sweep = (TAU * self.phase).sin() * 2.0 * self.depth.next();
            let hz = (800.0 * sweep.exp2()).min(ctx.sample_rate * 0.45);
            let t = (PI * hz / ctx.sample_rate).tan();
            let a = (t - 1.0) / (t + 1.0);
            let mut y = x + self.last * self.feedback.next();
            for state in &mut self.stages {
                let passed = a * y + *state;
                *state = y - a * passed;
                y = passed;
            }
            self.last = y;
            let mix = self.mix.next();
            *out = x * (1.0 - 0.5 * mix) + y * 0.5 * mix;
            self.phase = (self.phase + step).fract();
        }
    }
}

/// Compresseur : réduit le niveau au-dessus d'un seuil. La détection se fait
/// sur l'entrée « Détection » si elle est câblée, sinon sur le signal traité.
#[derive(Clone, Debug)]
pub(crate) struct Compressor {
    /// Seuil, en décibels.
    threshold: f32,
    ratio: f32,
    attack: f32,
    release: f32,
    /// Gain de sortie, linéaire.
    makeup: Smoothed,
    /// Niveau détecté, linéaire.
    envelope: f32,
}

impl Compressor {
    pub fn new() -> Self {
        Self {
            threshold: -18.0,
            ratio: 4.0,
            attack: 0.01,
            release: 0.2,
            makeup: Smoothed::new(1.0),
            envelope: 0.0,
        }
    }
}

fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

impl Module for Compressor {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.threshold = value,
            1 => self.ratio = value.max(1.0),
            2 => self.attack = value.max(1e-4),
            3 => self.release = value.max(1e-4),
            4 => self.makeup.set(db_to_gain(value)),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.makeup);
    }

    fn adopt(&mut self, old: &Self) {
        self.envelope = old.envelope;
        self.makeup.adopt(&old.makeup);
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let attack = (-1.0 / (self.attack * ctx.sample_rate)).exp();
        let release = (-1.0 / (self.release * ctx.sample_rate)).exp();
        let detector = if connected[1] { &inputs[1] } else { &inputs[0] };
        let slope = 1.0 - 1.0 / self.ratio;
        for (i, out) in out.iter_mut().enumerate() {
            let level = detector[i].abs();
            let coeff = if level > self.envelope {
                attack
            } else {
                release
            };
            self.envelope = level + (self.envelope - level) * coeff;
            let over = 20.0 * self.envelope.max(1e-6).log10() - self.threshold;
            let gain = if over > 0.0 {
                db_to_gain(-over * slope)
            } else {
                1.0
            };
            *out = inputs[0][i] * gain * self.makeup.next();
        }
    }
}

/// Nombre d'échantillons d'un cycle de table d'ondes.
const TABLE_SIZE: usize = 1024;
/// Nombre de cycles entre lesquels la position se déplace.
const FRAMES: usize = 8;
/// Nombre de versions de chaque cycle, de la plus riche (64 harmoniques) à
/// la plus pauvre (une seule) : on lit celle qui ne dépasse pas la moitié de
/// la fréquence d'échantillonnage.
const LEVELS: usize = 7;
/// Nombre de tables : dans l'ordre des valeurs du paramètre `table`.
const TABLES: usize = 4;

type Cycle = [f32; TABLE_SIZE];

/// Toutes les tables, calculées une fois au premier usage (hors du thread
/// audio : à la compilation d'un graphe).
struct Wavetables {
    /// Rangés par table, puis par cycle, puis par niveau.
    cycles: Vec<Cycle>,
}

impl Wavetables {
    fn get() -> &'static Wavetables {
        static TABLES_ONCE: OnceLock<Wavetables> = OnceLock::new();
        TABLES_ONCE.get_or_init(Wavetables::build)
    }

    /// Amplitude de l'harmonique `h` (à partir de 1) du cycle `frame` de la
    /// table `table`.
    fn amplitude(table: usize, frame: usize, h: usize) -> f32 {
        let t = frame as f32 / (FRAMES - 1) as f32;
        let n = h as f32;
        match table {
            // Analogique : de la dent de scie au carré, en retirant peu à
            // peu les harmoniques paires.
            0 => {
                if h % 2 == 0 {
                    (1.0 - t) / n
                } else {
                    1.0 / n
                }
            }
            // Harmoniques : une bosse qui monte dans le spectre.
            1 => {
                let center = 1.0 + t * 20.0;
                (-(n - center).powi(2) / 6.0).exp() + 0.3 / (n * n)
            }
            // Formants : une dent de scie colorée par deux résonances qui
            // se déplacent, comme une voyelle qui change.
            2 => {
                let first = 3.0 + 6.0 * t;
                let second = 22.0 - 10.0 * t;
                let bump = |center: f32| (-(n - center).powi(2) / 4.0).exp();
                (1.0 + 5.0 * bump(first) + 3.0 * bump(second)) / n
            }
            // Numérique : des spectres creux, différents à chaque cycle.
            _ => {
                if (h * (frame + 3)) % 7 < 2 || h == 1 {
                    1.0 / n.sqrt()
                } else {
                    0.0
                }
            }
        }
    }

    fn build() -> Wavetables {
        let sine: Vec<f32> = (0..TABLE_SIZE)
            .map(|i| (TAU * i as f32 / TABLE_SIZE as f32).sin())
            .collect();
        let mut cycles = vec![[0.0; TABLE_SIZE]; TABLES * FRAMES * LEVELS];
        for table in 0..TABLES {
            for frame in 0..FRAMES {
                let first = (table * FRAMES + frame) * LEVELS;
                // On ajoute les harmoniques une à une ; chaque niveau est la
                // somme arrêtée à une puissance de deux.
                let mut sum = [0.0f32; TABLE_SIZE];
                for h in 1..=1usize << (LEVELS - 1) {
                    let amplitude = Self::amplitude(table, frame, h);
                    for (i, x) in sum.iter_mut().enumerate() {
                        *x += amplitude * sine[(i * h) % TABLE_SIZE];
                    }
                    if h.is_power_of_two() {
                        // Niveau 0 : le plus riche.
                        let level = LEVELS - 1 - h.trailing_zeros() as usize;
                        cycles[first + level] = sum;
                    }
                }
                // Même gain pour tous les niveaux d'un cycle : changer de
                // niveau ne change pas le volume.
                let peak = sum.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
                for cycle in &mut cycles[first..first + LEVELS] {
                    cycle.iter_mut().for_each(|x| *x /= peak);
                }
            }
        }
        Wavetables { cycles }
    }

    #[inline]
    fn read(&self, table: usize, frame: usize, level: usize, phase: f32) -> f32 {
        let cycle = &self.cycles[(table * FRAMES + frame) * LEVELS + level];
        let position = phase * TABLE_SIZE as f32;
        let index = position as usize % TABLE_SIZE;
        let fraction = position - position.floor();
        let a = cycle[index];
        let b = cycle[(index + 1) % TABLE_SIZE];
        a + (b - a) * fraction
    }
}

/// Oscillateur à table d'ondes : la position choisit, entre huit formes
/// d'onde, celle qui est lue.
#[derive(Clone, Debug)]
pub(crate) struct Wavetable {
    table: usize,
    position: Smoothed,
    tune: f32,
    fine: f32,
    detune: Smoothed,
    phase: f32,
}

impl Wavetable {
    pub fn new() -> Self {
        // Calcule les tables dès la compilation du graphe.
        Wavetables::get();
        Self {
            table: 0,
            position: Smoothed::new(0.0),
            tune: 0.0,
            fine: 0.0,
            detune: Smoothed::new(0.0),
            phase: 0.0,
        }
    }
}

impl Module for Wavetable {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.table = (value.round() as usize).min(TABLES - 1),
            1 => self.position.set(value),
            2 => self.tune = value,
            3 => self.fine = value,
            _ => {}
        }
        self.detune.set(self.tune + self.fine / 100.0);
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.position);
        f(&mut self.detune);
    }

    fn adopt(&mut self, old: &Self) {
        self.phase = old.phase;
        self.position.adopt(&old.position);
        self.detune.adopt(&old.detune);
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let tables = Wavetables::get();
        let max_hz = ctx.sample_rate * 0.45;
        for (i, out) in out.iter_mut().enumerate() {
            let note = 60.0 + self.detune.next() + 12.0 * inputs[0][i];
            let hz = midi_to_hz(note).clamp(0.0, max_hz);
            // Le niveau le plus riche dont toutes les harmoniques passent.
            let harmonics = (max_hz / hz.max(1.0)) as usize;
            let richest = (usize::BITS - 1 - harmonics.max(1).leading_zeros()) as usize;
            let level = (LEVELS - 1).saturating_sub(richest);

            let position = (self.position.next() + inputs[1][i]).clamp(0.0, 1.0);
            let place = position * (FRAMES - 1) as f32;
            let frame = (place as usize).min(FRAMES - 2);
            let blend = place - frame as f32;
            let a = tables.read(self.table, frame, level, self.phase);
            let b = tables.read(self.table, frame + 1, level, self.phase);
            *out = a + (b - a) * blend;
            self.phase = (self.phase + hz / ctx.sample_rate).fract();
        }
    }
}

/// Oscillateur additif : la fondamentale et ses harmoniques suivantes, des
/// sinusoïdes dont chacune a son niveau.
#[derive(Clone, Debug)]
pub(crate) struct Harmonics {
    levels: [Smoothed; HARMONICS],
    tune: f32,
    fine: f32,
    detune: Smoothed,
    phase: f32,
}

impl Harmonics {
    pub fn new() -> Self {
        Self {
            levels: [Smoothed::new(0.0); HARMONICS],
            tune: 0.0,
            fine: 0.0,
            detune: Smoothed::new(0.0),
            phase: 0.0,
        }
    }
}

impl Module for Harmonics {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            _ if index < HARMONICS => self.levels[index].set(value),
            _ if index == HARMONICS => self.tune = value,
            _ => self.fine = value,
        }
        self.detune.set(self.tune + self.fine / 100.0);
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        self.levels.iter_mut().for_each(&mut *f);
        f(&mut self.detune);
    }

    fn adopt(&mut self, old: &Self) {
        self.phase = old.phase;
        self.detune.adopt(&old.detune);
        for (new, old) in self.levels.iter_mut().zip(&old.levels) {
            new.adopt(old);
        }
    }

    fn reset(&mut self) {
        self.phase = 0.0;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let max_hz = ctx.sample_rate * 0.45;
        for (i, out) in out.iter_mut().enumerate() {
            let note = 60.0 + self.detune.next() + 12.0 * inputs[0][i];
            let hz = midi_to_hz(note).clamp(0.0, max_hz);
            let mut sum = 0.0;
            let mut total = 0.0;
            for (index, level) in self.levels.iter_mut().enumerate() {
                let rank = (index + 1) as f32;
                let level = level.next();
                total += level;
                // Une harmonique trop aiguë s'efface au lieu de se replier.
                let room = ((max_hz - hz * rank) / (0.05 * max_hz)).clamp(0.0, 1.0);
                if level * room > 0.0 {
                    sum += level * room * (TAU * rank * self.phase).sin();
                }
            }
            // La somme ne dépasse jamais 1, quels que soient les niveaux.
            *out = sum / total.max(1.0);
            self.phase = (self.phase + hz / ctx.sample_rate).fract();
        }
    }
}

/// Filtre du second ordre (variable d'état, forme trapézoïdale).
#[derive(Copy, Clone, Debug, Default)]
struct StateVariable {
    ic1: f32,
    ic2: f32,
}

impl StateVariable {
    /// Sorties passe-bas et passe-haut ; `g` donne la coupure, `k`
    /// l'amortissement.
    fn next(&mut self, g: f32, k: f32, input: f32) -> (f32, f32) {
        let v3 = input - self.ic2;
        let v1 = (self.ic1 + g * v3) / (1.0 + g * (g + k));
        let v2 = self.ic2 + g * v1;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, input - k * v1 - v2)
    }
}

/// Bruit blanc entre un passe-haut et un passe-bas, que la hauteur reçue
/// déplace ensemble. Serrés l'un contre l'autre et résonants, ils en font un
/// souffle qui chante la note.
#[derive(Clone, Debug)]
pub(crate) struct FilteredNoise {
    highpass: Smoothed,
    lowpass: Smoothed,
    resonance: Smoothed,
    tracking: Smoothed,
    level: Smoothed,
    /// Pente de 24 dB par octave : chaque filtre est doublé.
    steep: bool,
    high: [StateVariable; 2],
    low: [StateVariable; 2],
    seed: u32,
    state: u32,
}

impl FilteredNoise {
    /// Amortissement d'un filtre sans résonance.
    const FLAT: f32 = std::f32::consts::SQRT_2;

    pub fn new(voice: usize) -> Self {
        let seed = noise_seed(voice);
        Self {
            highpass: Smoothed::new(200.0),
            lowpass: Smoothed::new(1_000.0),
            resonance: Smoothed::new(0.3),
            tracking: Smoothed::new(1.0),
            level: Smoothed::new(1.0),
            steep: false,
            high: Default::default(),
            low: Default::default(),
            seed,
            state: seed,
        }
    }
}

impl Module for FilteredNoise {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.highpass.set(value),
            1 => self.lowpass.set(value),
            2 => self.resonance.set(value),
            3 => self.steep = value >= 0.5,
            4 => self.tracking.set(value),
            5 => self.level.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.highpass);
        f(&mut self.lowpass);
        f(&mut self.resonance);
        f(&mut self.tracking);
        f(&mut self.level);
    }

    fn adopt(&mut self, old: &Self) {
        self.high = old.high;
        self.low = old.low;
        self.state = old.state;
        self.highpass.adopt(&old.highpass);
        self.lowpass.adopt(&old.lowpass);
        self.resonance.adopt(&old.resonance);
        self.tracking.adopt(&old.tracking);
        self.level.adopt(&old.level);
    }

    fn reset(&mut self) {
        self.high = Default::default();
        self.low = Default::default();
        self.state = self.seed;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let max_hz = (ctx.sample_rate * 0.45).min(20_000.0);
        for (i, out) in out.iter_mut().enumerate() {
            let shift = (self.tracking.next() * inputs[0][i])
                .clamp(-10.0, 10.0)
                .exp2();
            let g = |hz: f32| (PI * (hz * shift).clamp(20.0, max_hz) / ctx.sample_rate).tan();
            let (high, low) = (g(self.highpass.next()), g(self.lowpass.next()));
            let k = Self::FLAT - (Self::FLAT - 0.06) * self.resonance.next();
            let mut x = white(&mut self.state);
            if self.steep {
                x = self.high[1].next(high, Self::FLAT, x).1;
                x = self.low[1].next(low, Self::FLAT, x).0;
            }
            x = self.high[0].next(high, k, x).1;
            x = self.low[0].next(low, k, x).0;
            // La résonance gonfle le bruit : `k` compense, et une saturation
            // douce arrête les pointes qui restent.
            *out = (x * k / Self::FLAT * self.level.next()).tanh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Voice;
    use crate::engine::Transport;

    const SR: f32 = 48_000.0;

    /// Fait tourner un module sur des entrées constantes ; renvoie la gauche
    /// et la droite.
    fn run(module: &mut impl Module, inputs: &[&dyn Fn(usize) -> f32], n: usize) -> [Vec<f32>; 2] {
        let voice = Voice::default();
        let transport = Transport::default();
        let ctx = Context {
            sample_rate: SR,
            voice: &voice,
            transport: &transport,
            meters: None,
        };
        let mut connected = [false; MAX_INPUTS];
        connected[..inputs.len()].fill(true);
        let mut result = [Vec::new(), Vec::new()];
        for start in (0..n).step_by(MAX_BLOCK) {
            let len = MAX_BLOCK.min(n - start);
            let mut block = [[0.0; MAX_BLOCK]; MAX_INPUTS];
            for (port, input) in inputs.iter().enumerate() {
                for (i, slot) in block[port][..len].iter_mut().enumerate() {
                    *slot = input(start + i);
                }
            }
            let mut left = [0.0; MAX_BLOCK];
            let mut right = [0.0; MAX_BLOCK];
            module.process_stereo(&ctx, &block, connected, &mut left[..len], &mut right[..len]);
            result[0].extend_from_slice(&left[..len]);
            result[1].extend_from_slice(&right[..len]);
        }
        result
    }

    fn sine(hz: f32) -> impl Fn(usize) -> f32 {
        move |i| (TAU * hz * i as f32 / SR).sin()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    fn rising_crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count()
    }

    /// Amplitude de la composante de fréquence `hz`.
    fn component(samples: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &x) in samples.iter().enumerate() {
            let angle = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(SR);
            re += f64::from(x) * angle.cos();
            im += f64::from(x) * angle.sin();
        }
        (2.0 * re.hypot(im) / samples.len() as f64) as f32
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Module réglé par `params`, sans attendre le lissage.
    fn ready<M: Module>(mut module: M, params: &[f32]) -> M {
        for (index, &value) in params.iter().enumerate() {
            module.set_param(index, value);
        }
        module.smoothed(&mut |s| s.snap());
        module
    }

    #[test]
    fn each_harmonic_has_its_own_level() {
        // Un la 440 : neuf demi-tons au-dessus du do central.
        let levels = [0.3, 0.0, 0.2, 0.1, 0.0, 0.25];
        let mut osc = ready(Harmonics::new(), &levels);
        let [out, _] = run(&mut osc, &[&|_| 0.75], 48_000);
        for (index, level) in levels.into_iter().enumerate() {
            let found = component(&out, 440.0 * (index + 1) as f32);
            assert!((found - level).abs() < 0.005, "{index} : {found}");
        }
        // Tous au maximum, la somme reste dans les bornes.
        let mut osc = ready(Harmonics::new(), &[1.0; HARMONICS]);
        let [out, _] = run(&mut osc, &[&|_| 0.0], 48_000);
        assert!(peak(&out) <= 1.0 && peak(&out) > 0.5);
        // Une note très aiguë : les harmoniques hors de portée se taisent.
        let mut osc = ready(Harmonics::new(), &[0.5; HARMONICS]);
        let [out, _] = run(&mut osc, &[&|_| 5.75], 48_000);
        let aliased = SR - 14_080.0 * 2.0;
        assert!(component(&out, 14_080.0) > 0.1);
        assert!(component(&out, aliased) < 0.001);
    }

    #[test]
    fn filtered_noise_follows_the_pitch() {
        // Bruit serré autour du do central, en pente raide.
        let crossings = |pitch: f32, tracking: f32| {
            let params = [261.6, 261.6, 0.8, 1.0, tracking, 1.0];
            let mut noise = ready(FilteredNoise::new(0), &params);
            let [out, _] = run(&mut noise, &[&|_| pitch], 96_000);
            rising_crossings(&out[4_800..]) as f32 / (91_200.0 / SR)
        };
        for (pitch, tracking, wanted) in [(0.0, 1.0, 261.6), (2.0, 1.0, 1_046.5), (2.0, 0.0, 261.6)]
        {
            let hz = crossings(pitch, tracking);
            assert!((hz / wanted - 1.0).abs() < 0.1, "{hz} au lieu de {wanted}");
        }
    }

    #[test]
    fn filtered_noise_keeps_what_lies_between_its_filters() {
        // Énergie de part et d'autre de 1 kHz, par un passe-bas et un
        // passe-haut de mesure.
        let split = |params: &[f32]| {
            let [out, _] = run(&mut ready(FilteredNoise::new(0), params), &[], 96_000);
            let g = (PI * 1_000.0 / SR).tan();
            let mut filter = StateVariable::default();
            let parts: Vec<(f32, f32)> = out
                .iter()
                .map(|&x| filter.next(g, FilteredNoise::FLAT, x))
                .collect();
            let low: Vec<f32> = parts.iter().map(|p| p.0).collect();
            let high: Vec<f32> = parts.iter().map(|p| p.1).collect();
            (rms(&low), rms(&high))
        };
        let (low, high) = split(&[20.0, 200.0, 0.0, 1.0]);
        assert!(low > high * 10.0, "grave : {low} {high}");
        let (low, high) = split(&[5_000.0, 20_000.0, 0.0, 1.0]);
        assert!(high > low * 10.0, "aigu : {low} {high}");
        // La pente raide coupe davantage.
        let (_, gentle) = split(&[20.0, 200.0, 0.0, 0.0]);
        let (_, steep) = split(&[20.0, 200.0, 0.0, 1.0]);
        assert!(steep < gentle * 0.5, "{steep} {gentle}");
    }

    #[test]
    fn filtered_noise_stays_audible_and_bounded() {
        for resonance in [0.0, 0.5, 1.0] {
            for (high, low) in [(200.0, 1_000.0), (261.6, 261.6), (8_000.0, 8_000.0)] {
                for steep in [0.0, 1.0] {
                    let params = [high, low, resonance, steep, 1.0, 1.0];
                    let mut noise = ready(FilteredNoise::new(0), &params);
                    let [out, _] = run(&mut noise, &[], 48_000);
                    let level = rms(&out[4_800..]);
                    assert!((0.005..0.7).contains(&level), "{params:?} : {level}");
                    assert!(peak(&out) <= 1.0);
                }
            }
        }
    }

    #[test]
    fn chorus_widens_a_mono_signal() {
        let mut chorus = Chorus::new();
        chorus.set_param(2, 1.0);
        chorus.mix.snap();
        let [left, right] = run(&mut chorus, &[&sine(440.0)], 48_000);
        assert!(peak(&left) > 0.5 && peak(&right) > 0.5);
        assert!(left.iter().chain(&right).all(|x| x.is_finite()));
        let difference: f32 = left.iter().zip(&right).map(|(l, r)| (l - r).abs()).sum();
        assert!(difference > 100.0, "les deux canaux diffèrent");

        // Dosage à zéro : le signal passe tel quel des deux côtés.
        let mut dry = Chorus::new();
        dry.set_param(2, 0.0);
        dry.mix.snap();
        let [left, right] = run(&mut dry, &[&sine(440.0)], 4_800);
        assert_eq!(left, right);
        assert!((left[100] - sine(440.0)(100)).abs() < 1e-6);
    }

    #[test]
    fn phaser_carves_moving_notches() {
        let mut phaser = Phaser::new();
        phaser.set_param(3, 1.0);
        phaser.mix.snap();
        // Un bruit large bande : son niveau par tranche varie avec le balayage.
        let mut state = 1u32;
        let noise: Vec<f32> = (0..96_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            })
            .collect();
        let [out, _] = run(&mut phaser, &[&|i| noise[i]], noise.len());
        assert!(out.iter().all(|x| x.is_finite()));
        assert!(peak(&out) > 0.3 && peak(&out) < 4.0);
        assert!(out != noise, "le signal est modifié");

        let mut dry = Phaser::new();
        dry.set_param(3, 0.0);
        dry.mix.snap();
        let [out, _] = run(&mut dry, &[&|i| noise[i]], 4_800);
        assert_eq!(out, noise[..4_800]);
    }

    #[test]
    fn compressor_reduces_what_exceeds_the_threshold() {
        let loud = |i: usize| 0.9 * sine(440.0)(i);
        let quiet = |i: usize| 0.05 * sine(440.0)(i);

        let mut compressor = Compressor::new();
        let [out, _] = run(&mut compressor, &[&loud], 48_000);
        let settled = peak(&out[24_000..]);
        assert!(settled < 0.45, "un signal fort est réduit : {settled}");
        assert!(settled > 0.1);

        // Sous le seuil (-18 dB, soit 0,126), rien ne change.
        let mut compressor = Compressor::new();
        let [out, _] = run(&mut compressor, &[&quiet], 48_000);
        assert!((peak(&out[24_000..]) - 0.05).abs() < 1e-3);

        // Détection externe : un signal faible est réduit par un signal fort.
        let mut ducked = Compressor::new();
        let [out, _] = run(&mut ducked, &[&quiet, &loud], 48_000);
        assert!(peak(&out[24_000..]) < 0.03);

        // Le gain de sortie compense.
        let mut boosted = Compressor::new();
        boosted.set_param(4, 6.0);
        boosted.makeup.snap();
        let [out, _] = run(&mut boosted, &[&quiet], 48_000);
        assert!((peak(&out[24_000..]) - 0.05 * db_to_gain(6.0)).abs() < 1e-3);
    }

    #[test]
    fn wavetable_plays_in_tune_and_changes_with_position() {
        let play = |table: f32, position: f32, pitch: f32| {
            let mut osc = Wavetable::new();
            osc.set_param(0, table);
            osc.set_param(1, position);
            osc.position.snap();
            run(&mut osc, &[&move |_| pitch, &|_| 0.0], 48_000)[0].clone()
        };
        for table in 0..TABLES {
            let start = play(table as f32, 0.0, 0.0);
            let end = play(table as f32, 1.0, 0.0);
            assert!(start.iter().chain(&end).all(|x| x.is_finite()));
            assert!(peak(&start) > 0.5 && peak(&start) <= 1.01, "table {table}");
            assert!(start != end, "la position change le timbre (table {table})");
        }
        // Do central : 261,6 Hz, soit 262 cycles par seconde à un près.
        let middle_c = play(0.0, 0.0, 0.0);
        assert!((rising_crossings(&middle_c) as i32 - 262).abs() <= 1);
        let octave_up = play(0.0, 0.0, 1.0);
        assert!((rising_crossings(&octave_up) as i32 - 523).abs() <= 1);
    }

    #[test]
    fn wavetable_drops_harmonics_at_high_pitch() {
        // Quatre octaves au-dessus du do central (4,2 kHz) : cinq harmoniques
        // au plus passent sous 21,6 kHz ; le niveau lu en a quatre.
        let mut osc = Wavetable::new();
        let out = run(&mut osc, &[&|_| 4.0, &|_| 0.0], 48_000)[0].clone();
        assert!(out.iter().all(|x| x.is_finite()));
        // Sans repliement, le signal reste périodique : une période plus
        // tard (48000 / 4186 Hz n'est pas entier, on compare les passages).
        let crossings = rising_crossings(&out) as i32;
        assert!((crossings - 4186).abs() <= 2, "{crossings}");
    }

    #[test]
    fn wavetable_position_input_adds_to_the_knob() {
        let mut modulated = Wavetable::new();
        let swept = run(&mut modulated, &[&|_| 0.0, &|_| 1.0], 4_800)[0].clone();
        let mut fixed = Wavetable::new();
        fixed.set_param(1, 1.0);
        fixed.position.snap();
        let end = run(&mut fixed, &[&|_| 0.0, &|_| 0.0], 4_800)[0].clone();
        assert_eq!(swept, end);
    }
}
