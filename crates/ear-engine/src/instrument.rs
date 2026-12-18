//! Modules « Instrument » et « Batterie MIDI » : jouent les sons d'une banque
//! d'échantillons.
//!
//! Chaque voix du module joue une note à la fois, mais laisse les
//! précédentes s'éteindre. Une note met en jeu une ou plusieurs couches
//! ([`Layer`]), une par zone de la banque.

use std::f32::consts::PI;
use std::sync::Arc;

use ear_bank::{Envelope, Instrument, Looping, MAX_LAYERS, Target, Wobble, Zone};

use crate::dsp::{Context, MAX_BLOCK, MAX_INPUTS, REFERENCE_NOTE, Smoothed};
use crate::effects::Module;
use crate::midi::DEFAULT_VELOCITY;

/// Couches jouées ensemble, notes qui s'éteignent comprises.
const LAYERS: usize = 3 * MAX_LAYERS;
/// Enveloppes et modulations sont calculées tous les `STEP` échantillons.
const STEP: usize = 16;
/// Au-delà de cette atténuation, en décibels, une couche est finie.
const SILENCE_DB: f32 = 100.0;
/// Écart de hauteur qui relance la note sans câble sur « Gate », en
/// demi-tons : un vibrato n'y suffit pas.
const NEW_NOTE: f32 = 0.5;
/// Écart de hauteur qui frappe une autre percussion pendant que le gate reste
/// ouvert, en demi-tons : un peu plus d'un demi, pour qu'une hauteur à mi-
/// chemin n'en frappe pas sans cesse.
const NEXT_DRUM: f32 = 0.6;
/// Durée, en secondes, où s'éteint une percussion qu'une autre étouffe.
const CHOKE: f32 = 0.03;
/// Ramène le niveau de la banque à celui des autres sources.
const GAIN: f32 = 1.4;
/// Baisse une batterie, dont plusieurs percussions frappent ensemble et fort,
/// pour qu'un rythme complet ne sature pas.
const DRUMS_GAIN: f32 = 0.38;

/// Enveloppe de volume en cours : son âge, et son état au relâchement.
#[derive(Copy, Clone, Debug, Default)]
struct Progress {
    /// Secondes depuis l'attaque.
    age: f32,
    /// Valeur au relâchement, et secondes écoulées depuis.
    released: Option<(f32, f32)>,
}

impl Progress {
    fn advance(&mut self, seconds: f32) {
        self.age += seconds;
        if let Some((_, since)) = &mut self.released {
            *since += seconds;
        }
    }

    /// Temps passé dans la phase qui suit les durées `before`, rapporté à
    /// sa durée `length`.
    fn through(&self, before: f32, length: f32) -> f32 {
        (self.age - before) / length.max(1e-4)
    }

    /// Atténuation du volume, en décibels : montée droite, déclin et
    /// relâchement exponentiels (`decay` et `release` sont les temps mis à
    /// perdre 100 dB).
    fn decibels(&self, e: &Envelope) -> f32 {
        if let Some((from, since)) = self.released {
            return from + SILENCE_DB * since / e.release.max(1e-3);
        }
        let rise = self.through(e.delay, e.attack);
        if rise < 1.0 {
            return (-20.0 * rise.max(1e-5).log10()).min(SILENCE_DB - 0.1);
        }
        let fall = self.through(e.delay + e.attack + e.hold, e.decay);
        (SILENCE_DB * fall.max(0.0)).min(e.sustain)
    }

    /// Valeur de l'enveloppe de modulation, de 0 à 1, tout en droites.
    fn linear(&self, e: &Envelope) -> f32 {
        if let Some((from, since)) = self.released {
            return (from - since / e.release.max(1e-3)).max(0.0);
        }
        let rise = self.through(e.delay, e.attack);
        if rise < 1.0 {
            return rise.max(0.0);
        }
        let fall = self.through(e.delay + e.attack + e.hold, e.decay);
        (1.0 - fall.max(0.0)).max(e.sustain)
    }
}

/// Triangle de -1 à 1, qui part de zéro après son délai.
fn wobble(w: &Wobble, age: f32) -> f32 {
    let phase = ((age - w.delay).max(0.0) * w.hz + 0.25).fract();
    1.0 - 4.0 * (phase - 0.5).abs()
}

/// Couche d'une note : la lecture d'une zone.
#[derive(Copy, Clone, Debug)]
struct Layer {
    zone: usize,
    /// Note MIDI frappée, qui a choisi la zone.
    key: f32,
    /// Note MIDI jouée : elle suit la hauteur reçue jusqu'au relâchement.
    note: f32,
    position: f64,
    volume: Progress,
    modulation: Progress,
    volume_envelope: Envelope,
    modulation_envelope: Envelope,
    /// Gain à la fin du dernier pas.
    gain: f32,
    attenuation: f32,
    cutoff: f32,
    envelope_to_cutoff: f32,
    /// Groupe de sons qui s'étouffent (voir [`Zone::exclusive`]), en bit.
    group: u16,
    /// La zone filtre le son.
    filtered: bool,
    ic1: f32,
    ic2: f32,
}

