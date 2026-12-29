//! Traitement du signal de chaque module.
//!
//! Tout l'état est explicite et de taille fixe : rien ici n'alloue, et l'état
//! d'un module peut être repris par son successeur lors d'un remplacement du
//! graphe à chaud.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use ear_patch::{
    CLOCK_WRAP, ClipNote, CueText, Expression, KEYBOARD_OCTAVE_CENTER, KEYBOARD_VOICES, ModuleKind,
    PIANO_ROLL_BARS, Playhead, SCOPE_DECIMATIONS, SEQUENCER_CHORDS, SEQUENCER_FIRST_STEP_PARAM,
    SEQUENCER_RATES, SEQUENCER_STEPS, Segment,
};

use crate::cue::Cue;
use crate::effects::{Delay, Distortion, Math, Mixer, Module, Noise, Reverb, SampleData, Sampler};
use crate::engine::Transport;
use crate::instrument::InstrumentVoice;
use crate::listen::Transcriber;
use crate::meters::MeterBank;
use crate::midi::{DEFAULT_VELOCITY, MidiInput, MidiOutput};
use crate::modules::{Chorus, Compressor, FilteredNoise, Harmonics, Phaser, Wavetable};
use crate::percussion::Percussion;
use crate::soundtrack::{Role, Soundtrack};
use crate::surround::{CHANNELS, SurroundPan};
use crate::timeline::Timeline;

/// Taille maximale d'un bloc traité d'un seul tenant.
pub const MAX_BLOCK: usize = 64;
/// Nombre maximal d'entrées d'un module : celles d'un mixeur.
pub(crate) const MAX_INPUTS: usize = ear_patch::MIXER_SLOTS;
/// Entrées que lit au plus un module autre qu'un mixeur.
pub(crate) const FEW_INPUTS: usize = 6;
const _: () = assert!(FEW_INPUTS <= MAX_INPUTS);
/// Nombre maximal de sorties d'un module.
pub(crate) const MAX_OUTPUTS: usize = 8;
/// Note MIDI de référence : hauteur d'un oscillateur dont l'entrée de
/// hauteur vaut zéro (do central).
pub(crate) const REFERENCE_NOTE: f32 = 60.0;

/// Une voix, pilotée par les notes (clavier MIDI ou clavier à l'écran). Les
/// voix n'entrent dans le graphe que par les modules « Clavier ».
#[derive(Copy, Clone, Debug)]
pub(crate) struct Voice {
    /// Note MIDI jouée (ou dernière note jouée).
    pub note: f32,
    /// Vrai tant qu'une touche est enfoncée.
    pub gate: bool,
    /// Compteur incrémenté à chaque nouvelle attaque.
    pub trigger: u32,
    /// Canal MIDI de la note ; `None` pour le clavier à l'écran.
    pub channel: Option<u8>,
    /// Force de la note, de 0 à 1.
    pub velocity: f32,
    /// Molette de hauteur du canal, de -1 à 1.
    pub bend: f32,
    /// Molette de modulation du canal, de 0 à 1.
    pub modulation: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            note: 60.0,
            gate: false,
            trigger: 0,
            channel: None,
            velocity: DEFAULT_VELOCITY,
            bend: 0.0,
            modulation: 0.0,
        }
    }
}

impl Voice {
    /// La voix tient la note `note`, venue du canal `channel`.
    pub fn plays(&self, note: u8, channel: Option<u8>) -> bool {
        self.gate && self.note == f32::from(note) && self.channel == channel
    }
}

pub(crate) struct Context<'a> {
    pub sample_rate: f32,
    /// Voix du traitement en cours.
    pub voice: &'a Voice,
    /// Position de lecture au début du bloc.
    pub transport: &'a Transport,
    /// Où écrire les mesures destinées à l'interface, s'il y a lieu.
    pub meters: Option<&'a MeterBank>,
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

    pub(crate) fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            coeff: 1.0,
        }
    }

    pub(crate) fn set(&mut self, value: f32) {
        self.target = value;
    }

    /// Valeur réglée, vers laquelle va la valeur courante.
    pub(crate) fn target(&self) -> f32 {
        self.target
    }

    pub(crate) fn prepare(&mut self, sample_rate: f32) {
        self.prepare_with(sample_rate, Self::TIME);
    }

    /// Comme [`Smoothed::prepare`], avec un temps de lissage choisi.
    pub(crate) fn prepare_with(&mut self, sample_rate: f32, time: f32) {
        self.coeff = 1.0 - (-1.0 / (time * sample_rate)).exp();
    }

    /// Reprend la valeur courante d'un prédécesseur, en gardant sa propre cible.
    pub(crate) fn adopt(&mut self, old: &Smoothed) {
        self.current = old.current;
    }

    pub(crate) fn snap(&mut self) {
        self.current = self.target;
    }

    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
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
pub(crate) fn midi_to_hz(note: f32) -> f32 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

#[derive(Clone, Debug)]
pub(crate) struct Oscillator {
    waveform: Waveform,
    tune: f32,
    fine: f32,
    detune: Smoothed,
    /// Indice de modulation de phase : amplitude, en radians, de ce que
    /// l'entrée « FM » ajoute à la phase.
    fm: Smoothed,
    phase: f32,
}

impl Oscillator {
    fn update_detune(&mut self) {
        self.detune.set(self.tune + self.fine / 100.0);
    }

