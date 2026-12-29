//! Modules du jalon 2 : bruit, échantillonneur, délai, réverbe, distorsion,
//! mixeur, maths.
//!
//! Comme dans [`crate::dsp`], tout l'état est explicite et alloué à la
//! compilation du graphe : rien ici n'alloue pendant le traitement.

use std::sync::Arc;

use ear_patch::Playhead;

use crate::dsp::{Context, MAX_BLOCK, MAX_INPUTS, Smoothed};

/// Fréquence d'échantillonnage maximale pour laquelle les mémoires des
/// effets sont dimensionnées.
pub(crate) const MAX_SAMPLE_RATE: f32 = 192_000.0;

/// Comportement commun des modules de ce fichier.
pub(crate) trait Module {
    /// Règle un paramètre, désigné par son rang dans la description du module.
    fn set_param(&mut self, index: usize, value: f32);
    /// Présente chaque paramètre lissé.
    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed));
    fn prepare(&mut self, _sample_rate: f32) {}
    /// Reprend l'état du module qui occupait ce nœud dans l'ancien graphe.
    fn adopt(&mut self, old: &Self);
    fn reset(&mut self);
    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    );
    /// Pour un module à deux sorties : calcule la gauche et la droite. Par
    /// défaut, la droite répète la gauche.
    fn process_stereo(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        self.process(ctx, inputs, connected, left);
        right.copy_from_slice(left);
    }
}

/// Échantillon suivant d'un bruit blanc, de -1 à 1 (xorshift32) ; `state`
/// n'est jamais nul.
pub(crate) fn white(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

/// Graine du bruit d'une voix : chacune a sa suite, pour que les voix ne
/// s'additionnent pas en un seul bruit plus fort.
pub(crate) fn noise_seed(voice: usize) -> u32 {
    0x9E37_79B9u32.wrapping_mul(voice as u32 + 1) | 1
}

/// Bruit blanc.
#[derive(Clone, Debug)]
pub(crate) struct Noise {
    level: Smoothed,
    seed: u32,
    state: u32,
}

impl Noise {
    pub fn new(voice: usize) -> Self {
        let seed = noise_seed(voice);
        Self {
            level: Smoothed::new(1.0),
            seed,
            state: seed,
        }
    }
}

impl Module for Noise {
    fn set_param(&mut self, index: usize, value: f32) {
        if index == 0 {
            self.level.set(value);
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.level);
    }

    fn adopt(&mut self, old: &Self) {
        self.state = old.state;
        self.level.adopt(&old.level);
    }

    fn reset(&mut self) {
        self.state = self.seed;
    }

    fn process(
        &mut self,
        _ctx: &Context,
        _inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        for out in out.iter_mut() {
            *out = white(&mut self.state) * self.level.next();
        }
    }
}

/// Saturation douce.
#[derive(Clone, Debug)]
pub(crate) struct Distortion {
    drive: Smoothed,
    level: Smoothed,
}

impl Distortion {
    pub fn new() -> Self {
        Self {
            drive: Smoothed::new(1.0),
            level: Smoothed::new(1.0),
        }
    }
}

impl Module for Distortion {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.drive.set(value),
            1 => self.level.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.drive);
        f(&mut self.level);
    }

    fn adopt(&mut self, old: &Self) {
        self.drive.adopt(&old.drive);
        self.level.adopt(&old.level);
    }

    fn reset(&mut self) {}

    fn process(
        &mut self,
        _ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        for (out, &x) in out.iter_mut().zip(&inputs[0]) {
            *out = (x * self.drive.next()).tanh() * self.level.next();
        }
    }
}

/// Mixeur : chaque entrée a son niveau, et leur somme passe par le niveau
/// général.
#[derive(Clone, Debug)]
pub(crate) struct Mixer {
    levels: [Smoothed; Self::INPUTS],
    master: Smoothed,
}

impl Mixer {
    const INPUTS: usize = MAX_INPUTS;

    pub fn new() -> Self {
        Self {
            levels: [Smoothed::new(1.0); Self::INPUTS],
            master: Smoothed::new(1.0),
        }
    }
}

