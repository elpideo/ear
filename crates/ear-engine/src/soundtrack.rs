//! Module « Bande son » : joue une partie d'un fichier son, calée sur le
//! morceau. Le micro et l'enregistreur rejouent de la même façon ce qu'ils
//! ont enregistré (voir [`Role`]). Sans attendre de départ, le son commence avec le morceau et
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

/// Durée d'un grain de l'étirement, en secondes : deux grains se
/// recouvrent toujours, l'un s'efface pendant que l'autre monte.
const GRAIN: f64 = 0.02;
/// Plus grand écart cherché de part et d'autre de l'endroit où un grain
/// devrait commencer, en secondes : assez pour une période des voix graves.
const REACH: f64 = 0.01;
/// Pas de la première recherche, et un échantillon sur combien est comparé.
const COARSE: i64 = 4;

/// Lecture à une autre vitesse sans changer la hauteur : le son est coupé
/// en grains joués tels quels, pris plus ou moins loin les uns des autres
/// dans le fichier, et chacun commence là où il prolonge le mieux le
/// précédent.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    /// Instant du fichier où commencent le grain qui s'efface et celui qui
    /// monte.
    fading: f64,
    rising: f64,
    /// Temps écoulé depuis le début du grain qui monte.
    phase: f64,
    /// Rien n'est en cours : le prochain grain part de l'instant demandé.
    fresh: bool,
}

impl Stretch {
    const fn new() -> Self {
        Self {
            fading: 0.0,
            rising: 0.0,
            phase: 0.0,
            fresh: true,
        }
    }
}

/// Début de grain, près de `wanted`, qui prolonge le mieux ce que le
/// fichier joue à partir de `follows` ; les deux en secondes.
fn aligned(sound: &ear_sound::Sound, follows: f64, wanted: f64) -> f64 {
    let rate = f64::from(sound.rate);
    let grain = (GRAIN * rate) as i64;
    let reach = (REACH * rate) as i64;
    let (target, nominal) = (
        (follows * rate).round() as i64,
        (wanted * rate).round() as i64,
    );
    let frames = sound.left.len() as i64;
    let mono = |index: i64| match index >= 0 && index < frames {
        true => sound.left[index as usize] + sound.right[index as usize],
        false => 0.0,
    };
    // Ressemblance du grain qui commencerait en `start`, un échantillon
    // sur `every` : la corrélation, rapportée à sa propre force.
    let likeness = |start: i64, every: i64| {
        let (mut dot, mut energy) = (0.0f32, 1e-9f32);
        let mut i = 0;
        while i < grain {
            let (a, b) = (mono(target + i), mono(start + i));
            dot += a * b;
            energy += b * b;
            i += every;
        }
        dot / energy.sqrt()
    };
    let mut best = (likeness(nominal, COARSE), nominal);
    let mut shift = -reach;
    while shift <= reach {
        let score = likeness(nominal + shift, COARSE);
        if score > best.0 {
            best = (score, nominal + shift);
        }
        shift += COARSE;
    }
    let coarse = best.1;
    best.0 = likeness(coarse, 2);
    for shift in 1 - COARSE..COARSE {
        let score = likeness(coarse + shift, 2);
        if score > best.0 {
            best = (score, coarse + shift);
        }
    }
    best.1 as f64 / rate
}

/// Ce que fait le module en plus de jouer son fichier.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// « Bande son » : rien d'autre.
    File,
    /// « Micro » : sans fichier, il laisse passer l'entrée audio, que le
    /// graphe met sur sa deuxième entrée ; il la donne aussi à enregistrer,
    /// dans la case `slot` de la banque de mesures.
    Microphone { slot: Option<usize> },
    /// « Enregistreur » : il donne à enregistrer ce qui arrive sur ses deux
    /// premières entrées.
    Recorder { slot: Option<usize> },
}

impl Role {
    /// Rang de l'entrée « Horloge ».
    fn clock(self) -> usize {
        match self {
            Role::File | Role::Microphone { .. } => 0,
            Role::Recorder { .. } => 2,
        }
    }
}

/// Entrée où le graphe met le son de l'entrée audio d'un micro.
pub(crate) const LIVE_INPUT: usize = 1;

#[derive(Clone, Debug)]
pub(crate) struct Soundtrack {
    role: Role,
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
    speed: f64,
    stretch: Stretch,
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
    pub fn new(role: Role) -> Self {
        Self {
            role,
            sound: None,
            level: Smoothed::new(1.0),
            active: Smoothed::new(0.0),
            offset: 0.0,
            length: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looped: false,
            cued: false,
            speed: 1.0,
            stretch: Stretch::new(),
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
            speed: self.speed,
        };
    }

