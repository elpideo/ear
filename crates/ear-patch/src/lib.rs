//! Description du graphe : nœuds, ports, câbles, paramètres.
//!
//! Le patch sérialisé est la seule source de vérité du projet : le moteur
//! audio ne connaît que lui, l'interface ne fait que le lire et le modifier.

mod audition;
mod compose;
mod connector;
mod cues;
mod error;
mod expression;
mod factory;
mod form;
mod generate;
mod group;
mod harmony;
mod instrument;
mod links;
mod midi_file;
mod midi_marks;
mod mixer;
mod module;
mod node_preset;
mod panel;
mod pattern;
mod percussion;
mod phrases;
mod program;
mod repeats;
mod script;
mod sound;
mod tracks;
mod vary;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use audition::{Audition, AuditionSound};
pub use compose::{Composed, ComposedTrack, Plan, Role, Style, compose};
pub use connector::{Connector, PortInfo};
pub use cues::{CueRun, CueText, Cues, Playhead};
pub use error::PatchError;
pub use expression::{
    Contour, Expression, Gesture, MAX_BEND, MAX_VIBRATO_DELAY, MAX_VIBRATO_DEPTH, MAX_VOLUME,
    VIBRATO_RATE, VIBRATO_RATES, Vibrato,
};
pub use factory::factory_presets;
pub use form::{DEFAULT_SECTION_BARS, Form, FormPart, MAX_SONG_BARS, TimeSignature, parse_form};
pub use generate::{Place, Taste, Voice, generate, proposal_pattern};
pub use harmony::{Chord, ChordSpan, Harmony, Key, Mode, check_chords};
pub use instrument::{INSTRUMENT_FAMILIES, INSTRUMENTS, PHRASE_SOUNDS, instrument_family};
pub use links::{FileUse, LIBRARY_PREFIX, LinkKind, Links, link_kind};
pub use midi_file::{MidiImport, MidiPart, MidiSong, patch_from_midi, read_midi};
pub use mixer::MixerFace;
pub use module::{
    CLOCK_WRAP, CUE_GRAINS, HARMONICS, KEYBOARD_OCTAVE_CENTER, KEYBOARD_OCTAVES, KEYBOARD_VOICES,
    MATH_OPERATIONS, MAX_VOICES, MIXER_SLOTS, MUTE_PORT, ModuleCategory, ModuleKind,
    PARAM_PORT_PREFIX, PIANO_ROLL_BARS, Param, Port, SCOPE_DECIMATIONS, SEQUENCER_ACCENTS,
    SEQUENCER_CHORDS, SEQUENCER_FIRST_STEP_PARAM, SEQUENCER_RATES, SEQUENCER_STEPS,
    SOUND_NOTE_PORTS, SOUND_ROOT, SOUNDTRACK_LEAD, SOUNDTRACK_SECONDS, Scale, SignalKind,
    TEMPO_RANGE, ValueKind, WAVEFORMS, WAVETABLES,
};
pub use node_preset::NodePreset;
pub use pattern::{
    MAX_CYCLES, MAX_SONG_NOTES, MotifNote, MotifSection, Pattern, PatternNote, PhraseOrigin,
    RANDOM_CYCLES, SectionBlock, Sections, WRITE_STEPS_PER_BEAT, WriteOptions, WrittenKind,
    WrittenRun, WrittenStep, motif_position, motif_section, motif_section_at, note_name,
    parse_pattern, parse_pattern_in, parse_percussion, parse_percussion_in, pattern_sections,
    set_motif_duration, set_motif_pitch, write_pattern, write_pattern_with, written_runs,
};
use pattern::{parse_pattern_without_phrases, parse_percussion_without_phrases};
pub use percussion::{
    DRUM_KITS, DRUM_VARIANTS, DRUMS, Drum, MIDI_DRUM_NOTES, MIDI_KITS, RHYTHMS, drum_by_id,
};
pub use phrases::{Phrases, phrase_call, phrase_names, phrase_place, read_phrases};

pub use panel::Panel;
pub use program::{
    BEATS_PER_BAR, ProgramError, Segment, Unit, parse_program, parse_program_in, write_program,
};
pub use script::{ScriptError, from_script, from_script_named, to_script};
pub use sound::SoundRegion;
pub use tracks::{BoxSlot, TrackGroup, TrackKey, TrackStart};
pub use vary::{Learned, Unvaried, Variation, followed, vary};

/// Version courante du format de patch sérialisé.
///
/// - 1 : les notes MIDI pilotaient implicitement tous les oscillateurs et
///   toutes les enveloppes.
/// - 2 : les notes passent par un module « Clavier », câblé explicitement.
/// - 3 : nouveaux modules, polyphonie, fichier d'échantillon, macros.
/// - 4 : piano roll, sous-patchs, oscilloscope.
/// - 5 : stéréo, piano roll polyphonique, accords du séquenceur, macros dans
///   les sous-patchs.
/// - 6 : enregistreur, périphériques choisis dans les modules, modules
///   repliés.
/// - 7 : prises de réglage, sorties coupées, connecteurs de groupe à la
///   place des modules « Entrées » et « Sorties ».
/// - 8 : programme de tempo, en segments.
/// - 9 : programme écrit en texte, à la manière de Strudel.
/// - 10 : coupures du bruit filtré en pourcentage de la note.
/// - 11 : bruit filtré sans résonance ni pente.
/// - 12 : bruit filtré en passe-bande autour de la note, sans le réglage
///   « Air » propre à la version 11.
/// - 13 : bruit filtré en deux bandes réglées par leur écart à la note.
/// - 14 : modules coupés en entier, et non plus sortie par sortie ; modules
///   contournés.
/// - 15 : prise qui coupe un module.
/// - 16 : forme du morceau, et motifs écrits par sections.
/// - 17 : vu-mètre ; niveau général du mixeur.
/// - 18 : chiffrage de mesure.
/// - 19 : module « Phrases », et appels de phrases dans les motifs.
/// - 20 : modules qui attendent leur départ (motif, percussions, piano roll,
///   séquenceur), départs posés dans la frise, ordre de ses pistes, boucle
///   sur tout le morceau.
/// - 21 : l'enregistreur rejoue ce qu'il a enregistré.
/// - 22 : modules « Texte » et « Image ».
/// - 23 : variations écrites sur les notes d'un motif (`:b`, `:vib`, `:vol`,
///   `:pan`), et ses sorties « Volume » et « Panoramique ».
/// - 24 : tonalité et grille d'accords du morceau, et motifs écrits en
///   degrés de l'une (`V`) ou de l'autre (`°5`).
pub const FORMAT_VERSION: u32 = 24;

/// Taille du champ d'un module « Texte » qui n'a pas été étiré.
pub const TEXT_SIZE: [f32; 2] = [260.0, 70.0];

/// Place prise par un module « Image » qui n'a pas encore d'image.
pub const IMAGE_SIZE: [f32; 2] = [320.0, 240.0];

/// Identifiant stable d'un nœud : jamais réutilisé au sein d'un patch.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u64);

/// Un module posé dans le patch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub kind: ModuleKind,
    /// Position dans l'éditeur.
    pub position: [f32; 2],
    /// Valeur de chaque paramètre, par identifiant.
    #[serde(default)]
    params: BTreeMap<String, f32>,
    /// Chemin du fichier WAV d'un échantillonneur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<String>,
    /// Notes d'un piano roll, triées par début.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<ClipNote>,
    /// Programme d'un module « Tempo », écrit dans le langage de
    /// [`parse_program`]. En version 8, une liste de segments, relue comme
    /// texte.
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        deserialize_with = "program::deserialize"
    )]
    program: String,
    /// Nom donné au module (à défaut, celui de son type).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Contenu d'un sous-patch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inner: Option<Box<Patch>>,
    /// Périphérique choisi : sortie audio du module « Sortie », entrée MIDI
    /// du clavier. Aucun : celui du système (tous les claviers MIDI). Seule
    /// l'application autonome s'en sert ; un plugin passe par son hôte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Dossier où un enregistreur écrit ses fichiers (aucun : le dossier
    /// par défaut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Nom des fichiers qu'un enregistreur écrit, sans « .wav » (aucun :
    /// « Ear – prise 1 », « Ear – rendu 1 »…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    /// Réglages masqués dans l'éditeur : seuls le titre et les ports restent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
    /// Texte d'un module « Texte ».
    #[serde(default, skip_serializing_if = "String::is_empty")]
    comment: String,
    /// Chemin du fichier d'un module « Image ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Taille du champ de programme dans l'éditeur (largeur, hauteur, à
    /// l'échelle 1), quand elle a été étirée ; de même pour le champ d'un
    /// module « Texte » et pour l'image d'un module « Image ».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_size: Option<[f32; 2]>,
    /// Mesures où le départ d'un motif qui l'attend est donné, telles que
    /// [`Cues`] les écrit (vide : aucune).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    cues: String,
    /// Module coupé : il n'est pas calculé, et tout se passe comme si rien
    /// n'était branché à ses sorties. Avant la version 14, la liste des
    /// sorties coupées : une seule suffit à couper le module.
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "deserialize_muted"
    )]
    pub muted: bool,
    /// Module contourné : il n'est pas calculé, et ses sorties audio donnent
    /// ce que reçoivent ses entrées audio (voir [`Node::bypass_routes`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bypassed: bool,
}