impl Layer {
    /// Coupure à partir de laquelle le filtre n'a plus d'effet audible.
    const OPEN: f32 = 13_500.0;

    fn new(index: usize, zone: &Zone, key: f32, note: f32, velocity: f32) -> Self {
        let offset = |target| zone.offset(target, key, velocity);
        let longer = |target| (offset(target) / 1_200.0).exp2();
        let scaled = |mut e: Envelope| {
            e.hold *= ((REFERENCE_NOTE - key) * e.hold_per_key).exp2();
            e.decay *= ((REFERENCE_NOTE - key) * e.decay_per_key).exp2();
            e
        };
        let mut volume_envelope = scaled(zone.volume);
        volume_envelope.attack *= longer(Target::Attack);
        volume_envelope.decay *= longer(Target::Decay);
        volume_envelope.release *= longer(Target::Release);
        let cutoff = zone.cutoff + offset(Target::Cutoff);
        let envelope_to_cutoff = zone.envelope_to_cutoff + offset(Target::EnvelopeToCutoff);
        Self {
            zone: index,
            key,
            note,
            position: f64::from(zone.skip),
            volume: Progress::default(),
            modulation: Progress::default(),
            volume_envelope,
            modulation_envelope: scaled(zone.modulation),
            gain: 0.0,
            attenuation: (zone.attenuation + offset(Target::Attenuation)).max(0.0),
            cutoff,
            envelope_to_cutoff,
            group: group(zone),
            filtered: cutoff < Self::OPEN
                || zone.resonance > 0.0
                || envelope_to_cutoff < 0.0
                || zone.tremolo_to_cutoff != 0.0,
            ic1: 0.0,
            ic2: 0.0,
        }
    }

    fn held(&self) -> bool {
        self.volume.released.is_none()
    }

    /// Atténuation de l'enveloppe, en décibels.
    fn decibels(&self) -> f32 {
        self.volume.decibels(&self.volume_envelope)
    }

    fn release(&mut self, length: f32) {
        if self.held() {
            self.volume.released = Some((self.decibels(), 0.0));
            self.volume_envelope.release *= length;
            let modulation = self.modulation.linear(&self.modulation_envelope);
            self.modulation.released = Some((modulation, 0.0));
        }
    }

    /// Éteint la couche en un instant : une autre percussion l'étouffe.
    fn choke(&mut self) {
        self.volume.released = Some((self.decibels(), 0.0));
        self.volume_envelope.release = CHOKE;
    }

    /// Ajoute la suite du son à `out`, d'au plus [`STEP`] échantillons.
    /// Renvoie faux quand la couche est finie.
    fn render(&mut self, zone: &Zone, data: &[i16], sample_rate: f32, out: &mut [f32]) -> bool {
        let seconds = out.len() as f32 / sample_rate;
        let tremolo = wobble(&zone.tremolo, self.volume.age);
        let vibrato = wobble(&zone.vibrato, self.volume.age);
        let envelope = self.modulation.linear(&self.modulation_envelope);

        let cents = zone.cents_per_key * (self.key - zone.root)
            + 100.0 * (self.note - self.key)
            + zone.tune
            + tremolo * zone.tremolo_to_pitch
            + vibrato * zone.vibrato_to_pitch
            + envelope * zone.envelope_to_pitch;
        let speed = f64::from((cents / 1_200.0).exp2() * zone.rate / sample_rate);

        self.volume.advance(seconds);
        self.modulation.advance(seconds);
        let decibels = self.decibels();
        // Centre : 1 ; un son tout d'un côté ne compte que pour son canal.
        let angle = (zone.pan + 1.0) * PI / 4.0;
        let mono = (angle.cos() + angle.sin()) * std::f32::consts::FRAC_1_SQRT_2;
        let lost = decibels + (self.attenuation + tremolo * zone.tremolo_to_volume) / 10.0;
        let target = GAIN * mono * 10f32.powf(-lost / 20.0);
        let slope = (target - self.gain) / out.len() as f32;

        // Passe-bas à variable d'état, comme celui du module « Filtre ».
        let cutoff =
            self.cutoff + envelope * self.envelope_to_cutoff + tremolo * zone.tremolo_to_cutoff;
        let hz =
            (8.176 * (cutoff.clamp(1_500.0, Self::OPEN) / 1_200.0).exp2()).min(0.45 * sample_rate);
        let g = (PI * hz / sample_rate).tan();
        let k = 10f32.powf(-(zone.resonance - 3.01) / 20.0);
        let makeup = 10f32.powf(-zone.resonance / 40.0);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;

        let looped = match zone.looping {
            Looping::Never => false,
            Looping::Always => true,
            Looping::UntilRelease => self.held(),
        };
        let start = zone.loop_range.0 as usize;
        let end = (zone.loop_range.1 as usize).min(data.len());
        let looped = looped && start < end;
        let length = end.saturating_sub(start);
        let at = |index: usize| {
            let index = if looped && index >= end {
                start + (index - start) % length
            } else {
                index
            };
            data.get(index).map_or(0.0, |&x| f32::from(x) / 32_768.0)
        };
        for out in out.iter_mut() {
            let index = self.position as usize;
            if index >= data.len() {
                return false;
            }
            // Interpolation cubique (Hermite) sur quatre points.
            let t = (self.position - index as f64) as f32;
            let (a, b, c, d) = (
                at(index.saturating_sub(1)),
                at(index),
                at(index + 1),
                at(index + 2),
            );
            let slope_b = 0.5 * (c - a);
            let slope_c = 0.5 * (d - b);
            let square = 3.0 * (c - b) - 2.0 * slope_b - slope_c;
            let cube = 2.0 * (b - c) + slope_b + slope_c;
            let mut x = b + t * (slope_b + t * (square + t * cube));
            if self.filtered {
                let v3 = x - self.ic2;
                let v1 = a1 * self.ic1 + a2 * v3;
                let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
                self.ic1 = 2.0 * v1 - self.ic1;
                self.ic2 = 2.0 * v2 - self.ic2;
                x = v2 * makeup;
            }
            self.gain += slope;
            *out += x * self.gain;
            self.position += speed;
            if looped && self.position >= end as f64 {
                self.position = start as f64 + (self.position - start as f64) % length as f64;
            }
        }
        decibels < SILENCE_DB
    }
}

