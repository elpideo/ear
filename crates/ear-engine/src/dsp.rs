//! Traitement du signal de chaque module.
//!
//! Tout l'état est explicite et de taille fixe : rien ici n'alloue, et l'état
//! d'un module peut être repris par son successeur lors d'un remplacement du
//! graphe à chaud.

use std::f32::consts::{PI, TAU};

use ear_patch::ModuleKind;

/// Taille maximale d'un bloc traité d'un seul tenant.
pub const MAX_BLOCK: usize = 64;
/// Nombre maximal d'entrées d'un module.
pub(crate) const MAX_INPUTS: usize = 2;

/// Voix unique du prototype, pilotée par le MIDI.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Voice {
    /// Note MIDI jouée (ou dernière note jouée).
    pub note: f32,
    /// Vrai tant qu'une touche est enfoncée.
    pub gate: bool,
    /// Compteur incrémenté à chaque nouvelle attaque.
    pub trigger: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: 60.0,
            gate: false,
            trigger: 0,
        }
    }
}

pub(crate) struct Context<'a> {
    pub sample_rate: f32,
    pub voice: &'a Voice,
}

/// Paramètre lissé, pour éviter les sauts audibles quand on tourne un
/// potentiomètre.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Smoothed {
    current: f32,
    target: f32,
    coeff: f32,
}

impl Smoothed {
    const TIME: f32 = 0.005;

    fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            coeff: 1.0,
        }
    }

    fn set(&mut self, value: f32) {
        self.target = value;
    }

    fn prepare(&mut self, sample_rate: f32) {
        self.coeff = 1.0 - (-1.0 / (Self::TIME * sample_rate)).exp();
    }

    /// Reprend la valeur courante d'un prédécesseur, en gardant sa propre cible.
    fn adopt(&mut self, old: &Smoothed) {
        self.current = old.current;
    }

    fn snap(&mut self) {
        self.current = self.target;
    }

    #[inline]
    fn next(&mut self) -> f32 {
        self.current += self.coeff * (self.target - self.current);
        self.current
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Waveform {
    Sine,
    Saw,
    Square,
    Triangle,
}

impl Waveform {
    fn from_param(value: f32) -> Self {
        match value.round() as i32 {
            0 => Waveform::Sine,
            1 => Waveform::Saw,
            2 => Waveform::Square,
            _ => Waveform::Triangle,
        }
    }
}

/// Correction PolyBLEP d'une discontinuité en `phase == 0`.
#[inline]
fn poly_blep(phase: f32, dt: f32) -> f32 {
    if phase < dt {
        let t = phase / dt;
        2.0 * t - t * t - 1.0
    } else if phase > 1.0 - dt {
        let t = (phase - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

#[inline]
fn midi_to_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

#[derive(Clone, Debug)]
pub(crate) struct Oscillator {
    waveform: Waveform,
    tune: f32,
    fine: f32,
    detune: Smoothed,
    phase: f32,
}

impl Oscillator {
    fn update_detune(&mut self) {
        self.detune.set(self.tune + self.fine / 100.0);
    }

    fn process(&mut self, ctx: &Context, pitch: &[f32], out: &mut [f32]) {
        let max_hz = ctx.sample_rate * 0.45;
        for (out, &pitch) in out.iter_mut().zip(pitch) {
            let note = ctx.voice.note + self.detune.next() + 12.0 * pitch;
            let dt = midi_to_hz(note).clamp(0.0, max_hz) / ctx.sample_rate;
            let phase = self.phase;
            *out = match self.waveform {
                Waveform::Sine => (TAU * phase).sin(),
                Waveform::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
                Waveform::Square => {
                    let naive = if phase < 0.5 { 1.0 } else { -1.0 };
                    naive + poly_blep(phase, dt) - poly_blep((phase + 0.5).fract(), dt)
                }
                Waveform::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            };
            self.phase = (phase + dt).fract();
        }
    }
}

/// Filtre passe-bas à variable d'état (forme trapézoïdale).
#[derive(Clone, Debug)]
pub(crate) struct Filter {
    cutoff: Smoothed,
    resonance: Smoothed,
    mod_amount: f32,
    ic1: f32,
    ic2: f32,
}

impl Filter {
    fn process(
        &mut self,
        ctx: &Context,
        input: &[f32],
        modulation: Option<&[f32]>,
        out: &mut [f32],
    ) {
        let max_hz = (ctx.sample_rate * 0.45).min(20_000.0);
        for (i, (out, &x)) in out.iter_mut().zip(input).enumerate() {
            let mut cutoff = self.cutoff.next();
            if let Some(modulation) = modulation {
                cutoff *= (self.mod_amount * modulation[i]).clamp(-10.0, 10.0).exp2();
            }
            let g = (PI * cutoff.clamp(20.0, max_hz) / ctx.sample_rate).tan();
            let k = 2.0 - 1.96 * self.resonance.next();
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;
            let v3 = x - self.ic2;
            let v1 = a1 * self.ic1 + a2 * v3;
            let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
            self.ic1 = 2.0 * v1 - self.ic1;
            self.ic2 = 2.0 * v2 - self.ic2;
            *out = v2;
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    /// Déclin puis maintien : le niveau tend vers le niveau de maintien.
    Hold,
    Release,
}

/// Enveloppe ADSR déclenchée par les notes MIDI.
#[derive(Clone, Debug)]
pub(crate) struct Envelope {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    stage: Stage,
    level: f32,
    /// Dernière attaque prise en compte ; `None` avant le premier bloc.
    seen_trigger: Option<u32>,
}

impl Envelope {
    /// Niveau en dessous duquel la relâche est considérée terminée.
    const SILENCE: f32 = 1e-4;

    /// Coefficient par échantillon d'une décroissance exponentielle qui
    /// atteint 1 % de son écart initial en `time` secondes.
    fn decay_coeff(time: f32, sample_rate: f32) -> f32 {
        (-4.6 / (time * sample_rate)).exp()
    }

    fn process(&mut self, ctx: &Context, out: &mut [f32]) {
        let voice = ctx.voice;
        if self.seen_trigger != Some(voice.trigger) {
            // Une enveloppe ajoutée pendant qu'une note est tenue démarre aussi.
            if voice.gate {
                self.stage = Stage::Attack;
            }
            self.seen_trigger = Some(voice.trigger);
        }
        if !voice.gate && matches!(self.stage, Stage::Attack | Stage::Hold) {
            self.stage = Stage::Release;
        }
        let attack_step = 1.0 / (self.attack * ctx.sample_rate);
        let decay = Self::decay_coeff(self.decay, ctx.sample_rate);
        let release = Self::decay_coeff(self.release, ctx.sample_rate);
        for out in out.iter_mut() {
            match self.stage {
                Stage::Idle => {}
                Stage::Attack => {
                    self.level += attack_step;
                    if self.level >= 1.0 {
                        self.level = 1.0;
                        self.stage = Stage::Hold;
                    }
                }
                Stage::Hold => {
                    self.level = self.sustain + (self.level - self.sustain) * decay;
                }
                Stage::Release => {
                    self.level *= release;
                    if self.level < Self::SILENCE {
                        self.level = 0.0;
                        self.stage = Stage::Idle;
                    }
                }
            }
            *out = self.level;
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Lfo {
    waveform: Waveform,
    rate: f32,
    depth: Smoothed,
    phase: f32,
}

impl Lfo {
    fn process(&mut self, ctx: &Context, out: &mut [f32]) {
        let dt = self.rate / ctx.sample_rate;
        for out in out.iter_mut() {
            let phase = self.phase;
            let value = match self.waveform {
                Waveform::Sine => (TAU * phase).sin(),
                Waveform::Saw => 2.0 * phase - 1.0,
                Waveform::Square => {
                    if phase < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                Waveform::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            };
            *out = value * self.depth.next();
            self.phase = (phase + dt).fract();
        }
    }
}

/// Traitement d'un nœud du graphe compilé.
#[derive(Clone, Debug)]
pub(crate) enum Processor {
    Oscillator(Oscillator),
    Filter(Filter),
    Envelope(Envelope),
    Lfo(Lfo),
    /// Amplificateur : `gain` lissé, multiplié par l'entrée de niveau.
    Vca(Smoothed),
    /// Sortie : volume lissé.
    Output(Smoothed),
}

impl Processor {
    /// Crée le traitement d'un module ; `params` suit l'ordre de
    /// [`ModuleKind::params`].
    pub fn new(kind: ModuleKind, params: impl Iterator<Item = f32>) -> Self {
        let mut processor = match kind {
            ModuleKind::Oscillator => Processor::Oscillator(Oscillator {
                waveform: Waveform::Saw,
                tune: 0.0,
                fine: 0.0,
                detune: Smoothed::new(0.0),
                phase: 0.0,
            }),
            ModuleKind::Filter => Processor::Filter(Filter {
                cutoff: Smoothed::new(2_000.0),
                resonance: Smoothed::new(0.0),
                mod_amount: 0.0,
                ic1: 0.0,
                ic2: 0.0,
            }),
            ModuleKind::Envelope => Processor::Envelope(Envelope {
                attack: 0.01,
                decay: 0.2,
                sustain: 0.7,
                release: 0.3,
                stage: Stage::Idle,
                level: 0.0,
                seen_trigger: None,
            }),
            ModuleKind::Lfo => Processor::Lfo(Lfo {
                waveform: Waveform::Sine,
                rate: 2.0,
                depth: Smoothed::new(1.0),
                phase: 0.0,
            }),
            ModuleKind::Vca => Processor::Vca(Smoothed::new(1.0)),
            ModuleKind::Output => Processor::Output(Smoothed::new(0.5)),
        };
        for (index, value) in params.enumerate() {
            processor.set_param(index, value);
        }
        processor.snap();
        processor
    }

    /// Règle un paramètre, désigné par son rang dans [`ModuleKind::params`].
    pub fn set_param(&mut self, index: usize, value: f32) {
        match (self, index) {
            (Processor::Oscillator(o), 0) => o.waveform = Waveform::from_param(value),
            (Processor::Oscillator(o), 1) => {
                o.tune = value;
                o.update_detune();
            }
            (Processor::Oscillator(o), 2) => {
                o.fine = value;
                o.update_detune();
            }
            (Processor::Filter(f), 0) => f.cutoff.set(value),
            (Processor::Filter(f), 1) => f.resonance.set(value),
            (Processor::Filter(f), 2) => f.mod_amount = value,
            (Processor::Envelope(e), 0) => e.attack = value.max(1e-4),
            (Processor::Envelope(e), 1) => e.decay = value.max(1e-4),
            (Processor::Envelope(e), 2) => e.sustain = value,
            (Processor::Envelope(e), 3) => e.release = value.max(1e-4),
            (Processor::Lfo(l), 0) => l.waveform = Waveform::from_param(value),
            (Processor::Lfo(l), 1) => l.rate = value,
            (Processor::Lfo(l), 2) => l.depth.set(value),
            (Processor::Vca(gain), 0) => gain.set(value),
            (Processor::Output(volume), 0) => volume.set(value),
            _ => {}
        }
    }

    fn smoothed(&mut self) -> [Option<&mut Smoothed>; 2] {
        match self {
            Processor::Oscillator(o) => [Some(&mut o.detune), None],
            Processor::Filter(f) => [Some(&mut f.cutoff), Some(&mut f.resonance)],
            Processor::Envelope(_) => [None, None],
            Processor::Lfo(l) => [Some(&mut l.depth), None],
            Processor::Vca(s) | Processor::Output(s) => [Some(s), None],
        }
    }

    fn snap(&mut self) {
        self.smoothed()
            .into_iter()
            .flatten()
            .for_each(Smoothed::snap);
    }

    /// Adapte les lissages à la fréquence d'échantillonnage.
    pub fn prepare(&mut self, sample_rate: f32) {
        for smoothed in self.smoothed().into_iter().flatten() {
            smoothed.prepare(sample_rate);
        }
    }

    /// Reprend l'état (phase, mémoire du filtre, niveau d'enveloppe…) du
    /// traitement qui occupait ce nœud dans l'ancien graphe, pour que le son
    /// continue sans rupture. Les réglages restent ceux du nouveau graphe.
    pub fn adopt(&mut self, old: &Processor) {
        match (self, old) {
            (Processor::Oscillator(new), Processor::Oscillator(old)) => {
                new.phase = old.phase;
                new.detune.adopt(&old.detune);
            }
            (Processor::Filter(new), Processor::Filter(old)) => {
                new.ic1 = old.ic1;
                new.ic2 = old.ic2;
                new.cutoff.adopt(&old.cutoff);
                new.resonance.adopt(&old.resonance);
            }
            (Processor::Envelope(new), Processor::Envelope(old)) => {
                new.stage = old.stage;
                new.level = old.level;
                new.seen_trigger = old.seen_trigger;
            }
            (Processor::Lfo(new), Processor::Lfo(old)) => {
                new.phase = old.phase;
                new.depth.adopt(&old.depth);
            }
            (Processor::Vca(new), Processor::Vca(old))
            | (Processor::Output(new), Processor::Output(old)) => new.adopt(old),
            _ => {}
        }
    }

    /// Remet l'état à zéro, sans toucher aux réglages.
    pub fn reset(&mut self) {
        match self {
            Processor::Oscillator(o) => o.phase = 0.0,
            Processor::Filter(f) => {
                f.ic1 = 0.0;
                f.ic2 = 0.0;
            }
            Processor::Envelope(e) => {
                e.stage = Stage::Idle;
                e.level = 0.0;
                e.seen_trigger = None;
            }
            Processor::Lfo(l) => l.phase = 0.0,
            Processor::Vca(_) | Processor::Output(_) => {}
        }
        self.snap();
    }

    /// Calcule un bloc. `inputs[i]` est la somme des câbles arrivant sur
    /// l'entrée `i`, et `connected[i]` dit si au moins un câble y arrive.
    pub fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        match self {
            Processor::Oscillator(o) => o.process(ctx, &inputs[0], out),
            Processor::Filter(f) => {
                let modulation = connected[1].then_some(&inputs[1][..]);
                f.process(ctx, &inputs[0], modulation, out);
            }
            Processor::Envelope(e) => e.process(ctx, out),
            Processor::Lfo(l) => l.process(ctx, out),
            Processor::Vca(gain) => {
                for (i, out) in out.iter_mut().enumerate() {
                    let level = if connected[1] { inputs[1][i] } else { 1.0 };
                    *out = inputs[0][i] * gain.next() * level;
                }
            }
            Processor::Output(volume) => {
                for (out, &x) in out.iter_mut().zip(&inputs[0]) {
                    *out = x * volume.next();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn run(
        processor: &mut Processor,
        voice: &Voice,
        input: f32,
        modulation: Option<f32>,
        n: usize,
    ) -> Vec<f32> {
        let ctx = Context {
            sample_rate: SR,
            voice,
        };
        let mut inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        inputs[0] = [input; MAX_BLOCK];
        inputs[1] = [modulation.unwrap_or(0.0); MAX_BLOCK];
        let connected = [true, modulation.is_some()];
        let mut result = Vec::new();
        while result.len() < n {
            let mut out = [0.0; MAX_BLOCK];
            processor.process(&ctx, &inputs, connected, &mut out);
            result.extend_from_slice(&out);
        }
        result.truncate(n);
        result
    }

    fn make(kind: ModuleKind, overrides: &[(&str, f32)]) -> Processor {
        let params = kind.params().iter().map(|p| {
            overrides
                .iter()
                .find(|(id, _)| *id == p.id)
                .map_or(p.default, |&(_, v)| v)
        });
        let mut processor = Processor::new(kind, params);
        processor.prepare(SR);
        processor
    }

    fn held(note: f32) -> Voice {
        Voice {
            note,
            gate: true,
            trigger: 1,
        }
    }

    fn rising_crossings(signal: &[f32]) -> usize {
        signal
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count()
    }

    #[test]
    fn oscillator_plays_the_midi_note_for_every_waveform() {
        for waveform in 0..4 {
            let mut osc = make(ModuleKind::Oscillator, &[("waveform", waveform as f32)]);
            let out = run(&mut osc, &held(69.0), 0.0, None, SR as usize);
            let crossings = rising_crossings(&out) as i32;
            assert!(
                (crossings - 440).abs() <= 1,
                "forme {waveform}: {crossings}"
            );
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                (0.9..=1.3).contains(&peak),
                "forme {waveform}: crête {peak}"
            );
        }
    }

    #[test]
    fn oscillator_tune_and_pitch_input_shift_by_octaves() {
        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0), ("tune", 12.0)]);
        let out = run(&mut osc, &held(69.0), 0.0, None, SR as usize);
        assert!((rising_crossings(&out) as i32 - 880).abs() <= 1);

        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0)]);
        let out = run(&mut osc, &held(69.0), -1.0, None, SR as usize);
        assert!((rising_crossings(&out) as i32 - 220).abs() <= 1);
    }

    fn rms(signal: &[f32]) -> f32 {
        (signal.iter().map(|x| x * x).sum::<f32>() / signal.len() as f32).sqrt()
    }

    fn filtered_level(osc_note: f32, filter: &mut Processor, modulation: Option<f32>) -> f32 {
        let voice = held(osc_note);
        let ctx = Context {
            sample_rate: SR,
            voice: &voice,
        };
        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0)]);
        let mut all = Vec::new();
        for _ in 0..200 {
            let mut inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
            let mut tone = [0.0; MAX_BLOCK];
            osc.process(&ctx, &inputs, [false; 2], &mut tone);
            inputs[0] = tone;
            inputs[1] = [modulation.unwrap_or(0.0); MAX_BLOCK];
            let mut out = [0.0; MAX_BLOCK];
            filter.process(&ctx, &inputs, [true, modulation.is_some()], &mut out);
            all.extend_from_slice(&out);
        }
        rms(&all[all.len() / 2..])
    }

    #[test]
    fn filter_passes_lows_and_cuts_highs() {
        let params = [("cutoff", 1_000.0), ("resonance", 0.0)];
        // La 2 (110 Hz) passe, la 8 (7 040 Hz) est fortement atténué.
        let low = filtered_level(45.0, &mut make(ModuleKind::Filter, &params), None);
        let high = filtered_level(117.0, &mut make(ModuleKind::Filter, &params), None);
        assert!(low > 0.6, "{low}");
        assert!(high < 0.03, "{high}");
    }

    #[test]
    fn filter_cutoff_input_opens_the_filter() {
        let params = [("cutoff", 500.0), ("resonance", 0.0), ("mod_amount", 5.0)];
        let closed = filtered_level(105.0, &mut make(ModuleKind::Filter, &params), Some(0.0));
        let open = filtered_level(105.0, &mut make(ModuleKind::Filter, &params), Some(1.0));
        assert!(open > 10.0 * closed, "{closed} -> {open}");
    }

    #[test]
    fn envelope_follows_attack_decay_sustain_release() {
        let params = [
            ("attack", 0.01),
            ("decay", 0.05),
            ("sustain", 0.5),
            ("release", 0.1),
        ];
        let mut env = make(ModuleKind::Envelope, &params);
        let silent = Voice::default();
        assert!(
            run(&mut env, &silent, 0.0, None, 256)
                .iter()
                .all(|&x| x == 0.0)
        );

        let on = held(60.0);
        let rise = run(&mut env, &on, 0.0, None, (0.01 * SR) as usize + 64);
        assert!(rise.windows(2).take(400).all(|w| w[1] > w[0]));
        assert!(rise.contains(&1.0));
        let sustained = run(&mut env, &on, 0.0, None, (0.2 * SR) as usize);
        assert!((sustained.last().unwrap() - 0.5).abs() < 1e-3);

        let off = Voice { gate: false, ..on };
        let tail = run(&mut env, &off, 0.0, None, (0.3 * SR) as usize);
        assert!(tail.windows(2).all(|w| w[1] <= w[0]));
        assert!(tail[(0.1 * SR) as usize] < 0.01);
        assert_eq!(*tail.last().unwrap(), 0.0);
    }

    #[test]
    fn envelope_retriggers_from_its_current_level() {
        let mut env = make(ModuleKind::Envelope, &[("attack", 0.1), ("sustain", 0.5)]);
        let first = held(60.0);
        // Un nombre entier de blocs, pour connaître le niveau exact atteint.
        let settled = *run(&mut env, &first, 0.0, None, 64 * 1_000).last().unwrap();
        assert!((settled - 0.5).abs() < 1e-3);
        let second = Voice {
            trigger: 2,
            ..first
        };
        let after = run(&mut env, &second, 0.0, None, 64);
        assert!(after[0] > settled && after[0] - settled < 0.001);
        assert!(after.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn lfo_oscillates_within_its_depth() {
        let mut lfo = make(ModuleKind::Lfo, &[("rate", 10.0), ("depth", 0.5)]);
        let out = run(&mut lfo, &Voice::default(), 0.0, None, SR as usize);
        assert_eq!(rising_crossings(&out[1..]), 9);
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.5).abs() < 1e-3, "{peak}");
    }

    #[test]
    fn vca_scales_by_gain_and_level_input() {
        let mut vca = make(ModuleKind::Vca, &[("gain", 0.5)]);
        let voice = Voice::default();
        assert_eq!(run(&mut vca, &voice, 0.8, None, 8)[7], 0.4);
        assert_eq!(run(&mut vca, &voice, 0.8, Some(0.5), 8)[7], 0.2);
        assert_eq!(run(&mut vca, &voice, 0.8, Some(0.0), 8)[7], 0.0);
    }

    #[test]
    fn parameter_changes_are_smoothed() {
        let mut out = make(ModuleKind::Output, &[("volume", 0.0)]);
        let voice = Voice::default();
        out.set_param(0, 1.0);
        let ramp = run(&mut out, &voice, 1.0, None, 4_800);
        assert!(ramp[0] < 0.01);
        assert!(ramp.windows(2).all(|w| w[1] >= w[0]));
        assert!(*ramp.last().unwrap() > 0.999);
    }
}