/// Note d'un piano roll. Les temps sont en noires depuis le début de la
/// boucle.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipNote {
    pub start: f32,
    pub length: f32,
    /// Note MIDI.
    pub note: u8,
    /// Vélocité, de 0 à 1.
    #[serde(default = "full_velocity", skip_serializing_if = "is_full_velocity")]
    pub velocity: f32,
    /// Réglages libres X, Y et Z, de -1 à 1 : seul le Motif en donne, par
    /// `:x`, `:y` et `:z`. Pour une percussion : sa variante et sa résonance. Ils ne s'enregistrent pas avec un piano roll.
    #[serde(skip)]
    pub controls: [f32; 3],
}

/// Relit la coupure d'un module : oui ou non, ou avant la version 14 une
/// liste de sorties.
fn deserialize_muted<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Module(bool),
        Outputs(Vec<String>),
    }

    Ok(match Stored::deserialize(deserializer)? {
        Stored::Module(muted) => muted,
        Stored::Outputs(outputs) => !outputs.is_empty(),
    })
}

fn full_velocity() -> f32 {
    1.0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_full_velocity(velocity: &f32) -> bool {
    *velocity == 1.0
}

impl MacroTarget {
    /// Module du patch principal dont dépend la cible : elle-même, ou le
    /// premier sous-patch qui la contient.
    pub fn outermost(&self) -> NodeId {
        self.path.first().copied().unwrap_or(self.node)
    }
}

impl ClipNote {
    fn is_valid(&self) -> bool {
        self.start.is_finite()
            && self.length.is_finite()
            && self.start >= 0.0
            && self.length > 0.0
            && self.note <= 127
    }
}

impl Node {
    /// Place du module à l'écran, pour ranger un patch : une estimation,
    /// par excès, de ce que l'éditeur dessine. Un mixeur grandit avec ce
    /// qu'on y branche : voir [`Patch::mixer_size`].
    pub fn layout_size(&self) -> [f32; 2] {
        use ModuleKind as K;
        let [width, height] = match self.kind {
            K::Sequencer => [960.0, 160.0],
            K::Harmonics => [680.0, 130.0],
            K::Percussion => [550.0, 200.0],
            K::MidiInput => [530.0, 170.0],
            K::Compressor | K::Mixer | K::FilteredNoise | K::Wavetable => [480.0, 130.0],
            K::Pattern | K::Keyboard => [430.0, 200.0],
            K::PianoRoll => [200.0, 320.0],
            K::Curve | K::Tempo => [390.0, 180.0],
            K::Scope => [330.0, 210.0],
            K::Soundtrack => [430.0, 240.0],
            K::Sound => [430.0, 330.0],
            K::Sampler | K::SurroundPan | K::MidiOutput => [410.0, 160.0],
            K::Instrument | K::Recorder | K::SurroundRecorder | K::Transcriber => [340.0, 170.0],
            K::Phrases => [430.0, 200.0],
            K::Noise | K::Microphone | K::Output | K::Vca | K::Lfo => [290.0, 130.0],
            K::SurroundOutput => [290.0, 160.0],
            // Étirés à la main : la taille choisie, plus la barre de titre.
            K::Text | K::Image => {
                let [width, height] = self.program_size.unwrap_or(match self.kind {
                    K::Text => TEXT_SIZE,
                    _ => IMAGE_SIZE,
                });
                [width + 30.0, height + 50.0]
            }
            _ => [410.0, 130.0],
        };
        // Un texte de programme a une ligne de champ par ligne écrite ; un
        // piano roll s'élargit avec ses mesures.
        let lines = match self.kind.has_program() {
            true => self.program().lines().count().saturating_sub(1),
            false => 0,
        };
        let bars = match self.kind {
            K::PianoRoll => {
                let choice = self.param("bars").unwrap_or(0.0) as usize;
                PIANO_ROLL_BARS[choice.min(PIANO_ROLL_BARS.len() - 1)]
            }
            _ => 0,
        };
        // Le bandeau de départ, en tête de ceux qui en ont un : son sélecteur
        // a trois positions sur ce qui joue un son.
        let band = match self.kind {
            _ if self.kind.plays_sound() => 90.0,
            K::Tempo | K::Curve | K::Sampler => 70.0,
            _ if self.kind.takes_cues() => 70.0,
            _ => 0.0,
        };
        // Avec la place de son bouton et de sa granularité, le bandeau élargit
        // un module étroit.
        let width = match self.kind.takes_cues() {
            true => (width + 200.0 * bars as f32).max(540.0),
            false => width + 200.0 * bars as f32,
        };
        [width, height + band + 20.0 * lines as f32]
    }

    fn new(id: NodeId, kind: ModuleKind, position: [f32; 2]) -> Self {
        let mut node = Self {
            id,
            kind,
            position,
            params: BTreeMap::new(),
            sample: None,
            notes: Vec::new(),
            program: String::new(),
            label: None,
            inner: (kind == ModuleKind::SubPatch).then(|| Box::new(Patch::new())),
            device: None,
            folder: None,
            file_name: None,
            collapsed: false,
            comment: String::new(),
            image: None,
            program_size: None,
            cues: String::new(),
            muted: false,
            bypassed: false,
        };
        node.fill_defaults();
        // Un motif neuf joue tout de suite quelque chose.
        match kind {
            ModuleKind::Pattern => node.program = DEFAULT_PATTERN.to_owned(),
            ModuleKind::Percussion => node.program = RHYTHMS[0].1.to_owned(),
            _ => {}
        }
        node
    }

    /// Donne leur valeur par défaut aux paramètres absents.
    fn fill_defaults(&mut self) {
        for param in self.kind.params() {
            self.params
                .entry(param.id.to_owned())
                .or_insert(param.default);
        }
    }

    /// Valeur d'un paramètre ; `None` si le module n'a pas ce paramètre.
    pub fn param(&self, id: &str) -> Option<f32> {
        self.params.get(id).copied()
    }

    /// Contenu d'un sous-patch ; `None` pour les autres modules.
    pub fn inner(&self) -> Option<&Patch> {
        self.inner.as_deref()
    }

    pub(crate) fn inner_mut(&mut self) -> Option<&mut Patch> {
        self.inner.as_deref_mut()
    }

    /// Notes d'un piano roll, triées par début.
    pub fn notes(&self) -> &[ClipNote] {
        &self.notes
    }

    /// Texte du programme d'un module « Tempo », « Courbe » ou « Motif » ;
    /// vide pour les autres.
    pub fn program(&self) -> &str {
        &self.program
    }

    /// Texte d'un module « Texte » ; vide pour les autres.
    pub fn comment(&self) -> &str {
        &self.comment
    }

    /// Mesures où le départ du module est donné (voir [`Cues`]).
    pub fn cues(&self) -> Cues {
        Cues::parse(&self.cues).unwrap_or_default()
    }

    /// Le module (motif, percussions, piano roll, séquenceur) attend son
    /// départ pour jouer.
    pub fn is_cued(&self) -> bool {
        self.kind.takes_cues() && self.param("cued").is_some_and(|value| value >= 0.5)
    }

    /// Division où un départ du module prend effet, en temps, dans un
    /// morceau aux mesures de `bar` temps : la mesure, ou plus fin selon son
    /// réglage « Granularité ». Jamais plus qu'une mesure : la grille repart
    /// à chaque mesure.
    pub fn cue_grain(&self, bar: f64) -> f64 {
        let choice = self
            .param("grain")
            .map_or(usize::MAX, |value| value.max(0.0) as usize);
        match module::CUE_GRAIN_BEATS.get(choice).copied().flatten() {
            Some(beats) if self.kind.takes_cues() => beats.min(bar),
            _ => bar,
        }
    }

    /// Motif d'un module qui attend son départ, et le texte que lance un
    /// départ selon la mesure où il est donné (voir [`CueText`]).
    fn cued_pattern(&self, form: &Form) -> (Pattern, Vec<CueText>) {
        let drums = self.kind == ModuleKind::Percussion;
        let seed = self.param("seed").unwrap_or(0.0).max(0.0) as u64;
        let parse = |phrases| pattern::parse_cued(&self.program, seed, drums, form, phrases);
        parse(true).or_else(|_| parse(false)).unwrap_or_default()
    }

    /// Texte que lance un départ selon la mesure où il est donné : aucun
    /// quand le module n'en a qu'un, long de [`Node::cue_length`].
    pub fn cue_texts(&self, form: &Form) -> Vec<CueText> {
        match self.kind.plays_pattern() && self.is_cued() {
            true => self.cued_pattern(form).1,
            false => Vec::new(),
        }
    }

    /// Longueur de ce que joue un départ, en temps, dans un morceau de forme
    /// `form` : le motif, la boucle du piano roll, les pas du séquenceur.
    pub fn cue_length(&self, form: &Form) -> f64 {
        match self.kind {
            ModuleKind::PianoRoll => {
                let choice = self.param("bars").unwrap_or(0.0).max(0.0) as usize;
                let bars = PIANO_ROLL_BARS[choice.min(PIANO_ROLL_BARS.len() - 1)];
                bars as f64 * form.bar()
            }
            ModuleKind::Sequencer => {
                let choice = self.param("rate").unwrap_or(0.0).max(0.0) as usize;
                let (_, per_beat) = SEQUENCER_RATES[choice.min(SEQUENCER_RATES.len() - 1)];
                f64::from(self.param("steps").unwrap_or(1.0).round().max(1.0)) / per_beat
            }
            // Une bande son se compte en secondes : voir `played_beats`.
            kind if kind.plays_sound() => 0.0,
            _ => self.pattern_in(form).length(),
        }
    }

    /// Comme [`Node::cue_length`], au tempo `tempo` : une bande son dure ce
    /// que durent son silence et son son.
    pub fn played_beats(&self, form: &Form, tempo: f32) -> f64 {
        let Some(region) = self.sound_region(None) else {
            return self.cue_length(form);
        };
        let beats = region.total() * f64::from(tempo) / 60.0;
        // Lancée par un départ, elle compte pour des divisions entières : un
        // départ encore donné après elle la relance sur une division.
        let grain = self.cue_grain(form.bar());
        match self.is_cued() && beats > 0.0 {
            true => (beats / grain - 1e-9).ceil().max(1.0) * grain,
            false => beats,
        }
    }

    /// Motif déroulé d'un module « Motif » ou « Percussions » ; muet pour les autres. Le texte
    /// est vérifié quand il est donné : il se relit toujours.
    pub fn pattern(&self) -> Pattern {
        self.pattern_in(&Form::default())
    }

    /// Comme [`Node::pattern`], dans un morceau de forme `form` : un motif
    /// écrit par sections s'y déroule d'un bout à l'autre.
    pub fn pattern_in(&self, form: &Form) -> Pattern {
        if self.kind.plays_pattern() && self.is_cued() {
            return self.cued_pattern(form).0;
        }
        let parse = match self.kind {
            ModuleKind::Pattern => parse_pattern_in,
            ModuleKind::Percussion => parse_percussion_in,
            _ => return Pattern::default(),
        };
        let seed = self.param("seed").unwrap_or(0.0).max(0.0) as u64;
        // Une phrase introuvable ou illisible ici reste muette : le reste
        // du motif joue.
        let silent = |_| match self.kind {
            ModuleKind::Pattern => parse_pattern_without_phrases(&self.program, seed, form),
            _ => parse_percussion_without_phrases(&self.program, seed, form),
        };
        parse(&self.program, seed, form)
            .or_else(silent)
            .unwrap_or_default()
    }

    /// Notes du motif telles que le module les joue : avec les écarts de son
    /// réglage « Humain », tirés d'après sa graine.
    pub fn played_notes(&self) -> Vec<ClipNote> {
        self.played_notes_in(&Form::default())
    }

    /// Comme [`Node::played_notes`], dans un morceau de forme `form`.
    pub fn played_notes_in(&self, form: &Form) -> Vec<ClipNote> {
        self.played_from(&self.pattern_in(form))
    }

    /// Notes que le module joue pour son motif `pattern`, déjà déroulé (voir
    /// [`Node::pattern_in`]) : avec les écarts de son réglage « Humain ».
    pub fn played_from(&self, pattern: &Pattern) -> Vec<ClipNote> {
        self.performed_from(pattern).0
    }

    /// Les notes de [`Node::played_from`] et, dans le même ordre, les
    /// variations écrites sur chacune.
    pub fn performed_from(
        &self,
        pattern: &Pattern,
    ) -> (Vec<ClipNote>, Vec<Option<std::sync::Arc<Expression>>>) {
        let seed = self.param("seed").unwrap_or(0.0).max(0.0) as u64;
        pattern.performed(self.param("human").unwrap_or(0.0), seed)
    }

    /// Segments du programme ; aucun sans programme. Le texte est vérifié
    /// quand il est donné : il se relit toujours.
    pub fn segments(&self) -> Vec<Segment> {
        self.segments_in(f64::from(BEATS_PER_BAR))
    }

    /// Comme [`Node::segments`], dans un morceau dont les mesures durent
    /// `bar` temps.
    pub fn segments_in(&self, bar: f64) -> Vec<Segment> {
        match self.kind.program_range() {
            Some(range) => parse_program_in(&self.program, range, bar).unwrap_or_default(),
            None => Vec::new(),
        }
    }

    /// Valeurs des paramètres, dans l'ordre de [`ModuleKind::params`].
    pub fn param_values(&self) -> impl Iterator<Item = f32> + '_ {
        self.kind
            .params()
            .iter()
            .map(|p| self.params.get(p.id).copied().unwrap_or(p.default))
    }
}