/// Groupe de sons de la zone, en bit ; 0 si elle n'en étouffe aucun.
fn group(zone: &Zone) -> u16 {
    match zone.exclusive {
        0 => 0,
        rank => 1 << rank.min(15),
    }
}

/// Voix du module « Instrument » ou « Batterie MIDI ».
#[derive(Clone, Debug)]
pub(crate) struct InstrumentVoice {
    /// Batterie : la hauteur choisit la percussion, sans la transposer.
    drums: bool,
    /// Groupes de percussions frappés depuis le dernier
    /// [`InstrumentVoice::take_struck`].
    groups: u16,
    instrument: Option<Arc<Instrument>>,
    level: Smoothed,
    tune: f32,
    release: f32,
    layers: [Option<Layer>; LAYERS],
    gate: bool,
    /// Note MIDI reçue à l'échantillon précédent.
    note: f32,
    /// Sans câble sur « Gate » : note frappée en dernier.
    struck: Option<f32>,
}

impl InstrumentVoice {
    pub fn new(drums: bool) -> Self {
        Self {
            drums,
            groups: 0,
            instrument: None,
            level: Smoothed::new(1.0),
            tune: 0.0,
            release: 1.0,
            layers: [None; LAYERS],
            gate: false,
            note: REFERENCE_NOTE,
            struck: None,
        }
    }

    pub fn set_instrument(&mut self, instrument: Arc<Instrument>) {
        self.instrument = Some(instrument);
    }

    /// Groupes de percussions que cette voix vient de frapper.
    pub fn take_struck(&mut self) -> u16 {
        std::mem::take(&mut self.groups)
    }

    /// Étouffe les percussions de ces groupes.
    pub fn choke(&mut self, groups: u16) {
        for layer in self.layers.iter_mut().flatten() {
            if layer.group & groups != 0 {
                layer.choke();
            }
        }
    }

    fn release(&mut self) {
        for layer in self.layers.iter_mut().flatten() {
            layer.release(self.release);
        }
    }