    /// Les deux canaux à l'instant joué `self.cursor`, à une autre vitesse
    /// que celle du fichier ; `step` : le temps d'un échantillon.
    fn stretched(&mut self, step: f64) -> (f32, f32) {
        let wanted = self.region.file_time(self.cursor);
        let mut stretch = self.stretch;
        if stretch.fresh {
            // Le premier grain prolonge le fichier lui-même : le son
            // commence net.
            stretch = Stretch {
                fading: wanted - GRAIN,
                rising: wanted,
                phase: 0.0,
                fresh: false,
            };
        } else if stretch.phase >= GRAIN {
            let follows = stretch.rising + GRAIN;
            stretch.fading = stretch.rising;
            stretch.phase -= GRAIN;
            stretch.rising = match self.sound.as_deref() {
                Some(loaded) => aligned(&loaded.sound, follows, wanted),
                None => wanted,
            };
        }
        let rise = (0.5 - 0.5 * (std::f64::consts::PI * stretch.phase / GRAIN).cos()) as f32;
        let (fl, fr) = self.frame(stretch.fading + GRAIN + stretch.phase);
        let (rl, rr) = self.frame(stretch.rising + stretch.phase);
        stretch.phase += step;
        self.stretch = stretch;
        (fl + (rl - fl) * rise, fr + (rr - fr) * rise)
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
            8 => {
                // La vitesse change en cours de route : le son continue de
                // là où il en est dans le fichier.
                let speed = ear_patch::Node::sound_speed(Some(value));
                let lead = self.region.lead;
                if speed != self.speed && self.cursor > lead {
                    self.cursor = lead + (self.cursor - lead) * self.speed / speed;
                }
                self.speed = speed;
            }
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
        self.stretch = old.stretch;
    }

    fn reset(&mut self) {
        self.cue.reset();
        self.cursor = 0.0;
        self.sounding = false;
        self.previous = None;
        self.run = None;
        self.stretch = Stretch::new();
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
        // Le micro n'a qu'une sortie : les deux côtés de sa prise s'y mêlent.
        if matches!(self.role, Role::Microphone { .. }) {
            for (out, right) in out.iter_mut().zip(&right) {
                *out = (*out + right) / 2.0;
            }
        }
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
        let len = left.len();
        let clock = self.role.clock();
        if let (Role::Recorder { slot: Some(slot) }, Some(meters)) = (self.role, ctx.meters) {
            // Sans câble à droite, la gauche est enregistrée des deux côtés,
            // comme pour la sortie générale.
            let side = if connected[1] { &inputs[1] } else { &inputs[0] };
            meters.push_record(slot, [&inputs[0][..len], &side[..len]]);
        }
        let listens = matches!(self.role, Role::Microphone { .. });
        let mut live = [0.0; MAX_BLOCK];
        for (i, (left, right)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let beats = match connected[clock] {
                true => self.clock.beats(inputs[clock][i], playing),
                false => transport.beats + beats_per_sample * i as f64,
            };
            if self.cued {
                // Le départ lance le son sur une division. Le son compte
                // pour des divisions entières : un départ encore donné
                // après lui le relance sur une division, jamais entre deux.
                let bar = self.cue.grain();
                let bars = (total * beats_per_second / bar - 1e-9).ceil().max(1.0);
                let at = self.cue.position(beats, playing, bars * bar);
                let restarted = match (at, self.run) {
                    (Some(at), Some(before)) => at < before,
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                if let (Some(at), true) = (at, restarted) {
                    self.cursor = at / beats_per_second;
                    self.stretch.fresh = true;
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
                    self.stretch.fresh = true;
                }
                self.previous = Some(beats);
            }
            if self.sounding && self.cursor >= total {
                match self.looped && !self.cued && total > 0.0 {
                    true => {
                        self.cursor %= total;
                        self.stretch.fresh = true;
                    }
                    false => self.sounding = false,
                }
            }
            self.active.set(if self.sounding { 1.0 } else { 0.0 });
            let level = self.level.next();
            let gain = self.region.gain(self.cursor) * level * self.active.next();
            let (l, r) = match gain > 0.0 {
                true if self.speed == 1.0 => self.frame(self.region.file_time(self.cursor)),
                true => self.stretched(step),
                false => {
                    self.stretch.fresh = true;
                    (0.0, 0.0)
                }
            };
            *left = l * gain;
            *right = r * gain;
            self.cursor += step;
            if listens {
                live[i] = inputs[LIVE_INPUT][i] * level;
                // Tant qu'il n'a rien enregistré, le micro s'entend.
                if self.sound.is_none() {
                    *left = live[i];
                    *right = live[i];
                }
            }
        }
        if let (Role::Microphone { slot: Some(slot) }, Some(meters)) = (self.role, ctx.meters) {
            meters.push_record(slot, [&live[..len], &live[..len]]);
        }
    }
}