/// Désigne un port d'un nœud.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PortRef {
    pub node: NodeId,
    pub port: String,
}

impl PortRef {
    pub fn new(node: NodeId, port: &str) -> Self {
        Self {
            node,
            port: port.to_owned(),
        }
    }
}

/// Un câble, d'une sortie vers une entrée. Plusieurs câbles peuvent arriver
/// sur la même entrée : leurs signaux s'additionnent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cable {
    pub from: PortRef,
    pub to: PortRef,
}

/// Clé sous laquelle des modules copiés s'écrivent dans le presse-papiers.
const CLIP_MARK: &str = "ear-modules";
/// Décalage d'un module collé sans position, pour ne pas couvrir l'original.
const PASTE_SHIFT: f32 = 40.0;

/// Ce qui passe par le presse-papiers : des modules et les câbles entre eux.
#[derive(Serialize, Deserialize)]
struct Clip {
    nodes: Vec<Node>,
    cables: Vec<Cable>,
}

/// Le graphe complet. Toute instance obtenue par les méthodes publiques ou
/// par désérialisation est valide au sens de [`Patch::validate`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawPatch")]
pub struct Patch {
    version: u32,
    next_id: u64,
    nodes: Vec<Node>,
    cables: Vec<Cable>,
    /// Paramètre piloté par chaque macro ; toujours [`MACRO_COUNT`] cases.
    macros: Vec<Option<MacroTarget>>,
    /// Prises montrées sur le groupe qui contient ce patch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    connectors: Vec<Connector>,
    /// Panneaux qui encadrent des modules de ce niveau.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    panels: Vec<Panel>,
    /// Boucle de lecture de l'application autonome.
    #[serde(default, skip_serializing_if = "PlaybackLoop::is_default")]
    playback_loop: PlaybackLoop,
    /// Tempo de lecture de l'application autonome, en battements par minute.
    #[serde(default = "default_tempo", skip_serializing_if = "is_default_tempo")]
    tempo: f32,
    /// Forme du morceau, en texte (voir [`parse_form`]) ; vide : pas de
    /// forme. Seule celle du patch principal compte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    form: String,
    /// Chiffrage de mesure du morceau. Seul celui du patch principal compte.
    #[serde(default, skip_serializing_if = "TimeSignature::is_default")]
    signature: TimeSignature,
    /// Tonalité du morceau. Seule celle du patch principal compte.
    #[serde(default, skip_serializing_if = "Key::is_default")]
    key: Key,
    /// Grille d'accords du morceau, en texte (voir [`harmony`]) ; vide :
    /// pas de grille. Seule celle du patch principal compte.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    chords: String,
    /// Ordre choisi des pistes de la frise : pour chacune, les groupes à
    /// traverser puis le module. Les autres suivent, de haut en bas. Seul
    /// celui du patch principal compte.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tracks: Vec<Vec<NodeId>>,
    /// Groupes de pistes, pistes lancées depuis la « Box » et ordre de ses
    /// boutons (voir [`TrackGroup`]). Seuls ceux du patch principal comptent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    track_groups: Vec<TrackGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launched: Vec<TrackKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    box_order: Vec<BoxSlot>,
}

/// Tempo d'un patch neuf, en battements par minute.
const DEFAULT_TEMPO: f32 = 120.0;

fn default_tempo() -> f32 {
    DEFAULT_TEMPO
}

fn is_default_tempo(tempo: &f32) -> bool {
    *tempo == DEFAULT_TEMPO
}

/// Boucle de lecture : de la mesure `start` à la mesure `end` comprise
/// (comptées à partir de 1), quand elle est active.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackLoop {
    pub enabled: bool,
    pub start: u32,
    pub end: u32,
    /// La boucle, quand elle est active, prend tout le morceau : ses mesures
    /// de départ et de fin ne comptent pas.
    #[serde(default, skip_serializing_if = "is_false")]
    pub whole: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Default for PlaybackLoop {
    fn default() -> Self {
        Self {
            enabled: false,
            start: 1,
            end: 4,
            whole: false,
        }
    }
}

impl PlaybackLoop {
    /// Plus grand numéro de mesure.
    pub const MAX_BAR: u32 = 9999;

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Bornes en temps depuis le début, quand la boucle est active : du
    /// début de la mesure `start` à la fin de la mesure `end`, pour des
    /// mesures de `bar` temps.
    pub fn beats(&self, bar: f64) -> Option<(f64, f64)> {
        let beats = bar;
        self.enabled.then(|| {
            (
                f64::from(self.start - 1) * beats,
                f64::from(self.end) * beats,
            )
        })
    }

    /// Ramène les mesures dans les limites : `1 <= start <= end`.
    fn clamped(self) -> Self {
        let start = self.start.clamp(1, Self::MAX_BAR);
        Self {
            start,
            end: self.end.clamp(start, Self::MAX_BAR),
            ..self
        }
    }
}

/// Nombre de macros : des réglages exposés à l'hôte pour l'automation.
pub const MACRO_COUNT: usize = 8;