    fn process(&mut self, ctx: &Context, pitch: &[f32], fm: &[f32], out: &mut [f32]) {
        let max_hz = ctx.sample_rate * 0.45;
        for ((out, &pitch), &fm) in out.iter_mut().zip(pitch).zip(fm) {
            let note = REFERENCE_NOTE + self.detune.next() + 12.0 * pitch;
            let dt = midi_to_hz(note).clamp(0.0, max_hz) / ctx.sample_rate;
            // Modulation de phase : le modulateur décale la lecture de la
            // forme d'onde, sans toucher à la phase qui avance.
            let offset = self.fm.next() * fm / TAU;
            let phase = (self.phase + offset).rem_euclid(1.0);
            *out = match self.waveform {
                Waveform::Sine => (TAU * phase).sin(),
                Waveform::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
                Waveform::Square => {
                    let naive = if phase < 0.5 { 1.0 } else { -1.0 };
                    naive + poly_blep(phase, dt) - poly_blep((phase + 0.5).fract(), dt)
                }
                Waveform::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            };
            self.phase = (self.phase + dt).fract();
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
    /// Coupure `cutoff` déplacée par l'entrée « Coupure ».
    fn shifted(&self, cutoff: f32, signal: f32) -> f32 {
        cutoff * (self.mod_amount * signal).clamp(-10.0, 10.0).exp2()
    }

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
                cutoff = self.shifted(cutoff, modulation[i]);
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

/// Enveloppe ADSR, déclenchée par son entrée gate.
#[derive(Clone, Debug)]
pub(crate) struct Envelope {
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    stage: Stage,
    level: f32,
    /// État du gate à l'échantillon précédent.
    gate: bool,
    /// Vélocité de la note en cours, lue à son attaque : la hauteur du pic,
    /// et le palier à proportion.
    velocity: f32,
}

impl Envelope {
    /// Niveau en dessous duquel la relâche est considérée terminée.
    const SILENCE: f32 = 1e-4;

    /// Coefficient par échantillon d'une décroissance exponentielle qui
    /// atteint 1 % de son écart initial en `time` secondes.
    fn decay_coeff(time: f32, sample_rate: f32) -> f32 {
        (-4.6 / (time * sample_rate)).exp()
    }

    /// Sans entrée de vélocité (`None`), le pic monte à 1.
    fn process(&mut self, ctx: &Context, gate: &[f32], velocity: Option<&[f32]>, out: &mut [f32]) {
        let attack_step = 1.0 / (self.attack * ctx.sample_rate);
        let decay = Self::decay_coeff(self.decay, ctx.sample_rate);
        let release = Self::decay_coeff(self.release, ctx.sample_rate);
        for (i, (out, &gate)) in out.iter_mut().zip(gate).enumerate() {
            let gate = gate > 0.5;
            if gate && !self.gate {
                // Repart du niveau courant : pas de saut à la réattaque.
                self.stage = Stage::Attack;
                self.velocity = velocity.map_or(1.0, |v| v[i].clamp(0.0, 1.0));
            } else if !gate && self.gate && self.stage != Stage::Idle {
                self.stage = Stage::Release;
            }
            self.gate = gate;
            match self.stage {
                Stage::Idle => {}
                Stage::Attack => {
                    // Une réattaque plus douce que le niveau courant passe
                    // directement à la décroissance vers son palier.
                    self.level += attack_step;
                    if self.level >= self.velocity {
                        self.level = self.level.min(1.0).max(self.velocity);
                        self.stage = Stage::Hold;
                    }
                }
                Stage::Hold => {
                    let sustain = self.sustain * self.velocity;
                    self.level = sustain + (self.level - sustain) * decay;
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

/// Source des notes : sort la hauteur et le gate de la voix.
#[derive(Clone, Debug)]
pub(crate) struct Keyboard {
    /// Décalage, en octaves.
    octave: f32,
    /// Dernière attaque vue ; `None` avant le premier bloc.
    seen_trigger: Option<u32>,
    /// Une touche était-elle tenue à la fin du bloc précédent ?
    held: bool,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            octave: 0.0,
            seen_trigger: None,
            held: false,
        }
    }

    pub fn adopt(&mut self, old: &Self) {
        self.seen_trigger = old.seen_trigger;
        self.held = old.held;
    }

    pub fn process(
        &mut self,
        voice: &Voice,
        pitch: &mut [f32],
        gate: &mut [f32],
        velocity: &mut [f32],
    ) {
        velocity.fill(voice.velocity);
        pitch.fill((voice.note - REFERENCE_NOTE) / 12.0 + self.octave);
        gate.fill(if voice.gate { 1.0 } else { 0.0 });
        // Nouvelle note alors qu'une autre est tenue : le gate retombe le
        // temps d'un échantillon pour redéclencher les enveloppes.
        let new_note = self.seen_trigger.is_some_and(|seen| seen != voice.trigger);
        if new_note
            && self.held
            && voice.gate
            && let Some(first) = gate.first_mut()
        {
            *first = 0.0;
        }
        self.seen_trigger = Some(voice.trigger);
        self.held = voice.gate;
    }
}

/// Lecture de l'entrée « Horloge » : la position, en temps, que donne la
/// sortie « Position » d'un module « Tempo ». Celle-ci repart de zéro tous
/// les [`CLOCK_WRAP`] temps ; le lecteur compte les tours pour qu'une boucle
/// d'une longueur qui ne divise pas ce nombre reste juste.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClockReader {
    previous: f32,
    turns: f64,
    was_playing: bool,
}

impl ClockReader {
    pub fn beats(&mut self, position: f32, playing: bool) -> f64 {
        if playing && !self.was_playing {
            self.turns = 0.0;
        } else if position < self.previous - CLOCK_WRAP / 2.0 {
            self.turns += 1.0;
        }
        self.previous = position;
        self.was_playing = playing;
        self.turns * f64::from(CLOCK_WRAP) + f64::from(position)
    }
}

/// Séquenceur à pas : sort la hauteur et le gate du pas courant, d'après la
/// position de lecture de l'hôte. Il n'a pas d'état : deux lectures du même
/// passage donnent le même résultat.
#[derive(Clone, Debug)]
pub(crate) struct Sequencer {
    steps_per_beat: f64,
    length: usize,
    /// Part du pas pendant laquelle le gate est ouvert ; à 1, les pas se
    /// lient sans réattaque.
    gate_length: f64,
    /// Hauteur de chaque pas, en demi-tons.
    pitches: [f32; SEQUENCER_STEPS],
    active: [bool; SEQUENCER_STEPS],
    /// Intervalles de l'accord, en demi-tons ; cette voix en joue un.
    chord: &'static [f32],
    /// Force des pas ordinaires, de 0 à 1.
    velocity: f32,
    /// Un pas sur `accent` joue à pleine force, à partir du premier ; 0 :
    /// aucun.
    accent: usize,
    voice: usize,
    clock: ClockReader,
    /// Départ qu'attend le séquenceur, s'il en attend un.
    cue: Cue,
    /// Où il en est, au dernier bloc.
    playhead: Playhead,
}

impl Sequencer {
    /// `clock` : l'entrée « Horloge », si un câble y arrive ; sans elle, la
    /// position de lecture du patch.
    fn process(
        &mut self,
        ctx: &Context,
        clock: Option<&[f32]>,
        pitch: &mut [f32],
        gate: &mut [f32],
        velocity: &mut [f32],
    ) {
        let transport = ctx.transport;
        let beats_per_sample = transport.tempo / 60.0 / f64::from(ctx.sample_rate);
        let len = pitch.len();
        for (i, (pitch, gate)) in pitch.iter_mut().zip(gate.iter_mut()).enumerate() {
            let beats = match clock {
                Some(clock) => self.clock.beats(clock[i], transport.playing),
                None => transport.beats + beats_per_sample * i as f64,
            };
            // Un séquenceur qui attend son départ se tait jusque-là.
            let length = self.length as f64 / self.steps_per_beat;
            let at = self.cue.position(beats, transport.playing, length);
            let position = at.unwrap_or(0.0) * self.steps_per_beat;
            let whole = position.floor();
            let step = (whole as i64).rem_euclid(self.length as i64) as usize;
            let accented = self.accent > 0 && step % self.accent == 0;
            velocity[i] = if accented { 1.0 } else { self.velocity };
            // Une voix par note de l'accord ; les voix en trop se taisent.
            let interval = self.chord.get(self.voice).copied();
            let open = transport.playing
                && at.is_some()
                && self.active[step]
                && interval.is_some()
                && position - whole < self.gate_length;
            *pitch = (self.pitches[step] + interval.unwrap_or(0.0)) / 12.0;
            *gate = if open { 1.0 } else { 0.0 };
            if i + 1 == len {
                self.playhead = match self.cue.enabled() {
                    true => self.cue.playhead(),
                    false => Playhead::turning(at.filter(|_| transport.playing), length),
                };
            }
        }
    }
}

/// Piano roll : joue ses notes en boucle d'après la position de lecture de
/// l'hôte. Chaque voix joue une part des notes, répartie une fois pour
/// toutes à la compilation : les notes simultanées (accords) vont à des voix
/// différentes. Sur une même voix, si des notes se recouvrent, la dernière
/// commencée l'emporte.
#[derive(Clone, Debug)]
pub(crate) struct PianoRoll {
    /// Notes de cette voix, triées par début.
    notes: Vec<ClipNote>,
    /// Variations de ces notes, dans le même ordre ; vide quand aucune n'en
    /// a.
    expressions: Vec<Option<Arc<Expression>>>,
    /// Début de la note dont `since` et `age` suivent les variations.
    begun: Option<f32>,
    /// Temps écoulés depuis ce début, au dernier échantillon.
    since: f64,
    /// Et les secondes, sur lesquelles bat le vibrato.
    age: f64,
    /// Volume et panoramique de la dernière note jouée, tenus comme sa
    /// hauteur.
    volume: f32,
    pan: f32,
    /// Longueur de la plus longue de ces notes, en noires.
    longest: f64,
    /// Longueur de la boucle, en noires.
    length: f64,
    /// Longueur du piano roll en mesures, et d'une mesure en noires.
    bars: f64,
    bar: f64,
    /// Note en cours à l'échantillon précédent.
    playing: Option<usize>,
    /// Dernière hauteur jouée, tenue pendant les silences.
    pitch: f32,
    /// Vélocité de la dernière note jouée, tenue de même.
    velocity: f32,
    /// Réglages X, Y et Z de la dernière note jouée, tenus de même.
    controls: [f32; 3],
    clock: ClockReader,
    /// Part de chaque note pendant laquelle le gate reste ouvert.
    gate: f64,
    /// Transposition, en demi-tons.
    transpose: f32,
    /// Rang du module « Motif » dans la banque de mesures, où il publie sa
    /// position de lecture.
    slot: Option<usize>,
    /// Départ qu'attend le « Motif », s'il en attend un.
    cue: Cue,
    /// Note qu'on fait entendre seule, depuis l'éditeur du motif : sa
    /// hauteur, les échantillons qui lui restent, et si elle vient d'être
    /// demandée.
    heard: Option<(u8, u32, bool)>,
    /// Où il en est, au dernier bloc.
    playhead: Playhead,
}

impl PianoRoll {
    /// Fait entendre `note` seule pendant `samples` échantillons, par-dessus
    /// ce que le module joue.
    pub fn sound(&mut self, note: u8, samples: u32) {
        self.heard = Some((note, samples, true)).filter(|_| samples > 0);
    }

    /// Piano roll de la voix `voice`, parmi `voices` ; `notes` est trié par
    /// début.
    pub fn new(notes: &[ClipNote], voice: usize, voices: usize) -> Self {
        let notes: Vec<ClipNote> = Self::share(notes, voices.max(1))
            .into_iter()
            .zip(notes)
            .filter(|&(owner, _)| owner == voice)
            .map(|(_, &note)| note)
            .collect();
        Self {
            expressions: Vec::new(),
            begun: None,
            since: 0.0,
            age: 0.0,
            volume: 1.0,
            pan: 0.0,
            longest: notes
                .iter()
                .fold(0.0, |longest, note| longest.max(f64::from(note.length))),
            notes,
            length: 4.0,
            bars: 1.0,
            bar: 4.0,
            playing: None,
            pitch: 0.0,
            velocity: 1.0,
            controls: [0.0; 3],
            clock: ClockReader::default(),
            gate: 1.0,
            transpose: 0.0,
            slot: None,
            cue: Cue::default(),
            heard: None,
            playhead: Playhead::Silent,
        }
    }

    /// Donne leurs variations aux notes du piano roll de la voix `voice` ;
    /// `notes` et `expressions` sont ceux de tout le motif, dans le même
    /// ordre.
    fn express(
        &mut self,
        notes: &[ClipNote],
        expressions: &[Option<Arc<Expression>>],
        voice: usize,
        voices: usize,
    ) {
        self.expressions = Vec::new();
        if expressions.iter().any(Option::is_some) {
            let owners = Self::share(notes, voices.max(1)).into_iter();
            let mine = owners.zip(expressions).filter(|&(owner, _)| owner == voice);
            self.expressions = mine.map(|(_, expression)| expression.clone()).collect();
        }
    }

    /// Règle la hauteur, le volume et le panoramique de la note `index`, à
    /// `position` temps du début de la boucle ; `second` : durée d'un
    /// échantillon.
    fn vary(&mut self, index: usize, position: f64, second: f64) {
        let note = self.notes[index];
        let mut pitch = f32::from(note.note) + self.transpose;
        (self.volume, self.pan) = (1.0, 0.0);
        let beats = position - f64::from(note.start);
        // Une autre note, ou la même reprise au tour suivant.
        if self.begun != Some(note.start) || beats < self.since {
            self.begun = Some(note.start);
            self.age = 0.0;
        }
        self.since = beats;
        if let Some(Some(expression)) = self.expressions.get(index) {
            if let Some(bend) = &expression.bend {
                pitch += bend.at(beats);
            }
            if let Some(vibrato) = &expression.vibrato {
                let swinging = self.age - f64::from(vibrato.delay);
                if swinging > 0.0 {
                    let phase = (swinging * f64::from(vibrato.rate)).fract();
                    let swing = (phase * std::f64::consts::TAU).sin() as f32;
                    pitch += vibrato.depth.at(beats) * swing;
                }
            }
            if let Some(volume) = &expression.volume {
                self.volume = volume.at(beats);
            }
            if let Some(pan) = &expression.pan {
                self.pan = pan.at(beats);
            }
        }
        self.pitch = (pitch - REFERENCE_NOTE) / 12.0;
        self.age += second;
    }

    /// Voix de chaque note : la première voix libre à son début, ou à
    /// défaut celle dont la note a commencé le plus tôt.
    fn share(notes: &[ClipNote], voices: usize) -> Vec<usize> {
        // Pour chaque voix : début et fin de sa dernière note.
        let mut busy = vec![(f32::NEG_INFINITY, f32::NEG_INFINITY); voices];
        notes
            .iter()
            .map(|note| {
                let free = busy.iter().position(|&(_, end)| end <= note.start + 1e-4);
                let oldest = (0..voices).min_by(|&a, &b| busy[a].0.total_cmp(&busy[b].0));
                let voice = free.or(oldest).unwrap_or(0);
                busy[voice] = (note.start, note.start + note.length);
                voice
            })
            .collect()
    }

    /// Rang de la note jouée à `position` : la dernière commencée parmi
    /// celles qui durent encore. Les notes sont triées par début : la
    /// recherche part de la dernière commencée et remonte, sans aller plus
    /// loin que la plus longue note ne peut porter. Un morceau entier se lit
    /// ainsi sans parcourir toutes ses notes à chaque échantillon.
    fn note_at(&self, position: f64) -> Option<usize> {
        let begun = self
            .notes
            .partition_point(|note| f64::from(note.start) <= position);
        for index in (0..begun).rev() {
            let note = &self.notes[index];
            let start = f64::from(note.start);
            if position < start + f64::from(note.length) * self.gate {
                return Some(index);
            }
            if start + self.longest <= position {
                break;
            }
        }
        None
    }

    /// `extras` : les sorties que seul le Motif possède, vélocité, X, Y, Z,
    /// volume puis panoramique ; vide pour le piano roll.
    fn process(
        &mut self,
        ctx: &Context,
        clock: Option<&[f32]>,
        pitch: &mut [f32],
        gate: &mut [f32],
        extras: &mut [[f32; MAX_BLOCK]],
    ) {
        let transport = ctx.transport;
        let beats_per_sample = transport.tempo / 60.0 / f64::from(ctx.sample_rate);
        let mut position = None;
        for (i, (pitch, gate)) in pitch.iter_mut().zip(gate.iter_mut()).enumerate() {
            let beats = match clock {
                Some(clock) => self.clock.beats(clock[i], transport.playing),
                None => transport.beats + beats_per_sample * i as f64,
            };
            // Un motif qui attend son départ se tait jusque-là.
            let at = self.cue.position(beats, transport.playing, self.length);
            position = at.map(|at| at.rem_euclid(self.length));
            let current = match position {
                Some(position) if transport.playing => self.note_at(position),
                _ => None,
            };
            if let (Some(index), Some(position)) = (current, position) {
                self.vary(index, position, 1.0 / f64::from(ctx.sample_rate));
                self.velocity = self.notes[index].velocity;
                self.controls = self.notes[index].controls;
            }
            let [x, y, z] = self.controls;
            let values = [self.velocity, x, y, z, self.volume, self.pan];
            for (out, value) in extras.iter_mut().zip(values) {
                out[i] = value;
            }
            // Deux notes qui s'enchaînent : le gate retombe un échantillon
            // pour redéclencher les enveloppes.
            let chained = current.is_some() && self.playing.is_some() && current != self.playing;
            *gate = if current.is_some() && !chained {
                1.0
            } else {
                0.0
            };
            *pitch = self.pitch;
            self.playing = current;
            // La note qu'on fait entendre passe devant : son gate retombe
            // d'abord un échantillon, pour déclencher les enveloppes.
            if let Some((note, left, fresh)) = self.heard {
                self.pitch = (f32::from(note) + self.transpose - REFERENCE_NOTE) / 12.0;
                self.velocity = 1.0;
                *pitch = self.pitch;
                *gate = if fresh { 0.0 } else { 1.0 };
                if let Some(first) = extras.first_mut() {
                    first[i] = self.velocity;
                }
                // Entendue droite, à plein volume et au centre.
                (self.volume, self.pan) = (1.0, 0.0);
                if let Some([volume, pan]) = extras.get_mut(4..6) {
                    (volume[i], pan[i]) = (1.0, 0.0);
                }
                self.heard = (left > 1).then_some((note, left - 1, false));
            }
        }
        self.playhead = match self.cue.enabled() {
            true => self.cue.playhead(),
            false => Playhead::turning(position.filter(|_| transport.playing), self.length),
        };
        if let (Some(slot), Some(meters)) = (self.slot, ctx.meters) {
            meters.set_pattern_position(slot, position.filter(|_| transport.playing));
        }
    }
}

/// Oscilloscope : envoie à l'interface un point tous les `decimation`
/// échantillons.
#[derive(Clone, Debug)]
pub(crate) struct Scope {
    /// Rang de la trace dans la banque de mesures ; `None` au-delà du
    /// nombre d'oscilloscopes affichables.
    slot: Option<usize>,
    decimation: usize,
    counter: usize,
}

impl Scope {
    fn process(&mut self, ctx: &Context, input: &[f32]) {
        let (Some(slot), Some(meters)) = (self.slot, ctx.meters) else {
            return;
        };
        for &x in input {
            if self.counter == 0 {
                meters.push_scope(slot, x);
            }
            self.counter = (self.counter + 1) % self.decimation;
        }
    }
}

/// Enregistreur 5.1 : envoie au fil d'écriture ce qu'il reçoit.
#[derive(Clone, Debug)]
pub(crate) struct Recorder {
    /// Rang dans la banque de mesures ; `None` au-delà du nombre
    /// d'enregistreurs servis.
    slot: Option<usize>,
}

/// Module « Tempo » : son réglage cadence le patch (le moteur le lit), et
/// il sort une impulsion à chaque temps et à chaque mesure, d'après la
/// position de lecture. Avec un programme, le tempo suit ses segments depuis
/// le début de la lecture ; le réglage est alors le départ d'une première
/// rampe.
#[derive(Clone, Debug)]
pub(crate) struct Tempo {
    timeline: Timeline,
    /// La lecture était lancée au bloc précédent.
    was_playing: bool,
    /// Ce module règle le tempo du patch : il bat la position de lecture.
    /// Les autres sont des horloges à part, qui comptent leurs temps.
    master: bool,
    /// Temps comptés depuis le début de la lecture, hors module maître.
    beats: f64,
    /// Temps par mesure, pour la sortie « Mesure ».
    bar: f64,
    /// Où en est son programme, au dernier bloc.
    playhead: Playhead,
}

impl Tempo {
    pub fn new() -> Self {
        let mut timeline = Timeline::new(Vec::new());
        timeline.start = 120.0;
        Self {
            timeline,
            was_playing: false,
            master: false,
            beats: 0.0,
            bar: 4.0,
            playhead: Playhead::Silent,
        }
    }

    /// Tempo du prochain bloc. Arrêté, ou au premier bloc d'une lecture :
    /// celui du début du programme.
    pub fn tempo(&self, playing: bool) -> f64 {
        if playing && self.was_playing {
            f64::from(self.timeline.value())
        } else {
            f64::from(self.timeline.initial_value())
        }
    }

    /// Segment joué du programme ; `None` sans programme ou à l'arrêt.
    pub fn segment(&self) -> Option<usize> {
        self.timeline.index().filter(|_| self.was_playing)
    }

    fn process(&mut self, ctx: &Context, beat: &mut [f32], bar: &mut [f32], position: &mut [f32]) {
        let transport = ctx.transport;
        let playing = transport.playing;
        // Le maître joue au tempo du patch, que le moteur a déjà lu ; une
        // autre horloge, au sien.
        let tempo = if self.master {
            transport.tempo
        } else {
            self.tempo(playing)
        };
        if playing && !self.was_playing {
            self.timeline.restart();
            self.beats = 0.0;
        }
        let start = if self.master {
            transport.beats
        } else {
            self.beats
        };
        let seconds = beat.len() as f64 / f64::from(ctx.sample_rate);
        if playing {
            if self.master && self.timeline.follows_beats() {
                // Écrit en temps, le programme du maître suit la position
                // de lecture : déplacée ou reprise en boucle, le tempo est
                // celui de l'endroit.
                self.timeline.locate(start + tempo / 60.0 * seconds);
            } else {
                self.timeline.advance(seconds, tempo / 60.0 * seconds);
            }
            self.beats += tempo / 60.0 * seconds;
        }
        self.was_playing = playing;
        self.playhead = program_playhead(&self.timeline, playing, tempo);
        let beats_per_sample = tempo / 60.0 / f64::from(ctx.sample_rate);
        let samples = beat.iter_mut().zip(bar.iter_mut()).zip(position.iter_mut());
        for (i, ((beat, bar), position)) in samples.enumerate() {
            let at = if playing {
                start + beats_per_sample * i as f64
            } else {
                start
            };
            // Ouvert pendant la première moitié du temps, lecture lancée.
            let on_beat = playing && at.rem_euclid(1.0) < 0.5;
            let on_bar = playing && at.rem_euclid(self.bar) < 0.5;
            *beat = f32::from(u8::from(on_beat));
            *bar = f32::from(u8::from(on_bar));
            *position = at.rem_euclid(f64::from(CLOCK_WRAP)) as f32;
        }
    }
}

/// Module « Courbe » : sort la valeur de son programme. Sans câble sur son
/// déclencheur, il suit la lecture (sa position si le programme est écrit en
/// temps ou en mesures ; sinon le temps écoulé depuis son lancement) ;
/// avec, chaque front montant le relance, lecture lancée ou non.
#[derive(Clone, Debug)]
pub(crate) struct Curve {
    timeline: Timeline,
    /// Le programme avance.
    running: bool,
    was_playing: bool,
    /// Déclencheur à l'échantillon précédent.
    trigger: f32,
    /// Un câble arrive sur le déclencheur : la courbe ne suit pas la
    /// lecture.
    triggered: bool,
    /// Où en est son programme, au dernier bloc.
    playhead: Playhead,
}

/// Temps de lecture écoulé depuis son lancement : un module qui n'était pas
/// calculé s'en sert pour reprendre là où il en serait.
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct Played {
    playing: bool,
    /// Nombre de lancements de la lecture.
    starts: u32,
    seconds: f64,
    beats: f64,
}

impl Played {
    /// Ajoute un bloc de `seconds` secondes.
    pub fn advance(&mut self, transport: &Transport, seconds: f64) {
        if transport.playing {
            if !self.playing {
                self.starts = self.starts.wrapping_add(1);
                (self.seconds, self.beats) = (0.0, 0.0);
            }
            self.seconds += seconds;
            self.beats += transport.tempo / 60.0 * seconds;
        }
        self.playing = transport.playing;
    }
}

impl Curve {
    fn new() -> Self {
        Self {
            timeline: Timeline::new(Vec::new()),
            running: false,
            was_playing: false,
            trigger: 0.0,
            triggered: false,
            playhead: Playhead::Silent,
        }
    }

    fn adopt(&mut self, old: &Self) {
        self.timeline.adopt(&old.timeline);
        self.running = old.running;
        self.was_playing = old.was_playing;
        self.trigger = old.trigger;
        self.triggered = old.triggered;
    }

    /// Segment que la courbe joue ou, finie, qu'elle tient ; `None` tant
    /// qu'elle n'est pas lancée.
    pub fn segment(&self) -> Option<usize> {
        self.timeline.index().filter(|_| self.running)
    }

    /// Rattrape ce qui s'est joué entre `from` et `to`, où la courbe n'a pas
    /// été calculée. Un déclencheur n'a pas été entendu pendant ce temps :
    /// la courbe qu'il lance reprend où elle s'était arrêtée.
    fn catch_up(&mut self, from: &Played, to: &Played) {
        if self.triggered {
            return;
        }
        if from.starts == to.starts {
            let (seconds, beats) = (to.seconds - from.seconds, to.beats - from.beats);
            self.timeline.skip(seconds, beats);
        } else {
            self.timeline.restart();
            self.timeline.skip(to.seconds, to.beats);
        }
        self.was_playing = to.playing;
    }

    fn process(&mut self, ctx: &Context, trigger: Option<&[f32]>, out: &mut [f32]) {
        let transport = ctx.transport;
        self.triggered = trigger.is_some();
        let seconds = 1.0 / f64::from(ctx.sample_rate);
        let beats = transport.tempo / 60.0 * seconds;
        if trigger.is_none() {
            if transport.playing && !self.was_playing {
                self.timeline.restart();
            }
            self.running = transport.playing;
            if transport.playing {
                // Écrite en temps, la courbe suit la position de lecture,
                // déplacée ou reprise en boucle ; en secondes, elle compte
                // le temps écoulé.
                self.timeline.locate(transport.beats);
            }
        }
        self.was_playing = transport.playing;
        for (i, out) in out.iter_mut().enumerate() {
            if let Some(trigger) = trigger {
                let x = trigger[i];
                if x >= 0.5 && self.trigger < 0.5 {
                    self.timeline.restart();
                    self.running = true;
                }
                self.trigger = x;
            }
            *out = if self.running {
                self.timeline.value()
            } else {
                self.timeline.initial_value()
            };
            if self.running {
                self.timeline.advance(seconds, beats);
            }
        }
        self.playhead = program_playhead(&self.timeline, self.running, transport.tempo);
    }
}

/// Où en est le programme d'un module « Tempo » ou « Courbe » qui avance,
/// au tempo de `tempo` battements par minute.
fn program_playhead(timeline: &Timeline, running: bool, tempo: f64) -> Playhead {
    let progress = running.then(|| timeline.progress(tempo / 60.0)).flatten();
    progress.map_or(Playhead::Silent, |progress| Playhead::Playing {
        progress,
        ending: false,
    })
}

/// Traitement d'un nœud du graphe compilé.
#[derive(Clone, Debug)]
pub(crate) enum Processor {
    Tempo(Tempo),
    Curve(Curve),
    Keyboard(Keyboard),
    MidiInput(MidiInput),
    MidiOutput(MidiOutput),
    Sequencer(Sequencer),
    PianoRoll(PianoRoll),
    /// Module « Motif » : un piano roll dont les notes viennent du texte.
    Pattern(PianoRoll),
    Scope(Scope),
    /// Enregistreur 5.1 : toutes ses entrées, telles quelles.
    SurroundRecorder(Recorder),
    /// En boîte : il garde de quoi analyser le son.
    Transcriber(Box<Transcriber>),
    Oscillator(Oscillator),
    Filter(Filter),
    Envelope(Envelope),
    Lfo(Lfo),
    /// Amplificateur : `gain` lissé, multiplié par l'entrée de niveau.
    Vca(Smoothed),
    /// Sortie : volume lissé.
    Output(Smoothed),
    /// Panoramique : position lissée, de -1 (gauche) à 1 (droite).
    Pan(Smoothed),
    /// En boîte : ses filtres en double précision le font plus lourd que les
    /// autres.
    SurroundPan(Box<SurroundPan>),
    /// Sortie 5.1 : volume lissé, commun aux six canaux.
    SurroundOutput(Smoothed),
    Noise(Noise),
    Percussion(Box<Percussion>),
    Sampler(Sampler),
    Soundtrack(Box<Soundtrack>),
    /// En boîte : il tient les notes qui s'éteignent.
    Instrument(Box<InstrumentVoice>),
    Delay(Delay),
    /// En boîte : bien plus gros que les autres modules.
    Reverb(Box<Reverb>),
    Distortion(Distortion),
    Mixer(Mixer),
    Math(Math),
    Chorus(Chorus),
    Phaser(Phaser),
    Compressor(Compressor),
    Wavetable(Wavetable),
    Harmonics(Harmonics),
    // Ses filtres en double précision le font plus lourd que les autres.
    FilteredNoise(Box<FilteredNoise>),
}

/// Applique la même expression à celui des modules de [`crate::effects`]
/// que contient un `Processor` ; `$other` traite les autres cas.
macro_rules! with_module {
    ($processor:expr, $module:ident => $action:expr, $other:pat => $fallback:expr) => {
        match $processor {
            Processor::Noise($module) => $action,
            Processor::Percussion($module) => $action,
            Processor::Sampler($module) => $action,
            Processor::Soundtrack($module) => $action,
            Processor::Instrument($module) => $action,
            Processor::Delay($module) => $action,
            Processor::Reverb($module) => $action,
            Processor::Distortion($module) => $action,
            Processor::Mixer($module) => $action,
            Processor::Math($module) => $action,
            Processor::Chorus($module) => $action,
            Processor::Phaser($module) => $action,
            Processor::Compressor($module) => $action,
            Processor::Wavetable($module) => $action,
            Processor::Harmonics($module) => $action,
            Processor::FilteredNoise($module) => $action,
            $other => $fallback,
        }
    };
}

impl Processor {
    /// Crée le traitement d'un module pour la voix `voice` ; `params` suit
    /// l'ordre de [`ModuleKind::params`]. `sample` est l'échantillon d'un
    /// échantillonneur.
    pub fn new(
        kind: ModuleKind,
        params: impl Iterator<Item = f32>,
        voice: usize,
        sample: Option<std::sync::Arc<SampleData>>,
        notes: &[ClipNote],
        // Rang de la trace d'un oscilloscope, ou du signal d'un enregistreur.
        scope: Option<usize>,
    ) -> Self {
        let params: Vec<f32> = params.collect();
        let choice = |id: &str| {
            let index = kind.param_index(id)?;
            Some(params.get(index)?.round() as usize)
        };
        let mut processor = match kind {
            ModuleKind::Tempo => Processor::Tempo(Tempo::new()),
            ModuleKind::Curve => Processor::Curve(Curve::new()),
            ModuleKind::Keyboard => Processor::Keyboard(Keyboard::new()),
            ModuleKind::MidiInput => Processor::MidiInput(MidiInput::new()),
            ModuleKind::MidiOutput => Processor::MidiOutput(MidiOutput::new()),
            ModuleKind::Oscillator => Processor::Oscillator(Oscillator {
                waveform: Waveform::Saw,
                tune: 0.0,
                fine: 0.0,
                detune: Smoothed::new(0.0),
                fm: Smoothed::new(0.0),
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
                gate: false,
                velocity: 1.0,
            }),
            ModuleKind::Lfo => Processor::Lfo(Lfo {
                waveform: Waveform::Sine,
                rate: 2.0,
                depth: Smoothed::new(1.0),
                phase: 0.0,
            }),
            ModuleKind::Vca => Processor::Vca(Smoothed::new(1.0)),
            // Le vu-mètre laisse passer le son tel quel : son niveau de
            // sortie, publié comme celui de tout module, est ce qu'il montre.
            ModuleKind::Meter => Processor::Vca(Smoothed::new(1.0)),
            ModuleKind::Output => Processor::Output(Smoothed::new(0.5)),
            ModuleKind::Pan => Processor::Pan(Smoothed::new(0.0)),
            ModuleKind::SurroundPan => Processor::SurroundPan(Box::new(SurroundPan::new())),
            ModuleKind::SurroundOutput => Processor::SurroundOutput(Smoothed::new(0.5)),
            ModuleKind::Sequencer => Processor::Sequencer(Sequencer {
                steps_per_beat: 4.0,
                length: SEQUENCER_STEPS,
                gate_length: 0.5,
                pitches: [0.0; SEQUENCER_STEPS],
                active: [true; SEQUENCER_STEPS],
                chord: SEQUENCER_CHORDS[0],
                velocity: 0.8,
                accent: 0,
                voice,
                clock: ClockReader::default(),
                cue: Cue::default(),
                playhead: Playhead::Silent,
            }),
            ModuleKind::PianoRoll => {
                let voices = choice("voices").and_then(|c| KEYBOARD_VOICES.get(c).copied());
                Processor::PianoRoll(PianoRoll::new(notes, voice, voices.unwrap_or(1)))
            }
            ModuleKind::Pattern => {
                let mut roll = PianoRoll::new(&[], voice, 1);
                roll.slot = scope;
                Processor::Pattern(roll)
            }
            ModuleKind::Scope => Processor::Scope(Scope {
                slot: scope,
                decimation: 4,
                counter: 0,
            }),
            ModuleKind::Recorder => {
                Processor::Soundtrack(Box::new(Soundtrack::new(Role::Recorder { slot: scope })))
            }
            ModuleKind::SurroundRecorder => Processor::SurroundRecorder(Recorder { slot: scope }),
            ModuleKind::Microphone => {
                Processor::Soundtrack(Box::new(Soundtrack::new(Role::Microphone { slot: scope })))
            }
            // Seule la première voix d'un module « Son » écoute le micro.
            ModuleKind::Sound => Processor::Soundtrack(Box::new(Soundtrack::new(Role::Sound {
                slot: scope.filter(|_| voice == 0),
                first: voice == 0,
            }))),
            ModuleKind::Transcriber => Processor::Transcriber(Box::new(Transcriber::new(scope))),
            // Les sous-patchs et leurs frontières disparaissent à la mise à
            // plat : ces modules ne sont jamais exécutés. Un mixeur sans
            // entrée, donc muet, tient leur place. Il tient aussi celle du
            // module « Phrases », qui ne joue rien lui-même : ses phrases
            // sont déjà dans les motifs qui les appellent. De même pour les
            // annotations.
            ModuleKind::SubPatch
            | ModuleKind::SubInput
            | ModuleKind::SubOutput
            | ModuleKind::Phrases
            | ModuleKind::Text
            | ModuleKind::Image => Processor::Mixer(Mixer::new()),
            ModuleKind::Noise => Processor::Noise(Noise::new(voice)),
            ModuleKind::Percussion => Processor::Percussion(Box::new(Percussion::new(scope))),
            ModuleKind::Sampler => Processor::Sampler(Sampler::new(sample)),
            ModuleKind::Soundtrack => Processor::Soundtrack(Box::new(Soundtrack::new(Role::File))),
            ModuleKind::Instrument | ModuleKind::DrumKit => {
                Processor::Instrument(Box::new(InstrumentVoice::new(kind == ModuleKind::DrumKit)))
            }
            ModuleKind::Delay => Processor::Delay(Delay::new()),
            ModuleKind::Reverb => Processor::Reverb(Box::new(Reverb::new())),
            ModuleKind::Distortion => Processor::Distortion(Distortion::new()),
            ModuleKind::Mixer => Processor::Mixer(Mixer::new()),
            ModuleKind::Math => Processor::Math(Math::new()),
            ModuleKind::Chorus => Processor::Chorus(Chorus::new()),
            ModuleKind::Phaser => Processor::Phaser(Phaser::new()),
            ModuleKind::Compressor => Processor::Compressor(Compressor::new()),
            ModuleKind::Wavetable => Processor::Wavetable(Wavetable::new()),
            ModuleKind::Harmonics => Processor::Harmonics(Harmonics::new()),
            ModuleKind::FilteredNoise => {
                Processor::FilteredNoise(Box::new(FilteredNoise::new(voice)))
            }
        };
        for (index, value) in params.into_iter().enumerate() {
            processor.set_param(index, value);
        }
        processor.snap();
        processor
    }

    /// Règle un paramètre, désigné par son rang dans [`ModuleKind::params`].
    /// Fait d'un module « Tempo » celui qui règle le tempo du patch.
    pub fn set_master(&mut self) {
        if let Processor::Tempo(tempo) = self {
            tempo.master = true;
        }
    }

    /// Donne ses sons à un module « Instrument » ; sans effet ailleurs.
    pub fn set_instrument(&mut self, instrument: std::sync::Arc<ear_bank::Instrument>) {
        if let Processor::Instrument(voice) = self {
            voice.set_instrument(instrument);
        }
    }

    /// Donne son fichier à une « Bande son », un micro ou un enregistreur ;
    /// sans effet ailleurs.
    pub fn set_sound(&mut self, sound: Option<std::sync::Arc<ear_sound::Loaded>>) {
        if let Processor::Soundtrack(soundtrack) = self {
            soundtrack.set_sound(sound);
        }
    }

    /// Dit à un module « Sortie MIDI » qui il est, pour signer ses notes ;
    /// sans effet ailleurs.
    pub fn set_identity(&mut self, id: crate::flatten::FlatId) {
        if let Processor::MidiOutput(output) = self {
            output.id = id;
        }
    }

    /// Donne son programme à un module qui en a un ; sans effet ailleurs.
    pub fn set_program(&mut self, segments: &[Segment]) {
        let current = match self {
            Processor::Tempo(tempo) => &mut tempo.timeline,
            Processor::Curve(curve) => &mut curve.timeline,
            _ => return,
        };
        let mut timeline = Timeline::new(segments.to_vec());
        timeline.start = current.start;
        timeline.looping = current.looping;
        *current = timeline;
    }

    /// Donne la longueur des mesures du morceau, en temps : celle des
    /// mesures d'un piano roll, et de la sortie « Mesure » d'un tempo.
    pub fn set_bar(&mut self, bar: f64) {
        match self {
            Processor::PianoRoll(roll) => {
                roll.bar = bar.max(f64::EPSILON);
                roll.length = roll.bar * roll.bars;
            }
            Processor::Tempo(tempo) => tempo.bar = bar.max(f64::EPSILON),
            _ => {}
        }
    }

    /// Donne ses notes à un module « Motif » ou « Percussions » (`notes` trié par début, sur
    /// une boucle de `length` temps, réparties entre `voices` voix) ; sans
    /// effet ailleurs.
    pub fn set_pattern(&mut self, notes: &[ClipNote], length: f64, voices: usize, voice: usize) {
        if let Processor::Pattern(roll) = self {
            let fresh = PianoRoll::new(notes, voice, voices);
            roll.expressions = fresh.expressions;
            roll.notes = fresh.notes;
            roll.longest = fresh.longest;
            roll.length = length.max(f64::EPSILON);
        }
        if let Processor::Percussion(percussion) = self {
            percussion.set_pattern(notes, length);
        }
    }

    /// Donne à un module « Motif » les variations de ses notes, dans l'ordre
    /// de celles données à [`Processor::set_pattern`] ; sans effet ailleurs.
    pub fn set_expressions(
        &mut self,
        notes: &[ClipNote],
        expressions: &[Option<Arc<Expression>>],
        voices: usize,
        voice: usize,
    ) {
        if let Processor::Pattern(roll) = self {
            roll.express(notes, expressions, voice, voices);
        }
    }

    /// Dit à un module qui peut attendre son départ s'il l'attend, les
    /// endroits où il est donné d'avance, en temps (voir
    /// [`ear_patch::Cues`]), le texte lancé selon la mesure et la division
    /// où un départ prend effet ; sans effet ailleurs.
    pub fn set_cues(
        &mut self,
        cued: bool,
        zones: &[(f64, f64)],
        texts: &[CueText],
        bar: f64,
        grain: f64,
    ) {
        if let Some(cue) = self.cue_mut() {
            cue.set(cued, zones, texts, bar, grain);
        }
    }

    /// Tient le départ du module depuis le groupe de sa piste ou son bouton
    /// de la « Box » (voir [`ear_patch::TrackStart`]) ; sans effet ailleurs.
    pub fn set_launch(&mut self, launch: bool) {
        if let Some(cue) = self.cue_mut() {
            cue.set_launch(launch);
        }
    }

    /// Où en est le module, s'il attend un départ ou tourne en boucle (voir
    /// [`Playhead`]).
    pub fn playhead(&self) -> Playhead {
        match self {
            Processor::Pattern(roll) | Processor::PianoRoll(roll) => roll.playhead,
            Processor::Sequencer(sequencer) => sequencer.playhead,
            Processor::Percussion(percussion) => percussion.playhead,
            Processor::Soundtrack(soundtrack) => soundtrack.playhead,
            Processor::Tempo(tempo) => tempo.playhead,
            Processor::Curve(curve) => curve.playhead,
            Processor::Sampler(sampler) => sampler.playhead(),
            _ => Playhead::Silent,
        }
    }

    /// Annule un départ pas encore parti (voir [`Cue::cancel`]).
    pub fn cancel_cue(&mut self) {
        if let Some(cue) = self.cue_mut() {
            cue.cancel();
        }
    }

    /// Le départ d'un module qui peut l'attendre.
    fn cue_mut(&mut self) -> Option<&mut Cue> {
        match self {
            Processor::Pattern(roll) | Processor::PianoRoll(roll) => Some(&mut roll.cue),
            Processor::Sequencer(sequencer) => Some(&mut sequencer.cue),
            Processor::Percussion(percussion) => Some(&mut percussion.cue),
            Processor::Soundtrack(soundtrack) => Some(&mut soundtrack.cue),
            _ => None,
        }
    }

    /// Fait entendre `note` seule par un « Motif » (voir
    /// [`PianoRoll::sound`]) ; les autres modules l'ignorent.
    pub fn sound(&mut self, note: u8, samples: u32) {
        if let Processor::Pattern(roll) = self {
            roll.sound(note, samples);
        }
    }

    pub fn set_param(&mut self, index: usize, value: f32) {
        with_module!(self, module => return module.set_param(index, value), _ => {});
        if let Processor::Sequencer(sequencer) = self {
            let step = index.wrapping_sub(SEQUENCER_FIRST_STEP_PARAM);
            match index {
                0 => {
                    let rate = SEQUENCER_RATES.get(value.round() as usize);
                    sequencer.steps_per_beat = rate.map_or(4.0, |&(_, steps)| steps);
                }
                1 => sequencer.length = (value.round() as usize).clamp(1, SEQUENCER_STEPS),
                2 => sequencer.gate_length = f64::from(value),
                _ if step < SEQUENCER_STEPS => sequencer.pitches[step] = value,
                _ if step < 2 * SEQUENCER_STEPS => {
                    sequencer.active[step - SEQUENCER_STEPS] = value >= 0.5;
                }
                _ if step == 2 * SEQUENCER_STEPS => {
                    let chord = SEQUENCER_CHORDS.get(value.round() as usize);
                    sequencer.chord = chord.copied().unwrap_or(SEQUENCER_CHORDS[0]);
                }
                _ if step == 2 * SEQUENCER_STEPS + 1 => sequencer.velocity = value.clamp(0.0, 1.0),
                _ if step == 2 * SEQUENCER_STEPS + 2 => {
                    // Aucun, le premier pas, un sur deux, un sur quatre.
                    sequencer.accent = [0, SEQUENCER_STEPS, 2, 4][(value.round() as usize).min(3)];
                }
                _ if step == 2 * SEQUENCER_STEPS + 4 => sequencer.cue.set_live(value >= 0.5),
                _ => {}
            }
            return;
        }
        match (self, index) {
            (Processor::Scope(scope), 0) => {
                let decimation = SCOPE_DECIMATIONS.get(value.round() as usize).copied();
                scope.decimation = decimation.unwrap_or(4).max(1);
            }
            (Processor::PianoRoll(roll), 0) => {
                let bars = PIANO_ROLL_BARS.get(value.round() as usize).copied();
                roll.bars = bars.unwrap_or(1) as f64;
                roll.length = roll.bar * roll.bars;
            }
            (Processor::Pattern(roll), 0) => roll.gate = f64::from(value).clamp(0.0, 1.0),
            (Processor::Pattern(roll), 1) => roll.transpose = value.round(),
            (Processor::Pattern(roll), 5) | (Processor::PianoRoll(roll), 3) => {
                roll.cue.set_live(value >= 0.5);
            }
            (Processor::Tempo(tempo), 0) => tempo.timeline.start = value,
            (Processor::Tempo(tempo), 1) => tempo.timeline.looping = value >= 0.5,
            (Processor::Curve(curve), 0) => curve.timeline.looping = value >= 0.5,
            (Processor::Keyboard(k), 0) => k.octave = value - KEYBOARD_OCTAVE_CENTER,
            (Processor::MidiInput(m), 0) => m.keys.octave = value - KEYBOARD_OCTAVE_CENTER,
            (Processor::MidiInput(m), 3) => m.channel = (value.round() as u8).checked_sub(1),
            (Processor::MidiInput(m), 4) => m.range = value,
            (Processor::MidiOutput(m), 3) => m.level = value,
            (Processor::MidiOutput(m), 4) => m.octave = value.round() - KEYBOARD_OCTAVE_CENTER,
            (Processor::Oscillator(o), 0) => o.waveform = Waveform::from_param(value),
            (Processor::Oscillator(o), 1) => {
                o.tune = value;
                o.update_detune();
            }
            (Processor::Oscillator(o), 2) => {
                o.fine = value;
                o.update_detune();
            }
            (Processor::Oscillator(o), 3) => o.fm.set(value),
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
            (Processor::Output(volume) | Processor::SurroundOutput(volume), 0) => volume.set(value),
            (Processor::SurroundPan(pan), index) => pan.set_param(index, value),
            (Processor::Pan(position), 0) => position.set(value),
            (Processor::Transcriber(t), 0) => t.threshold = value,
            (Processor::Transcriber(t), 1) => t.hold = value.max(0.0),
            _ => {}
        }
    }

    /// Présente chaque paramètre lissé du module.
    fn for_each_smoothed(&mut self, f: &mut dyn FnMut(&mut Smoothed)) {
        match self {
            Processor::Oscillator(o) => {
                f(&mut o.detune);
                f(&mut o.fm);
            }
            Processor::Filter(filter) => {
                f(&mut filter.cutoff);
                f(&mut filter.resonance);
            }
            Processor::MidiInput(midi) => {
                f(&mut midi.bend);
                f(&mut midi.modulation);
            }
            Processor::Keyboard(_)
            | Processor::MidiOutput(_)
            | Processor::Tempo(_)
            | Processor::Sequencer(_)
            | Processor::PianoRoll(_)
            | Processor::Pattern(_)
            | Processor::Scope(_)
            | Processor::SurroundRecorder(_)
            | Processor::Envelope(_) => {}
            Processor::Lfo(l) => f(&mut l.depth),
            Processor::Vca(s)
            | Processor::Output(s)
            | Processor::SurroundOutput(s)
            | Processor::Pan(s) => f(s),
            Processor::SurroundPan(pan) => pan.smoothed(f),
            _ => {}
        }
        with_module!(self, module => module.smoothed(f), _ => {});
    }

    fn snap(&mut self) {
        self.for_each_smoothed(&mut Smoothed::snap);
    }

    /// Adapte le module à la fréquence d'échantillonnage.
    pub fn prepare(&mut self, sample_rate: f32) {
        self.for_each_smoothed(&mut |s| s.prepare(sample_rate));
        if let Processor::Transcriber(transcriber) = self {
            transcriber.prepare(sample_rate);
        }
        if let Processor::SurroundPan(pan) = self {
            pan.prepare(sample_rate);
        }
        with_module!(self, module => module.prepare(sample_rate), _ => {});
    }

    /// Reprend l'état (phase, mémoire du filtre, niveau d'enveloppe…) du
    /// traitement qui occupait ce nœud dans l'ancien graphe, pour que le son
    /// continue sans rupture. Les réglages restent ceux du nouveau graphe.
    pub fn adopt(&mut self, old: &Processor) {
        match (self, old) {
            (Processor::Oscillator(new), Processor::Oscillator(old)) => {
                new.phase = old.phase;
                new.detune.adopt(&old.detune);
                new.fm.adopt(&old.fm);
            }
            (Processor::Filter(new), Processor::Filter(old)) => {
                new.ic1 = old.ic1;
                new.ic2 = old.ic2;
                new.cutoff.adopt(&old.cutoff);
                new.resonance.adopt(&old.resonance);
            }
            (Processor::Keyboard(new), Processor::Keyboard(old)) => new.adopt(old),
            (Processor::MidiInput(new), Processor::MidiInput(old)) => new.adopt(old),
            (Processor::MidiOutput(new), Processor::MidiOutput(old)) => new.adopt(old),
            (Processor::Curve(new), Processor::Curve(old)) => new.adopt(old),
            (Processor::Tempo(new), Processor::Tempo(old)) => {
                // Le programme a pu changer : la lecture y reste où elle en est.
                new.timeline.adopt(&old.timeline);
                new.was_playing = old.was_playing;
                new.beats = old.beats;
            }
            (Processor::PianoRoll(new), Processor::PianoRoll(old))
            | (Processor::Pattern(new), Processor::Pattern(old)) => {
                // Les notes ont pu changer : seule la hauteur tenue se reprend.
                new.pitch = old.pitch;
                new.velocity = old.velocity;
                new.controls = old.controls;
                new.volume = old.volume;
                new.pan = old.pan;
                // Une note en cours garde son vibrato là où il en est.
                (new.begun, new.since, new.age) = (old.begun, old.since, old.age);
                new.heard = old.heard;
                new.clock = old.clock.clone();
                new.cue.adopt(&old.cue);
            }
            (Processor::Sequencer(new), Processor::Sequencer(old)) => {
                new.clock = old.clock.clone();
                new.cue.adopt(&old.cue);
            }
            (Processor::Envelope(new), Processor::Envelope(old)) => {
                new.stage = old.stage;
                new.level = old.level;
                new.gate = old.gate;
                new.velocity = old.velocity;
            }
            (Processor::Lfo(new), Processor::Lfo(old)) => {
                new.phase = old.phase;
                new.depth.adopt(&old.depth);
            }
            (Processor::Vca(new), Processor::Vca(old))
            | (Processor::Output(new), Processor::Output(old))
            | (Processor::SurroundOutput(new), Processor::SurroundOutput(old))
            | (Processor::Pan(new), Processor::Pan(old)) => new.adopt(old),
            (Processor::SurroundPan(new), Processor::SurroundPan(old)) => new.adopt(old),
            (Processor::Transcriber(new), Processor::Transcriber(old)) => new.adopt(old),
            (Processor::Noise(new), Processor::Noise(old)) => new.adopt(old),
            (Processor::Percussion(new), Processor::Percussion(old)) => new.adopt(old),
            (Processor::Sampler(new), Processor::Sampler(old)) => new.adopt(old),
            (Processor::Instrument(new), Processor::Instrument(old)) => new.adopt(old),
            (Processor::Delay(new), Processor::Delay(old)) => new.adopt(old),
            (Processor::Reverb(new), Processor::Reverb(old)) => new.adopt(old),
            (Processor::Distortion(new), Processor::Distortion(old)) => new.adopt(old),
            (Processor::Mixer(new), Processor::Mixer(old)) => new.adopt(old),
            (Processor::Math(new), Processor::Math(old)) => new.adopt(old),
            (Processor::Chorus(new), Processor::Chorus(old)) => new.adopt(old),
            (Processor::Phaser(new), Processor::Phaser(old)) => new.adopt(old),
            (Processor::Compressor(new), Processor::Compressor(old)) => new.adopt(old),
            (Processor::Wavetable(new), Processor::Wavetable(old)) => new.adopt(old),
            (Processor::Harmonics(new), Processor::Harmonics(old)) => new.adopt(old),
            (Processor::FilteredNoise(new), Processor::FilteredNoise(old)) => new.adopt(old),
            (Processor::Soundtrack(new), Processor::Soundtrack(old)) => new.adopt(old),
            _ => {}
        }
    }

    /// Reprend, après une absence de `from` à `to`, la place dans le temps
    /// d'un module que l'ancien graphe ne calculait plus. Le reste de l'état
    /// est oublié : ni fin d'écho, ni note d'avant la coupure.
    pub fn resume(&mut self, old: &Processor, from: &Played, to: &Played) {
        let restarted = from.starts != to.starts;
        let kept = |clock: &ClockReader| match restarted {
            true => ClockReader::default(),
            false => clock.clone(),
        };
        match (self, old) {
            (Processor::Curve(new), Processor::Curve(old)) => {
                new.adopt(old);
                new.catch_up(from, to);
            }
            (Processor::PianoRoll(new), Processor::PianoRoll(old))
            | (Processor::Pattern(new), Processor::Pattern(old)) => new.clock = kept(&old.clock),
            (Processor::Sequencer(new), Processor::Sequencer(old)) => {
                new.clock = kept(&old.clock);
            }
            (Processor::Percussion(new), Processor::Percussion(old)) => {
                new.clock = kept(&old.clock);
            }
            (Processor::Soundtrack(new), Processor::Soundtrack(old)) => {
                new.clock = kept(&old.clock);
            }
            _ => {}
        }
    }

    /// Reprend, dans le même graphe, après une absence de `from` à `to` : le
    /// module garde sa place dans le temps et oublie le reste (voir
    /// [`Processor::resume`]).
    pub fn wake(&mut self, from: &Played, to: &Played) {
        if let Processor::Curve(curve) = self {
            curve.catch_up(from, to);
            return;
        }
        self.reset();
        if from.starts != to.starts {
            match self {
                Processor::PianoRoll(roll) | Processor::Pattern(roll) => {
                    roll.clock = ClockReader::default();
                }
                Processor::Sequencer(sequencer) => sequencer.clock = ClockReader::default(),
                Processor::Percussion(percussion) => percussion.clock = ClockReader::default(),
                Processor::Soundtrack(soundtrack) => soundtrack.clock = ClockReader::default(),
                _ => {}
            }
        }
    }

    /// Valeur qu'a vraiment le réglage que déplace une entrée du module (voir
    /// [`crate::meters::shifting_input`]) quand elle reçoit `signal`, limites
    /// non comprises.
    pub fn shifted(&self, signal: f32) -> Option<f32> {
        Some(match self {
            Processor::Filter(f) => f.shifted(f.cutoff.target(), signal),
            Processor::Pan(position) => position.target() + signal,
            Processor::SurroundPan(pan) => pan.shifted(signal),
            Processor::Wavetable(wavetable) => wavetable.shifted(signal),
            _ => return None,
        })
    }

    /// Remet l'état à zéro, sans toucher aux réglages.
    pub fn reset(&mut self) {
        match self {
            Processor::Oscillator(o) => o.phase = 0.0,
            Processor::Filter(f) => {
                f.ic1 = 0.0;
                f.ic2 = 0.0;
            }
            Processor::Keyboard(k) => {
                k.seen_trigger = None;
                k.held = false;
            }
            Processor::MidiInput(midi) => {
                midi.keys.seen_trigger = None;
                midi.keys.held = false;
                midi.last = Voice::default();
            }
            Processor::Envelope(e) => {
                e.stage = Stage::Idle;
                e.level = 0.0;
                e.gate = false;
            }
            Processor::Lfo(l) => l.phase = 0.0,
            Processor::Tempo(tempo) => {
                tempo.timeline.restart();
                tempo.was_playing = false;
            }
            Processor::Curve(curve) => {
                curve.timeline.restart();
                curve.running = false;
                curve.was_playing = false;
            }
            Processor::PianoRoll(roll) | Processor::Pattern(roll) => {
                roll.playing = None;
                roll.pitch = 0.0;
                roll.velocity = 1.0;
                roll.controls = [0.0; 3];
                roll.cue.reset();
            }
            Processor::Sequencer(sequencer) => sequencer.cue.reset(),
            Processor::Transcriber(transcriber) => transcriber.reset(),
            Processor::SurroundPan(pan) => pan.reset(),
            _ => {}
        }
        with_module!(self, module => module.reset(), _ => {});
        self.snap();
    }

    /// Calcule un bloc de `len` échantillons. `inputs[i]` est la somme des
    /// câbles arrivant sur l'entrée `i`, et `connected[i]` dit si au moins un
    /// câble y arrive. `outputs` contient un tampon par sortie du module (un
    /// seul pour un module sans sortie, qui y écrit ce qu'il envoie au mix).
    pub fn process(
        &mut self,
        ctx: &Context,
        inputs: &[[f32; MAX_BLOCK]; MAX_INPUTS],
        connected: [bool; MAX_INPUTS],
        outputs: &mut [[f32; MAX_BLOCK]],
        len: usize,
    ) {
        if let Processor::Curve(curve) = self {
            let trigger = connected[0].then(|| &inputs[0][..len]);
            curve.process(ctx, trigger, &mut outputs[0][..len]);
            return;
        }
        if let Processor::Tempo(tempo) = self {
            if let [beat, bar, position, ..] = outputs {
                tempo.process(ctx, &mut beat[..len], &mut bar[..len], &mut position[..len]);
            }
            return;
        }
        if let Processor::MidiInput(midi) = self {
            if let Some(outputs) = outputs.first_chunk_mut::<4>() {
                midi.process(ctx, outputs.each_mut().map(|out| &mut out[..len]));
            }
            return;
        }
        if let Processor::MidiOutput(midi) = self {
            outputs[0][..len].fill(0.0);
            let velocity = connected[2].then(|| &inputs[2][..len]);
            midi.process(ctx, &inputs[1][..len], &inputs[0][..len], velocity);
            return;
        }
        if let Processor::Transcriber(transcriber) = self {
            if let [pitch, gate, velocity, ..] = outputs {
                let clock = connected[1].then(|| &inputs[1][..len]);
                transcriber.process(
                    ctx,
                    &inputs[0][..len],
                    clock,
                    &mut pitch[..len],
                    &mut gate[..len],
                    &mut velocity[..len],
                );
            }
            return;
        }
        // Modules à six canaux (5.1).
        if matches!(
            self,
            Processor::SurroundPan(_) | Processor::SurroundOutput(_)
        ) {
            let Some(outputs) = outputs.first_chunk_mut::<CHANNELS>() else {
                return;
            };
            match self {
                Processor::SurroundPan(pan) => {
                    let turn = connected[1].then(|| &inputs[1][..len]);
                    pan.process(&inputs[0][..len], turn, outputs);
                }
                Processor::SurroundOutput(volume) => {
                    for i in 0..len {
                        let volume = volume.next();
                        for (out, input) in outputs.iter_mut().zip(inputs) {
                            out[i] = input[i] * volume;
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        // Sources de notes : hauteur et gate, puis les sorties du Motif.
        if matches!(
            self,
            Processor::Keyboard(_)
                | Processor::Sequencer(_)
                | Processor::PianoRoll(_)
                | Processor::Pattern(_)
        ) {
            let [pitch, gate, extras @ ..] = outputs else {
                return;
            };
            let (pitch, gate) = (&mut pitch[..len], &mut gate[..len]);
            let clock = connected[0].then(|| &inputs[0][..len]);
            match self {
                Processor::Keyboard(keyboard) => {
                    if let [velocity, ..] = extras {
                        keyboard.process(ctx.voice, pitch, gate, &mut velocity[..len]);
                    }
                }
                Processor::Sequencer(sequencer) => {
                    if let [velocity, ..] = extras {
                        sequencer.process(ctx, clock, pitch, gate, &mut velocity[..len]);
                    }
                }
                Processor::PianoRoll(roll) | Processor::Pattern(roll) => {
                    roll.process(ctx, clock, pitch, gate, extras);
                }
                _ => {}
            }
            return;
        }
        // Modules à deux canaux : gauche et droite.
        if matches!(
            self,
            Processor::Output(_)
                | Processor::Pan(_)
                | Processor::Reverb(_)
                | Processor::Chorus(_)
                | Processor::Soundtrack(_)
        ) && let [left, right, ..] = outputs
        {
            let (left, right) = (&mut left[..len], &mut right[..len]);
            match self {
                Processor::Output(volume) => {
                    // Sans câble à droite, la gauche alimente les deux canaux.
                    let source = if connected[1] { &inputs[1] } else { &inputs[0] };
                    for (i, (left, right)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                        let volume = volume.next();
                        *left = inputs[0][i] * volume;
                        *right = source[i] * volume;
                    }
                }
                Processor::Pan(position) => {
                    for (i, (left, right)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                        // Puissance constante : au centre, chaque canal est à -3 dB.
                        let modulation = if connected[1] { inputs[1][i] } else { 0.0 };
                        let position = (position.next() + modulation).clamp(-1.0, 1.0);
                        let angle = (position + 1.0) * PI / 4.0;
                        *left = inputs[0][i] * angle.cos();
                        *right = inputs[0][i] * angle.sin();
                    }
                }
                other => {
                    with_module!(
                        other,
                        module => module.process_stereo(ctx, inputs, connected, left, right),
                        _ => {}
                    );
                }
            }
            return;
        }
        let Some(out) = outputs.first_mut() else {
            return;
        };
        let out = &mut out[..len];
        with_module!(
            self,
            module => return module.process(ctx, inputs, connected, out),
            _ => {}
        );
        match self {
            Processor::Scope(scope) => {
                // Pas de sortie : le tampon du module reste muet.
                out.fill(0.0);
                scope.process(ctx, &inputs[0][..len]);
            }
            Processor::SurroundRecorder(recorder) => {
                out.fill(0.0);
                if let (Some(slot), Some(meters)) = (recorder.slot, ctx.meters) {
                    let channels: [&[f32]; CHANNELS] = std::array::from_fn(|c| &inputs[c][..len]);
                    meters.push_record(slot, channels);
                }
            }
            Processor::Oscillator(o) => o.process(ctx, &inputs[0], &inputs[1], out),
            Processor::Filter(f) => {
                let modulation = connected[1].then_some(&inputs[1][..]);
                f.process(ctx, &inputs[0], modulation, out);
            }
            Processor::Envelope(e) => {
                let velocity = connected[1].then_some(&inputs[1][..]);
                e.process(ctx, &inputs[0], velocity, out);
            }
            Processor::Lfo(l) => l.process(ctx, out),
            Processor::Vca(gain) => {
                for (i, out) in out.iter_mut().enumerate() {
                    let level = if connected[1] { inputs[1][i] } else { 1.0 };
                    *out = inputs[0][i] * gain.next() * level;
                }
            }
            // Traités plus haut : `with_module!` et modules à deux canaux.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Hauteur, en octaves depuis le do central, d'une note MIDI.
    fn pitch_of(note: f32) -> f32 {
        (note - REFERENCE_NOTE) / 12.0
    }

    /// Fait tourner un module avec des entrées constantes et renvoie ses
    /// sorties (la seconde est vide pour un module à une sortie).
    fn run_all(
        processor: &mut Processor,
        voice: &Voice,
        input: f32,
        modulation: Option<f32>,
        n: usize,
    ) -> [Vec<f32>; 2] {
        let ctx = Context {
            sample_rate: SR,
            voice,
            transport: &Transport::default(),
            meters: None,
        };
        let mut inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        inputs[0] = [input; MAX_BLOCK];
        inputs[1] = [modulation.unwrap_or(0.0); MAX_BLOCK];
        let mut connected = [false; MAX_INPUTS];
        (connected[0], connected[1]) = (true, modulation.is_some());
        let mut result = [Vec::new(), Vec::new()];
        while result[0].len() < n {
            let mut outputs = [[0.0; MAX_BLOCK]; MAX_OUTPUTS];
            processor.process(&ctx, &inputs, connected, &mut outputs, MAX_BLOCK);
            result[0].extend_from_slice(&outputs[0]);
            result[1].extend_from_slice(&outputs[1]);
        }
        result.iter_mut().for_each(|r| r.truncate(n));
        result
    }

    fn run(processor: &mut Processor, input: f32, modulation: Option<f32>, n: usize) -> Vec<f32> {
        let [first, _] = run_all(processor, &Voice::default(), input, modulation, n);
        first
    }

    fn make(kind: ModuleKind, overrides: &[(&str, f32)]) -> Processor {
        let params = kind.params().iter().map(|p| {
            overrides
                .iter()
                .find(|(id, _)| *id == p.id)
                .map_or(p.default, |&(_, v)| v)
        });
        let mut processor = Processor::new(kind, params, 0, None, &[], None);
        processor.prepare(SR);
        processor
    }

    fn rising_crossings(signal: &[f32]) -> usize {
        signal
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count()
    }

    #[test]
    fn the_clock_reader_counts_the_turns_of_the_position() {
        let mut clock = ClockReader::default();
        assert_eq!(clock.beats(0.0, true), 0.0);
        assert_eq!(clock.beats(255.5, true), 255.5);
        // La position repart de zéro : un tour de plus.
        assert_eq!(clock.beats(0.25, true), 256.25);
        // Une lecture relancée repart du début.
        clock.beats(0.0, false);
        assert_eq!(clock.beats(0.0, true), 0.0);
    }

    #[test]
    fn keyboard_outputs_the_pitch_and_gate_of_the_voice() {
        let mut keyboard = make(ModuleKind::Keyboard, &[]);
        let idle = Voice::default();
        let [pitch, gate] = run_all(&mut keyboard, &idle, 0.0, None, 64);
        assert!(pitch.iter().all(|&p| p == 0.0), "do central au repos");
        assert!(gate.iter().all(|&g| g == 0.0));

        // La 4, une touche enfoncée.
        let a4 = Voice {
            note: 69.0,
            gate: true,
            trigger: 1,
            ..Voice::default()
        };
        let [pitch, gate] = run_all(&mut keyboard, &a4, 0.0, None, 64);
        assert!(pitch.iter().all(|&p| p == 0.75));
        assert!(gate.iter().all(|&g| g == 1.0));

        // Nouvelle note sans relâcher : le gate retombe un échantillon.
        let a5 = Voice {
            note: 81.0,
            trigger: 2,
            ..a4
        };
        let [pitch, gate] = run_all(&mut keyboard, &a5, 0.0, None, 128);
        assert_eq!(pitch[0], 1.75);
        assert_eq!(gate[0], 0.0);
        assert!(gate[1..].iter().all(|&g| g == 1.0));
    }

    /// Fait tourner un séquenceur pendant `n` échantillons de lecture.
    fn run_sequencer(sequencer: &mut Processor, transport: Transport, n: usize) -> [Vec<f32>; 2] {
        let voice = Voice::default();
        let inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        let mut result = [Vec::new(), Vec::new()];
        let mut transport = transport;
        while result[0].len() < n {
            let ctx = Context {
                sample_rate: SR,
                voice: &voice,
                transport: &transport,
                meters: None,
            };
            let mut outputs = [[0.0; MAX_BLOCK]; MAX_OUTPUTS];
            sequencer.process(&ctx, &inputs, [false; MAX_INPUTS], &mut outputs, MAX_BLOCK);
            result[0].extend_from_slice(&outputs[0]);
            result[1].extend_from_slice(&outputs[1]);
            if transport.playing {
                transport.beats += transport.tempo / 60.0 / f64::from(SR) * MAX_BLOCK as f64;
            }
        }
        result
    }

    /// Sortie « Vélocité » d'une source de notes, en lecture depuis le début.
    fn velocity_out(source: &mut Processor, voice: &Voice, n: usize) -> Vec<f32> {
        let inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        let mut result = Vec::new();
        let mut transport = Transport {
            playing: true,
            tempo: 120.0,
            beats: 0.0,
        };
        while result.len() < n {
            let ctx = Context {
                sample_rate: SR,
                voice,
                transport: &transport,
                meters: None,
            };
            let mut outputs = [[0.0; MAX_BLOCK]; MAX_OUTPUTS];
            source.process(&ctx, &inputs, [false; MAX_INPUTS], &mut outputs, MAX_BLOCK);
            result.extend_from_slice(&outputs[2]);
            transport.beats += transport.tempo / 60.0 / f64::from(SR) * MAX_BLOCK as f64;
        }
        result
    }

    #[test]
    fn note_sources_give_the_velocity_of_their_notes() {
        // Le clavier : la force de la frappe.
        let soft = Voice {
            gate: true,
            velocity: 0.25,
            ..Voice::default()
        };
        let mut keyboard = make(ModuleKind::Keyboard, &[]);
        assert_eq!(velocity_out(&mut keyboard, &soft, 64)[10], 0.25);

        // Le séquenceur, en croches : son réglage, et 1 sur un pas accentué.
        let idle = Voice::default();
        let step = 12_000;
        let steps = |accent: f32| {
            let settings = [("rate", 1.0), ("velocity", 0.5), ("accent", accent)];
            let mut sequencer = make(ModuleKind::Sequencer, &settings);
            let velocity = velocity_out(&mut sequencer, &idle, 9 * step);
            (0..9).map(|i| velocity[i * step + 10]).collect::<Vec<_>>()
        };
        assert_eq!(steps(0.0), [0.5; 9]);
        assert_eq!(steps(1.0), [1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 1.0]);
        assert_eq!(steps(2.0), [1.0, 0.5, 1.0, 0.5, 1.0, 0.5, 1.0, 0.5, 1.0]);
        assert_eq!(steps(3.0), [1.0, 0.5, 0.5, 0.5, 1.0, 0.5, 0.5, 0.5, 1.0]);

        // Le piano roll : la vélocité de chaque note, tenue ensuite.
        let note = |start, velocity| ClipNote {
            start,
            length: 0.5,
            note: 60,
            velocity,
            controls: [0.0; 3],
        };
        let notes = [note(0.0, 0.3), note(1.0, 0.9)];
        let mut roll = Processor::new(
            ModuleKind::PianoRoll,
            [0.0].into_iter(),
            0,
            None,
            &notes,
            None,
        );
        roll.prepare(SR);
        let velocity = velocity_out(&mut roll, &idle, 48_000);
        let beat = 24_000;
        assert_eq!(
            [velocity[100], velocity[beat - 100], velocity[beat + 100]],
            [0.3, 0.3, 0.9]
        );
    }

    #[test]
    fn a_pattern_plays_the_variations_of_its_notes() {
        // À 120 à la noire, une mesure de deux secondes : la première note
        // monte de deux demi-tons en s'éteignant, la seconde vibre après un
        // quart de seconde, à droite.
        let text = "c3:b(0..2):vol(1..0) c3:vib(1,4,0.25):pan1";
        let pattern = ear_patch::parse_pattern(text, 0).unwrap();
        let (notes, expressions) = pattern.performed(0.0, 0);
        let mut roll = Processor::new(
            ModuleKind::Pattern,
            ModuleKind::Pattern.params().iter().map(|p| p.default),
            0,
            None,
            &[],
            None,
        );
        roll.prepare(SR);
        roll.set_pattern(&notes, pattern.length(), 1, 0);
        roll.set_expressions(&notes, &expressions, 1, 0);
        let voice = Voice::default();
        let inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        let mut transport = Transport {
            playing: true,
            tempo: 120.0,
            beats: 0.0,
        };
        let (mut pitch, mut volume, mut pan) = (Vec::new(), Vec::new(), Vec::new());
        while pitch.len() < 96_000 {
            let ctx = Context {
                sample_rate: SR,
                voice: &voice,
                transport: &transport,
                meters: None,
            };
            let mut outputs = [[0.0; MAX_BLOCK]; MAX_OUTPUTS];
            roll.process(&ctx, &inputs, [false; MAX_INPUTS], &mut outputs, MAX_BLOCK);
            pitch.extend_from_slice(&outputs[0]);
            volume.extend_from_slice(&outputs[6]);
            pan.extend_from_slice(&outputs[7]);
            transport.beats += 2.0 / f64::from(SR) * MAX_BLOCK as f64;
        }
        // Demi-tons au-dessus du do 3.
        let semitones = |at: usize| (pitch[at] + 1.0) * 12.0;
        let second = SR as usize;
        assert!((semitones(second / 2) - 1.0).abs() < 1e-3);
        assert!((volume[second / 2] - 0.5).abs() < 1e-3);
        assert_eq!((pan[second / 2], pan[second * 3 / 2]), (0.0, 1.0));
        assert_eq!(volume[second + 10], 1.0);
        // Droite pendant le retard, puis en haut un quart d'ondulation après.
        assert!(semitones(second + second / 8).abs() < 1e-3);
        let top = second + second / 4 + second / 16;
        assert!((semitones(top) - 1.0).abs() < 0.01, "{}", semitones(top));
    }

    #[test]
    fn sequencer_steps_through_its_notes_in_time_with_the_tempo() {
        // Croches à 120 à la noire : un pas toutes les 12 000 échantillons.
        let mut sequencer = make(
            ModuleKind::Sequencer,
            &[
                ("rate", 1.0),
                ("steps", 4.0),
                ("gate", 0.5),
                ("pitch1", 0.0),
                ("pitch2", 12.0),
                ("pitch3", -12.0),
                ("pitch4", 6.0),
                ("on3", 0.0),
            ],
        );
        let playing = Transport {
            playing: true,
            tempo: 120.0,
            beats: 0.0,
        };
        let [pitch, gate] = run_sequencer(&mut sequencer, playing, 60_000);
        let step = 12_000;
        let pitches: Vec<f32> = (0..5).map(|i| pitch[i * step + 10]).collect();
        assert_eq!(pitches, [0.0, 1.0, -1.0, 0.5, 0.0], "retour au pas 1");
        // Gate ouvert la première moitié du pas, fermé la seconde.
        assert_eq!(gate[10], 1.0);
        assert_eq!(gate[step / 2 - 10], 1.0);
        assert_eq!(gate[step / 2 + 10], 0.0);
        assert_eq!(gate[step + 10], 1.0);
        // Le pas 3 est désactivé.
        assert!(gate[2 * step..3 * step].iter().all(|&g| g == 0.0));
    }

    #[test]
    fn sequencer_follows_the_host_position_and_waits_when_stopped() {
        let mut sequencer = make(ModuleKind::Sequencer, &[("rate", 0.0), ("pitch3", 5.0)]);
        // À l'arrêt : gate fermé.
        let stopped = Transport {
            playing: false,
            tempo: 120.0,
            beats: 2.25,
        };
        let [pitch, gate] = run_sequencer(&mut sequencer, stopped, 256);
        assert!(gate.iter().all(|&g| g == 0.0));
        assert!((pitch[0] - 5.0 / 12.0).abs() < 1e-6, "troisième noire");
        // En lecture depuis la même position : le troisième pas joue.
        let playing = Transport {
            playing: true,
            ..stopped
        };
        let [_, gate] = run_sequencer(&mut sequencer, playing, 256);
        assert!(gate.iter().all(|&g| g == 1.0));
    }

    #[test]
    fn piano_roll_gives_each_note_of_a_chord_its_own_voice() {
        let note = |start, length, note| ClipNote {
            start,
            length,
            note,
            velocity: 1.0,
            controls: [0.0; 3],
        };
        // Un accord de trois notes, puis une note seule.
        let notes = [
            note(0.0, 1.0, 60),
            note(0.0, 1.0, 64),
            note(0.0, 1.0, 67),
            note(2.0, 1.0, 72),
        ];
        let playing = Transport {
            playing: true,
            tempo: 120.0,
            beats: 0.0,
        };
        // Paramètres : une mesure, puis le nombre de voix (2 → quatre voix).
        let voice = |voice: usize, voices: f32| {
            let params = [0.0, voices].into_iter();
            let mut roll = Processor::new(ModuleKind::PianoRoll, params, voice, None, &notes, None);
            roll.prepare(SR);
            run_sequencer(&mut roll, playing, 96_000)
        };
        let at_chord = 100;
        let at_single = 2 * 24_000 + 100;
        for (index, semitones) in [0.0, 4.0, 7.0].into_iter().enumerate() {
            let [pitch, gate] = voice(index, 2.0);
            assert_eq!((pitch[at_chord], gate[at_chord]), (semitones / 12.0, 1.0));
        }
        // La note seule reprend la première voix libre ; la quatrième voix
        // n'a rien à jouer.
        let [pitch, gate] = voice(0, 2.0);
        assert_eq!((pitch[at_single], gate[at_single]), (1.0, 1.0));
        let [_, gate] = voice(1, 2.0);
        assert_eq!(gate[at_single], 0.0);
        let [_, gate] = voice(3, 2.0);
        assert!(gate.iter().all(|&g| g == 0.0));

        // À une voix, la dernière note de l'accord l'emporte, comme avant.
        let [pitch, gate] = voice(0, 0.0);
        assert_eq!((pitch[at_chord], gate[at_chord]), (7.0 / 12.0, 1.0));

        // Deux voix pour trois notes : la troisième reprend la plus ancienne.
        let [pitch, _] = voice(0, 1.0);
        assert_eq!(pitch[at_chord], 7.0 / 12.0);
        let [pitch, _] = voice(1, 1.0);
        assert_eq!(pitch[at_chord], 4.0 / 12.0);
    }

    #[test]
    fn sequencer_chord_spreads_its_notes_over_the_voices() {
        let playing = Transport {
            playing: true,
            tempo: 120.0,
            beats: 0.0,
        };
        let voice = |voice: usize, chord: f32| {
            let kind = ModuleKind::Sequencer;
            let params = kind.params().iter().map(|p| match p.id {
                "chord" => chord,
                "pitch1" => 2.0,
                _ => p.default,
            });
            let mut sequencer = Processor::new(kind, params, voice, None, &[], None);
            sequencer.prepare(SR);
            let [pitch, gate] = run_sequencer(&mut sequencer, playing, MAX_BLOCK);
            (pitch[0], gate[0])
        };
        // Accord mineur sur un ré : ré, fa, la.
        assert_eq!(voice(0, 4.0), (2.0 / 12.0, 1.0));
        assert_eq!(voice(1, 4.0), (5.0 / 12.0, 1.0));
        assert_eq!(voice(2, 4.0), (9.0 / 12.0, 1.0));
        assert_eq!(voice(3, 4.0).1, 0.0, "pas de quatrième note");
        // Sans accord, seule la première voix joue.
        assert_eq!(voice(0, 0.0), (2.0 / 12.0, 1.0));
        assert_eq!(voice(1, 0.0).1, 0.0);
    }

    #[test]
    fn piano_roll_plays_its_notes_in_a_loop() {
        let note = |start, length, note| ClipNote {
            start,
            length,
            note,
            velocity: 1.0,
            controls: [0.0; 3],
        };
        // Une mesure : do, puis mi et sol enchaînés, puis un silence.
        let notes = [note(0.0, 0.5, 60), note(1.0, 1.0, 64), note(2.0, 0.5, 67)];
        let mut roll = Processor::new(
            ModuleKind::PianoRoll,
            [0.0].into_iter(),
            0,
            None,
            &notes,
            None,
        );
        roll.prepare(SR);
        let playing = Transport {
            playing: true,
            tempo: 120.0,
            beats: 0.0,
        };
        // 120 à la noire : 24 000 échantillons par temps, 96 000 par mesure.
        let [pitch, gate] = run_sequencer(&mut roll, playing, 120_000);
        let beat = 24_000;
        assert_eq!((pitch[100], gate[100]), (0.0, 1.0), "do");
        assert_eq!(gate[beat / 2 + 100], 0.0, "silence après le do");
        assert_eq!(pitch[beat / 2 + 100], 0.0, "la hauteur est tenue");
        assert_eq!(
            (pitch[beat + 100], gate[beat + 100]),
            (4.0 / 12.0, 1.0),
            "mi"
        );
        // Le sol s'enchaîne au mi : le gate retombe un seul échantillon.
        let seam = &gate[2 * beat - 4..2 * beat + 4];
        assert_eq!(seam.iter().filter(|&&g| g == 0.0).count(), 1, "{seam:?}");
        assert_eq!((pitch[2 * beat + 4], gate[2 * beat + 4]), (7.0 / 12.0, 1.0));
        assert_eq!(gate[3 * beat + 100], 0.0, "silence en fin de mesure");
        assert_eq!(
            (pitch[4 * beat + 100], gate[4 * beat + 100]),
            (0.0, 1.0),
            "la boucle reprend"
        );

        // À l'arrêt, rien ne joue.
        let stopped = Transport {
            playing: false,
            ..playing
        };
        let [_, gate] = run_sequencer(&mut roll, stopped, 256);
        assert!(gate.iter().all(|&g| g == 0.0));
    }

    #[test]
    fn keyboard_octave_shifts_the_pitch() {
        let mut keyboard = make(ModuleKind::Keyboard, &[("octave", 1.0)]);
        let [pitch, _] = run_all(&mut keyboard, &Voice::default(), 0.0, None, 8);
        assert_eq!(pitch[0], -2.0);
    }

    #[test]
    fn oscillator_follows_its_pitch_input_for_every_waveform() {
        for waveform in 0..4 {
            let mut osc = make(ModuleKind::Oscillator, &[("waveform", waveform as f32)]);
            let out = run(&mut osc, pitch_of(69.0), None, SR as usize);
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
    fn oscillator_without_pitch_plays_middle_c_and_tune_shifts_it() {
        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0)]);
        let out = run(&mut osc, 0.0, None, SR as usize);
        assert!((rising_crossings(&out) as i32 - 262).abs() <= 1);

        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0), ("tune", 9.0)]);
        let out = run(&mut osc, 0.0, None, SR as usize);
        assert!((rising_crossings(&out) as i32 - 440).abs() <= 1);

        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0), ("tune", 9.0)]);
        let out = run(&mut osc, -1.0, None, SR as usize);
        assert!((rising_crossings(&out) as i32 - 220).abs() <= 1);
    }

    #[test]
    fn oscillator_fm_input_shifts_the_phase_by_its_index() {
        let quarter_turn = std::f32::consts::FRAC_PI_2;
        // Indice nul : l'entrée FM est sans effet.
        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0)]);
        let plain = run(&mut osc, 0.0, Some(quarter_turn), 256);
        assert_eq!(plain[0], 0.0);

        // Indice 1 : un modulateur constant de π/2 avance le sinus d'un
        // quart de tour, sans changer sa fréquence.
        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0), ("fm", 1.0)]);
        let shifted = run(&mut osc, 0.0, Some(quarter_turn), SR as usize);
        assert!((shifted[0] - 1.0).abs() < 1e-5);
        assert!((rising_crossings(&shifted) as i32 - 262).abs() <= 1);
        assert!(shifted.iter().all(|x| x.is_finite() && x.abs() <= 1.0001));
    }

    fn rms(signal: &[f32]) -> f32 {
        (signal.iter().map(|x| x * x).sum::<f32>() / signal.len() as f32).sqrt()
    }

    fn filtered_level(note: f32, filter: &mut Processor, modulation: Option<f32>) -> f32 {
        let mut osc = make(ModuleKind::Oscillator, &[("waveform", 0.0)]);
        let tone = run(&mut osc, pitch_of(note), None, 200 * MAX_BLOCK);
        let voice = Voice::default();
        let ctx = Context {
            sample_rate: SR,
            voice: &voice,
            transport: &Transport::default(),
            meters: None,
        };
        let mut all = Vec::new();
        for block in tone.chunks(MAX_BLOCK) {
            let mut inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
            inputs[0].copy_from_slice(block);
            inputs[1] = [modulation.unwrap_or(0.0); MAX_BLOCK];
            let mut outputs = [[0.0; MAX_BLOCK]; 1];
            let mut connected = [false; MAX_INPUTS];
            (connected[0], connected[1]) = (true, modulation.is_some());
            filter.process(&ctx, &inputs, connected, &mut outputs, MAX_BLOCK);
            all.extend_from_slice(&outputs[0]);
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

    const GATE_ON: f32 = 1.0;
    const GATE_OFF: f32 = 0.0;

    #[test]
    fn envelope_follows_attack_decay_sustain_release() {
        let params = [
            ("attack", 0.01),
            ("decay", 0.05),
            ("sustain", 0.5),
            ("release", 0.1),
        ];
        let mut env = make(ModuleKind::Envelope, &params);
        assert!(run(&mut env, GATE_OFF, None, 256).iter().all(|&x| x == 0.0));

        let rise = run(&mut env, GATE_ON, None, (0.01 * SR) as usize + 64);
        assert!(rise.windows(2).take(400).all(|w| w[1] > w[0]));
        assert!(rise.contains(&1.0));
        let sustained = run(&mut env, GATE_ON, None, (0.2 * SR) as usize);
        assert!((sustained.last().unwrap() - 0.5).abs() < 1e-3);

        let tail = run(&mut env, GATE_OFF, None, (0.3 * SR) as usize);
        assert!(tail.windows(2).all(|w| w[1] <= w[0]));
        assert!(tail[(0.1 * SR) as usize] < 0.01);
        assert_eq!(*tail.last().unwrap(), 0.0);
    }

    #[test]
    fn envelope_stays_closed_without_a_gate_cable() {
        let mut env = make(ModuleKind::Envelope, &[]);
        let voice = Voice {
            note: 60.0,
            gate: true,
            trigger: 1,
            ..Voice::default()
        };
        let ctx = Context {
            sample_rate: SR,
            voice: &voice,
            transport: &Transport::default(),
            meters: None,
        };
        // Une note est tenue, mais rien n'est branché sur le gate.
        let inputs = [[0.0; MAX_BLOCK]; MAX_INPUTS];
        let mut outputs = [[1.0; MAX_BLOCK]; 1];
        env.process(&ctx, &inputs, [false; MAX_INPUTS], &mut outputs, MAX_BLOCK);
        assert!(outputs[0].iter().all(|&x| x == 0.0));
    }

    #[test]
    fn envelope_retriggers_from_its_current_level() {
        let mut env = make(ModuleKind::Envelope, &[("attack", 0.1), ("sustain", 0.5)]);
        // Un nombre entier de blocs, pour connaître le niveau exact atteint.
        let settled = *run(&mut env, GATE_ON, None, 64 * 1_000).last().unwrap();
        assert!((settled - 0.5).abs() < 1e-3);
        // Le gate retombe brièvement, puis remonte.
        let dip = *run(&mut env, GATE_OFF, None, 64).last().unwrap();
        assert!(dip < settled && dip > 0.45);
        let after = run(&mut env, GATE_ON, None, 64);
        assert!(after[0] > dip && after[0] - dip < 0.001);
        assert!(after.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn lfo_oscillates_within_its_depth() {
        let mut lfo = make(ModuleKind::Lfo, &[("rate", 10.0), ("depth", 0.5)]);
        let out = run(&mut lfo, 0.0, None, SR as usize);
        assert_eq!(rising_crossings(&out[1..]), 9);
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.5).abs() < 1e-3, "{peak}");
    }

    #[test]
    fn vca_scales_by_gain_and_level_input() {
        let mut vca = make(ModuleKind::Vca, &[("gain", 0.5)]);
        assert_eq!(run(&mut vca, 0.8, None, 8)[7], 0.4);
        assert_eq!(run(&mut vca, 0.8, Some(0.5), 8)[7], 0.2);
        assert_eq!(run(&mut vca, 0.8, Some(0.0), 8)[7], 0.0);
    }

    #[test]
    fn parameter_changes_are_smoothed() {
        let mut out = make(ModuleKind::Output, &[("volume", 0.0)]);
        out.set_param(0, 1.0);
        let ramp = run(&mut out, 1.0, None, 4_800);
        assert!(ramp[0] < 0.01);
        assert!(ramp.windows(2).all(|w| w[1] >= w[0]));
        assert!(*ramp.last().unwrap() > 0.999);
    }
}
