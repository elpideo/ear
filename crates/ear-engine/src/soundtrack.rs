//! Module « Bande son » : joue une partie d'un fichier son, calée sur le
//! morceau. Sans attendre de départ, le son commence avec le morceau et
//! suit la lecture quand elle saute ; s'il attend son départ, il commence
//! au début de la mesure où le départ est donné (voir [`crate::cue`]).

use std::sync::Arc;

use ear_patch::SoundRegion;
use ear_sound::Loaded;

use crate::cue::Cue;
use crate::dsp::{ClockReader, Context, MAX_BLOCK, MAX_INPUTS, Smoothed};
use crate::effects::Module;

/// Écart entre deux positions de lecture au-delà duquel la lecture a sauté,
/// en temps.
const JUMP: f64 = 0.5;

#[derive(Clone, Debug)]
pub(crate) struct Soundtrack {
    sound: Option<Arc<Loaded>>,
    level: Smoothed,
    /// Monte quand le son commence et retombe quand il s'arrête : ni l'un ni
    /// l'autre ne claque.
    active: Smoothed,
    /// Réglages « Début » et « Durée », en secondes, et les fondus.
    offset: f64,
    length: f64,
    fade_in: f64,
    fade_out: f64,
    looped: bool,
    cued: bool,
    /// Ce qui est joué du fichier, d'après ces réglages et sa durée.
    region: SoundRegion,
    pub cue: Cue,
    pub clock: ClockReader,
    /// Instant joué, compté depuis le début du silence qui précède le son,
    /// en secondes.
    cursor: f64,
    sounding: bool,
    /// Position de lecture à l'échantillon précédent ; `None` à l'arrêt.
    previous: Option<f64>,
    /// Place dans le son lancé par un départ, à l'échantillon précédent.
    run: Option<f64>,
}

impl Soundtrack {
    pub fn new() -> Self {
        Self {
            sound: None,
            level: Smoothed::new(1.0),
            active: Smoothed::new(0.0),
            offset: 0.0,
            length: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looped: false,
            cued: false,
            region: SoundRegion::default(),
            cue: Cue::default(),
            clock: ClockReader::default(),
            cursor: 0.0,
            sounding: false,
            previous: None,
            run: None,
        }
    }

    /// Donne son fichier au module.
    pub fn set_sound(&mut self, sound: Option<Arc<Loaded>>) {
        self.sound = sound;
        self.update();
    }

    fn update(&mut self) {
        let file = self.sound.as_ref().map_or(0.0, |s| s.sound.seconds());
        let left = (file - self.offset.max(0.0)).max(0.0);
        let length = match self.length > 0.0 {
            true => self.length.min(left),
            false => left,
        };
        self.region = SoundRegion {
            lead: (-self.offset).max(0.0),
            skip: self.offset.max(0.0),
            length,
            fade_in: self.fade_in.clamp(0.0, length),
            fade_out: self.fade_out.clamp(0.0, length),
            looped: self.looped,
        };
    }

    /// Les deux canaux du fichier à l'instant `at`, en secondes.
    fn frame(&self, at: f64) -> (f32, f32) {
        let Some(sound) = self.sound.as_deref().map(|loaded| &loaded.sound) else {
            return (0.0, 0.0);
        };
        let position = at * f64::from(sound.rate);
        if position < 0.0 {
            return (0.0, 0.0);
        }
        let index = position as usize;
        let fraction = (position - index as f64) as f32;
        let read = |channel: &[f32]| {
            let current = channel.get(index).copied().unwrap_or(0.0);
            let next = channel.get(index + 1).copied().unwrap_or(0.0);
            current + (next - current) * fraction
        };
        (read(&sound.left), read(&sound.right))
    }
}

impl Module for Soundtrack {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.level.set(value),
            1 => self.offset = f64::from(value),
            2 => self.length = f64::from(value),
            3 => self.fade_in = f64::from(value),
            4 => self.fade_out = f64::from(value),
            5 => self.looped = value >= 0.5,
            6 => self.cued = value >= 0.5,
            7 => self.cue.set_live(value >= 0.5),
            _ => {}
        }
        self.update();
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.level);
        f(&mut self.active);
    }

    fn adopt(&mut self, old: &Self) {
        self.level.adopt(&old.level);
        self.active.adopt(&old.active);
        self.cue.adopt(&old.cue);
        self.clock = old.clock.clone();
        self.cursor = old.cursor;
        self.sounding = old.sounding;
        self.previous = old.previous;
        self.run = old.run;
    }

    fn reset(&mut self) {
        self.cue.reset();
        self.cursor = 0.0;
        self.sounding = false;
        self.previous = None;
        self.run = None;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let mut right = [0.0; MAX_BLOCK];
        let len = out.len();
        self.process_stereo(ctx, inputs, connected, out, &mut right[..len]);
    }

    fn process_stereo(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let transport = ctx.transport;
        let playing = transport.playing;
        let beats_per_second = transport.tempo / 60.0;
        let beats_per_sample = beats_per_second / f64::from(ctx.sample_rate);
        let step = 1.0 / f64::from(ctx.sample_rate);
        let total = self.region.total();
        for (i, (left, right)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let beats = match connected[0] {
                true => self.clock.beats(inputs[0][i], playing),
                false => transport.beats + beats_per_sample * i as f64,
            };
            if self.cued {
                // Le départ lance le son au début d'une mesure. Le son
                // compte pour des mesures entières : un départ encore donné
                // après lui le relance au début d'une mesure, jamais au
                // milieu.
                let bar = self.cue.bar();
                let bars = (total * beats_per_second / bar - 1e-9).ceil().max(1.0);
                let at = self.cue.position(beats, playing, bars * bar);
                let restarted = match (at, self.run) {
                    (Some(at), Some(before)) => at < before,
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                if let (Some(at), true) = (at, restarted) {
                    self.cursor = at / beats_per_second;
                }
                if restarted {
                    self.sounding = true;
                } else if at.is_none() {
                    self.sounding = false;
                }
                self.run = at;
            } else if !playing {
                self.sounding = false;
                self.previous = None;
            } else {
                // Le son suit le morceau : il se recale quand la lecture
                // commence ou saute, puis avance de lui-même.
                let followed = self
                    .previous
                    .is_some_and(|p| beats >= p && beats - p < JUMP);
                if !followed {
                    self.cursor = beats / beats_per_second;
                    self.sounding = true;
                }
                self.previous = Some(beats);
            }
            if self.sounding && self.cursor >= total {
                match self.looped && !self.cued && total > 0.0 {
                    true => self.cursor %= total,
                    false => self.sounding = false,
                }
            }
            self.active.set(if self.sounding { 1.0 } else { 0.0 });
            let gain = self.region.gain(self.cursor) * self.level.next() * self.active.next();
            let (l, r) = match gain > 0.0 {
                true => self.frame(self.region.file_time(self.cursor)),
                false => (0.0, 0.0),
            };
            *left = l * gain;
            *right = r * gain;
            self.cursor += step;
        }
    }
}