/// Paramètre piloté par une macro.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MacroTarget {
    /// Sous-patchs à traverser depuis le patch principal pour atteindre le
    /// module ; vide pour un module du patch principal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<NodeId>,
    pub node: NodeId,
    pub param: String,
}

/// Forme brute d'un patch lu depuis un fichier, avant validation.
#[derive(Deserialize)]
struct RawPatch {
    version: u32,
    next_id: u64,
    nodes: Vec<Node>,
    cables: Vec<Cable>,
    #[serde(default)]
    macros: Vec<Option<MacroTarget>>,
    #[serde(default)]
    connectors: Vec<Connector>,
    #[serde(default)]
    panels: Vec<Panel>,
    #[serde(default)]
    playback_loop: PlaybackLoop,
    #[serde(default = "default_tempo")]
    tempo: f32,
    #[serde(default)]
    form: String,
    #[serde(default)]
    signature: TimeSignature,
    /// Une tonalité illisible ne fait pas perdre le patch.
    #[serde(default)]
    key: String,
    #[serde(default)]
    chords: String,
    #[serde(default)]
    tracks: Vec<Vec<NodeId>>,
    #[serde(default)]
    track_groups: Vec<TrackGroup>,
    #[serde(default)]
    launched: Vec<TrackKey>,
    #[serde(default)]
    box_order: Vec<BoxSlot>,
}