impl Module for Mixer {
    fn set_param(&mut self, index: usize, value: f32) {
        match self.levels.get_mut(index) {
            Some(level) => level.set(value),
            None if index == Self::INPUTS => self.master.set(value),
            None => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        self.levels.iter_mut().for_each(&mut *f);
        f(&mut self.master);
    }

    fn adopt(&mut self, old: &Self) {
        for (new, old) in self.levels.iter_mut().zip(&old.levels) {
            new.adopt(old);
        }
        self.master.adopt(&old.master);
    }

    fn reset(&mut self) {}

    fn process(
        &mut self,
        _ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        out.fill(0.0);
        // Seules les entrées branchées comptent : les autres ne sont même
        // pas remplies.
        let fed = inputs.iter().zip(&mut self.levels).zip(connected);
        for ((input, level), _) in fed.filter(|(_, connected)| *connected) {
            for (out, &x) in out.iter_mut().zip(input) {
                *out += x * level.next();
            }
        }
        for out in out.iter_mut() {
            *out *= self.master.next();
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Operation {
    Add,
    Subtract,
    Multiply,
    Min,
    Max,
}

/// Opération entre deux signaux, puis gain et décalage.
#[derive(Clone, Debug)]
pub(crate) struct Math {
    operation: Operation,
    scale: Smoothed,
    offset: Smoothed,
}

impl Math {
    pub fn new() -> Self {
        Self {
            operation: Operation::Add,
            scale: Smoothed::new(1.0),
            offset: Smoothed::new(0.0),
        }
    }
}

impl Module for Math {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => {
                self.operation = match value.round() as i32 {
                    0 => Operation::Add,
                    1 => Operation::Subtract,
                    2 => Operation::Multiply,
                    3 => Operation::Min,
                    _ => Operation::Max,
                }
            }
            1 => self.scale.set(value),
            2 => self.offset.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.scale);
        f(&mut self.offset);
    }

    fn adopt(&mut self, old: &Self) {
        self.scale.adopt(&old.scale);
        self.offset.adopt(&old.offset);
    }

    fn reset(&mut self) {}

    fn process(
        &mut self,
        _ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        for (i, out) in out.iter_mut().enumerate() {
            let a = inputs[0][i];
            // Sans câble sur B, l'opération laisse A inchangé.
            let result = if connected[1] {
                let b = inputs[1][i];
                match self.operation {
                    Operation::Add => a + b,
                    Operation::Subtract => a - b,
                    Operation::Multiply => a * b,
                    Operation::Min => a.min(b),
                    Operation::Max => a.max(b),
                }
            } else {
                a
            };
            *out = result * self.scale.next() + self.offset.next();
        }
    }
}

/// Délai à répétitions.
#[derive(Clone, Debug)]
pub(crate) struct Delay {
    time: Smoothed,
    feedback: Smoothed,
    mix: Smoothed,
    buffer: Vec<f32>,
    write: usize,
}

impl Delay {
    const MAX_SECONDS: f32 = 2.0;

    pub fn new() -> Self {
        Self {
            time: Smoothed::new(0.3),
            feedback: Smoothed::new(0.0),
            mix: Smoothed::new(0.5),
            buffer: vec![0.0; (Self::MAX_SECONDS * MAX_SAMPLE_RATE) as usize + 2],
            write: 0,
        }
    }
}

impl Module for Delay {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.time.set(value),
            1 => self.feedback.set(value),
            2 => self.mix.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.time);
        f(&mut self.feedback);
        f(&mut self.mix);
    }

    fn prepare(&mut self, sample_rate: f32) {
        // Le temps glisse lentement, pour éviter les sauts de hauteur.
        self.time.prepare_with(sample_rate, 0.05);
    }

    fn adopt(&mut self, old: &Self) {
        self.buffer.copy_from_slice(&old.buffer);
        self.write = old.write;
        self.time.adopt(&old.time);
        self.feedback.adopt(&old.feedback);
        self.mix.adopt(&old.mix);
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write = 0;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let len = self.buffer.len();
        let longest = (len - 2) as f32;
        for (out, &x) in out.iter_mut().zip(&inputs[0]) {
            let delay = (self.time.next() * ctx.sample_rate).clamp(1.0, longest);
            let whole = delay as usize;
            let fraction = delay - whole as f32;
            let newer = self.buffer[(self.write + len - whole) % len];
            let older = self.buffer[(self.write + len - whole - 1) % len];
            let delayed = newer + (older - newer) * fraction;
            self.buffer[self.write] = x + delayed * self.feedback.next();
            self.write = (self.write + 1) % len;
            let mix = self.mix.next();
            *out = x * (1.0 - mix) + delayed * mix;
        }
    }
}

