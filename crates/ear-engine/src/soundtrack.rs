//! Module « Bande son » : joue une partie d'un fichier son, calée sur le
//! morceau. Le micro et l'enregistreur rejouent de la même façon ce qu'ils
//! ont enregistré (voir [`Role`]) ; le module « Son » aussi, qui se joue en
//! plus en notes. Sans attendre de départ, le son commence avec le morceau et
//! suit la lecture quand elle saute ; s'il attend son départ, il commence
//! au début de la mesure où le départ est donné (voir [`crate::cue`]).

use std::sync::Arc;

use ear_patch::{Playhead, SoundRegion};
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
    /// « Son » : micro ouvert, il fait comme le micro, par l'entrée
    /// [`SOUND_LIVE_INPUT`] ; dès qu'un câble arrive sur ses prises de
    /// notes, ce sont elles qui le jouent, à leur hauteur. `first` : la
    /// première voix, la seule à écouter le micro.
    Sound { slot: Option<usize>, first: bool },
}

impl Role {
    /// Rang de l'entrée « Horloge ».
    fn clock(self) -> usize {
        match self {
            Role::File | Role::Microphone { .. } | Role::Sound { .. } => 0,
            Role::Recorder { .. } => 2,
        }
    }

    /// Entrée où le graphe met le son de l'entrée audio, et la case où le
    /// donner à enregistrer.
    fn live(self) -> Option<(usize, Option<usize>)> {
        match self {
            Role::Microphone { slot } => Some((LIVE_INPUT, slot)),
            Role::Sound { slot, first: true } => Some((SOUND_LIVE_INPUT, slot)),
            _ => None,
        }
    }
}

/// Prises de notes d'un module « Son ».
const PITCH: usize = 1;
const GATE: usize = 2;
const VELOCITY: usize = 3;
/// Entrée où le graphe met le son de l'entrée audio d'un module « Son ».
pub(crate) const SOUND_LIVE_INPUT: usize = 4;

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
    /// Module « Son » : la note que donne le son tel quel et son accord
    /// fin, en demi-tons ; et si le micro est ouvert.
    root: f64,
    fine: f64,
    listening: bool,
    /// Une note plus aiguë ou plus grave ne change pas la durée du son.
    keep: bool,
    /// Gate à l'échantillon précédent, et force de la note en cours.
    gate: bool,
    velocity: f32,
    /// Où le module en est, au dernier bloc.
    pub(crate) playhead: Playhead,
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
            root: f64::from(ear_patch::SOUND_ROOT),
            fine: 0.0,
            listening: false,
            keep: false,
            gate: false,
            velocity: 1.0,
            playhead: Playhead::Silent,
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
            10 if matches!(self.role, Role::Sound { .. }) => self.root = f64::from(value),
            11 if matches!(self.role, Role::Sound { .. }) => self.fine = f64::from(value),
            12 if matches!(self.role, Role::Sound { .. }) => self.listening = value >= 0.5,
            13 if matches!(self.role, Role::Sound { .. }) => self.keep = value >= 0.5,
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
        self.gate = old.gate;
        self.velocity = old.velocity;
    }

    fn reset(&mut self) {
        self.cue.reset();
        self.cursor = 0.0;
        self.sounding = false;
        self.previous = None;
        self.run = None;
        self.stretch = Stretch::new();
        self.gate = false;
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
        // Le micro écoute toujours ; le module « Son », micro ouvert.
        let heard = self
            .role
            .live()
            .filter(|_| self.listening || matches!(self.role, Role::Microphone { .. }));
        // Des notes jouent le module « Son » : il ne suit plus le morceau.
        let notes = matches!(self.role, Role::Sound { .. })
            && (connected[PITCH] || connected[GATE] || connected[VELOCITY]);
        if !notes {
            self.gate = false;
        }
        let mut live = [0.0; MAX_BLOCK];
        for (i, (left, right)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            let beats = match connected[clock] {
                true => self.clock.beats(inputs[clock][i], playing),
                false => transport.beats + beats_per_sample * i as f64,
            };
            // Vitesse à laquelle le fichier défile pour donner la hauteur de
            // la note : 1 sur la note du son.
            let mut rate = 1.0;
            if notes {
                let gate = inputs[GATE][i] > 0.5;
                if gate && !self.gate {
                    // Chaque note reprend le son à son début, sans le
                    // silence qui le précède dans le morceau.
                    self.cursor = self.region.lead;
                    self.sounding = true;
                    self.stretch.fresh = true;
                    self.velocity = match connected[VELOCITY] {
                        true => inputs[VELOCITY][i].clamp(0.0, 1.0),
                        false => 1.0,
                    };
                } else if !gate && self.gate && self.looped {
                    // Une boucle dure ce que dure la note.
                    self.sounding = false;
                }
                self.gate = gate;
                let reference = f64::from(crate::dsp::REFERENCE_NOTE);
                let semitones =
                    12.0 * f64::from(inputs[PITCH][i]) + reference - self.root - self.fine;
                rate = (semitones / 12.0).clamp(-4.0, 4.0).exp2();
                self.previous = None;
                self.run = None;
            } else if self.cued {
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
                match self.looped && (notes || !self.cued) && total > 0.0 {
                    true => {
                        self.cursor %= total;
                        if notes {
                            // La boucle d'une note saute le silence.
                            self.cursor = self.cursor.max(self.region.lead);
                        }
                        self.stretch.fresh = true;
                    }
                    false => self.sounding = false,
                }
            }
            self.active.set(if self.sounding { 1.0 } else { 0.0 });
            let level = self.level.next();
            let velocity = if notes { self.velocity } else { 1.0 };
            let gain = self.region.gain(self.cursor) * level * velocity * self.active.next();
            // Ce dont le son avance à chaque échantillon : avec la hauteur
            // de la note, ou sans elle s'il garde sa durée. Le fichier se
            // lit tel quel quand il défile à la vitesse où il est lu ;
            // sinon, par grains.
            let advance = if self.keep { 1.0 } else { rate };
            let direct = (advance * self.speed - rate).abs() < 1e-9;
            let (l, r) = match gain > 0.0 {
                true if direct => {
                    self.stretch.fresh = true;
                    self.frame(self.region.file_time(self.cursor))
                }
                true => self.stretched(step * rate),
                false => {
                    self.stretch.fresh = true;
                    (0.0, 0.0)
                }
            };
            *left = l * gain;
            *right = r * gain;
            self.cursor += step * advance;
            if let Some((input, _)) = heard {
                live[i] = inputs[input][i] * level;
                // Tant qu'il n'a rien enregistré, le micro s'entend.
                if self.sound.is_none() {
                    *left = live[i];
                    *right = live[i];
                }
            }
        }
        // La barre suit le son lui-même : lancé, il peut finir avant la
        // division qui clôt son départ.
        let progress = match total > 0.0 {
            true => (self.cursor / total).clamp(0.0, 1.0) as f32,
            false => 0.0,
        };
        self.playhead = match self.cued && !notes {
            true => match self.cue.playhead() {
                Playhead::Playing { ending, .. } => Playhead::Playing {
                    progress: if self.sounding { progress } else { 1.0 },
                    ending,
                },
                other => other,
            },
            false if self.sounding && total > 0.0 => Playhead::Playing {
                progress,
                ending: false,
            },
            false => Playhead::Silent,
        };
        if let (Some((_, Some(slot))), Some(meters)) = (heard, ctx.meters) {
            meters.push_record(slot, [&live[..len], &live[..len]]);
        }
    }
}