impl RawPatch {
    /// En version 1, les notes pilotaient d'office les oscillateurs et les
    /// enveloppes. Un clavier câblé sur chacun d'eux donne le même son.
    fn migrate_from_v1(&mut self) {
        let targets: Vec<(NodeId, &str)> = self
            .nodes
            .iter()
            .filter_map(|node| match node.kind {
                ModuleKind::Oscillator => Some((node.id, "pitch")),
                ModuleKind::Envelope => Some((node.id, "gate")),
                _ => None,
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        let left = self.nodes.iter().map(|n| n.position[0]).fold(0.0, f32::min);
        let top = self.nodes.iter().map(|n| n.position[1]).fold(0.0, f32::min);
        let keyboard = NodeId(self.next_id);
        self.next_id += 1;
        self.nodes.push(Node::new(
            keyboard,
            ModuleKind::Keyboard,
            [left - 320.0, top],
        ));
        for (node, port) in targets {
            self.cables.push(Cable {
                from: PortRef::new(keyboard, port),
                to: PortRef::new(node, port),
            });
        }
    }
}

impl RawPatch {
    /// Avant la version 5, le piano roll ne jouait qu'une note à la fois :
    /// ceux des anciens patchs restent à une voix.
    fn migrate_from_v4(&mut self) {
        for node in &mut self.nodes {
            if node.kind == ModuleKind::PianoRoll {
                node.params.entry("voices".to_owned()).or_insert(0.0);
            }
        }
    }
}

impl RawPatch {
    /// Avant la version 10, les coupures du bruit filtré étaient en hertz,
    /// pour le do central.
    fn migrate_from_v9(&mut self) {
        const MIDDLE_C: f32 = 261.625_57;
        for node in &mut self.nodes {
            if node.kind != ModuleKind::FilteredNoise {
                continue;
            }
            for (id, default) in [("highpass", 200.0), ("lowpass", 1_000.0)] {
                let hz = node.params.entry(id.to_owned()).or_insert(default);
                *hz = (*hz * 100.0 / MIDDLE_C).clamp(2.0, 5_000.0);
            }
        }
    }
}

impl RawPatch {
    /// Avant la version 13, le bruit filtré a eu une résonance, une pente au
    /// choix, une part d'air, puis un passe-haut et un passe-bas. Ces deux-là
    /// deviennent l'écart de la première bande (leur moyenne géométrique), la
    /// seconde bande restant muette : le son ne change pas plus que le
    /// filtre. Ce qui menait aux autres réglages est retiré.
    fn migrate_from_v12(&mut self) {
        const GONE: [&str; 5] = ["resonance", "slope", "air", "highpass", "lowpass"];
        let mut changed = Vec::new();
        for node in &mut self.nodes {
            if node.kind == ModuleKind::FilteredNoise {
                let percent =
                    |id: &str, default: f32| node.params.get(id).copied().unwrap_or(default);
                let ratio =
                    (100.0 / percent("highpass", 99.7)) * (percent("lowpass", 100.3) / 100.0);
                let width = (ratio.max(1.0).sqrt() - 1.0) * 100.0;
                node.params.retain(|id, _| !GONE.contains(&id.as_str()));
                node.params
                    .insert("width".to_owned(), width.clamp(0.2, 1_000.0));
                node.params.insert("level2".to_owned(), 0.0);
                changed.push(node.id);
            }
        }
        let gone = |node: NodeId, param: &str| changed.contains(&node) && GONE.contains(&param);
        self.cables.retain(|cable| {
            cable
                .to
                .port
                .strip_prefix(PARAM_PORT_PREFIX)
                .is_none_or(|param| !gone(cable.to.node, param))
        });
        for target in &mut self.macros {
            if target
                .as_ref()
                .is_some_and(|t| t.path.is_empty() && gone(t.node, &t.param))
            {
                *target = None;
            }
        }
    }
}

impl RawPatch {
    /// Version 21 : l'enregistreur rejoue ce qu'il a enregistré, avec les
    /// réglages d'une bande son. Sa « Durée », celle du rendu hors ligne,
    /// devient « Durée du rendu » : « Durée » dit désormais ce qui est joué.
    fn migrate_from_v20(&mut self) {
        for node in &mut self.nodes {
            if node.kind == ModuleKind::Recorder
                && let Some(length) = node.params.remove("length")
            {
                node.params.insert("render".to_owned(), length);
            }
        }
    }
}

impl TryFrom<RawPatch> for Patch {
    type Error = PatchError;

    fn try_from(raw: RawPatch) -> Result<Self, PatchError> {
        if raw.version == 0 || raw.version > FORMAT_VERSION {
            return Err(PatchError::UnsupportedVersion(raw.version));
        }
        let mut raw = raw;
        if raw.version == 1 {
            raw.migrate_from_v1();
        }
        if raw.version < 5 {
            raw.migrate_from_v4();
        }
        if raw.version < 10 {
            raw.migrate_from_v9();
        }
        if raw.version < 13 {
            raw.migrate_from_v12();
        }
        if raw.version < 21 {
            raw.migrate_from_v20();
        }
        let mut patch = Patch {
            version: FORMAT_VERSION,
            next_id: raw.next_id,
            nodes: raw.nodes,
            cables: raw.cables,
            macros: raw.macros,
            connectors: raw.connectors,
            panels: raw.panels,
            playback_loop: raw.playback_loop.clamped(),
            tempo: raw.tempo.clamp(TEMPO_RANGE.0, TEMPO_RANGE.1),
            // Une forme illisible ne fait pas perdre le patch.
            form: Some(raw.form)
                .filter(|form| parse_form(form).is_ok())
                .unwrap_or_default(),
            signature: TimeSignature::new(raw.signature.count, raw.signature.unit)
                .unwrap_or_default(),
            key: raw.key.parse().unwrap_or_default(),
            // Une grille illisible non plus.
            chords: Some(raw.chords)
                .filter(|chords| check_chords(chords).is_ok())
                .unwrap_or_default(),
            tracks: raw.tracks,
            track_groups: raw.track_groups,
            launched: raw.launched,
            box_order: raw.box_order,
        };
        if patch.macros.len() < MACRO_COUNT {
            patch.macros.resize(MACRO_COUNT, None);
        }
        for node in &mut patch.nodes {
            node.fill_defaults();
        }
        patch.lift_groups();
        patch.prune_panels();
        patch.validate()?;
        Ok(patch)
    }
}

impl Default for Patch {
    fn default() -> Self {
        Self::new()
    }
}

impl Patch {
    /// Patch vide.
    pub fn new() -> Self {
        Self {
            version: FORMAT_VERSION,
            next_id: 1,
            nodes: Vec::new(),
            cables: Vec::new(),
            macros: vec![None; MACRO_COUNT],
            connectors: Vec::new(),
            panels: Vec::new(),
            playback_loop: PlaybackLoop::default(),
            tempo: DEFAULT_TEMPO,
            form: String::new(),
            signature: TimeSignature::default(),
            key: Key::default(),
            chords: String::new(),
            tracks: Vec::new(),
            track_groups: Vec::new(),
            launched: Vec::new(),
            box_order: Vec::new(),
        }
    }

    /// Chiffrage de mesure du morceau.
    pub fn time_signature(&self) -> TimeSignature {
        self.signature
    }

    /// Change le chiffrage de mesure ; un chiffrage qui n'existe pas est
    /// laissé de côté.
    pub fn set_time_signature(&mut self, signature: TimeSignature) {
        if let Some(signature) = TimeSignature::new(signature.count, signature.unit) {
            self.signature = signature;
        }
    }

    /// Longueur d'une mesure du morceau, en temps du tempo.
    pub fn bar(&self) -> f64 {
        self.signature.bar()
    }

    /// Forme du morceau, telle qu'elle est écrite ; vide : pas de forme.
    pub fn form_text(&self) -> &str {
        &self.form
    }

    /// Forme du morceau, déroulée : ses sections dans l'ordre où elles se
    /// jouent. Le texte est vérifié quand il est donné : il se relit
    /// toujours.
    pub fn form(&self) -> Form {
        let form = parse_form(&self.form).unwrap_or_default();
        Form {
            signature: self.signature,
            phrases: self.phrases(),
            harmony: Harmony::new(self.key, &self.chords, &form.parts, self.signature.bar()),
            ..form
        }
    }

    /// Tonalité du morceau.
    pub fn key(&self) -> Key {
        self.key
    }

    /// Change la tonalité du morceau : ce qui est écrit en degrés la suit.
    pub fn set_key(&mut self, key: Key) {
        self.key = key;
    }

    /// Grille d'accords du morceau, telle qu'elle est écrite ; vide : pas
    /// de grille.
    pub fn chords_text(&self) -> &str {
        &self.chords
    }

    /// Remplace la grille d'accords du morceau (vide : plus de grille). Un
    /// texte illisible est refusé, avec la raison.
    pub fn set_chords(&mut self, chords: String) -> Result<(), ProgramError> {
        check_chords(&chords)?;
        self.chords = chords;
        Ok(())
    }

    /// Phrases du morceau : celles de ses modules « Phrases », ceux des
    /// groupes compris, dans l'ordre des modules. Un module coupé ne donne
    /// pas les siennes : les motifs qui les appellent les jouent muettes.
    pub fn phrases(&self) -> Phrases {
        fn texts<'a>(patch: &'a Patch, found: &mut Vec<&'a str>) {
            for node in patch.nodes() {
                if node.kind == ModuleKind::Phrases && !node.muted {
                    found.push(node.program());
                }
            }
            for inner in patch.nodes().iter().filter_map(Node::inner) {
                texts(inner, found);
            }
        }
        let mut found = Vec::new();
        texts(self, &mut found);
        Phrases::from_texts(found)
    }

    /// Remplace la forme du morceau (vide : plus de forme). Un texte
    /// illisible est refusé, avec la raison.
    pub fn set_form(&mut self, form: String) -> Result<(), ProgramError> {
        parse_form(&form)?;
        self.form = form;
        Ok(())
    }

    /// Boucle de lecture.
    pub fn playback_loop(&self) -> PlaybackLoop {
        self.playback_loop
    }

    /// Ordre choisi des pistes de la frise : pour chacune, les groupes à
    /// traverser puis le module.
    pub fn track_order(&self) -> &[Vec<NodeId>] {
        &self.tracks
    }

    pub fn set_track_order(&mut self, tracks: Vec<Vec<NodeId>>) {
        self.tracks = tracks;
    }

    /// Longueur du morceau, en mesures : celle de sa forme ; sans forme, ce
    /// qu'il faut pour que chaque source de notes (motif, percussions, piano
    /// roll, séquenceur) joue une fois, ou ses départs. `None` sans forme ni
    /// source : rien ne dit où le morceau finit.
    pub fn song_bars(&self) -> Option<u64> {
        let form = self.form();
        if !form.is_empty() {
            return Some(form.bars());
        }
        self.sources_bars(&form, self.tempo(), self, &mut Vec::new())
            .map(|bars| bars.min(MAX_SONG_BARS))
    }

    /// Mesures que prennent les sources de notes de ce patch et de ses
    /// groupes, sans forme. `root` : le patch principal, qui porte les
    /// groupes de pistes ; `path` : les groupes de modules traversés.
    fn sources_bars(
        &self,
        form: &Form,
        tempo: f32,
        root: &Patch,
        path: &mut Vec<NodeId>,
    ) -> Option<u64> {
        let bar = form.bar();
        let bars = |beats: f64| (beats / bar - 1e-9).ceil().max(1.0) as u64;
        let mut of = |node: &Node| {
            path.push(node.id);
            let found = self.source_bars(node, form, tempo, root, path, &bars);
            path.pop();
            found
        };
        let mut longest = None;
        for node in &self.nodes {
            longest = longest.max(of(node));
        }
        longest
    }

    /// Mesures que prend le module `node`, au bout de `path`.
    fn source_bars(
        &self,
        node: &Node,
        form: &Form,
        tempo: f32,
        root: &Patch,
        path: &mut Vec<NodeId>,
        bars: &dyn Fn(f64) -> u64,
    ) -> Option<u64> {
        let bar = form.bar();
        {
            if let Some(inner) = node.inner() {
                return inner.sources_bars(form, tempo, root, path);
            }
            if !node.kind.plays_pattern() && !node.kind.takes_cues() {
                return None;
            }
            let length = node.played_beats(form, tempo);
            // Une bande son sans fichier, ou dont la durée n'est pas encore
            // connue, ne dit rien de la longueur du morceau.
            let silent = length <= 0.0 || !self.plays_sound(node.id);
            if node.kind.plays_sound() && silent {
                return None;
            }
            if !node.is_cued() {
                return Some(bars(length));
            }
            // Ses départs, et ceux de son groupe de pistes.
            let mut cues = node.cues();
            if let Some(start) = root.track_start(path) {
                cues = cues.union(&start.zones);
            }
            let runs = cues.runs(&node.cue_texts(form), length, bar, MAX_SONG_BARS);
            Some(runs.last().map_or(1, |run| bars(run.start + run.length)))
        }
    }

    /// Règle la boucle de lecture ; les mesures sont ramenées dans leurs
    /// limites (`1 <= start <= end`).
    pub fn set_playback_loop(&mut self, playback_loop: PlaybackLoop) {
        self.playback_loop = playback_loop.clamped();
    }

    /// Tempo de lecture, en battements par minute : celui du module
    /// « Tempo » du patch, ou à défaut celui de la barre du haut.
    pub fn tempo(&self) -> f32 {
        self.tempo_module()
            .and_then(|id| self.node(id)?.param("bpm"))
            .unwrap_or(self.tempo)
    }

    /// Règle le tempo de lecture, ramené dans [`TEMPO_RANGE`], et le module
    /// « Tempo » s'il y en a un.
    pub fn set_tempo(&mut self, tempo: f32) {
        if !tempo.is_finite() {
            return;
        }
        self.tempo = tempo.clamp(TEMPO_RANGE.0, TEMPO_RANGE.1);
        if let Some(id) = self.tempo_module() {
            let _ = self.set_param(id, "bpm", self.tempo);
        }
    }

    /// Avant les connecteurs, un groupe recevait et rendait ses signaux par
    /// des modules « Entrées » et « Sorties ». Ils laissent place à des
    /// connecteurs, et les câbles du groupe sont rebranchés sur eux.
    fn lift_groups(&mut self) {
        let mut lifted = Vec::new();
        for node in &mut self.nodes {
            let Some(inner) = node.inner.as_deref_mut() else {
                continue;
            };
            if inner.nodes.iter().any(|n| n.kind.is_boundary()) {
                inner.lift_boundaries().rewire(node.id, &mut self.cables);
                lifted.push(node.id);
            }
        }
        if lifted.is_empty() {
            return;
        }
        // Une ancienne sortie de groupe pouvait tout alimenter ; un
        // connecteur a le type de sa prise, et certains câbles ne passent
        // plus.
        let touches =
            |cable: &Cable| lifted.contains(&cable.from.node) || lifted.contains(&cable.to.node);
        let cables = std::mem::take(&mut self.cables);
        self.cables = cables
            .into_iter()
            .filter(|cable| !touches(cable) || self.check_cable(cable).is_ok())
            .collect();
    }

    /// Patch de départ : oscillateur → filtre → VCA → sortie, le VCA étant
    /// piloté par une enveloppe. Un clavier donne la hauteur à l'oscillateur
    /// et déclenche l'enveloppe.
    pub fn default_synth() -> Self {
        let mut patch = Self::new();
        let osc = patch.add_node(ModuleKind::Oscillator, [340.0, 40.0]);
        let filter = patch.add_node(ModuleKind::Filter, [600.0, 40.0]);
        let vca = patch.add_node(ModuleKind::Vca, [860.0, 40.0]);
        let out = patch.add_node(ModuleKind::Output, [1100.0, 40.0]);
        let env = patch.add_node(ModuleKind::Envelope, [600.0, 300.0]);
        let keyboard = patch.add_node(ModuleKind::Keyboard, [20.0, 240.0]);
        for (from, from_port, to, to_port) in [
            (keyboard, "pitch", osc, "pitch"),
            (keyboard, "gate", env, "gate"),
            (osc, "out", filter, "in"),
            (filter, "out", vca, "in"),
            (vca, "out", out, "in"),
            (env, "out", vca, "cv"),
        ] {
            patch
                .connect(PortRef::new(from, from_port), PortRef::new(to, to_port))
                .expect("le patch de départ est valide");
        }
        patch.auto_layout();
        patch
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Module « Tempo » qui règle le tempo du patch : le premier du patch
    /// principal. Les autres modules « Tempo » ne font que battre la mesure.
    pub fn tempo_module(&self) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|node| node.kind == ModuleKind::Tempo)
            .map(|node| node.id)
    }

    pub fn cables(&self) -> &[Cable] {
        &self.cables
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub(crate) fn nodes_mut(&mut self) -> impl Iterator<Item = &mut Node> {
        self.nodes.iter_mut()
    }

    fn node_mut(&mut self, id: NodeId) -> Result<&mut Node, PatchError> {
        self.nodes
            .iter_mut()
            .find(|n| n.id == id)
            .ok_or(PatchError::UnknownNode(id))
    }

    /// Ajoute un module et renvoie son identifiant.
    pub fn add_node(&mut self, kind: ModuleKind, position: [f32; 2]) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        self.nodes.push(Node::new(id, kind, position));
        id
    }