/// Ligne à retard de la réverbe, dont la longueur utile dépend de la
/// fréquence d'échantillonnage.
#[derive(Clone, Debug)]
struct Line {
    buffer: Vec<f32>,
    /// Longueur à 44,1 kHz.
    tuning: usize,
    len: usize,
    pos: usize,
    /// Mémoire du filtre d'amortissement (peignes uniquement).
    store: f32,
}

impl Line {
    fn new(tuning: usize) -> Self {
        let capacity = (tuning as f32 * MAX_SAMPLE_RATE / 44_100.0) as usize + 1;
        Self {
            buffer: vec![0.0; capacity],
            tuning,
            len: tuning,
            pos: 0,
            store: 0.0,
        }
    }

    fn prepare(&mut self, sample_rate: f32) {
        let len = (self.tuning as f32 * sample_rate / 44_100.0) as usize;
        self.len = len.clamp(1, self.buffer.len());
        self.pos %= self.len;
    }

    fn adopt(&mut self, old: &Line) {
        self.buffer.copy_from_slice(&old.buffer);
        self.pos = old.pos % self.len;
        self.store = old.store;
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.pos = 0;
        self.store = 0.0;
    }

    #[inline]
    fn comb(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let out = self.buffer[self.pos];
        self.store = out * (1.0 - damping) + self.store * damping;
        self.buffer[self.pos] = input + self.store * feedback;
        self.pos = (self.pos + 1) % self.len;
        out
    }

    #[inline]
    fn allpass(&mut self, input: f32) -> f32 {
        let delayed = self.buffer[self.pos];
        self.buffer[self.pos] = input + delayed * 0.5;
        self.pos = (self.pos + 1) % self.len;
        delayed - input
    }
}

/// Peignes et passe-tout d'un canal de la réverbe.
#[derive(Clone, Debug)]
struct Tank {
    combs: [Line; 8],
    allpasses: [Line; 4],
}

impl Tank {
    /// `spread` allonge toutes les lignes : deux canaux de longueurs
    /// différentes donnent deux queues décorrélées.
    fn new(spread: usize) -> Self {
        Self {
            combs: [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617].map(|t| Line::new(t + spread)),
            allpasses: [556, 441, 341, 225].map(|t| Line::new(t + spread)),
        }
    }

    fn lines(&mut self) -> impl Iterator<Item = &mut Line> {
        self.combs.iter_mut().chain(&mut self.allpasses)
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let mut wet = 0.0;
        for comb in &mut self.combs {
            wet += comb.comb(input, feedback, damping);
        }
        for allpass in &mut self.allpasses {
            wet = allpass.allpass(wet);
        }
        wet
    }
}

/// Réverbe de type Freeverb (peignes amortis en parallèle, puis passe-tout),
/// à deux canaux décorrélés.
#[derive(Clone, Debug)]
pub(crate) struct Reverb {
    size: Smoothed,
    damping: Smoothed,
    mix: Smoothed,
    left: Tank,
    right: Tank,
}

impl Reverb {
    pub fn new() -> Self {
        Self {
            size: Smoothed::new(0.5),
            damping: Smoothed::new(0.5),
            mix: Smoothed::new(0.3),
            left: Tank::new(0),
            right: Tank::new(Self::STEREO_SPREAD),
        }
    }

    /// Écart de longueur entre les lignes des deux canaux, à 44,1 kHz.
    const STEREO_SPREAD: usize = 23;

    fn lines(&mut self) -> impl Iterator<Item = &mut Line> {
        self.left.lines().chain(self.right.lines())
    }
}

impl Module for Reverb {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.size.set(value),
            1 => self.damping.set(value),
            2 => self.mix.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.size);
        f(&mut self.damping);
        f(&mut self.mix);
    }

    fn prepare(&mut self, sample_rate: f32) {
        self.lines().for_each(|line| line.prepare(sample_rate));
    }

    fn adopt(&mut self, old: &Self) {
        let old_lines = [&old.left, &old.right]
            .into_iter()
            .flat_map(|tank| tank.combs.iter().chain(&tank.allpasses));
        for (new, old) in self.lines().zip(old_lines) {
            new.adopt(old);
        }
        self.size.adopt(&old.size);
        self.damping.adopt(&old.damping);
        self.mix.adopt(&old.mix);
    }

    fn reset(&mut self) {
        self.lines().for_each(Line::clear);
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
        _ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        for ((left, right), &x) in left.iter_mut().zip(right.iter_mut()).zip(&inputs[0]) {
            let feedback = 0.7 + 0.28 * self.size.next();
            let damping = 0.4 * self.damping.next();
            let input = x * 0.015;
            let mix = self.mix.next();
            let dry = x * (1.0 - mix);
            *left = dry + self.left.process(input, feedback, damping) * 3.0 * mix;
            *right = dry + self.right.process(input, feedback, damping) * 3.0 * mix;
        }
    }
}