    /// Frappe la note `note`, pendant que les précédentes s'éteignent.
    fn strike(&mut self, note: f32, velocity: f32) {
        self.release();
        let Some(instrument) = self.instrument.as_deref() else {
            return;
        };
        let key = note.round().clamp(0.0, 127.0);
        // L'accord d'une batterie transpose ses sons, sans changer lequel.
        let note = if self.drums { key + self.tune } else { note };
        let velocity = (velocity * 127.0).clamp(0.0, 127.0);
        // Une note de vélocité nulle est un silence, comme en MIDI.
        if velocity < 0.5 {
            return;
        }
        let drums = self.drums;
        // Une note sans percussion se tait, au lieu d'en jouer une voisine.
        let zones = instrument
            .struck(key as u8, velocity.round() as u8)
            .filter(|&z| !drums || instrument.zones()[z].covers(key as u8));
        if drums {
            let groups = zones
                .clone()
                .fold(0, |all, z| all | group(&instrument.zones()[z]));
            self.groups |= groups;
            for layer in self.layers.iter_mut().flatten() {
                if layer.group & groups != 0 {
                    layer.choke();
                }
            }
        }
        for index in zones {
            let layer = Layer::new(index, &instrument.zones()[index], key, note, velocity);
            // Une place libre, ou celle de la couche la plus faible.
            let quietness = |slot: &Option<Layer>| match slot {
                None => f32::INFINITY,
                Some(layer) if layer.held() => f32::NEG_INFINITY,
                Some(layer) => layer.decibels(),
            };
            let slot = self
                .layers
                .iter_mut()
                .max_by(|a, b| quietness(a).total_cmp(&quietness(b)));
            if let Some(slot) = slot {
                *slot = Some(layer);
            }
        }
    }

    /// Ajoute la suite des couches à `out`.
    fn render(&mut self, sample_rate: f32, out: &mut [f32]) {
        let Some(instrument) = self.instrument.as_deref() else {
            return;
        };
        for slot in &mut self.layers {
            let Some(layer) = slot else { continue };
            let zone = &instrument.zones()[layer.zone];
            let Some(data) = instrument.sample(zone.sample) else {
                // Son pas encore prêt : la note l'attend tant qu'on la tient.
                if !layer.held() {
                    *slot = None;
                }
                continue;
            };
            if layer.held() && !self.drums {
                layer.note = self.note;
            }
            for out in out.chunks_mut(STEP) {
                if !layer.render(zone, data, sample_rate, out) {
                    *slot = None;
                    break;
                }
            }
        }
    }
}

impl Module for InstrumentVoice {
    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            1 => self.level.set(value),
            2 => self.tune = value,
            3 => self.release = value.max(0.01),
            // L'instrument arrive par `set_instrument`.
            _ => {}
        }
    }

    fn smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        f(&mut self.level);
    }

    fn adopt(&mut self, old: &Self) {
        self.level.adopt(&old.level);
        self.note = old.note;
        let same = match (&self.instrument, &old.instrument) {
            (Some(new), Some(old)) => Arc::ptr_eq(new, old),
            _ => false,
        };
        // Un autre instrument : ses zones sont autres. La note encore tenue
        // est frappée de nouveau.
        if same {
            self.layers = old.layers;
        }
        // Une batterie, elle, attend le coup suivant.
        if same || self.drums {
            self.gate = old.gate;
            self.struck = old.struck;
        }
    }

    fn reset(&mut self) {
        self.layers = [None; LAYERS];
        self.gate = false;
        self.struck = None;
    }

    fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        out: &mut [f32],
    ) {
        let [pitches, gates, velocities, ..] = inputs;
        out.fill(0.0);
        if !connected[1] && std::mem::take(&mut self.gate) {
            // Le câble du gate n'est plus là, ou sa source vient d'être
            // coupée : personne ne relâchera la note tenue.
            self.release();
        }
        let mut done = 0;
        for i in 0..out.len() {
            let tune = if self.drums { 0.0 } else { self.tune };
            let note = REFERENCE_NOTE + 12.0 * pitches[i].clamp(-8.0, 8.0) + tune;
            let strike = if connected[1] {
                let gate = gates[i] > 0.5;
                let (rise, fall) = (gate && !self.gate, !gate && self.gate);
                self.gate = gate;
                if fall {
                    // La hauteur suivante est celle d'une autre note.
                    self.render(ctx.sample_rate, &mut out[done..i]);
                    done = i;
                    self.release();
                }
                let moved = |struck: f32| (note - struck).abs() >= NEXT_DRUM;
                rise || self.drums && gate && self.struck.is_some_and(moved)
            } else {
                connected[0]
                    && self
                        .struck
                        .is_none_or(|struck| (note - struck).abs() >= NEW_NOTE)
            };
            if strike {
                self.render(ctx.sample_rate, &mut out[done..i]);
                done = i;
                let velocity = if connected[2] {
                    velocities[i]
                } else {
                    DEFAULT_VELOCITY
                };
                self.strike(note, velocity);
                self.struck = Some(note);
            }
            self.note = note;
            // La hauteur avance par pas, pour que les glissandos soient lisses.
            if i + 1 - done == STEP {
                self.render(ctx.sample_rate, &mut out[done..=i]);
                done = i + 1;
            }
        }
        self.render(ctx.sample_rate, &mut out[done..]);
        let balance = self.instrument.as_deref().map_or(1.0, Instrument::gain);
        let gain = balance * if self.drums { DRUMS_GAIN } else { 1.0 };
        for out in out.iter_mut() {
            *out *= gain * self.level.next();
        }
    }
}