    /// Texte de ces modules pour le presse-papiers : eux, leurs réglages,
    /// leurs programmes, leurs notes, le contenu des groupes, et les câbles
    /// qui les relient entre eux. [`Patch::paste`] le relit. `None` si aucun
    /// n'est dans ce patch.
    pub fn to_clip(&self, ids: &[NodeId]) -> Option<String> {
        let copied = |id: NodeId| ids.contains(&id);
        let clip = Clip {
            nodes: self
                .nodes
                .iter()
                .filter(|n| copied(n.id))
                .cloned()
                .collect(),
            cables: self
                .cables
                .iter()
                .filter(|c| copied(c.from.node) && copied(c.to.node))
                .cloned()
                .collect(),
        };
        (!clip.nodes.is_empty()).then(|| serde_json::json!({ CLIP_MARK: clip }).to_string())
    }

    /// Pose une copie des modules écrits par [`Patch::to_clip`], câblés entre
    /// eux comme l'étaient les originaux, et rien avec le reste du patch.
    /// Leur coin haut gauche va à `position`, leur disposition gardée ; sans
    /// position, un peu en dessous de là où ils ont été copiés. Renvoie les
    /// modules posés ; aucun, et le patch ne change pas, si `clip` n'est pas
    /// une telle copie ou n'en est pas une valide.
    pub fn paste(&mut self, clip: &str, position: Option<[f32; 2]>) -> Vec<NodeId> {
        self.pasted(clip, position).unwrap_or_default()
    }

    fn pasted(&mut self, clip: &str, position: Option<[f32; 2]>) -> Option<Vec<NodeId>> {
        let mut value: serde_json::Value = serde_json::from_str(clip).ok()?;
        let clip: Clip = serde_json::from_value(value.get_mut(CLIP_MARK)?.take()).ok()?;
        let corner = |axis: usize| {
            let places = clip.nodes.iter().map(|node| node.position[axis]);
            places.fold(f32::MAX, f32::min)
        };
        let shift = match position {
            Some([x, y]) => [x - corner(0), y - corner(1)],
            None => [PASTE_SHIFT; 2],
        };
        let mut patch = self.clone();
        // Ancien identifiant, et celui de la copie.
        let mut renamed: Vec<(NodeId, NodeId)> = Vec::with_capacity(clip.nodes.len());
        for mut node in clip.nodes {
            if renamed.iter().any(|&(old, _)| old == node.id) {
                return None;
            }
            let id = NodeId(patch.next_id);
            patch.next_id += 1;
            renamed.push((node.id, id));
            node.id = id;
            node.position = [node.position[0] + shift[0], node.position[1] + shift[1]];
            node.fill_defaults();
            patch.nodes.push(node);
        }
        for mut cable in clip.cables {
            for end in [&mut cable.from, &mut cable.to] {
                end.node = renamed.iter().find(|&&(old, _)| old == end.node)?.1;
            }
            patch.cables.push(cable);
        }
        patch.validate().ok()?;
        *self = patch;
        Some(renamed.into_iter().map(|(_, new)| new).collect())
    }

    /// Supprime un module et tous les câbles qui y sont branchés.
    pub fn remove_node(&mut self, id: NodeId) -> Result<(), PatchError> {
        let index = self
            .nodes
            .iter()
            .position(|n| n.id == id)
            .ok_or(PatchError::UnknownNode(id))?;
        self.nodes.remove(index);
        self.cables.retain(|c| c.from.node != id && c.to.node != id);
        self.connectors.retain(|c| c.port.node != id);
        self.prune_panels();
        // Les macros du module, ou de ce que contenait un sous-patch.
        for target in &mut self.macros {
            if target.as_ref().is_some_and(|t| t.outermost() == id) {
                *target = None;
            }
        }
        Ok(())
    }

    /// Paramètre piloté par chaque macro.
    pub fn macros(&self) -> &[Option<MacroTarget>] {
        &self.macros
    }

    /// Macro qui pilote ce paramètre d'un module du patch principal, s'il y
    /// en a une.
    pub fn macro_of(&self, node: NodeId, param: &str) -> Option<usize> {
        self.macro_of_at(&[], node, param)
    }

    /// Comme [`Patch::macro_of`], pour un module situé au bout de `path`, la
    /// suite des sous-patchs traversés depuis le patch principal.
    pub fn macro_of_at(&self, path: &[NodeId], node: NodeId, param: &str) -> Option<usize> {
        self.macros.iter().position(|t| {
            t.as_ref()
                .is_some_and(|t| t.path == path && t.node == node && t.param == param)
        })
    }

    /// Module désigné par une cible de macro.
    pub fn macro_node(&self, target: &MacroTarget) -> Option<&Node> {
        self.subpatch(&target.path)?.node(target.node)
    }

    /// Libère les macros dont la cible n'existe plus : un module supprimé ou
    /// regroupé à l'intérieur d'un sous-patch, que le patch principal ne voit
    /// pas passer. Renvoie `true` si une macro a été libérée.
    pub fn prune_macros(&mut self) -> bool {
        let stale: Vec<usize> = (0..self.macros.len())
            .filter(|&index| {
                self.macros[index]
                    .as_ref()
                    .is_some_and(|target| self.macro_param(target).is_err())
            })
            .collect();
        for &index in &stale {
            self.macros[index] = None;
        }
        !stale.is_empty()
    }