/// Échantillon chargé en mémoire, en mono.
#[derive(Debug, PartialEq)]
pub struct SampleData {
    pub samples: Vec<f32>,
    /// Fréquence d'échantillonnage du fichier.
    pub rate: f32,
}

/// Lecteur d'échantillon : chaque front montant du gate relance la lecture.
#[derive(Clone, Debug)]
pub(crate) struct Sampler {
    data: Option<Arc<SampleData>>,
    level: Smoothed,
    looped: bool,
    position: f64,
    playing: bool,
    gate: bool,
}

impl Sampler {
    /// Où en est la lecture de l'échantillon.
    pub fn playhead(&self) -> Playhead {
        let length = self.data.as_deref().map_or(0, |data| data.samples.len());
        if !self.playing || length == 0 {
            return Playhead::Silent;
        }
        Playhead::Playing {
            progress: (self.position / length as f64).clamp(0.0, 1.0) as f32,
            ending: false,
        }
    }

    pub fn new(data: Option<Arc<SampleData>>) -> Self {
        Self {
            data,
            level: Smoothed::new(1.0),
            looped: false,
            position: 0.0,
            playing: false,
            gate: false,
        }
    }
}

impl Module for Sampler {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.level.set(value),
            1 => self.looped = value >= 0.5,
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.level);
    }

    fn adopt(&mut self, old: &Self) {
        self.position = old.position;
        self.playing = old.playing;
        self.gate = old.gate;
        self.level.adopt(&old.level);
    }

    fn reset(&mut self) {
        self.position = 0.0;
        self.playing = false;
        self.gate = false;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        _connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let Some(data) = self.data.as_deref().filter(|d| !d.samples.is_empty()) else {
            out.fill(0.0);
            return;
        };
        let length = data.samples.len() as f64;
        let base_speed = f64::from(data.rate / ctx.sample_rate);
        for (i, out) in out.iter_mut().enumerate() {
            let gate = inputs[1][i] > 0.5;
            if gate && !self.gate {
                self.position = 0.0;
                self.playing = true;
            }
            self.gate = gate;
            let level = self.level.next();
            if !self.playing {
                *out = 0.0;
                continue;
            }
            let index = self.position as usize;
            let fraction = (self.position - index as f64) as f32;
            let current = data.samples[index];
            let next = match data.samples.get(index + 1) {
                Some(&next) => next,
                None if self.looped => data.samples[0],
                None => 0.0,
            };
            *out = (current + (next - current) * fraction) * level;

            let speed = base_speed * f64::from(inputs[0][i].clamp(-8.0, 8.0).exp2());
            self.position += speed;
            if self.position >= length {
                if self.looped {
                    self.position %= length;
                } else {
                    self.playing = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Voice;
    use crate::engine::Transport;

    const SR: f32 = 48_000.0;

    /// Fait tourner un module sur `inputs`, donnés entrée par entrée.
    fn run(module: &mut impl Module, inputs: &[&[f32]], n: usize) -> Vec<f32> {
        let voice = Voice::default();
        let transport = Transport::default();
        let ctx = Context {
            sample_rate: SR,
            voice: &voice,
            transport: &transport,
            meters: None,
        };
        let mut connected = [false; MAX_INPUTS];
        for flag in connected.iter_mut().take(inputs.len()) {
            *flag = true;
        }
        let mut result = Vec::with_capacity(n);
        for start in (0..n).step_by(MAX_BLOCK) {
            let len = MAX_BLOCK.min(n - start);
            let mut block = [[0.0; MAX_BLOCK]; MAX_INPUTS];
            for (port, input) in inputs.iter().enumerate() {
                for (i, slot) in block[port][..len].iter_mut().enumerate() {
                    *slot = input.get(start + i).copied().unwrap_or(0.0);
                }
            }
            let mut out = [0.0; MAX_BLOCK];
            module.process(&ctx, &block, connected, &mut out[..len]);
            result.extend_from_slice(&out[..len]);
        }
        result
    }

    fn ready<M: Module>(mut module: M, params: &[f32]) -> M {
        for (index, &value) in params.iter().enumerate() {
            module.set_param(index, value);
        }
        module.smoothed(&mut |s| s.snap());
        module.prepare(SR);
        module.smoothed(&mut |s| s.prepare(SR));
        module
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn noise_is_bounded_reproducible_and_differs_between_voices() {
        let first = run(&mut ready(Noise::new(0), &[1.0]), &[], 48_000);
        assert!(peak(&first) <= 1.0);
        assert!((rms(&first) - 0.577).abs() < 0.02, "{}", rms(&first));
        let mean = first.iter().sum::<f32>() / first.len() as f32;
        assert!(mean.abs() < 0.02, "{mean}");
        assert_eq!(first, run(&mut ready(Noise::new(0), &[1.0]), &[], 48_000));
        assert_ne!(first, run(&mut ready(Noise::new(1), &[1.0]), &[], 48_000));
        assert_eq!(peak(&run(&mut ready(Noise::new(0), &[0.0]), &[], 512)), 0.0);
    }

    #[test]
    fn distortion_saturates_without_exceeding_its_level() {
        let loud = vec![0.9; 256];
        let quiet = vec![0.01; 256];
        let mut distortion = ready(Distortion::new(), &[20.0, 0.5]);
        let out = run(&mut distortion, &[&loud], 256);
        assert!(out.iter().all(|&x| x > 0.49 && x <= 0.5));
        // Un signal faible est amplifié presque linéairement.
        let out = run(&mut ready(Distortion::new(), &[20.0, 0.5]), &[&quiet], 256);
        assert!((out[255] - 0.01 * 20.0 * 0.5).abs() < 0.002);
    }

    #[test]
    fn mixer_sums_its_inputs_with_their_levels() {
        let (a, b, c, d) = (vec![1.0; 64], vec![0.5; 64], vec![-0.25; 64], vec![2.0; 64]);
        let mut mixer = ready(Mixer::new(), &[1.0, 0.5, 1.0, 0.0]);
        let out = run(&mut mixer, &[&a, &b, &c, &d], 64);
        assert!(out.iter().all(|&x| (x - 1.0).abs() < 1e-6));
        // Le niveau général s'applique à la somme.
        let mut mixer = Mixer::new();
        mixer.set_param(MAX_INPUTS, 1.5);
        let mut mixer = ready(mixer, &[1.0, 0.5, 1.0, 0.0]);
        let out = run(&mut mixer, &[&a, &b, &c, &d], 64);
        assert!(out.iter().all(|&x| (x - 1.5).abs() < 1e-6));
        // La dernière entrée compte comme la première.
        let mut mixer = ready(Mixer::new(), &[]);
        let mut block = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        block[MAX_INPUTS - 1] = [0.75; MAX_BLOCK];
        let mut connected = [false; MAX_INPUTS];
        connected[MAX_INPUTS - 1] = true;
        let ctx = Context {
            sample_rate: SR,
            voice: &Voice::default(),
            transport: &Transport::default(),
            meters: None,
        };
        let mut out = [0.0; MAX_BLOCK];
        mixer.process(&ctx, &block, connected, &mut out);
        assert!(out.iter().all(|&x| (x - 0.75).abs() < 1e-6));
    }

    #[test]
    fn math_combines_two_signals() {
        let (a, b) = (vec![0.5; 64], vec![0.25; 64]);
        let expected = [0.75, 0.25, 0.125, 0.25, 0.5];
        for (op, expected) in expected.into_iter().enumerate() {
            let mut math = ready(Math::new(), &[op as f32, 1.0, 0.0]);
            assert_eq!(
                run(&mut math, &[&a, &b], 64)[63],
                expected,
                "opération {op}"
            );
        }
        // Gain et décalage : inverser et recentrer un signal.
        let mut math = ready(Math::new(), &[0.0, -2.0, 1.0]);
        assert_eq!(run(&mut math, &[&a], 64)[63], 0.0);
    }

    #[test]
    fn delay_repeats_an_impulse_at_the_set_time() {
        let mut impulse = vec![0.0; 48_000];
        impulse[0] = 1.0;
        // 100 ms, répétitions à 50 %, signal retardé seul.
        let mut delay = ready(Delay::new(), &[0.1, 0.5, 1.0]);
        let out = run(&mut delay, &[&impulse], 48_000);
        let at = |seconds: f32| out[(seconds * SR) as usize];
        assert!((at(0.1) - 1.0).abs() < 1e-3, "{}", at(0.1));
        assert!((at(0.2) - 0.5).abs() < 1e-3);
        assert!((at(0.3) - 0.25).abs() < 1e-3);
        assert_eq!(peak(&out[..4_700]), 0.0, "rien avant le premier écho");
        assert!(peak(&out[4_900..9_500]) < 1e-3, "rien entre deux échos");

        // Dosage à zéro : le signal passe inchangé.
        let dry = run(
            &mut ready(Delay::new(), &[0.1, 0.5, 0.0]),
            &[&impulse],
            9_600,
        );
        assert_eq!(dry, impulse[..9_600]);
    }

    #[test]
    fn reverb_leaves_a_decaying_tail() {
        let mut impulse = vec![0.0; 96_000];
        impulse[0] = 1.0;
        let out = run(
            &mut ready(Reverb::new(), &[0.6, 0.4, 1.0]),
            &[&impulse],
            96_000,
        );
        assert!(out.iter().all(|x| x.is_finite()));
        let early = rms(&out[2_400..12_000]);
        let late = rms(&out[72_000..96_000]);
        assert!(early > 1e-3, "{early}");
        assert!(late > 0.0 && late < early / 3.0, "{early} -> {late}");

        // Une pièce plus grande résonne plus longtemps.
        let small = run(
            &mut ready(Reverb::new(), &[0.0, 0.4, 1.0]),
            &[&impulse],
            96_000,
        );
        assert!(rms(&small[72_000..]) < late);
        // Dosage à zéro : le signal passe inchangé.
        let dry = run(
            &mut ready(Reverb::new(), &[0.6, 0.4, 0.0]),
            &[&impulse],
            4_800,
        );
        assert_eq!(dry, impulse[..4_800]);
    }

    fn ramp_sample() -> Arc<SampleData> {
        Arc::new(SampleData {
            samples: (0..1_000).map(|i| i as f32 / 1_000.0).collect(),
            rate: SR,
        })
    }

    #[test]
    fn sampler_plays_once_per_gate() {
        let mut gate = vec![0.0; 4_000];
        gate[100..300].fill(1.0);
        gate[2_000..2_100].fill(1.0);
        let mut sampler = ready(Sampler::new(Some(ramp_sample())), &[1.0, 0.0]);
        let out = run(&mut sampler, &[&[0.0; 4_000], &gate], 4_000);
        assert_eq!(peak(&out[..100]), 0.0, "rien avant le gate");
        assert!(
            (out[600] - 0.5).abs() < 1e-3,
            "l'échantillon suit son cours"
        );
        assert_eq!(peak(&out[1_100..2_000]), 0.0, "il s'arrête à la fin");
        assert!(
            (out[2_250] - 0.25).abs() < 1e-3,
            "le second gate le relance"
        );
    }

    #[test]
    fn sampler_pitch_changes_the_playback_speed() {
        let mut gate = vec![0.0; 2_000];
        gate[0..10].fill(1.0);
        let octave_up = vec![1.0; 2_000];
        let mut sampler = ready(Sampler::new(Some(ramp_sample())), &[1.0, 0.0]);
        let out = run(&mut sampler, &[&octave_up, &gate], 2_000);
        assert!((out[250] - 0.5).abs() < 1e-3, "deux fois plus vite");
        assert_eq!(peak(&out[500..]), 0.0);
    }

    #[test]
    fn sampler_can_loop_and_stays_silent_without_a_file() {
        let mut gate = vec![0.0; 3_000];
        gate[0..10].fill(1.0);
        let mut looping = ready(Sampler::new(Some(ramp_sample())), &[1.0, 1.0]);
        let out = run(&mut looping, &[&[0.0; 3_000], &gate], 3_000);
        assert!((out[2_500] - 0.5).abs() < 1e-3);

        let mut empty = ready(Sampler::new(None), &[1.0, 0.0]);
        assert_eq!(peak(&run(&mut empty, &[&[0.0; 3_000], &gate], 3_000)), 0.0);
    }

    #[test]
    fn effects_keep_their_memory_across_a_graph_swap() {
        let mut impulse = vec![0.0; 9_600];
        impulse[0] = 1.0;
        let mut old = ready(Delay::new(), &[0.1, 0.5, 1.0]);
        run(&mut old, &[&impulse], 2_400);
        let mut new = ready(Delay::new(), &[0.1, 0.5, 1.0]);
        new.adopt(&old);
        let out = run(&mut new, &[], 4_800);
        assert!((out[2_400] - 1.0).abs() < 1e-3, "l'écho en cours continue");
    }
}