    /// Paramètre désigné par une cible de macro, s'il se prête à
    /// l'automation : continu, et sans effet sur la forme du graphe.
    fn macro_param(&self, target: &MacroTarget) -> Result<&'static Param, PatchError> {
        let node = self
            .macro_node(target)
            .ok_or(PatchError::UnknownNode(target.node))?;
        node.kind
            .params()
            .iter()
            .find(|p| p.id == target.param && !p.structural && p.choices.is_empty())
            .ok_or_else(|| PatchError::UnknownParam {
                node: target.node,
                param: target.param.clone(),
            })
    }

    /// Cible de la macro `index`, avec le rang et la description du
    /// paramètre qu'elle pilote.
    pub fn macro_binding(&self, index: usize) -> Option<(&MacroTarget, usize, &'static Param)> {
        let target = self.macros.get(index)?.as_ref()?;
        let node = self.macro_node(target)?;
        let param = node.kind.param_index(&target.param)?;
        Some((target, param, &node.kind.params()[param]))
    }

    /// Fait piloter un paramètre par la macro `index`. Un paramètre n'a
    /// qu'une macro : il est retiré de celle qui le pilotait.
    pub fn assign_macro(
        &mut self,
        index: usize,
        node: NodeId,
        param: &str,
    ) -> Result<(), PatchError> {
        self.assign_macro_at(index, &[], node, param)
    }

    /// Comme [`Patch::assign_macro`], pour un module situé au bout de
    /// `path`, la suite des sous-patchs traversés depuis le patch principal.
    /// Les macros appartiennent toujours au patch principal.
    pub fn assign_macro_at(
        &mut self,
        index: usize,
        path: &[NodeId],
        node: NodeId,
        param: &str,
    ) -> Result<(), PatchError> {
        let target = MacroTarget {
            path: path.to_vec(),
            node,
            param: param.to_owned(),
        };
        self.macro_param(&target)?;
        if index >= MACRO_COUNT {
            return Err(PatchError::UnknownMacro(index));
        }
        if let Some(previous) = self.macro_of_at(path, node, param) {
            self.macros[previous] = None;
        }
        self.macros[index] = Some(target);
        Ok(())
    }

    /// Libère la macro `index`.
    pub fn clear_macro(&mut self, index: usize) {
        if let Some(target) = self.macros.get_mut(index) {
            *target = None;
        }
    }

    pub fn set_position(&mut self, id: NodeId, position: [f32; 2]) -> Result<(), PatchError> {
        self.node_mut(id)?.position = position;
        Ok(())
    }

    /// Règle un paramètre. La valeur est ramenée dans l'intervalle du
    /// paramètre ; la valeur retenue est renvoyée.
    pub fn set_param(&mut self, id: NodeId, param: &str, value: f32) -> Result<f32, PatchError> {
        let node = self.node_mut(id)?;
        let index = node
            .kind
            .param_index(param)
            .ok_or_else(|| PatchError::UnknownParam {
                node: id,
                param: param.to_owned(),
            })?;
        let value = node.kind.params()[index].clamp(value);
        node.params.insert(param.to_owned(), value);
        Ok(value)
    }

    /// Choisit le fichier d'un échantillonneur (`None` : aucun).
    pub fn set_sample(&mut self, id: NodeId, path: Option<String>) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        node.sample = path.filter(|p| !p.trim().is_empty());
        Ok(())
    }

    /// Remplace les notes d'un piano roll. Elles sont triées par début.
    pub fn set_notes(&mut self, id: NodeId, mut notes: Vec<ClipNote>) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        if node.kind != ModuleKind::PianoRoll || notes.iter().any(|n| !n.is_valid()) {
            return Err(PatchError::InvalidNotes(id));
        }
        notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
        node.notes = notes;
        Ok(())
    }

    /// Remplace le texte du programme d'un module « Tempo » (vide : pas de
    /// programme). Un texte illisible est refusé, avec la raison.
    pub fn set_program(&mut self, id: NodeId, program: String) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        check_program(node.kind, &program).map_err(|e| PatchError::InvalidProgram(id, e))?;
        node.program = program;
        Ok(())
    }

    /// Remplace les départs d'un « Motif » ou de « Percussions » (voir
    /// [`Cues`]) ; vide : plus aucun. Un texte illisible est refusé, avec la
    /// raison.
    pub fn set_cues(&mut self, id: NodeId, cues: &str) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        if !node.kind.takes_cues() {
            let reason = format!("le module « {} » n'a pas de départs", node.kind.label());
            return Err(PatchError::InvalidProgram(id, reason));
        }
        let cues = Cues::parse(cues).map_err(|e| PatchError::InvalidProgram(id, e.message))?;
        node.cues = cues.write();
        Ok(())
    }

    /// Vérifie qu'un câble relie deux ports existants et compatibles.
    fn check_cable(&self, cable: &Cable) -> Result<(), PatchError> {
        let from = self
            .node(cable.from.node)
            .ok_or(PatchError::UnknownNode(cable.from.node))?;
        let to = self
            .node(cable.to.node)
            .ok_or(PatchError::UnknownNode(cable.to.node))?;
        let output = from
            .output_index(&cable.from.port)
            .and_then(|i| from.output_kind(i))
            .ok_or_else(|| PatchError::UnknownOutput {
                node: from.id,
                port: cable.from.port.clone(),
            })?;
        let input = to
            .input_index(&cable.to.port)
            .and_then(|i| to.input_kind(i))
            .ok_or_else(|| PatchError::UnknownInput {
                node: to.id,
                port: cable.to.port.clone(),
            })?;
        if !output.can_feed(input) {
            return Err(PatchError::IncompatiblePorts {
                from: output,
                to: input,
            });
        }
        Ok(())
    }

    /// Indique si le câble pourrait être ajouté, et sinon pourquoi.
    pub fn can_connect(&self, from: &PortRef, to: &PortRef) -> Result<(), PatchError> {
        let cable = Cable {
            from: from.clone(),
            to: to.clone(),
        };
        self.check_cable(&cable)?;
        if self.cables.contains(&cable) {
            return Err(PatchError::DuplicateCable);
        }
        if self.reaches(to.node, from.node) {
            return Err(PatchError::Cycle);
        }
        Ok(())
    }

    /// Ajoute un câble d'une sortie vers une entrée.
    pub fn connect(&mut self, from: PortRef, to: PortRef) -> Result<(), PatchError> {
        self.can_connect(&from, &to)?;
        self.cables.push(Cable { from, to });
        Ok(())
    }

    /// Retire un câble. Renvoie `false` s'il n'existait pas.
    pub fn disconnect(&mut self, from: &PortRef, to: &PortRef) -> bool {
        let before = self.cables.len();
        self.cables.retain(|c| &c.from != from || &c.to != to);
        self.cables.len() != before
    }

    /// Indique si le signal de `start` atteint `target` sans passer par un
    /// module à retard (un nœud s'atteint lui-même).
    fn reaches(&self, start: NodeId, target: NodeId) -> bool {
        let mut stack = vec![start];
        let mut seen = vec![start];
        while let Some(current) = stack.pop() {
            if current == target {
                return true;
            }
            if self.node(current).is_some_and(|n| n.kind.breaks_cycles()) {
                continue;
            }
            for cable in self.cables.iter().filter(|c| c.from.node == current) {
                if !seen.contains(&cable.to.node) {
                    seen.push(cable.to.node);
                    stack.push(cable.to.node);
                }
            }
        }
        false
    }

    /// Ordre d'évaluation des nœuds : chaque nœud vient après ceux dont il
    /// reçoit le signal. L'ordre est déterministe.
    pub fn topological_order(&self) -> Result<Vec<NodeId>, PatchError> {
        let blocking = |cable: &&Cable| {
            self.node(cable.from.node)
                .is_some_and(|n| !n.kind.breaks_cycles())
        };
        let mut pending: Vec<(NodeId, usize)> = self
            .nodes
            .iter()
            .map(|node| {
                let incoming = self
                    .cables
                    .iter()
                    .filter(blocking)
                    .filter(|c| c.to.node == node.id)
                    .count();
                (node.id, incoming)
            })
            .collect();
        let mut order = Vec::with_capacity(pending.len());
        while let Some(index) = pending.iter().position(|&(_, incoming)| incoming == 0) {
            let (id, _) = pending.remove(index);
            order.push(id);
            for cable in self.cables.iter().filter(blocking) {
                if cable.from.node == id
                    && let Some(entry) = pending.iter_mut().find(|(n, _)| *n == cable.to.node)
                {
                    entry.1 -= 1;
                }
            }
        }
        if pending.is_empty() {
            Ok(order)
        } else {
            Err(PatchError::Cycle)
        }
    }

    /// Dispose les modules en colonnes, de gauche à droite dans le sens du
    /// signal : chaque module est placé à droite de ceux qui l'alimentent.
    /// Colonnes et rangées prennent la place que les modules occupent à
    /// l'écran, pour qu'aucun n'en couvre un autre.
    pub fn auto_layout(&mut self) {
        /// Espace laissé entre deux colonnes, puis entre deux modules d'une
        /// colonne : de quoi voir passer les câbles.
        const GAP: [f32; 2] = [80.0, 50.0];
        let Ok(order) = self.topological_order() else {
            return;
        };
        let mut columns: Vec<(NodeId, usize)> = Vec::with_capacity(order.len());
        for &id in &order {
            let column = self
                .cables
                .iter()
                .filter(|c| c.to.node == id)
                .filter_map(|c| columns.iter().find(|(n, _)| *n == c.from.node))
                .map(|&(_, column)| column + 1)
                .max()
                .unwrap_or(0);
            columns.push((id, column));
        }
        let count = columns.iter().map(|&(_, column)| column + 1).max();
        let size = |id: NodeId| {
            let node = self.node(id).map(Node::layout_size);
            self.mixer_size(id).or(node).unwrap_or([0.0; 2])
        };
        // Chaque colonne est aussi large que son plus large module.
        let mut lefts = vec![20.0f32; count.unwrap_or(0)];
        for column in 1..lefts.len() {
            let inside = columns.iter().filter(|&&(_, c)| c == column - 1);
            let width = inside.map(|&(id, _)| size(id)[0]).fold(0.0, f32::max);
            lefts[column] = lefts[column - 1] + width + GAP[0];
        }
        let mut tops = vec![20.0f32; lefts.len()];
        let mut positions = Vec::with_capacity(columns.len());
        for (id, column) in columns {
            positions.push((id, [lefts[column], tops[column]]));
            tops[column] += size(id)[1] + GAP[1];
        }
        for (id, position) in positions {
            if let Ok(node) = self.node_mut(id) {
                node.position = position;
            }
        }
    }

    /// Patch contenu dans le sous-patch désigné par `path` : la suite des
    /// sous-patchs à ouvrir depuis ce patch. Un chemin vide désigne ce patch.
    pub fn subpatch(&self, path: &[NodeId]) -> Option<&Patch> {
        match path.split_first() {
            None => Some(self),
            Some((&first, rest)) => self.node(first)?.inner()?.subpatch(rest),
        }
    }

    /// Comme [`Patch::subpatch`], en écriture.
    pub fn subpatch_mut(&mut self, path: &[NodeId]) -> Option<&mut Patch> {
        match path.split_first() {
            None => Some(self),
            Some((&first, rest)) => self
                .nodes
                .iter_mut()
                .find(|n| n.id == first)?
                .inner
                .as_deref_mut()?
                .subpatch_mut(rest),
        }
    }

    /// Ajoute un sous-patch contenant `inner`. Les modules « Entrées » et
    /// « Sorties » d'un ancien groupe y deviennent des connecteurs.
    pub fn add_subpatch(
        &mut self,
        mut inner: Patch,
        label: Option<String>,
        position: [f32; 2],
    ) -> NodeId {
        inner.lift_boundaries();
        let id = self.add_node(ModuleKind::SubPatch, position);
        if let Ok(node) = self.node_mut(id) {
            node.inner = Some(Box::new(inner));
            node.label = label.filter(|l| !l.trim().is_empty());
        }
        id
    }

    /// Nomme un module ; sans nom, il reprend celui de son type.
    pub fn set_label(&mut self, id: NodeId, label: Option<String>) -> Result<(), PatchError> {
        self.node_mut(id)?.label = label.filter(|l| !l.trim().is_empty());
        Ok(())
    }

    /// Choisit le périphérique d'un module (`None` : celui du système).
    pub fn set_device(&mut self, id: NodeId, device: Option<String>) -> Result<(), PatchError> {
        self.node_mut(id)?.device = device.filter(|d| !d.trim().is_empty());
        Ok(())
    }

    /// Un clavier MIDI annonce, sur le canal `channel` (de 0 à 15), qu'on y
    /// a choisi l'instrument `program` (de 0 à 127) : les modules
    /// « Instrument » branchés sur une entrée MIDI qui l'écoute, et qui suit
    /// l'instrument du clavier, le prennent. Renvoie `true` si l'un d'eux a
    /// changé.
    pub fn follow_program(&mut self, channel: u8, program: u8) -> bool {
        // Sur le canal 10, le programme désigne une batterie.
        if channel == 9 {
            return false;
        }
        let mut changed = false;
        let listens = |node: &Node| {
            let value = |id: &str| node.param(id).unwrap_or(0.0);
            let wanted = value("channel") as u8;
            node.kind == ModuleKind::MidiInput
                && value("follow") >= 0.5
                && (wanted == 0 || wanted == channel + 1)
        };
        let followers: Vec<NodeId> = self
            .cables
            .iter()
            .filter(|c| self.node(c.from.node).is_some_and(listens))
            .map(|c| c.to.node)
            .filter(|&id| {
                self.node(id)
                    .is_some_and(|node| node.kind == ModuleKind::Instrument)
            })
            .collect();
        for id in followers {
            let current = self.node(id).and_then(|node| node.param("program"));
            if current != Some(f32::from(program)) {
                changed |= self.set_param(id, "program", f32::from(program)).is_ok();
            }
        }
        for node in &mut self.nodes {
            if let Some(inner) = &mut node.inner {
                changed |= inner.follow_program(channel, program);
            }
        }
        changed
    }

    /// Nomme les fichiers d'un enregistreur (`None` : le nom par défaut). Le
    /// nom ne garde ni dossier ni « .wav ».
    pub fn set_file_name(&mut self, id: NodeId, name: Option<String>) -> Result<(), PatchError> {
        let clean = |name: String| {
            let name = name.replace(['/', '\\', ':'], " ");
            let name = name.trim();
            let stem = name.len().saturating_sub(4);
            let name = match name.get(stem..) {
                Some(end) if end.eq_ignore_ascii_case(".wav") => &name[..stem],
                _ => name,
            };
            let hidden = |c: char| c == '.' || c.is_whitespace();
            name.trim_start_matches(hidden).trim_end().to_owned()
        };
        self.node_mut(id)?.file_name = name.map(clean).filter(|name| !name.is_empty());
        Ok(())
    }

    /// Choisit le dossier d'un enregistreur (`None` : le dossier par défaut).
    pub fn set_folder(&mut self, id: NodeId, folder: Option<String>) -> Result<(), PatchError> {
        self.node_mut(id)?.folder = folder.filter(|f| !f.trim().is_empty());
        Ok(())
    }

    /// Masque (`true`) ou affiche les réglages d'un module dans l'éditeur.
    pub fn set_collapsed(&mut self, id: NodeId, collapsed: bool) -> Result<(), PatchError> {
        self.node_mut(id)?.collapsed = collapsed;
        Ok(())
    }

    /// Taille du champ de programme d'un module dans l'éditeur (`None` :
    /// celle qui suit le texte).
    pub fn set_program_size(
        &mut self,
        id: NodeId,
        size: Option<[f32; 2]>,
    ) -> Result<(), PatchError> {
        self.node_mut(id)?.program_size = size;
        Ok(())
    }

    /// Remplace le texte d'un module « Texte ».
    pub fn set_comment(&mut self, id: NodeId, comment: String) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        if node.kind == ModuleKind::Text {
            node.comment = comment;
        }
        Ok(())
    }

    /// Choisit le fichier d'un module « Image » (`None` : aucun).
    pub fn set_image(&mut self, id: NodeId, path: Option<String>) -> Result<(), PatchError> {
        let node = self.node_mut(id)?;
        if node.kind == ModuleKind::Image {
            node.image = path.filter(|p| !p.trim().is_empty());
        }
        Ok(())
    }

    /// Coupe ou rétablit le module `id`.
    pub fn set_muted(&mut self, id: NodeId, muted: bool) -> Result<(), PatchError> {
        self.node_mut(id)?.muted = muted;
        Ok(())
    }

    /// Contourne le module `id`, ou le remet dans le circuit.
    pub fn set_bypassed(&mut self, id: NodeId, bypassed: bool) -> Result<(), PatchError> {
        self.node_mut(id)?.bypassed = bypassed;
        Ok(())
    }

    /// Profondeur maximale d'imbrication des sous-patchs.
    pub const MAX_DEPTH: usize = 8;

    /// Vérifie la cohérence de tout le patch.
    pub fn validate(&self) -> Result<(), PatchError> {
        self.validate_at(0)
    }

    fn validate_at(&self, depth: usize) -> Result<(), PatchError> {
        for (index, node) in self.nodes.iter().enumerate() {
            if node.id.0 == 0 || node.id.0 >= self.next_id {
                return Err(PatchError::InvalidNodeId(node.id));
            }
            if self.nodes[..index].iter().any(|n| n.id == node.id) {
                return Err(PatchError::DuplicateNode(node.id));
            }
            match (&node.inner, node.kind) {
                (Some(inner), ModuleKind::SubPatch) if depth < Self::MAX_DEPTH => {
                    inner.validate_at(depth + 1)?;
                }
                (None, kind) if kind != ModuleKind::SubPatch => {}
                _ => return Err(PatchError::InvalidSubPatch(node.id)),
            }
            let sorted = node.notes.windows(2).all(|w| w[0].start <= w[1].start);
            let allowed = node.kind == ModuleKind::PianoRoll || node.notes.is_empty();
            if !allowed || !sorted || node.notes.iter().any(|n| !n.is_valid()) {
                return Err(PatchError::InvalidNotes(node.id));
            }
            check_program(node.kind, &node.program)
                .map_err(|e| PatchError::InvalidProgram(node.id, e))?;
            for (name, &value) in &node.params {
                let Some(param) = node.kind.params().iter().find(|p| p.id == name) else {
                    return Err(PatchError::UnknownParam {
                        node: node.id,
                        param: name.clone(),
                    });
                };
                if !param.accepts(value) {
                    return Err(PatchError::ParamOutOfRange {
                        node: node.id,
                        param: name.clone(),
                        value,
                    });
                }
            }
        }
        self.check_connectors()?;
        for (index, cable) in self.cables.iter().enumerate() {
            self.check_cable(cable)?;
            if self.cables[..index].contains(cable) {
                return Err(PatchError::DuplicateCable);
            }
        }
        if self.macros.len() != MACRO_COUNT {
            return Err(PatchError::UnknownMacro(self.macros.len()));
        }
        for (index, target) in self.macros.iter().enumerate() {
            let Some(target) = target else { continue };
            self.macro_param(target)?;
            if self.macros[..index].contains(&Some(target.clone())) {
                return Err(PatchError::UnknownMacro(index));
            }
        }
        self.topological_order().map(|_| ())
    }

    /// Sérialise le patch en JSON lisible.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("un patch est toujours sérialisable")
    }

    /// Lit un patch en JSON. Le résultat est validé.
    pub fn from_json(json: &str) -> Result<Self, PatchError> {
        #[derive(Deserialize)]
        struct Header {
            version: u32,
        }
        // La version est lue d'abord : un format plus récent peut avoir une
        // autre forme, et l'erreur doit alors parler de version.
        let header: Header =
            serde_json::from_str(json).map_err(|e| PatchError::Format(e.to_string()))?;
        if header.version == 0 || header.version > FORMAT_VERSION {
            return Err(PatchError::UnsupportedVersion(header.version));
        }
        let raw: RawPatch =
            serde_json::from_str(json).map_err(|e| PatchError::Format(e.to_string()))?;
        Self::try_from(raw)
    }
}

/// Comme [`read_program`], dans le morceau de forme `form` : un motif qui
/// appelle une phrase que le morceau n'a pas, ou qui ne s'y lit pas, est
/// une erreur. Un tel texte reste accepté par [`Patch::set_program`], et
/// la phrase muette : elle peut être écrite plus tard.
pub fn read_program_in(kind: ModuleKind, text: &str, form: &Form) -> Result<(), ProgramError> {
    match kind {
        ModuleKind::Pattern => parse_pattern_in(text, 0, form).map(|_| ()),
        ModuleKind::Percussion => parse_percussion_in(text, 0, form).map(|_| ()),
        _ => read_program(kind, text),
    }
}

/// Motif d'un module « Motif » qu'on vient d'ajouter.
pub const DEFAULT_PATTERN: &str = "c3 [e3 g3] <a3 b3> ~";

#[cfg(test)]
mod tests;

/// Vérifie le programme d'un module : seuls les modules qui en ont un
/// acceptent un texte non vide, et il doit se lire.
fn check_program(kind: ModuleKind, program: &str) -> Result<(), String> {
    read_program(kind, program).map_err(|e| e.message)
}

/// Lit le programme `text` d'un module du type `kind`, dans le langage qui
/// lui revient : des valeurs ([`parse_program`]), un motif
/// ([`parse_pattern`]) ou un rythme ([`parse_percussion`]). L'erreur dit où le texte pèche.
pub fn read_program(kind: ModuleKind, text: &str) -> Result<(), ProgramError> {
    match kind {
        ModuleKind::Pattern => return parse_pattern(text, 0).map(|_| ()),
        ModuleKind::Percussion => return parse_percussion(text, 0).map(|_| ()),
        ModuleKind::Phrases => return read_phrases(text),
        _ => {}
    }
    match kind.program_range() {
        Some(range) => parse_program(text, range).map(|_| ()),
        None if text.is_empty() => Ok(()),
        None => Err(ProgramError {
            span: 0..text.len(),
            message: format!("le module « {} » n'a pas de programme", kind.label()),
        }),
    }
}
