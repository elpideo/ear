//! Langage des motifs du module « Motif » : une suite de notes écrite dans
//! la mini-notation de Strudel. Un cycle dure une mesure du morceau (quatre
//! temps en 4/4, voir [`crate::TimeSignature`]).
//!
//! ```text
//! c3 e3 g3 ~           // quatre pas égaux dans le cycle, le dernier muet
//! c3 [e3 g3] a3*2      // un pas partagé en deux, un pas joué deux fois
//! <c3 eb3> g3          // c3 au premier cycle, eb3 au suivant
//! [c3,e3,g3] ~ c4@2    // un accord, un silence, une note longue de deux pas
//! c2(3,8)              // rythme euclidien : 3 coups répartis sur 8 pas
//! ```
//!
//! - une note : `c3`, `eb4`, `f#2` (`#` ou `s` pour dièse, `b` pour bémol ;
//!   sans octave, l'octave 3), ou un numéro de note MIDI (`60`) ;
//! - `~` ou `-` : un silence ;
//! - les pas d'une suite se partagent le cycle à parts égales ;
//! - `[ … ]` : une suite jouée dans un seul pas ;
//! - `< … >` : un élément par cycle, à tour de rôle ; `<a@3 b>` tient `a`
//!   trois cycles ;
//! - `{ … }` : polymétrie, chaque couche au pas de la première ; `{ … }%4` :
//!   quatre pas par cycle ;
//! - `a, b` (dans `[ ]`, `< >`, `{ }` ou au premier niveau) : joués
//!   ensemble ; `a | b` : l'un des deux, tiré au sort à chaque cycle ;
//! - `?` : la note joue une fois sur deux, au hasard ; `?0.3` : elle saute
//!   avec une probabilité de 0,3 ;
//! - `*2` : deux fois plus vite ; `/2` : deux fois plus lent ;
//! - `!3` : répète le pas trois fois ; `!` seul : une fois de plus ;
//! - `@3` : le pas compte pour trois ; `_` : le pas d'avant s'allonge
//!   d'un pas ;
//! - `(3,8)` ou `(3,8,2)` : rythme euclidien, avec une rotation ;
//! - `:v0.6` : vélocité de 0 à 1 (1 par défaut) ; `:d0.5` : durée, en
//!   part du pas (0,5 : staccato ; au-delà de 1, la note chevauche la
//!   suivante). Sur un groupe, ils valent pour ses notes qui n'ont pas les
//!   leurs : `[c3 e3:v1]:v0.5` ;
//! - `:x0.5`, `:y-1`, `:z0.2` : trois réglages libres, de -1 à 1 (0 par
//!   défaut), lus sur les sorties « X », « Y » et « Z » ; sur un groupe,
//!   même règle que `:v` ;
//! - `:b(0..2)`, `:vib0.3`, `:vol(0.5..1)`, `:pan-1` : des variations qui
//!   suivent la note pendant qu'elle sonne, hauteur (en demi-tons),
//!   vibrato, volume et panoramique (voir [`crate::Expression`]) ; sur un
//!   groupe, `[c3 e3]:vol(0..1)`, la forme le couvre d'un bout à l'autre ;
//! - `I`, `V`, `bVII` : un degré de la tonalité du morceau, en chiffres
//!   romains (voir [`crate::harmony`]) ; `V-12` : une octave plus bas ;
//! - `°1`, `°3`, `°5` : la fondamentale, la tierce, la quinte de l'accord
//!   que la grille donne à cet endroit ; `°` seul : l'accord entier ;
//! - `$theme` : la phrase « theme » d'un module « Phrases » (voir
//!   [`crate::phrases`]), jouée comme un groupe écrit à cet endroit ;
//!   `$theme+12` : transposée de douze demi-tons vers le haut. Dans une
//!   alternance, elle tient toutes ses mesures : `<$couplet $refrain>` les
//!   enchaîne ;
//! - `//` : commentaire jusqu'à la fin de la ligne.
//!
//! Dans un morceau qui a une forme ([`crate::form`]), le motif dit ce qu'il
//! joue dans chaque section : une ligne `nom:` ouvre le texte d'une section,
//! jusqu'à la suivante.
//!
//! ```text
//! c2 ~ c2 ~            // avant la première section : pour les autres
//! A: c3 e3 g3 e3
//! B, pont:             // un même texte pour deux sections
//!   <[f3 a3] [g3 b3]>
//! fin: ~               // rien dans cette section
//! ```
//!
//! À chaque passage d'une section, son texte repart du début et tourne
//! jusqu'à la fin du passage. Une section sans texte joue ce qui précède la
//! première ligne `nom:`, ou rien. Un motif sans section ne suit pas la
//! forme : il tourne en boucle d'un bout à l'autre du morceau.
//!
//! Le motif boucle sur le plus petit nombre de cycles au bout duquel il se
//! répète. Avec du hasard, il se déroule sur au moins [`RANDOM_CYCLES`]
//! cycles, puis le même tirage recommence ; la graine en donne un autre.

use std::ops::Range;
use std::sync::Arc;

use crate::ClipNote;
use crate::cues::CueText;
use crate::expression::{self, Attribute, Contour, Expression, Gesture, Vibrato, WrittenVibrato};
use crate::form::{Form, MAX_SONG_BARS, is_name_char};
use crate::harmony::{Harmony, Key};
use crate::phrases::Phrases;
use crate::program::{BEATS_PER_BAR, ProgramError};

/// Nombre maximal de cycles avant que le motif ne se répète.
pub const MAX_CYCLES: u64 = 256;
/// Nombre maximal de notes dans la boucle.
pub const MAX_NOTES: usize = 4096;
/// Nombre maximal de notes d'un motif déroulé sur tout un morceau : au-delà,
/// la fin du morceau reste muette.
pub const MAX_SONG_NOTES: usize = 100_000;
/// Octave d'une note écrite sans octave, comme dans Strudel.
pub const DEFAULT_OCTAVE: i32 = 3;
/// Plus grande durée `:d`, en pas.
const MAX_DURATION: f64 = 16.0;
/// Plus grand facteur de `*`, `/` et `@`, et plus grand nombre de pas d'un
/// rythme euclidien ou d'une répétition.
const MAX_FACTOR: u64 = 64;
/// Profondeur maximale des groupes imbriqués.
const MAX_DEPTH: usize = 32;
/// Travail maximal du calcul des notes : un motif plus dense est refusé.
const MAX_WORK: usize = 1_000_000;
/// Nombre maximal d'appels de phrases dans un motif, ceux des phrases
/// appelées compris.
const MAX_CALLS: usize = 1024;
const EPSILON: f64 = 1e-9;
/// Plus grand retard d'une note humanisée, en temps : 20 ms à 120 à la noire.
pub const HUMAN_DELAY: f64 = 0.04;
/// Plus grande part de sa vélocité que perd une note humanisée.
pub const HUMAN_SOFTENING: f64 = 0.35;
/// Distingue les tirages du réglage « Humain » de ceux du texte.
const HUMAN_SEED: u64 = 0x4855_4D41_494E;

/// Note d'un motif, en temps (noires) depuis le début de la boucle.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternNote {
    pub start: f64,
    pub length: f64,
    /// Note MIDI.
    pub note: u8,
    /// Vélocité, de 0 à 1.
    pub velocity: f32,
    /// Réglages libres X, Y et Z, de -1 à 1.
    pub controls: [f32; 3],
    /// Variations écrites sur la note ou sur son groupe : `:b`, `:vib`,
    /// `:vol` et `:pan` (voir [`crate::Expression`]).
    pub expression: Option<Arc<Expression>>,
    /// Place de la note dans le texte, en octets.
    pub span: Range<usize>,
}

/// Motif déroulé : ses notes sur toute la boucle.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    /// Notes triées par début.
    pub notes: Vec<PatternNote>,
    /// Longueur de la boucle, en cycles (mesures).
    pub cycles: u64,
    /// Longueur d'un cycle, en temps : celle d'une mesure du morceau.
    pub bar: f64,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            notes: Vec::new(),
            cycles: 1,
            bar: f64::from(BEATS_PER_BAR),
        }
    }
}

impl Pattern {
    /// Longueur de la boucle, en temps.
    pub fn length(&self) -> f64 {
        self.cycles as f64 * self.bar
    }

    /// Plus grand nombre de notes jouées en même temps (au moins 1).
    pub fn voices(&self) -> usize {
        let mut edges: Vec<(f64, i32)> = self
            .notes
            .iter()
            .flat_map(|n| [(n.start, 1), (n.start + n.length, -1)])
            .collect();
        // À temps égal, une fin passe avant un début.
        edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut current = 0;
        let mut most = 1;
        for (_, step) in edges {
            current += step;
            most = most.max(current);
        }
        most as usize
    }

    /// Notes à donner au lecteur du piano roll.
    pub fn clip_notes(&self) -> Vec<ClipNote> {
        self.notes
            .iter()
            .map(|n| ClipNote {
                start: n.start as f32,
                length: n.length as f32,
                note: n.note,
                velocity: n.velocity,
                controls: n.controls,
            })
            .collect()
    }

    /// Les mêmes notes, jouées par une main moins sûre : à `amount` = 1,
    /// chacune part jusqu'à [`HUMAN_DELAY`] temps plus tard et perd jusqu'à
    /// [`HUMAN_SOFTENING`] de sa vélocité ; à 0, rien ne change. Les écarts
    /// sont tirés au hasard, toujours les mêmes pour une graine donnée. Une
    /// note ne part jamais en avance et finit quand elle finissait : aucune
    /// n'empiète sur une autre.
    pub fn humanized(&self, amount: f32, seed: u64) -> Vec<ClipNote> {
        self.performed(amount, seed).0
    }

    /// Les notes de [`Pattern::humanized`] et, dans le même ordre, les
    /// variations de chacune.
    pub fn performed(
        &self,
        amount: f32,
        seed: u64,
    ) -> (Vec<ClipNote>, Vec<Option<Arc<Expression>>>) {
        let amount = f64::from(amount.clamp(0.0, 1.0));
        let mut notes = self.clip_notes();
        let expressions = self.notes.iter().map(|note| note.expression.clone());
        if amount == 0.0 {
            return (notes, expressions.collect());
        }
        for (note, written) in notes.iter_mut().zip(&self.notes) {
            // Deux tirages par note, distingués par sa hauteur dans un accord.
            let draw = |kind: u64| {
                random(
                    seed ^ HUMAN_SEED,
                    kind << 8 | u64::from(written.note),
                    written.start,
                )
            };
            let late = (amount * HUMAN_DELAY * draw(1)).min(written.length / 2.0);
            note.start = (written.start + late) as f32;
            note.length = (written.length - late) as f32;
            note.velocity *= (1.0 - amount * HUMAN_SOFTENING * draw(2)) as f32;
        }
        let mut played: Vec<_> = notes.into_iter().zip(expressions).collect();
        played.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
        played.into_iter().unzip()
    }

    /// Place dans le texte des notes jouées à `position` (en temps depuis le
    /// début de la boucle).
    pub fn playing(&self, position: f64) -> Vec<Range<usize>> {
        let position = position.rem_euclid(self.length());
        self.notes
            .iter()
            .filter(|n| n.start <= position + EPSILON && position < n.start + n.length - EPSILON)
            .map(|n| n.span.clone())
            .collect()
    }
}

/// Note que donne l'accord de la grille : elle n'est connue qu'une fois le
/// motif placé dans le morceau.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tone {
    /// Degré de l'accord, compté depuis sa fondamentale (1) ; `None` :
    /// l'accord entier.
    degree: Option<u8>,
    /// Demi-tons en plus ou en moins.
    shift: i32,
}

/// Plus grand degré d'un accord qu'un motif peut demander : deux octaves.
const MAX_TONE: u64 = 15;

/// Motif déroulé dont des notes attendent encore leur accord.
#[derive(Clone, Debug, Default)]
struct Draft {
    pattern: Pattern,
    /// Pour chaque note du motif, l'accord qu'elle attend.
    tones: Vec<Option<Tone>>,
}

impl Draft {
    fn waits(&self) -> bool {
        self.tones.iter().any(Option::is_some)
    }

    /// Ajoute à `out` la note de rang `rank`, jouée à `at` temps du début
    /// du morceau : telle quelle, ou celles que lui donne l'accord qui y
    /// sonne. Elle se tait où la grille écrit qu'il n'y a pas d'accord.
    fn settle(&self, rank: usize, at: f64, harmony: &Harmony, out: &mut Vec<PatternNote>) {
        let note = &self.pattern.notes[rank];
        let Some(tone) = self.tones[rank] else {
            out.push(note.clone());
            return;
        };
        let Some(chord) = harmony.chord_at(at) else {
            return;
        };
        let pitches = match tone.degree {
            Some(degree) => vec![chord.degree(degree)],
            None => chord.notes(),
        };
        for pitch in pitches {
            if let Ok(pitch @ 0..=127) = u8::try_from(pitch + tone.shift) {
                out.push(PatternNote {
                    note: pitch,
                    ..note.clone()
                });
            }
        }
    }

    /// Le motif joué une fois, depuis `origin` temps du début du morceau.
    fn fixed(self, harmony: &Harmony, origin: f64) -> Pattern {
        if !self.waits() {
            return self.pattern;
        }
        let mut notes = Vec::with_capacity(self.pattern.notes.len());
        for (rank, note) in self.pattern.notes.iter().enumerate() {
            self.settle(rank, origin + note.start, harmony, &mut notes);
        }
        sort(&mut notes);
        Pattern {
            notes,
            ..self.pattern
        }
    }

    /// Le motif qui tourne en boucle depuis le début du morceau : s'il suit
    /// la grille, il se déroule jusqu'au bout du morceau de forme `form`,
    /// ou, sans forme, jusqu'à ce que sa boucle et celle de la grille
    /// retombent ensemble.
    fn looped(self, harmony: &Harmony, form: Option<&Form>) -> Result<Pattern, ProgramError> {
        if !self.waits() {
            return Ok(self.pattern);
        }
        let form = form.filter(|form| !form.is_empty());
        let cycles = match form {
            Some(form) => form.bars(),
            None if harmony.has_grid() => lcm(self.pattern.cycles, harmony.bars()),
            None => self.pattern.cycles,
        };
        if cycles > form.map_or(MAX_CYCLES, |_| MAX_SONG_BARS) {
            let span = self
                .pattern
                .notes
                .first()
                .map_or(0..0, |note| note.span.clone());
            return Err(ProgramError {
                span,
                message: format!(
                    "motif et grille ne retombent ensemble qu'au bout de plus de {MAX_CYCLES} mesures"
                ),
            });
        }
        let (bar, length) = (self.pattern.bar, self.pattern.length());
        let end = cycles as f64 * bar;
        let mut notes = Vec::new();
        let mut turn = 0.0;
        'song: while turn < end - EPSILON {
            for (rank, note) in self.pattern.notes.iter().enumerate() {
                let at = turn + note.start;
                if at >= end - EPSILON {
                    break;
                }
                if notes.len() >= MAX_SONG_NOTES {
                    break 'song;
                }
                let from = notes.len();
                self.settle(rank, at, harmony, &mut notes);
                for placed in &mut notes[from..] {
                    placed.start = at;
                    placed.length = placed.length.min(end - at);
                }
            }
            turn += length;
        }
        sort(&mut notes);
        Ok(Pattern { notes, cycles, bar })
    }
}

/// Range des notes par début, puis de la plus grave à la plus aiguë.
fn sort(notes: &mut [PatternNote]) {
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
}

/// Ce qu'il faut du morceau pour lire un motif.
#[derive(Clone, Copy)]
struct Song<'a> {
    /// Longueur d'une mesure, en temps.
    bar: f64,
    /// Phrases du morceau ; `None` : les appels `$nom` restent muets.
    phrases: Option<&'a Phrases>,
    /// Tonalité du morceau : celle des degrés `I`, `V`…
    key: Key,
}

/// Nombre de cycles sur lesquels se déroule un motif qui contient du
/// hasard : le tirage se répète ensuite.
pub const RANDOM_CYCLES: u64 = 16;

/// Lit un motif et le déroule. Un texte vide (ou fait de commentaires)
/// donne un motif muet d'un cycle. `seed` fixe le tirage du hasard (`?`,
/// `|`) : une autre graine donne un autre tirage.
pub fn parse_pattern(text: &str, seed: u64) -> Result<Pattern, ProgramError> {
    arrange(text, seed, false, None)
}

/// Comme [`parse_pattern`], dans un morceau : un motif écrit par sections se
/// déroule sur toute la `form`, chaque section à ses passages.
pub fn parse_pattern_in(text: &str, seed: u64, form: &Form) -> Result<Pattern, ProgramError> {
    arrange(text, seed, false, Some(form))
}

/// Comme [`parse_pattern_in`], pour des percussions.
pub fn parse_percussion_in(text: &str, seed: u64, form: &Form) -> Result<Pattern, ProgramError> {
    arrange(text, seed, true, Some(form))
}

/// Comme [`parse_pattern_in`], les phrases appelées restant muettes : ce que
/// joue un motif dont une phrase manque ou ne se lit pas.
pub(crate) fn parse_pattern_without_phrases(
    text: &str,
    seed: u64,
    form: &Form,
) -> Result<Pattern, ProgramError> {
    arrange_with(text, seed, false, Some(form), None)
}

/// Comme [`parse_pattern_without_phrases`], pour des percussions.
pub(crate) fn parse_percussion_without_phrases(
    text: &str,
    seed: u64,
    form: &Form,
) -> Result<Pattern, ProgramError> {
    arrange_with(text, seed, true, Some(form), None)
}

/// Texte d'une section dans un motif.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionBlock {
    /// Sections qui jouent ce texte.
    pub names: Vec<String>,
    /// Place de l'en-tête `nom:` dans le texte, en octets.
    pub header: Range<usize>,
    /// Place du texte de la section.
    pub body: Range<usize>,
}

/// Découpe d'un motif en sections.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sections {
    /// Place du texte qui précède la première section : tout le texte
    /// quand il n'y en a pas.
    pub common: Range<usize>,
    pub blocks: Vec<SectionBlock>,
}

/// Noms d'un en-tête de section en début de ligne (`A:`, `B, pont:`), et sa
/// longueur en octets. L'en-tête finit la ligne ou est suivi d'un blanc :
/// `c3:v0.5` n'en est pas un.
fn section_header(line: &str) -> Option<(Vec<String>, usize)> {
    let colon = line.find(':')?;
    let after = line[colon + 1..].chars().next();
    if after.is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let names: Vec<String> = line[..colon]
        .split(',')
        .map(|name| name.trim().to_owned())
        .collect();
    let named = |name: &String| !name.is_empty() && name.chars().all(is_name_char);
    names.iter().all(named).then_some((names, colon + 1))
}

/// Découpe `text` en sections : chaque ligne qui commence par `nom:` en
/// ouvre une.
pub fn pattern_sections(text: &str) -> Sections {
    let mut sections = Sections {
        common: 0..text.len(),
        blocks: Vec::new(),
    };
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some((names, length)) = section_header(line) {
            // L'en-tête commence après les blancs du début de la ligne.
            let indent = line.len() - line.trim_start().len();
            match sections.blocks.last_mut() {
                Some(previous) => previous.body.end = offset,
                None => sections.common.end = offset,
            }
            sections.blocks.push(SectionBlock {
                names,
                header: offset + indent..offset + length,
                body: offset + length..text.len(),
            });
        }
        offset += line.len();
    }
    sections
}

/// Lit le morceau de texte `span` comme un motif entier ; les places des
/// notes et des erreurs sont celles du texte complet.
fn parse_span(
    text: &str,
    span: Range<usize>,
    seed: u64,
    drums: bool,
    song: Song,
) -> Result<Draft, ProgramError> {
    let shift = |range: Range<usize>| range.start + span.start..range.end + span.start;
    let parsed = parse(&text[span.clone()], seed, drums, song);
    let mut draft = parsed.map_err(|error| ProgramError {
        span: shift(error.span),
        message: error.message,
    })?;
    for note in &mut draft.pattern.notes {
        note.span = shift(note.span.clone());
    }
    Ok(draft)
}

/// Lit un motif, par sections s'il en a. Sans forme, un motif à sections
/// joue en boucle ce qui précède la première, ou à défaut la première. Avec
/// une forme, il se déroule sur tout le morceau.
fn arrange(
    text: &str,
    seed: u64,
    drums: bool,
    form: Option<&Form>,
) -> Result<Pattern, ProgramError> {
    // Sans morceau, les phrases appelées restent muettes.
    arrange_with(text, seed, drums, form, form.map(|form| &form.phrases))
}

/// [`arrange`], avec les phrases `phrases` (voir [`parse`]).
fn arrange_with(
    text: &str,
    seed: u64,
    drums: bool,
    form: Option<&Form>,
    phrases: Option<&Phrases>,
) -> Result<Pattern, ProgramError> {
    let song = Song::of(form, phrases);
    let bar = song.bar;
    let none = Harmony::default();
    let harmony = form.map_or(&none, |form| &form.harmony);
    let Some(Blocks {
        sections,
        common,
        blocks,
    }) = parse_blocks(text, seed, drums, song)?
    else {
        return parse(text, seed, drums, song)?.looped(harmony, form);
    };
    let Some(form) = form.filter(|form| !form.is_empty()) else {
        return unsectioned(common, blocks).looped(harmony, None);
    };
    let mut notes = Vec::new();
    'song: for part in &form.parts {
        let written = sections
            .blocks
            .iter()
            .position(|block| block.names.contains(&part.name));
        let block = written.map_or(&common, |rank| &blocks[rank]);
        let (start, end) = form.span(part);
        // Le texte de la section tourne jusqu'à la fin du passage.
        let mut turn = start;
        while turn < end - EPSILON && !block.pattern.notes.is_empty() {
            for (rank, note) in block.pattern.notes.iter().enumerate() {
                let at = turn + note.start;
                if at >= end - EPSILON {
                    break;
                }
                if notes.len() >= MAX_SONG_NOTES {
                    break 'song;
                }
                let from = notes.len();
                block.settle(rank, at, harmony, &mut notes);
                for placed in &mut notes[from..] {
                    placed.start = at;
                    // Une note ne déborde pas sur la section suivante.
                    placed.length = placed.length.min(end - at);
                }
            }
            turn += block.pattern.length();
        }
    }
    if common.waits() || blocks.iter().any(Draft::waits) {
        sort(&mut notes);
    }
    Ok(Pattern {
        notes,
        cycles: form.bars(),
        bar,
    })
}

/// Ce que joue, sans forme, un motif écrit par sections : ce qui précède la
/// première, ou à défaut la première.
fn unsectioned(common: Draft, mut blocks: Vec<Draft>) -> Draft {
    if common.pattern.notes.is_empty() {
        blocks.swap_remove(0)
    } else {
        common
    }
}

impl<'a> Song<'a> {
    /// Ce qu'on retient du morceau de forme `form` ; sans morceau, des
    /// mesures de quatre temps en do majeur.
    fn of(form: Option<&Form>, phrases: Option<&'a Phrases>) -> Self {
        Self {
            // Un cycle dure une mesure du morceau.
            bar: form.map_or(f64::from(BEATS_PER_BAR), Form::bar),
            phrases,
            key: form.map_or_else(Key::default, |form| form.harmony.key()),
        }
    }
}

/// Textes d'un motif écrit par sections.
struct Blocks {
    sections: Sections,
    /// Ce qui précède la première section.
    common: Draft,
    /// Le texte de chaque section, dans l'ordre de `sections.blocks`.
    blocks: Vec<Draft>,
}

/// Lit les textes d'un motif écrit par sections ; `None` s'il n'en a pas.
fn parse_blocks(
    text: &str,
    seed: u64,
    drums: bool,
    song: Song,
) -> Result<Option<Blocks>, ProgramError> {
    let parse_span = |span: Range<usize>| parse_span(text, span, seed, drums, song);
    let sections = pattern_sections(text);
    if sections.blocks.is_empty() {
        return Ok(None);
    }
    let common = parse_span(sections.common.clone())?;
    let mut blocks = Vec::with_capacity(sections.blocks.len());
    for (rank, block) in sections.blocks.iter().enumerate() {
        let earlier = &sections.blocks[..rank];
        let twice = |name: &String| earlier.iter().any(|other| other.names.contains(name));
        if let Some(name) = block.names.iter().find(|name| twice(name)) {
            return Err(ProgramError {
                span: block.header.clone(),
                message: format!("la section « {name} » est écrite deux fois"),
            });
        }
        blocks.push(parse_span(block.body.clone())?);
    }
    Ok(Some(Blocks {
        sections,
        common,
        blocks,
    }))
}

/// Motif d'un module qui attend son départ : écrit par sections dans un
/// morceau qui a une forme, ses textes sont mis bout à bout (ce qui précède
/// la première section, puis chacune), et un départ lance celui de la section
/// où il est donné (voir [`CueText`]). Sinon, c'est le motif de
/// [`parse_pattern_in`], qu'un départ lance en entier.
pub(crate) fn parse_cued(
    text: &str,
    seed: u64,
    drums: bool,
    form: &Form,
    with_phrases: bool,
) -> Result<(Pattern, Vec<CueText>), ProgramError> {
    let bar = form.bar();
    let phrases = with_phrases.then_some(&form.phrases);
    let song = Song::of(Some(form), phrases);
    let harmony = &form.harmony;
    let Some(Blocks {
        sections,
        common,
        blocks,
    }) = parse_blocks(text, seed, drums, song)?
    else {
        // Lancé par un départ, le motif joue une fois : il lit la grille
        // depuis son début.
        let pattern = parse(text, seed, drums, song)?.fixed(harmony, 0.0);
        return Ok((pattern, Vec::new()));
    };
    if form.is_empty() {
        let pattern = unsectioned(common, blocks).fixed(harmony, 0.0);
        return Ok((pattern, Vec::new()));
    }
    let mut notes = Vec::new();
    let mut cycles = 0;
    // Début et longueur de chaque texte, en cycles : le commun d'abord.
    let mut places = Vec::with_capacity(blocks.len() + 1);
    let names = sections.blocks.iter().map(|block| Some(&block.names));
    for (block, names) in std::iter::once(common)
        .chain(blocks)
        .zip(std::iter::once(None).chain(names))
    {
        // Le texte d'une section lit la grille comme à son premier passage.
        let part =
            names.and_then(|names| form.parts.iter().find(|part| names.contains(&part.name)));
        let origin = part.map_or(0.0, |part| form.span(part).0);
        let block = block.fixed(harmony, origin);
        let offset = cycles as f64 * bar;
        notes.extend(block.notes.iter().map(|note| PatternNote {
            start: note.start + offset,
            ..note.clone()
        }));
        places.push((offset, block.length()));
        cycles += block.cycles;
    }
    let place = |name: &str| {
        let written = sections
            .blocks
            .iter()
            .position(|block| block.names.iter().any(|other| other == name));
        places[written.map_or(0, |rank| rank + 1)]
    };
    let mut texts: Vec<CueText> = form
        .parts
        .iter()
        .map(|part| {
            let (offset, length) = place(&part.name);
            CueText {
                start: part.start,
                end: part.start + part.bars,
                offset,
                length,
            }
        })
        .collect();
    // Après la fin du morceau : ce qui précède la première section.
    texts.push(CueText {
        start: form.bars(),
        end: u64::MAX,
        offset: places[0].0,
        length: places[0].1,
    });
    let pattern = Pattern { notes, cycles, bar };
    Ok((pattern, texts))
}

/// Comme [`parse_pattern`], avec des percussions ([`crate::DRUMS`]) à la
/// place des notes : `bd sd`. `:3` choisit une variante, `:d` la résonance
/// du coup ; ils se lisent dans `controls`, dans cet ordre, car un coup n'a
/// pas de réglage libre.
pub fn parse_percussion(text: &str, seed: u64) -> Result<Pattern, ProgramError> {
    arrange(text, seed, true, None)
}

/// Vérifie que `text` se lit comme une phrase, de notes ou de percussions ;
/// les phrases qu'elle appelle ne sont pas suivies.
pub(crate) fn check_phrase(text: &str, drums: bool) -> Result<(), ProgramError> {
    parse(text, 0, drums, Song::of(None, None)).map(|_| ())
}

/// Déroule le texte d'une phrase jouée seule, les phrases qu'elle appelle
/// étant suivies : ce qu'en montre l'aperçu de son module. Elle est écrite
/// en `key`, et ses notes prises à l'accord de la grille le sont à celui de
/// cette tonalité.
pub(crate) fn unfold_phrase(
    text: &str,
    drums: bool,
    bar: f64,
    key: Key,
    phrases: &Phrases,
) -> Result<Pattern, ProgramError> {
    let song = Song {
        bar,
        phrases: Some(phrases),
        key,
    };
    let harmony = Harmony::new(key, "", &[], bar);
    Ok(parse(text, 0, drums, song)?.fixed(&harmony, 0.0))
}

/// Lit un motif et trouve ses notes, en cycles, sur le nombre de cycles au
/// bout duquel il se répète. `None` : des phrases restées muettes empêchent
/// de le dérouler, il se tait.
fn unfold(
    text: &str,
    seed: u64,
    drums: bool,
    phrases: Option<&Phrases>,
    key: Key,
) -> Result<Option<(Vec<Event>, u64)>, ProgramError> {
    let mut parser = Parser {
        text,
        position: 0,
        depth: 0,
        draws: 0,
        drums,
        phrases,
        key,
        calls: 0,
        chain: Vec::new(),
        unknown: false,
        outline: None,
        term_end: 0,
        term_note: None,
    };
    let term = parser.group(None)?;
    // Des phrases restées muettes, dont la longueur n'est pas connue : le
    // texte se lit, mais ses couches ne tombent plus forcément ensemble.
    let unknown = parser.unknown;
    let whole = || {
        let start = text.len() - text.trim_start().len();
        start..text.trim_end().len().max(start)
    };
    let mut cycles = term.period();
    if term.is_random() {
        cycles = lcm(cycles, RANDOM_CYCLES);
    }
    if cycles > MAX_CYCLES && unknown {
        return Ok(None);
    }
    if cycles > MAX_CYCLES {
        return Err(ProgramError {
            span: whole(),
            message: format!(
                "motif trop long : il ne se répète qu'au bout de plus de {MAX_CYCLES} cycles"
            ),
        });
    }
    let mut query = Query {
        out: Vec::new(),
        work: 0,
        seed,
    };
    if !term.query(0.0, cycles as f64, &mut query) {
        if unknown {
            return Ok(None);
        }
        return Err(ProgramError {
            span: whole(),
            message: format!("motif trop dense : plus de {MAX_NOTES} notes par boucle"),
        });
    }
    Ok(Some((query.out, cycles)))
}

/// Lit et déroule un motif. Avec `phrases`, les appels `$nom` jouent leur
/// phrase, et un nom inconnu est une erreur ; sans, ils restent muets.
fn parse(text: &str, seed: u64, drums: bool, song: Song) -> Result<Draft, ProgramError> {
    let bar = song.bar;
    let silent = Pattern {
        notes: Vec::new(),
        cycles: 1,
        bar,
    };
    let Some((events, cycles)) = unfold(text, seed, drums, song.phrases, song.key)? else {
        return Ok(Draft {
            pattern: silent,
            tones: Vec::new(),
        });
    };
    let beats = bar;
    // Une note longue (`:d` au-delà de 1) s'arrête à la fin de la boucle.
    let loop_end = cycles as f64;
    let mut notes: Vec<(PatternNote, Option<Tone>)> = events
        .into_iter()
        .map(|e| {
            let duration = e.shape.duration.unwrap_or(1.0);
            // Un coup garde la longueur de son pas.
            let end = e.start + (e.end - e.start) * if drums { 1.0 } else { duration };
            let expression = expression(&e, end, beats);
            let note = PatternNote {
                start: e.start * beats,
                length: (end.min(loop_end) - e.start) * beats,
                note: e.note,
                velocity: e.shape.velocity.unwrap_or(1.0) as f32,
                controls: if drums {
                    [e.shape.variant.unwrap_or(0.0) as f32, duration as f32, 0.0]
                } else {
                    e.shape.controls.map(|c| c.unwrap_or(0.0) as f32)
                },
                expression,
                span: e.span,
            };
            (note, e.tone)
        })
        .filter(|(n, _)| n.length > EPSILON)
        .collect();
    notes.sort_by(|(a, _), (b, _)| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
    let (notes, tones) = notes.into_iter().unzip();
    let pattern = Pattern { notes, cycles, bar };
    Ok(Draft { pattern, tones })
}

/// Variations de la note `event`, qui sonne jusqu'à `end` (en cycles), dans
/// des cycles de `beats` temps.
fn expression(event: &Event, end: f64, beats: f64) -> Option<Arc<Expression>> {
    if !event.shape.varies().contains(&true) {
        return None;
    }
    let gesture = |contour: &Arc<Contour>, (from, to): (f64, f64)| {
        // Écrite sur la note seule, ou sur son accord, la forme couvre ce
        // qu'elle sonne.
        let own = (from - event.start).abs() < 1e-6 && (to - event.end).abs() < 1e-6;
        let to = if own { end } else { to };
        Gesture {
            contour: contour.clone(),
            start: (from - event.start) * beats,
            length: (to - from) * beats,
        }
    };
    let [bend, vibrato, volume, pan] = event.extents;
    let shape = &event.shape;
    Some(Arc::new(Expression {
        bend: shape.bend.as_ref().map(|c| gesture(c, bend)),
        vibrato: shape.vibrato.as_ref().map(|written| Vibrato {
            depth: gesture(&written.depth, vibrato),
            rate: written.rate,
            delay: written.delay,
        }),
        volume: shape.volume.as_ref().map(|c| gesture(c, volume)),
        pan: shape.pan.as_ref().map(|c| gesture(c, pan)),
    }))
}

/// Suite de pas ; un pas seul est l'élément même, sans être coupé à la fin
/// du cycle.
fn sequence(mut steps: Vec<(Term, f64)>) -> Term {
    if steps.len() == 1 {
        steps.pop().map_or(Term::Rest, |(term, _)| term)
    } else {
        Term::Sequence(steps)
    }
}

/// Somme des poids des pas.
fn total_weight(steps: &[(Term, f64)]) -> f64 {
    steps.iter().map(|(_, w)| w).sum()
}

/// Mise en forme d'une note ou d'un groupe ; `None` : rien d'écrit.
#[derive(Clone, Debug, Default)]
struct Shape {
    /// `:v`.
    velocity: Option<f64>,
    /// `:d`, en part du pas.
    duration: Option<f64>,
    /// `:x`, `:y` et `:z`.
    controls: [Option<f64>; 3],
    /// `:3`, variante d'une percussion.
    variant: Option<f64>,
    /// `:b`.
    bend: Option<Arc<Contour>>,
    /// `:vib`.
    vibrato: Option<Arc<WrittenVibrato>>,
    /// `:vol`.
    volume: Option<Arc<Contour>>,
    /// `:pan`.
    pan: Option<Arc<Contour>>,
}

impl Shape {
    /// Complète ce qui n'est pas écrit par ce que donne `other`.
    fn or(self, other: &Shape) -> Shape {
        Shape {
            velocity: self.velocity.or(other.velocity),
            duration: self.duration.or(other.duration),
            controls: std::array::from_fn(|i| self.controls[i].or(other.controls[i])),
            variant: self.variant.or(other.variant),
            bend: self.bend.or_else(|| other.bend.clone()),
            vibrato: self.vibrato.or_else(|| other.vibrato.clone()),
            volume: self.volume.or_else(|| other.volume.clone()),
            pan: self.pan.or_else(|| other.pan.clone()),
        }
    }

    /// Lesquelles des variations `:b`, `:vib`, `:vol` et `:pan` sont
    /// écrites.
    fn varies(&self) -> [bool; 4] {
        [
            self.bend.is_some(),
            self.vibrato.is_some(),
            self.volume.is_some(),
            self.pan.is_some(),
        ]
    }
}

/// Note trouvée en parcourant le motif, en cycles.
#[derive(Clone, Debug)]
struct Event {
    start: f64,
    end: f64,
    note: u8,
    /// La note est celle d'un accord de la grille : `note` ne dit rien.
    tone: Option<Tone>,
    shape: Shape,
    /// Portion, en cycles, que couvre chaque variation de `shape`, dans
    /// l'ordre de [`Shape::varies`].
    extents: [(f64, f64); 4],
    span: Range<usize>,
    origin: Option<Arc<PhraseOrigin>>,
}

/// D'où vient une note jouée par l'appel d'une phrase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhraseOrigin {
    /// La phrase où la note est écrite.
    pub phrase: String,
    /// Place de son mot dans le texte de cette phrase, en octets.
    pub span: Range<usize>,
    /// Demi-tons dont les appels l'ont transposée.
    pub shift: i32,
}

/// État du déroulement : les notes trouvées, le travail fait, la graine du
/// hasard.
struct Query {
    out: Vec<Event>,
    work: usize,
    seed: u64,
}

impl Query {
    /// Compte une unité de travail ; `false` au-delà du maximum.
    fn tick(&mut self) -> bool {
        self.work += 1;
        self.work <= MAX_WORK
    }
}

/// Motif lu, avant d'être déroulé. Le temps de chaque élément se compte en
/// cycles ; son parent le place et le comprime.
#[derive(Clone, Debug)]
enum Term {
    /// Une note, la place de son mot et, venue d'une phrase appelée, où
    /// elle y est écrite.
    Note(u8, Range<usize>, Option<Arc<PhraseOrigin>>),
    /// Une note de l'accord de la grille, de même.
    Tone(Tone, Range<usize>, Option<Arc<PhraseOrigin>>),
    Rest,
    /// Pas joués l'un après l'autre dans le cycle, avec leur poids.
    Sequence(Vec<(Term, f64)>),
    /// Éléments joués ensemble.
    Stack(Vec<Term>),
    /// Temps accéléré par `numerator / denominator`.
    Speed(Box<Term>, u64, u64),
    /// Chaque note est retirée avec la probabilité donnée ; le dernier
    /// nombre distingue les tirages.
    Degrade(Box<Term>, f64, u64),
    /// Un élément tiré au sort à chaque cycle.
    Choice(Vec<Term>, u64),
    /// Mise en forme de ses notes qui n'ont pas la leur.
    Shape(Box<Term>, Shape),
}

/// Retient qu'une note écrite à `at` vient de la phrase `name`, appelée à
/// `span` et transposée de `shift` demi-tons : elle prend la place de l'appel.
fn called(
    origin: &mut Option<Arc<PhraseOrigin>>,
    at: &mut Range<usize>,
    span: &Range<usize>,
    shift: i32,
    name: &str,
) {
    // Une note d'une phrase appelée par celle-ci garde sa première origine.
    *origin = Some(Arc::new(match origin.take() {
        Some(inner) => PhraseOrigin {
            shift: inner.shift + shift,
            ..(*inner).clone()
        },
        None => PhraseOrigin {
            phrase: name.to_owned(),
            span: at.clone(),
            shift,
        },
    }));
    *at = span.clone();
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Plus petit commun multiple, plafonné juste au-dessus de [`MAX_CYCLES`].
fn lcm(a: u64, b: u64) -> u64 {
    (a / gcd(a, b)).saturating_mul(b).min(MAX_CYCLES + 1)
}

/// `value` en fraction `(numérateur, dénominateur)` réduite ; les poids
/// sont des sommes de fractions de petits dénominateurs.
fn fraction(value: f64) -> (u64, u64) {
    for denominator in 1..=4096u64 {
        let numerator = value * denominator as f64;
        if (numerator - numerator.round()).abs() < 1e-6 {
            let numerator = numerator.round().max(1.0) as u64;
            let divisor = gcd(numerator, denominator);
            return (numerator / divisor, denominator / divisor);
        }
    }
    (value.round().max(1.0) as u64, 1)
}

/// Brassage de 64 bits (splitmix64).
pub(crate) fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Nombre pseudo-aléatoire de [0, 1), toujours le même pour une graine, un
/// tirage et un instant donnés.
fn random(seed: u64, draw: u64, time: f64) -> f64 {
    let time = (time * 1e6).round() as i64 as u64;
    let hash = mix(seed ^ mix(draw ^ mix(time)));
    (hash >> 11) as f64 / (1u64 << 53) as f64
}

impl Term {
    /// Nombre de cycles au bout duquel l'élément se répète, hasard mis à
    /// part.
    fn period(&self) -> u64 {
        match self {
            Term::Note(..) | Term::Tone(..) | Term::Rest => 1,
            Term::Sequence(steps) => steps.iter().map(|(t, _)| t.period()).fold(1, lcm),
            Term::Stack(terms) | Term::Choice(terms, _) => {
                terms.iter().map(Term::period).fold(1, lcm)
            }
            Term::Degrade(term, ..) | Term::Shape(term, ..) => term.period(),
            // L'élément accéléré par a/b se répète au bout de p de ses
            // cycles : il faut P cycles avec P·a/b multiple de p.
            Term::Speed(term, numerator, denominator) => {
                let p = term.period().saturating_mul(*denominator);
                (p / gcd(p, *numerator)).min(MAX_CYCLES + 1)
            }
        }
    }

    /// L'élément contient du hasard.
    fn is_random(&self) -> bool {
        match self {
            Term::Note(..) | Term::Tone(..) | Term::Rest => false,
            Term::Degrade(..) | Term::Choice(..) => true,
            Term::Sequence(steps) => steps.iter().any(|(t, _)| t.is_random()),
            Term::Stack(terms) => terms.iter().any(Term::is_random),
            Term::Speed(term, ..) | Term::Shape(term, ..) => term.is_random(),
        }
    }

    /// Donne à toutes les notes la place `span` dans le texte, et les
    /// transpose de `shift` demi-tons : ce sont celles de la phrase `name`,
    /// appelée là, et chacune retient où elle y est écrite. `false` si l'une
    /// sort des notes MIDI.
    fn relocate(&mut self, span: &Range<usize>, shift: i32, name: &str) -> bool {
        match self {
            Term::Rest => true,
            Term::Note(note, at, origin) => {
                called(origin, at, span, shift, name);
                let moved = i32::from(*note) + shift;
                *note = moved.clamp(0, 127) as u8;
                (0..=127).contains(&moved)
            }
            Term::Tone(tone, at, origin) => {
                called(origin, at, span, shift, name);
                tone.shift += shift;
                true
            }
            Term::Sequence(steps) => steps.iter_mut().all(|(t, _)| t.relocate(span, shift, name)),
            Term::Stack(terms) | Term::Choice(terms, _) => {
                terms.iter_mut().all(|t| t.relocate(span, shift, name))
            }
            Term::Speed(term, ..) | Term::Degrade(term, ..) | Term::Shape(term, ..) => {
                term.relocate(span, shift, name)
            }
        }
    }

    /// Ajoute les notes qui commencent dans `[begin, end)`. Renvoie
    /// `false` si le motif est trop dense.
    fn query(&self, begin: f64, end: f64, query: &mut Query) -> bool {
        let cycles = (begin.floor() as i64)..(end.ceil() as i64);
        match self {
            Term::Rest => true,
            Term::Note(_, span, origin) | Term::Tone(_, span, origin) => {
                let (note, tone) = match self {
                    Term::Tone(tone, ..) => (0, Some(*tone)),
                    Term::Note(note, ..) => (*note, None),
                    _ => (0, None),
                };
                for cycle in cycles {
                    let at = cycle as f64;
                    if at >= begin - EPSILON && at < end - EPSILON {
                        if query.out.len() >= MAX_NOTES {
                            return false;
                        }
                        query.out.push(Event {
                            start: at,
                            end: at + 1.0,
                            note,
                            tone,
                            shape: Shape::default(),
                            extents: [(0.0, 0.0); 4],
                            span: span.clone(),
                            origin: origin.clone(),
                        });
                    }
                }
                true
            }
            Term::Sequence(steps) => {
                let total: f64 = steps.iter().map(|(_, w)| w).sum();
                for cycle in cycles {
                    let c = cycle as f64;
                    let mut offset = 0.0;
                    for (term, weight) in steps {
                        if !query.tick() {
                            return false;
                        }
                        let width = weight / total;
                        let start = c + offset / total;
                        offset += weight;
                        let stop = start + width;
                        let (lo, hi) = (begin.max(start), end.min(stop));
                        if hi - lo <= EPSILON {
                            continue;
                        }
                        let from = query.out.len();
                        let inner = (c + (lo - start) / width, c + (hi - start) / width);
                        if !term.query(inner.0, inner.1, query) {
                            return false;
                        }
                        for event in &mut query.out[from..] {
                            let place = |at: f64| start + (at - c) * width;
                            event.start = place(event.start);
                            event.end = place(event.end).min(stop);
                            event.extents = event.extents.map(|(a, b)| (place(a), place(b)));
                        }
                    }
                }
                true
            }
            Term::Choice(terms, draw) => {
                for cycle in cycles {
                    if !query.tick() {
                        return false;
                    }
                    let c = cycle as f64;
                    let (lo, hi) = (begin.max(c), end.min(c + 1.0));
                    if hi - lo <= EPSILON {
                        continue;
                    }
                    let pick = random(query.seed, *draw, c) * terms.len() as f64;
                    let term = &terms[(pick as usize).min(terms.len() - 1)];
                    if !term.query(lo, hi, query) {
                        return false;
                    }
                }
                true
            }
            Term::Degrade(term, probability, draw) => {
                let from = query.out.len();
                if !term.query(begin, end, query) {
                    return false;
                }
                let seed = query.seed;
                let mut index = 0;
                query.out.retain(|event| {
                    let keep = index < from || random(seed, *draw, event.start) >= *probability;
                    index += 1;
                    keep
                });
                true
            }
            Term::Stack(terms) => terms.iter().all(|t| t.query(begin, end, query)),
            Term::Shape(term, shape) => {
                let from = query.out.len();
                if !term.query(begin, end, query) {
                    return false;
                }
                // Les notes plus intérieures gardent les leurs.
                for event in &mut query.out[from..] {
                    // Une variation couvre un tour de ce qui la porte : le
                    // cycle où commence la note, ou toute la note ralentie
                    // au-delà.
                    let cycle = (event.start + EPSILON).floor();
                    let extent = (cycle, event.end.max(cycle + 1.0));
                    let (own, given) = (event.shape.varies(), shape.varies());
                    for (i, taken) in event.extents.iter_mut().enumerate() {
                        if given[i] && !own[i] {
                            *taken = extent;
                        }
                    }
                    event.shape = std::mem::take(&mut event.shape).or(shape);
                }
                true
            }
            Term::Speed(term, numerator, denominator) => {
                let factor = *numerator as f64 / *denominator as f64;
                let from = query.out.len();
                if !term.query(begin * factor, end * factor, query) {
                    return false;
                }
                for event in &mut query.out[from..] {
                    event.start /= factor;
                    event.end /= factor;
                    event.extents = event.extents.map(|(a, b)| (a / factor, b / factor));
                }
                true
            }
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    position: usize,
    depth: usize,
    /// Nombre de tirages au sort (`?`, `|`) déjà lus : chacun a le sien.
    draws: u64,
    /// Le texte nomme des percussions, pas des notes.
    drums: bool,
    /// Phrases du morceau ; `None` : les appels `$nom` restent muets.
    phrases: Option<&'a Phrases>,
    /// Tonalité du morceau.
    key: Key,
    /// Nombre d'appels de phrases déjà suivis.
    calls: usize,
    /// Phrases en cours de lecture, de la première appelée à celle-ci.
    chain: Vec<&'a str>,
    /// Un appel est resté muet faute de phrases : sa longueur n'est pas
    /// connue.
    unknown: bool,
    /// Les suites du texte, pas à pas, quand on les relève (voir
    /// [`written_runs`]).
    outline: Option<Vec<WrittenRun>>,
    /// Où finit l'élément du dernier pas lu, avant ses modificateurs, et sa
    /// note quand c'en est une que son mot suffit à dire.
    term_end: usize,
    term_note: Option<u8>,
}

/// Façon de jouer les pas d'un groupe, d'après ses délimiteurs.
#[derive(Copy, Clone, PartialEq)]
enum Bracket {
    /// `[ ]`, ou le premier niveau : les pas partagent le cycle.
    Square,
    /// `< >` : un pas par cycle.
    Angle,
    /// `{ }` : les couches gardent le pas de la première.
    Curly,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.position..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Passe les blancs et les commentaires.
    fn skip(&mut self) {
        loop {
            let rest = self.rest();
            let trimmed = rest.trim_start();
            self.position += rest.len() - trimmed.len();
            if trimmed.starts_with("//") {
                self.position += trimmed.find('\n').unwrap_or(trimmed.len());
            } else {
                break;
            }
        }
    }

    /// Mot à la position courante, pour situer une erreur.
    fn word(&self) -> Range<usize> {
        let rest = self.rest();
        let first = rest.chars().next().map_or(0, char::len_utf8);
        let length = rest
            .find(|c: char| c.is_whitespace() || "[]<>{},|".contains(c))
            .unwrap_or(rest.len())
            .max(first);
        self.position..self.position + length
    }

    fn error(&self, span: Range<usize>, message: impl Into<String>) -> ProgramError {
        ProgramError {
            span,
            message: message.into(),
        }
    }

    /// Ce qu'on trouve à la position courante, pour un message d'erreur.
    fn found(&self) -> String {
        match self.peek() {
            None => "fin du texte".to_owned(),
            Some(_) => format!("« {} »", &self.text[self.word()]),
        }
    }

    /// Contenu d'un groupe jusqu'à `close` (ou la fin du texte), son
    /// ouvrant déjà lu : des couches séparées par des virgules (jouées
    /// ensemble) ou par des barres (une tirée au sort à chaque cycle).
    fn group(&mut self, close: Option<char>) -> Result<Term, ProgramError> {
        let bracket = match close {
            Some('>') => Bracket::Angle,
            Some('}') => Bracket::Curly,
            _ => Bracket::Square,
        };
        let mut layers = Vec::new();
        let mut separator = None;
        loop {
            layers.push(self.steps(close)?);
            self.skip();
            match self.peek() {
                Some(c @ (',' | '|')) => {
                    if separator.is_some_and(|s| s != c) {
                        let span = self.position..self.position + 1;
                        return Err(self.error(
                            span,
                            "« , » et « | » ne se mélangent pas dans un même groupe",
                        ));
                    }
                    if c == '|' && bracket == Bracket::Curly {
                        let span = self.position..self.position + 1;
                        return Err(self.error(span, "« | » n'a pas de sens dans « { } »"));
                    }
                    separator = Some(c);
                    self.position += 1;
                }
                found if found == close => {
                    if close.is_some() {
                        self.position += 1;
                    }
                    break;
                }
                Some(c) => {
                    let wanted = close.map_or("la fin".to_owned(), |c| format!("« {c} »"));
                    let span = self.position..self.position + c.len_utf8();
                    return Err(self.error(span, format!("« {c} » en trop, au lieu de {wanted}")));
                }
                None => {
                    let close = close.unwrap_or(']');
                    let span = self.text.len()..self.text.len();
                    return Err(self.error(span, format!("« {close} » manquant")));
                }
            }
        }
        let mut terms: Vec<Term> = match bracket {
            Bracket::Square => layers.into_iter().map(sequence).collect(),
            // Une alternance est la suite ralentie de son nombre de pas :
            // `<a@3 b>` tient a trois cycles.
            Bracket::Angle => layers
                .into_iter()
                .map(|steps| {
                    let (numerator, denominator) = fraction(total_weight(&steps));
                    Term::Speed(Box::new(sequence(steps)), denominator, numerator)
                })
                .collect(),
            Bracket::Curly => {
                let steps = match self.peek() {
                    Some('%') => {
                        self.position += 1;
                        self.ratio()?
                    }
                    _ => fraction(total_weight(&layers[0])),
                };
                layers
                    .into_iter()
                    .map(|layer| {
                        let (numerator, denominator) = fraction(total_weight(&layer));
                        let factor = (steps.0 * denominator, steps.1 * numerator);
                        let divisor = gcd(factor.0, factor.1).max(1);
                        let sequence = Box::new(sequence(layer));
                        Term::Speed(sequence, factor.0 / divisor, factor.1 / divisor)
                    })
                    .collect()
            }
        };
        Ok(match separator {
            _ if terms.len() == 1 => terms.pop().unwrap_or(Term::Rest),
            Some('|') => {
                self.draws += 1;
                Term::Choice(terms, self.draws)
            }
            _ => Term::Stack(terms),
        })
    }

    /// Pas d'une suite, jusqu'à une virgule ou une fermeture.
    fn steps(&mut self, close: Option<char>) -> Result<Vec<(Term, f64)>, ProgramError> {
        let mut steps: Vec<(Term, f64)> = Vec::new();
        let mut written: Vec<WrittenStep> = Vec::new();
        let sign = |at: usize, kind| WrittenStep {
            span: at..at + 1,
            term: at..at + 1,
            kind,
        };
        loop {
            self.skip();
            let at = self.position;
            match self.peek() {
                None | Some(',' | '|' | ']' | '>' | '}') => break,
                Some(c) if Some(c) == close => break,
                Some('_') => {
                    self.position += 1;
                    let Some(last) = steps.last_mut() else {
                        return Err(self
                            .error(at..at + 1, "« _ » allonge le pas d'avant : il n'y en a pas"));
                    };
                    last.1 += 1.0;
                    written.push(sign(at, WrittenKind::Hold));
                }
                Some('!')
                    if self.rest()[1..].starts_with(|c: char| !c.is_ascii_digit())
                        || self.rest().len() == 1 =>
                {
                    self.position += 1;
                    let Some(last) = steps.last().cloned() else {
                        return Err(
                            self.error(at..at + 1, "« ! » répète le pas d'avant : il n'y en a pas")
                        );
                    };
                    steps.push(last);
                    written.push(sign(at, WrittenKind::Again));
                }
                Some(first) => {
                    let (term, weight, count) = self.step(close == Some('>'))?;
                    if steps.len() + count > MAX_NOTES {
                        return Err(self.error(at..self.position, "trop de pas"));
                    }
                    let kind = match first {
                        '[' | '<' | '{' => WrittenKind::Group,
                        '~' | '-' => WrittenKind::Rest,
                        '$' => WrittenKind::Call,
                        _ => WrittenKind::Note(self.term_note),
                    };
                    written.push(WrittenStep {
                        span: at..self.position,
                        term: at..self.term_end,
                        kind,
                    });
                    steps.extend(std::iter::repeat_n((term, weight), count));
                }
            }
        }
        if steps.is_empty() {
            steps.push((Term::Rest, 1.0));
        }
        if let Some(outline) = &mut self.outline {
            outline.push(WrittenRun {
                alternated: close == Some('>'),
                polymetric: close == Some('}'),
                depth: self.depth,
                steps: written,
            });
        }
        Ok(steps)
    }

    /// Un pas et ses modificateurs : élément, poids, nombre de répétitions.
    /// `alternated` : le pas est celui d'une alternance `< >`, où une phrase
    /// appelée tient toutes ses mesures au lieu d'un seul cycle.
    fn step(&mut self, alternated: bool) -> Result<(Term, f64, usize), ProgramError> {
        let called = self.peek() == Some('$');
        let mut term = self.term()?;
        self.term_end = self.position;
        self.term_note = match &term {
            Term::Note(note, ..) => Some(*note),
            _ => None,
        };
        let mut weight = 1.0;
        if alternated && called {
            let cycles = term.period();
            if (2..=MAX_CYCLES).contains(&cycles) {
                term = Term::Speed(Box::new(term), cycles, 1);
                weight = cycles as f64;
            }
        }
        let mut count = 1;
        loop {
            let at = self.position;
            match self.peek() {
                Some('*') => {
                    self.position += 1;
                    let (numerator, denominator) = self.ratio()?;
                    term = Term::Speed(Box::new(term), numerator, denominator);
                }
                Some('/') if !self.rest().starts_with("//") => {
                    self.position += 1;
                    let (numerator, denominator) = self.ratio()?;
                    term = Term::Speed(Box::new(term), denominator, numerator);
                }
                Some('!') => {
                    self.position += 1;
                    if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        let times = self.integer(1, MAX_FACTOR)?;
                        count *= times as usize;
                    } else {
                        count += 1;
                    }
                }
                Some('@') => {
                    self.position += 1;
                    let (numerator, denominator) = self.ratio()?;
                    weight = numerator as f64 / denominator as f64;
                }
                Some('(') => {
                    self.position += 1;
                    term = self.euclid(term, at)?;
                }
                Some('?') => {
                    self.position += 1;
                    let probability = if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                        let (numerator, denominator) = self.ratio()?;
                        let probability = numerator as f64 / denominator as f64;
                        if probability > 1.0 {
                            let span = at..self.position;
                            return Err(self.error(span, "une probabilité va de 0 à 1"));
                        }
                        probability
                    } else {
                        0.5
                    };
                    self.draws += 1;
                    term = Term::Degrade(Box::new(term), probability, self.draws);
                }
                Some(':') => {
                    self.position += 1;
                    let mut shape = Shape::default();
                    match self.peek() {
                        _ if expression::attribute_name(self.rest()).is_some() => {
                            self.variation(at, &mut shape)?;
                        }
                        Some('v') => {
                            self.position += 1;
                            let message = "une vélocité va de 0 à 1";
                            shape.velocity = Some(self.amount(at, 0.0, 1.0, message)?);
                        }
                        Some('d') => {
                            self.position += 1;
                            let message = "une durée va de 0 (exclu) à 16 pas";
                            let duration = self.amount(at, 0.0, MAX_DURATION, message)?;
                            if duration <= 0.0 {
                                return Err(self.error(at..self.position, message));
                            }
                            shape.duration = Some(duration);
                        }
                        Some(name @ 'x'..='z') if !self.drums => {
                            self.position += 1;
                            let message = "un réglage libre va de -1 à 1";
                            let value = self.amount(at, -1.0, 1.0, message)?;
                            shape.controls[name as usize - 'x' as usize] = Some(value);
                        }
                        Some('0'..='9') if self.drums => {
                            let last = u64::from(crate::DRUM_VARIANTS) - 1;
                            shape.variant = Some(self.integer(0, last)? as f64);
                        }
                        _ => {
                            return Err(self.error(
                                at..self.position + self.peek().map_or(0, char::len_utf8),
                                if self.drums {
                                    "« : » s'écrit « :v » (vélocité), « :d » (résonance) ou « :2 » (variante)"
                                } else {
                                    "« : » s'écrit « :v » (vélocité), « :d » (durée), « :x », « :y », « :z », « :b » (hauteur), « :vib » (vibrato), « :vol » (volume) ou « :pan » (panoramique)"
                                },
                            ));
                        }
                    }
                    term = match term {
                        // `c3:v0.5:d0.3` : une seule mise en forme.
                        Term::Shape(inner, before) => Term::Shape(inner, shape.or(&before)),
                        other => Term::Shape(Box::new(other), shape),
                    };
                }
                _ => break,
            }
        }
        Ok((term, weight, count))
    }

    /// Lit `:b`, `:vib`, `:vol` ou `:pan` dans `shape`, son « : » déjà lu ;
    /// `at` est la place de celui-ci.
    fn variation(&mut self, at: usize, shape: &mut Shape) -> Result<(), ProgramError> {
        let Some(name) = expression::attribute_name(self.rest()) else {
            return Ok(());
        };
        if self.drums {
            let span = at..self.position + name.len();
            return Err(self.error(
                span,
                format!("« :{name} » s'écrit sur des notes, pas sur des percussions"),
            ));
        }
        self.position += name.len();
        let start = self.position;
        let (attribute, length) = expression::read(name, self.rest()).map_err(|error| {
            let span = error.span.start + start..error.span.end + start;
            self.error(span, error.message)
        })?;
        self.position += length;
        match attribute {
            Attribute::Bend(contour) => shape.bend = Some(contour),
            Attribute::Vibrato(vibrato) => shape.vibrato = Some(vibrato),
            Attribute::Volume(contour) => shape.volume = Some(contour),
            Attribute::Pan(contour) => shape.pan = Some(contour),
        }
        Ok(())
    }

    /// Nombre décimal entre `min` et `max`, pour un modificateur
    /// « : » ; `at` est son début, pour situer une erreur.
    fn amount(
        &mut self,
        at: usize,
        min: f64,
        max: f64,
        message: &str,
    ) -> Result<f64, ProgramError> {
        let rest = self.rest();
        let sign = usize::from(min < 0.0 && rest.starts_with('-'));
        let length = rest[sign..]
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .map_or(rest.len(), |end| sign + end);
        let value = rest[..length].parse::<f64>().ok();
        self.position += length;
        match value {
            Some(value) if (min..=max).contains(&value) => Ok(value),
            _ => Err(self.error(at..self.position, message)),
        }
    }

    /// Note, silence ou groupe.
    fn term(&mut self) -> Result<Term, ProgramError> {
        let at = self.position;
        match self.peek() {
            Some(open @ ('[' | '<' | '{')) => {
                self.position += 1;
                let close = match open {
                    '[' => ']',
                    '<' => '>',
                    _ => '}',
                };
                self.nested(|parser| parser.group(Some(close)))
            }
            Some('~' | '-') => {
                self.position += 1;
                Ok(Term::Rest)
            }
            Some('$') => self.phrase(),
            Some(c) if self.drums && c.is_ascii_alphanumeric() => self.drum(),
            Some('°') if !self.drums => self.tone(),
            Some(_) if !self.drums && written_degree(self.rest()) => self.degree(),
            Some(c) if c.is_ascii_digit() => {
                let note = self.integer(0, 127)?;
                Ok(Term::Note(note as u8, at..self.position, None))
            }
            Some(c) if c.is_ascii_alphabetic() => self.note(),
            _ => Err(self.error(
                self.word(),
                format!(
                    "{} au lieu d'une {}",
                    self.found(),
                    if self.drums { "percussion" } else { "note" }
                ),
            )),
        }
    }

    /// Appel d'une phrase, `$nom` ou `$nom+12` : son texte, lu comme un
    /// groupe écrit ici. Ses notes prennent la place de l'appel dans le
    /// texte, et la transposition demandée.
    fn phrase(&mut self) -> Result<Term, ProgramError> {
        let at = self.position;
        self.position += 1;
        let text = self.text;
        let rest = self.rest();
        let length = rest.find(|c: char| !is_name_char(c)).unwrap_or(rest.len());
        if length == 0 {
            let message = "« $ » appelle une phrase par son nom : « $theme »";
            return Err(self.error(at..at + 1, message));
        }
        let name = &text[self.position..self.position + length];
        self.position += length;
        let shift = self.shift()?;
        let span = at..self.position;
        if shift != 0 && self.drums {
            return Err(self.error(span, "une percussion ne se transpose pas"));
        }
        let Some(phrases) = self.phrases else {
            self.unknown = true;
            return Ok(Term::Rest);
        };
        let Some(body) = phrases.get(name) else {
            return Err(self.error(span, format!("phrase « {name} » inconnue")));
        };
        if self.chain.contains(&name) {
            let message = format!("la phrase « {name} » s'appelle elle-même");
            return Err(self.error(span, message));
        }
        if self.calls == MAX_CALLS || self.depth == MAX_DEPTH {
            return Err(self.error(span, "trop d'appels de phrases"));
        }
        let mut chain = self.chain.clone();
        chain.push(name);
        let mut inner = Parser {
            text: body,
            position: 0,
            depth: self.depth + 1,
            draws: self.draws,
            drums: self.drums,
            phrases: self.phrases,
            key: self.key,
            calls: self.calls + 1,
            chain,
            unknown: false,
            outline: None,
            term_end: 0,
            term_note: None,
        };
        let mut term = inner.group(None).map_err(|error| {
            // L'erreur est dans la phrase : ici, on montre l'appel.
            self.error(
                span.clone(),
                format!("phrase « {name} » : {}", error.message),
            )
        })?;
        self.draws = inner.draws;
        self.calls = inner.calls;
        if !term.relocate(&span, shift, name) {
            let message = format!("« {} » sort des notes MIDI (0 à 127)", &text[span.clone()]);
            return Err(self.error(span, message));
        }
        Ok(term)
    }

    /// Transposition écrite derrière un mot, `+12` ou `-5` : ses demi-tons,
    /// ou 0 s'il n'y en a pas.
    fn shift(&mut self) -> Result<i32, ProgramError> {
        let sign = self.peek().filter(|c| matches!(c, '+' | '-'));
        match sign {
            Some(sign) if self.rest()[1..].starts_with(|c: char| c.is_ascii_digit()) => {
                self.position += 1;
                let amount = self.integer(0, 127)? as i32;
                Ok(if sign == '-' { -amount } else { amount })
            }
            _ => Ok(0),
        }
    }

    /// Le mot qui finit ici n'est pas collé à des lettres ou des chiffres :
    /// sinon ce n'est pas celui qu'on a cru lire.
    fn ends(&self) -> bool {
        !self
            .rest()
            .starts_with(|c: char| c.is_alphanumeric() || c == '#' || c == '°')
    }

    /// Degré de la tonalité, en chiffres romains : `I`, `bVII`, `V-12`.
    /// C'est une note de sa gamme, la tonique dans l'octave 3.
    fn degree(&mut self) -> Result<Term, ProgramError> {
        let (at, word) = (self.position, self.word());
        let read = crate::harmony::key_degree(self.rest());
        if let Some((_, _, _, length)) = read {
            self.position += length;
        }
        let Some((degree, alter, _, _)) = read.filter(|_| self.ends()) else {
            let message = format!(
                "« {} » : degré inconnu (de I à VII, comme bVII ou V-12)",
                &self.text[word.clone()]
            );
            return Err(self.error(word, message));
        };
        let shift = self.shift()?;
        let span = at..self.position;
        let note = self.key.note(degree as u8 + 1) + alter + shift;
        match u8::try_from(note) {
            Ok(note @ 0..=127) => Ok(Term::Note(note, span, None)),
            _ => {
                let message = format!(
                    "« {} » sort des notes MIDI (0 à 127)",
                    &self.text[span.clone()]
                );
                Err(self.error(span, message))
            }
        }
    }

    /// Note de l'accord que la grille donne ici : `°1` sa fondamentale, `°3`
    /// sa tierce, `°5-12` sa quinte une octave plus bas ; `°` seul, l'accord
    /// entier.
    fn tone(&mut self) -> Result<Term, ProgramError> {
        let at = self.position;
        self.position += '°'.len_utf8();
        let degree = match self.peek().is_some_and(|c| c.is_ascii_digit()) {
            true => Some(self.integer(1, MAX_TONE)? as u8),
            false => None,
        };
        let shift = self.shift()?;
        if !self.ends() {
            let word = at..self.word().end;
            let message = format!(
                "« {} » : note d'accord inconnue (°1, °3, °5-12, ou ° seul)",
                &self.text[word.clone()]
            );
            return Err(self.error(word, message));
        }
        Ok(Term::Tone(Tone { degree, shift }, at..self.position, None))
    }

    fn nested(
        &mut self,
        inner: impl FnOnce(&mut Self) -> Result<Term, ProgramError>,
    ) -> Result<Term, ProgramError> {
        let at = self.position - 1;
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error(at..at + 1, "trop de groupes imbriqués"));
        }
        let term = inner(self);
        self.depth -= 1;
        term
    }

    /// Nom de percussion.
    fn drum(&mut self) -> Result<Term, ProgramError> {
        let rest = self.rest();
        let length = rest
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(rest.len());
        let span = self.position..self.position + length;
        let Some(drum) = crate::drum_by_id(&rest[..length]) else {
            let known: Vec<&str> = crate::DRUMS.iter().map(|drum| drum.id).collect();
            let message = format!(
                "« {} » : percussion inconnue ({})",
                &rest[..length],
                known.join(", ")
            );
            return Err(self.error(span, message));
        };
        self.position = span.end;
        Ok(Term::Note(drum.note, span, None))
    }

    /// Nom de note : lettre, altérations, octave.
    fn note(&mut self) -> Result<Term, ProgramError> {
        let span = self.word();
        let text = self.text;
        let word = &text[span.clone()];
        let unknown = || ProgramError {
            span: span.clone(),
            message: format!("« {word} » : note inconnue"),
        };
        let mut chars = word.char_indices().peekable();
        let semitone = match chars.next().map(|(_, c)| c.to_ascii_lowercase()) {
            Some('c') => 0,
            Some('d') => 2,
            Some('e') => 4,
            Some('f') => 5,
            Some('g') => 7,
            Some('a') => 9,
            Some('b') => 11,
            _ => return Err(unknown()),
        };
        let mut shift = 0;
        while let Some(&(_, c)) = chars.peek() {
            match c {
                '#' | 's' => shift += 1,
                'b' => shift -= 1,
                _ => break,
            }
            chars.next();
        }
        // L'octave, puis les modificateurs (`*`, `!`, `(`…) qui suivent.
        let digits_at = chars.peek().map_or(word.len(), |&(i, _)| i);
        let digits = word[digits_at..]
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(word.len() - digits_at);
        let end = digits_at + digits;
        if word[end..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '#') {
            return Err(unknown());
        }
        let octave = match digits {
            0 => DEFAULT_OCTAVE,
            _ => word[digits_at..end].parse().map_err(|_| unknown())?,
        };
        let midi = (octave + 1) * 12 + semitone + shift;
        let span = span.start..span.start + end;
        if !(0..=127).contains(&midi) {
            let name = &text[span.clone()];
            return Err(self.error(span, format!("« {name} » sort des notes MIDI (0 à 127)")));
        }
        self.position = span.end;
        Ok(Term::Note(midi as u8, span, None))
    }

    /// Entier entre `min` et `max`.
    fn integer(&mut self, min: u64, max: u64) -> Result<u64, ProgramError> {
        let at = self.position;
        let length = self
            .rest()
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(self.rest().len());
        if length == 0 {
            return Err(self.error(self.word(), format!("{} au lieu d'un nombre", self.found())));
        }
        self.position += length;
        let value = self.text[at..self.position]
            .parse::<u64>()
            .unwrap_or(u64::MAX);
        if !(min..=max).contains(&value) {
            return Err(self.error(
                at..self.position,
                format!("{value} : hors de {min} à {max}"),
            ));
        }
        Ok(value)
    }

    /// Nombre positif, entier ou décimal, rendu en fraction.
    fn ratio(&mut self) -> Result<(u64, u64), ProgramError> {
        let at = self.position;
        let length = self
            .rest()
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(self.rest().len());
        let text = &self.text[at..at + length];
        let span = at..at + length.max(1);
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        let digits = format!("{whole}{fraction}");
        let parsed = (!digits.is_empty() && fraction.len() <= 3)
            .then(|| digits.parse::<u64>().ok())
            .flatten();
        let Some(numerator) = parsed else {
            let found = if text.is_empty() {
                self.found()
            } else {
                format!("« {text} »")
            };
            return Err(self.error(span, format!("{found} au lieu d'un nombre")));
        };
        let denominator = 10u64.pow(fraction.len() as u32);
        let divisor = gcd(numerator, denominator).max(1);
        let (numerator, denominator) = (numerator / divisor, denominator / divisor);
        if numerator == 0 || numerator > MAX_FACTOR || denominator > MAX_FACTOR {
            return Err(self.error(
                span,
                format!("{text} : hors de 1/{MAX_FACTOR} à {MAX_FACTOR}"),
            ));
        }
        self.position += length;
        Ok((numerator, denominator))
    }

    /// Rythme euclidien `(coups,pas[,rotation])`, la parenthèse ouvrante
    /// déjà lue : `term` joué sur `coups` des `pas`, répartis au mieux.
    fn euclid(&mut self, term: Term, at: usize) -> Result<Term, ProgramError> {
        let mut numbers = Vec::new();
        loop {
            self.skip();
            numbers.push(self.integer(0, MAX_FACTOR)?);
            self.skip();
            match self.peek() {
                Some(',') if numbers.len() < 3 => self.position += 1,
                Some(')') if numbers.len() >= 2 => {
                    self.position += 1;
                    break;
                }
                _ => {
                    let wanted = if numbers.len() < 2 {
                        "« , »"
                    } else {
                        "« ) »"
                    };
                    return Err(
                        self.error(self.word(), format!("{} au lieu de {wanted}", self.found()))
                    );
                }
            }
        }
        let (pulses, steps) = (numbers[0], numbers[1]);
        if steps == 0 || pulses > steps {
            let span = at..self.position;
            return Err(self.error(
                span,
                "rythme euclidien : il faut au moins un pas, et pas plus de coups que de pas",
            ));
        }
        let rotation = numbers.get(2).copied().unwrap_or(0);
        let steps = (0..steps)
            .map(|i| {
                let i = (i + rotation) % steps;
                let on = (i * pulses) % steps < pulses;
                (if on { term.clone() } else { Term::Rest }, 1.0)
            })
            .collect();
        Ok(Term::Sequence(steps))
    }
}

/// Ce qu'est un pas écrit dans une suite.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WrittenKind {
    /// Une note ou une percussion, avec sa note MIDI quand son mot suffit à
    /// la dire : pas une note de l'accord du moment (`°3`).
    Note(Option<u8>),
    /// `~` ou `-`.
    Rest,
    /// Un groupe entre ses délimiteurs.
    Group,
    /// L'appel d'une phrase, `$nom`.
    Call,
    /// `_` : le pas d'avant s'allonge.
    Hold,
    /// `!` seul : le pas d'avant est rejoué.
    Again,
}

/// Pas d'une suite, tel qu'il est écrit.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenStep {
    /// Place du pas entier dans le texte : son élément et ses modificateurs.
    pub span: Range<usize>,
    /// Place de son élément seul : un mot, ou un groupe et ses délimiteurs.
    pub term: Range<usize>,
    pub kind: WrittenKind,
}

/// Suite de pas écrite dans un texte : une couche du premier niveau ou d'un
/// groupe.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenRun {
    /// Dans `< >` : un pas par cycle, au lieu de se partager le cycle.
    pub alternated: bool,
    /// Dans `{ }`.
    pub polymetric: bool,
    /// Nombre de groupes qui l'entourent : 0 pour le premier niveau.
    pub depth: usize,
    pub steps: Vec<WrittenStep>,
}

/// Les suites du texte `text` d'un motif (ou de percussions), pas à pas : de
/// quoi le récrire par endroits sans toucher au reste. Celles d'un groupe
/// viennent avant celle qui le contient. Les phrases appelées ne sont pas
/// suivies.
pub fn written_runs(text: &str, drums: bool, key: Key) -> Result<Vec<WrittenRun>, ProgramError> {
    written(text, drums, key).map(|(runs, _)| runs)
}

/// Les suites de `text` (voir [`written_runs`]), et le nombre de cycles au
/// bout duquel il se répète, les phrases appelées comptant pour un.
pub(crate) fn written(
    text: &str,
    drums: bool,
    key: Key,
) -> Result<(Vec<WrittenRun>, u64), ProgramError> {
    let mut parser = Parser {
        text,
        position: 0,
        depth: 0,
        draws: 0,
        drums,
        phrases: None,
        key,
        calls: 0,
        chain: Vec::new(),
        unknown: false,
        outline: Some(Vec::new()),
        term_end: 0,
        term_note: None,
    };
    let term = parser.group(None)?;
    Ok((parser.outline.unwrap_or_default(), term.period()))
}

/// Note d'un texte de motif déroulé pour son éditeur, en temps depuis le
/// début du texte.
#[derive(Clone, Debug, PartialEq)]
pub struct MotifNote {
    pub start: f64,
    /// Ce que la note sonne : son pas, à sa durée `:d`.
    pub length: f64,
    /// Longueur de son pas.
    pub step: f64,
    /// Sa durée `:d`, en part du pas (1 quand rien n'est écrit).
    pub duration: f64,
    /// Note MIDI.
    pub note: u8,
    /// Vélocité, de 0 à 1.
    pub velocity: f32,
    /// Place dans le texte du mot qui la donne.
    pub span: Range<usize>,
    /// La note vient d'une phrase appelée : où elle y est écrite.
    pub origin: Option<PhraseOrigin>,
}

/// Texte d'un motif déroulé pour son éditeur : ce qui précède la première
/// section, ou une section.
#[derive(Clone, Debug, PartialEq)]
pub struct MotifSection {
    /// Notes triées par début.
    pub notes: Vec<MotifNote>,
    /// Longueur de la boucle du texte, en cycles (mesures).
    pub cycles: u64,
    /// Longueur d'un cycle, en temps.
    pub bar: f64,
    /// Noms des sections qui jouent ce texte ; aucun pour ce qui précède la
    /// première.
    pub names: Vec<String>,
}

/// Rang du texte de `text` où se trouve `cursor` (en octets) : 0 pour ce qui
/// précède la première section, puis 1 pour la première, et ainsi de suite.
pub fn motif_section_at(text: &str, cursor: usize) -> usize {
    let sections = pattern_sections(text);
    let before = |block: &&SectionBlock| block.header.start <= cursor;
    sections.blocks.iter().take_while(before).count()
}

/// Place et noms du texte de rang `rank` (voir [`motif_section_at`]) ; un
/// rang qui n'existe plus donne ce qui précède la première section.
fn motif_body(text: &str, rank: usize) -> (Range<usize>, Vec<String>) {
    let mut sections = pattern_sections(text);
    match rank.checked_sub(1).filter(|&at| at < sections.blocks.len()) {
        Some(at) => {
            let block = sections.blocks.swap_remove(at);
            (block.body, block.names)
        }
        None => (sections.common, Vec::new()),
    }
}

/// Déroule le texte de rang `rank` d'un motif, joué seul sur sa boucle : ce
/// que montre son éditeur. Une phrase appelée que le morceau n'a pas reste
/// muette.
pub fn motif_section(
    text: &str,
    rank: usize,
    seed: u64,
    form: &Form,
) -> Result<MotifSection, ProgramError> {
    let (body, names) = motif_body(text, rank);
    let bar = form.bar();
    let harmony = &form.harmony;
    let key = harmony.key();
    // Le texte lit la grille comme au premier passage de sa section.
    let first = form.parts.iter().find(|part| names.contains(&part.name));
    let origin = first.map_or(0.0, |part| form.span(part).0);
    let read = |phrases| unfold(&text[body.clone()], seed, false, phrases, key);
    let found = read(Some(&form.phrases)).or_else(|_| read(None));
    let (events, cycles) = found
        .map_err(|error| {
            // Une phrase de percussions se lit, mais pas comme des notes.
            if unfold(&text[body.clone()], seed, true, None, key).is_ok() {
                return ProgramError {
                    span: body.clone(),
                    message: "des percussions : ni hauteur ni durée à régler ici".to_owned(),
                };
            }
            ProgramError {
                span: error.span.start + body.start..error.span.end + body.start,
                message: error.message,
            }
        })?
        .unwrap_or((Vec::new(), 1));
    let loop_end = cycles as f64;
    let mut notes: Vec<MotifNote> = events
        .into_iter()
        .flat_map(|e| {
            let duration = e.shape.duration.unwrap_or(1.0);
            let end = e.start + (e.end - e.start) * duration;
            let span = e.span.start + body.start..e.span.end + body.start;
            // Une note d'accord : celles que la grille donne à cet endroit.
            let pitches: Vec<i32> = match e.tone {
                None => vec![i32::from(e.note)],
                Some(tone) => {
                    let chord = harmony.chord_at(origin + e.start * bar);
                    let pitches = chord.map_or_else(Vec::new, |chord| match tone.degree {
                        Some(degree) => vec![chord.degree(degree)],
                        None => chord.notes(),
                    });
                    pitches
                        .into_iter()
                        .map(|pitch| pitch + tone.shift)
                        .collect()
                }
            };
            let velocity = e.shape.velocity.unwrap_or(1.0) as f32;
            let origin = e.origin.map(|origin| (*origin).clone());
            let (start, step) = (e.start, e.end - e.start);
            pitches
                .into_iter()
                .filter_map(|pitch| u8::try_from(pitch).ok().filter(|pitch| *pitch <= 127))
                .map(move |note| MotifNote {
                    start: start * bar,
                    length: (end.min(loop_end) - start) * bar,
                    step: step * bar,
                    duration,
                    note,
                    velocity,
                    origin: origin.clone(),
                    span: span.clone(),
                })
        })
        .filter(|n| n.length > EPSILON)
        .collect();
    notes.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.note.cmp(&b.note)));
    Ok(MotifSection {
        notes,
        cycles,
        bar,
        names,
    })
}

/// Où en est le texte de rang `rank`, long de `length` temps, quand le motif
/// qui l'écrit en est à `position` temps de sa boucle ; `None` s'il joue alors
/// un autre de ses textes.
pub fn motif_position(
    text: &str,
    rank: usize,
    position: f64,
    length: f64,
    form: &Form,
) -> Option<f64> {
    if length <= 0.0 {
        return None;
    }
    let sections = pattern_sections(text);
    if sections.blocks.is_empty() {
        return Some(position.rem_euclid(length));
    }
    if form.is_empty() {
        // Sans forme, le motif tourne sur ce qui précède la première section,
        // ou à défaut sur elle.
        let common = motif_section(text, 0, 0, form);
        let played = usize::from(common.is_ok_and(|common| common.notes.is_empty()));
        return (rank == played).then(|| position.rem_euclid(length));
    }
    let at = position.rem_euclid(form.beats());
    let (_, part) = form.part_at((at / form.bar()) as u64)?;
    let written = sections
        .blocks
        .iter()
        .position(|block| block.names.contains(&part.name));
    let played = written.map_or(0, |block| block + 1);
    (rank == played).then(|| (at - form.span(part).0).rem_euclid(length))
}

/// Le mot `span` de `text` est une note écrite ici, qui peut être réécrite :
/// ni l'appel d'une phrase, ni autre chose qu'une note.
fn written_note(text: &str, span: &Range<usize>) -> bool {
    let word = text.get(span.clone()).unwrap_or("");
    word.starts_with(|c: char| c.is_ascii_alphanumeric()) && !written_degree(word)
}

/// `text` commence par un degré de la tonalité, en chiffres romains, avec
/// ou sans altération devant : `V`, `bVII`, `#iv`.
pub(crate) fn written_degree(text: &str) -> bool {
    let name = text.strip_prefix(['b', '#']).unwrap_or(text);
    name.starts_with(['i', 'I', 'v', 'V'])
}

/// `text`, où la note écrite à `span` devient `note` : seul ce mot change.
/// Une note écrite par son numéro le reste, et une note écrite avec un bémol
/// garde les bémols. `None` si `span` n'est pas une note écrite ici.
pub fn set_motif_pitch(text: &str, span: Range<usize>, note: u8) -> Option<String> {
    const FLATS: [&str; 12] = [
        "c", "db", "d", "eb", "e", "f", "gb", "g", "ab", "a", "bb", "b",
    ];
    if !written_note(text, &span) || note > 127 {
        return None;
    }
    let word = &text[span.clone()];
    let numbered = word.bytes().all(|c| c.is_ascii_digit());
    let flat = word[1..].starts_with('b');
    let name = match (numbered || note < 12, flat) {
        (true, _) => note.to_string(),
        (false, true) => format!("{}{}", FLATS[usize::from(note % 12)], note / 12 - 1),
        (false, false) => note_name(note),
    };
    Some(format!(
        "{}{name}{}",
        &text[..span.start],
        &text[span.end..]
    ))
}

/// Place du `:d` de la note qui finit à `end`, nombre compris : le dernier
/// de la suite de « : » écrite juste après elle, celui qui vaut pour elle.
fn written_duration(text: &str, end: usize) -> Option<Range<usize>> {
    let mut found = None;
    let mut at = end;
    while text[at..].starts_with(':') {
        let name = text[at + 1..].chars().next()?;
        if !name.is_ascii_alphabetic() {
            break;
        }
        // `:vib(0.3,6)` passe d'un bloc, parenthèse comprise.
        let variation = expression::attribute_name(&text[at + 1..]);
        let start = at + 1 + variation.map_or(1, str::len);
        let length = match variation {
            Some(_) => expression::value_length(&text[start..]),
            None => {
                let number = &text[start..];
                number
                    .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                    .unwrap_or(number.len())
            }
        };
        let stop = start + length;
        if variation.is_none() && name == 'd' {
            found = Some(at..stop);
        }
        at = stop;
    }
    found
}

/// `text`, où la note écrite à `span`, dans le texte de rang `rank` (voir
/// [`motif_section_at`]), dure `duration` parts de son pas : son `:d` est
/// écrit, changé ou, à 1, retiré quand rien d'autre ne lui donne une durée.
/// Le rythme ne change pas : ni son début, ni les autres notes. `None` si
/// `span` n'est pas une note écrite ici.
pub fn set_motif_duration(
    text: &str,
    rank: usize,
    span: Range<usize>,
    duration: f64,
) -> Option<String> {
    if !written_note(text, &span) {
        return None;
    }
    let duration = duration.clamp(0.001, MAX_DURATION);
    let own = written_duration(text, span.end);
    let cut = own.clone().unwrap_or(span.end..span.end);
    let with = |word: &str| format!("{}{word}{}", &text[..cut.start], &text[cut.end..]);
    if (duration - 1.0).abs() < EPSILON {
        // Sans son `:d`, la note dure son pas, sauf si son groupe en donne
        // un : alors le sien dit 1.
        let bare = with("");
        let (body, _) = motif_body(&bare, rank);
        let events = unfold(&bare[body.clone()], 0, false, None, Key::default())
            .ok()
            .flatten();
        let whole = events.is_some_and(|(events, _)| {
            let here = |e: &&Event| e.span.start + body.start == span.start;
            let mut here = events.iter().filter(here).peekable();
            here.peek().is_some() && here.all(|e| e.shape.duration.is_none())
        });
        if whole {
            return Some(bare);
        }
    }
    Some(with(&format!(":d{}", decimal(duration))))
}

/// Élément écrit par [`write_pattern`] : début et fin (en pas de la
/// grille), vélocité, ses notes (plusieurs pour un accord) et les variations
/// écrites derrière elles (`:b…`, `:vib…`).
type Item = (i64, i64, f32, Vec<u8>, String);

/// Pas de la grille de [`write_pattern`] par temps : la double croche.
pub const WRITE_STEPS_PER_BEAT: u32 = 4;

/// Façon d'écrire des notes en texte de Motif.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WriteOptions {
    /// Pas de la grille par temps.
    pub steps_per_beat: u32,
    /// Nombre de mesures écrites : les notes qui commencent après sont
    /// laissées, et les mesures vides de la fin écrites. Sans lui, jusqu'à
    /// la dernière note.
    pub bars: Option<u64>,
    /// Les notes qui commencent et finissent ensemble forment un accord même
    /// si leurs vélocités diffèrent : il prend la plus forte, arrondie au
    /// vingtième.
    pub loose_chords: bool,
    /// Numéros de note MIDI au lieu des noms : pour une batterie.
    pub numbers: bool,
    /// Une mesure par ligne, et les mesures vides qui se suivent réunies.
    pub lines: bool,
    /// Chiffrage : la longueur d'une mesure.
    pub signature: crate::TimeSignature,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            steps_per_beat: WRITE_STEPS_PER_BEAT,
            bars: None,
            loose_chords: false,
            numbers: false,
            lines: false,
            signature: crate::TimeSignature::default(),
        }
    }
}

/// Écrit des notes (temps en noires depuis le début de la première mesure)
/// en texte de Motif, calées sur la double croche : une mesure par cycle
/// dans `< >`, les notes qui commencent et finissent ensemble en accord, et
/// des couches séparées par des virgules quand des notes se chevauchent
/// sans être un accord. Une note qui déborde sur la mesure suivante y est
/// prolongée par `:d`, une vélocité sous 1 notée par `:v`. Sans note, un
/// silence d'une mesure.
pub fn write_pattern(notes: &[ClipNote]) -> String {
    write_pattern_with(notes, WriteOptions::default())
}

/// Comme [`write_pattern`], écrit selon `options`.
pub fn write_pattern_with(notes: &[ClipNote], options: WriteOptions) -> String {
    write_marked(notes, &[], options)
}

/// Comme [`write_pattern_with`], avec derrière chaque note ses variations
/// (voir [`write_measures`]).
pub(crate) fn write_marked(notes: &[ClipNote], marks: &[String], options: WriteOptions) -> String {
    let layers = write_measures(notes, marks, options);
    if layers.is_empty() {
        return "~".to_owned();
    }
    let layers = layers.into_iter();
    let texts: Vec<String> = layers
        .map(|measures| write_layer(measures, options.lines))
        .collect();
    texts.join(",\n")
}

/// Texte d'une couche de [`write_pattern_with`] à partir de ses mesures :
/// une alternance, ou la mesure même quand il n'y en a qu'une. `lines` :
/// une mesure par ligne, celles qui se suivent et se ressemblent réunies.
pub(crate) fn write_layer(measures: Vec<String>, lines: bool) -> String {
    let alone = measures.len() == 1;
    let measures = if lines {
        join_rests(measures)
    } else {
        measures
    };
    match measures.as_slice() {
        [only] if alone => only.clone(),
        _ if lines => format!("<\n{}\n>", measures.join("\n")),
        _ => format!("<{}>", measures.join(" ")),
    }
}

/// Les notes de [`write_pattern_with`], mesure par mesure : pour chaque
/// couche, le texte de chacune de ses mesures. Sans note, aucune couche.
/// `marks` donne dans l'ordre des notes les variations à écrire derrière
/// chacune ; il peut être vide.
pub(crate) fn write_measures(
    notes: &[ClipNote],
    marks: &[String],
    options: WriteOptions,
) -> Vec<Vec<String>> {
    let grid = f64::from(options.steps_per_beat.max(1));
    // Pas par mesure : entier pour les chiffrages et les grilles d'Ear.
    let bar = ((grid * options.signature.bar()).round() as i64).max(1);
    let limit = options.bars.map(|bars| bars.max(1) as i64 * bar);
    // Accords : notes de même début, même fin et même vélocité.
    let mut items: Vec<Item> = Vec::new();
    for (index, note) in notes.iter().enumerate() {
        let mark = marks.get(index).map_or("", String::as_str);
        let start = (f64::from(note.start) * grid).round().max(0.0) as i64;
        if limit.is_some_and(|limit| start >= limit) {
            continue;
        }
        let end = ((f64::from(note.start + note.length) * grid).round() as i64).max(start + 1);
        let rounding = if options.loose_chords { 20.0 } else { 100.0 };
        let velocity = (note.velocity.clamp(0.0, 1.0) * rounding).round() / rounding;
        match items.iter_mut().find(|(s, e, v, _, m)| {
            (*s, *e) == (start, end) && (options.loose_chords || *v == velocity) && m == mark
        }) {
            Some((_, _, strongest, chord, _)) => {
                *strongest = strongest.max(velocity);
                if !chord.contains(&note.note) {
                    chord.push(note.note);
                }
            }
            None => items.push((start, end, velocity, vec![note.note], mark.to_owned())),
        }
    }
    items.sort_by_key(|&(start, end, ..)| (start, end));
    // Couches : chaque élément va dans la première dont la dernière note est
    // finie à son début.
    let mut layers: Vec<Vec<Item>> = Vec::new();
    for item in items {
        match layers
            .iter_mut()
            .find(|layer| layer.last().is_none_or(|last| last.1 <= item.0))
        {
            Some(layer) => layer.push(item),
            None => layers.push(vec![item]),
        }
    }
    let last_end = layers
        .iter()
        .flatten()
        .map(|item| item.1)
        .max()
        .unwrap_or(1);
    let bars = limit.map_or(((last_end + bar - 1) / bar).max(1), |limit| limit / bar);
    let layers = layers.iter();
    layers
        .map(|layer| {
            (0..bars)
                .map(|index| write_bar(layer, index * bar, bar, options.numbers))
                .collect()
        })
        .collect()
}

/// Réunit les mesures qui se suivent et se ressemblent : `~@3` pour trois
/// mesures vides, `[c3 e3]!4` pour quatre mesures pareilles.
fn join_rests(measures: Vec<String>) -> Vec<String> {
    let mut joined = Vec::new();
    let mut measures = measures.into_iter().peekable();
    while let Some(measure) = measures.next() {
        // Une durée ou une répétition s'écrit jusqu'à 64 : au-delà, un
        // second groupe prend la suite.
        let mut count = 1;
        while count < 64 && measures.next_if_eq(&measure).is_some() {
            count += 1;
        }
        joined.push(match (measure.as_str(), count) {
            (_, 1) => measure,
            ("~", _) => format!("~@{count}"),
            // Une phrase appelée : chaque fois, toutes ses mesures.
            _ if measure.starts_with('$') => format!("{measure}!{count}"),
            // Une note seule porterait le `!` sur sa durée ou sa vélocité.
            _ if measure.starts_with('[') => format!("{measure}!{count}"),
            _ => format!("[{measure}]!{count}"),
        });
    }
    joined
}

/// Une mesure d'une couche, de `from` à `from + bar` pas.
fn write_bar(layer: &[Item], from: i64, bar: i64, numbers: bool) -> String {
    let name = |note: u8| {
        if numbers {
            note.to_string()
        } else {
            note_name(note)
        }
    };
    let until = from + bar;
    let inside: Vec<&Item> = layer
        .iter()
        .filter(|item| item.0 >= from && item.0 < until)
        .collect();
    if inside.is_empty() {
        return "~".to_owned();
    }
    // Unité : le plus grand pas commun à toutes les limites.
    let mut unit = bar;
    for item in &inside {
        unit = gcd_i(unit, item.0 - from);
        unit = gcd_i(unit, item.1.min(until) - from);
    }
    let unit = unit.max(1);
    let weighted = |text: String, steps: i64| match steps / unit {
        1 => text,
        weight => format!("{text}@{weight}"),
    };
    let mut tokens = Vec::new();
    let mut at = from;
    for &&(start, end, velocity, ref chord, ref mark) in &inside {
        if start > at {
            tokens.push(weighted("~".to_owned(), start - at));
        }
        let mut text = match chord.as_slice() {
            [one] => name(*one),
            _ => format!(
                "[{}]",
                chord.iter().map(|&n| name(n)).collect::<Vec<_>>().join(",")
            ),
        };
        let stop = end.min(until);
        if end > until {
            let duration = (end - start) as f64 / (stop - start) as f64;
            text.push_str(&format!(":d{}", decimal(duration.min(MAX_DURATION))));
        }
        if velocity < 1.0 {
            text.push_str(&format!(":v{}", decimal(f64::from(velocity))));
        }
        text.push_str(mark);
        tokens.push(weighted(text, stop - start));
        at = stop;
    }
    if at < until {
        tokens.push(weighted("~".to_owned(), until - at));
    }
    match tokens.as_slice() {
        [only] => only.clone(),
        _ => format!("[{}]", tokens.join(" ")),
    }
}

fn gcd_i(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd_i(b, a % b) }
}

/// Nombre court : au plus trois décimales, sans zéros inutiles.
fn decimal(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Nom d'une note MIDI dans le Motif (`c4` pour 60), ou son numéro sous
/// l'octave 0.
pub fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b",
    ];
    match note / 12 {
        0 => note.to_string(),
        octave => format!("{}{}", NAMES[usize::from(note % 12)], octave - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (début, durée, note) de chaque note, en temps.
    fn notes(text: &str) -> Vec<(f64, f64, u8)> {
        let pattern = parse_pattern(text, 0).unwrap();
        pattern
            .notes
            .iter()
            .map(|n| (n.start, n.length, n.note))
            .collect()
    }

    #[test]
    fn the_playback_is_placed_in_the_text_being_played() {
        let form = Form::default();
        // Sans sections, le texte tourne sur sa longueur.
        assert_eq!(motif_position("c3 e3", 0, 9.0, 4.0, &form), Some(1.0));
        // Sans forme, seul joue ce qui précède la première section, ou à
        // défaut elle.
        let text = "c3\nA: e3\nB: g3";
        assert_eq!(motif_position(text, 0, 5.0, 4.0, &form), Some(1.0));
        assert_eq!(motif_position(text, 1, 5.0, 4.0, &form), None);
        assert_eq!(
            motif_position("A: e3\nB: g3", 1, 5.0, 4.0, &form),
            Some(1.0)
        );
        // Avec une forme, la section que joue le passage en cours.
        let form = crate::parse_form("A@2 B@4").unwrap();
        let text = "c3\nB: <g3 a3>";
        assert_eq!(motif_position(text, 0, 5.0, 4.0, &form), Some(1.0));
        assert_eq!(motif_position(text, 1, 5.0, 8.0, &form), None);
        assert_eq!(motif_position(text, 1, 9.0, 8.0, &form), Some(1.0));
        assert_eq!(motif_position(text, 0, 9.0, 4.0, &form), None);
    }

    #[test]
    fn steps_share_the_cycle() {
        assert_eq!(
            notes("c3 e3 g3 ~"),
            [(0.0, 1.0, 48), (1.0, 1.0, 52), (2.0, 1.0, 55)]
        );
        assert_eq!(
            notes("c4 [d4 e4]"),
            [(0.0, 2.0, 60), (2.0, 1.0, 62), (3.0, 1.0, 64)]
        );
        // Noms de notes : altérations, octave par défaut, numéros MIDI.
        assert_eq!(
            notes("f#2 eb a 60"),
            [
                (0.0, 1.0, 42),
                (1.0, 1.0, 51),
                (2.0, 1.0, 57),
                (3.0, 1.0, 60)
            ]
        );
        assert_eq!(notes("Bb3 cs4"), [(0.0, 2.0, 58), (2.0, 2.0, 61)]);
    }

    /// Valeurs de `:b` aux débuts des notes et à leurs trois quarts.
    fn bends(text: &str) -> Vec<(f32, f32)> {
        let pattern = parse_pattern(text, 0).unwrap();
        pattern
            .notes
            .iter()
            .map(|note| {
                let bend = note.expression.as_ref().and_then(|e| e.bend.as_ref());
                bend.map_or((0.0, 0.0), |b| (b.at(0.0), b.at(note.length * 0.75)))
            })
            .collect()
    }

    #[test]
    fn a_shape_covers_its_note_or_its_whole_group() {
        // Sur une note : ce qu'elle sonne, à sa durée « :d ».
        assert_eq!(bends("c3:b(0..4) e3"), [(0.0, 3.0), (0.0, 0.0)]);
        assert_eq!(bends("c3:d0.5:b(0..4) e3"), [(0.0, 3.0), (0.0, 0.0)]);
        // Sur un groupe : d'un bout à l'autre, chaque note à sa place.
        assert_eq!(bends("[c3 e3]:b(0..4)"), [(0.0, 1.5), (2.0, 3.5)]);
        // Sur chaque note d'un accord, à part.
        assert_eq!(bends("[c3:b1,e3:b(0..4)]"), [(1.0, 1.0), (0.0, 3.0)]);
        assert_eq!(bends("[c3,e3]:b(0..4)"), [(0.0, 3.0), (0.0, 3.0)]);
        // La note garde la sienne devant celle de son groupe.
        assert_eq!(bends("[c3:b2 e3]:b(0..4)"), [(2.0, 2.0), (2.0, 3.5)]);
        // La forme suit sa portion de motif : quatre mesures ou une.
        assert_eq!(bends("<c3 e3:b(0..4)>")[1], (0.0, 3.0));
        assert_eq!(bends("<[c3 e3]:b(0..4)@2>"), [(0.0, 1.5), (2.0, 3.5)]);
        // Répétée, elle repart ; posée après la répétition, elle la couvre.
        assert_eq!(bends("c3:b(0..4)*2"), [(0.0, 3.0), (0.0, 3.0)]);
        assert_eq!(bends("c3*2:b(0..4)"), [(0.0, 1.5), (2.0, 3.5)]);
    }

    #[test]
    fn variations_are_read_with_the_other_values_of_a_note() {
        let text = "c3:v0.5:vib(0.3,6,0.25):vol(0 >1):pan-1:d2 e3";
        let pattern = parse_pattern(text, 0).unwrap();
        let note = &pattern.notes[0];
        assert_eq!((note.velocity, note.length), (0.5, 4.0));
        let expression = note.expression.as_ref().unwrap();
        let vibrato = expression.vibrato.as_ref().unwrap();
        assert_eq!((vibrato.rate, vibrato.delay), (6.0, 0.25));
        assert_eq!(vibrato.depth.at(1.0), 0.3);
        let volume = expression.volume.as_ref().unwrap();
        assert_eq!([volume.at(1.0), volume.at(3.0)], [0.0, 0.5]);
        assert_eq!(expression.pan.as_ref().unwrap().at(1.0), -1.0);
        assert!(pattern.notes[1].expression.is_none());
        // Un rythme euclidien suit un nombre seul.
        assert_eq!(notes("c3:b1(3,8)").len(), 3);
        for wrong in ["c3:b", "c3:b(0..99)", "c3:pan2", "c3:vol(0..1", "c3:q1"] {
            assert!(parse_pattern(wrong, 0).is_err(), "{wrong}");
        }
        // L'erreur désigne ce qui ne va pas dans la parenthèse.
        let error = parse_pattern("c3:b(0 99)", 0).unwrap_err();
        assert_eq!(&"c3:b(0 99)"[error.span], "99");
        let error = parse_percussion("bd:vol0.5", 0).unwrap_err();
        assert!(error.message.contains("percussions"), "{}", error.message);
        // L'éditeur change une durée sans toucher aux variations.
        let text = "c3:vib(0.3,6):d2 e3";
        assert_eq!(
            set_motif_duration(text, 0, 0..2, 0.5).as_deref(),
            Some("c3:vib(0.3,6):d0.5 e3")
        );
        assert_eq!(
            set_motif_duration("c3:vol(0..1) e3", 0, 0..2, 0.5).as_deref(),
            Some("c3:d0.5:vol(0..1) e3")
        );
    }

    #[test]
    fn alternation_takes_one_element_per_cycle() {
        let pattern = parse_pattern("c3 <e3 g3>", 0).unwrap();
        assert_eq!(pattern.cycles, 2);
        assert_eq!(
            notes("c3 <e3 g3>"),
            [
                (0.0, 2.0, 48),
                (2.0, 2.0, 52),
                (4.0, 2.0, 48),
                (6.0, 2.0, 55)
            ]
        );
        // Une alternance dans une alternance avance à son propre rythme.
        let melody: Vec<u8> = notes("<c3 <e3 g3>>").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 52, 48, 55]);
        // Accélérée, elle avance à chaque répétition.
        let melody: Vec<u8> = notes("<c3 e3>*2").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 52]);
    }

    #[test]
    fn speed_repeat_weight_and_elongation() {
        assert_eq!(
            notes("c3*2 e3"),
            [(0.0, 1.0, 48), (1.0, 1.0, 48), (2.0, 2.0, 52)]
        );
        assert_eq!(
            notes("c3!3 e3"),
            [
                (0.0, 1.0, 48),
                (1.0, 1.0, 48),
                (2.0, 1.0, 48),
                (3.0, 1.0, 52)
            ]
        );
        let melody: Vec<u8> = notes("c3 ! e3").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 48, 52]);
        assert_eq!(notes("c3@3 e3"), [(0.0, 3.0, 48), (3.0, 1.0, 52)]);
        assert_eq!(notes("c3 _ _ e3"), [(0.0, 3.0, 48), (3.0, 1.0, 52)]);
        // Ralentie de moitié, une note ne joue qu'un cycle sur deux, coupée
        // à la fin de son pas.
        let pattern = parse_pattern("c3/2 e3", 0).unwrap();
        assert_eq!(pattern.cycles, 2);
        assert_eq!(
            notes("c3/2 e3"),
            [(0.0, 2.0, 48), (2.0, 2.0, 52), (6.0, 2.0, 52)]
        );
        // Un facteur décimal : trois notes sur deux cycles.
        let pattern = parse_pattern("c3*1.5", 0).unwrap();
        assert_eq!(pattern.cycles, 2);
        assert_eq!(pattern.notes.len(), 3);
    }

    #[test]
    fn chords_and_euclidean_rhythms() {
        let pattern = parse_pattern("[c3,e3,g3] ~", 0).unwrap();
        assert_eq!(pattern.voices(), 3);
        assert_eq!(
            notes("[c3,e3,g3] ~"),
            [(0.0, 2.0, 48), (0.0, 2.0, 52), (0.0, 2.0, 55)]
        );
        // Deux couches au premier niveau.
        assert_eq!(notes("c2, e3 g3").len(), 3);
        let hits: Vec<f64> = notes("c2(3,8)").iter().map(|n| n.0).collect();
        assert_eq!(hits, [0.0, 1.5, 3.0]);
        let hits: Vec<f64> = notes("c2(3,8,2)").iter().map(|n| n.0).collect();
        assert_eq!(hits, [0.5, 2.0, 3.0]);
    }

    #[test]
    fn weights_inside_an_alternation_hold_for_several_cycles() {
        let pattern = parse_pattern("<c3@3 e3>", 0).unwrap();
        assert_eq!(pattern.cycles, 4);
        assert_eq!(notes("<c3@3 e3>"), [(0.0, 12.0, 48), (12.0, 4.0, 52)]);
        let melody: Vec<u8> = notes("<c3 _ e3>").iter().map(|n| n.2).collect();
        assert_eq!(melody, [48, 52]);
    }

    #[test]
    fn polymeters_keep_the_step_of_their_first_layer() {
        // Trois pas par cycle : la seconde couche, de deux pas, se décale.
        let pattern = parse_pattern("{c3 e3 g3, c2 g2}", 0).unwrap();
        assert_eq!(pattern.cycles, 2);
        let bass: Vec<(f64, u8)> = pattern
            .notes
            .iter()
            .filter(|n| n.note < 48)
            .map(|n| (n.start, n.note))
            .collect();
        assert_eq!(bass.len(), 6);
        let bass_notes: Vec<u8> = bass.iter().map(|b| b.1).collect();
        assert_eq!(bass_notes, [36, 43, 36, 43, 36, 43]);
        assert!((bass[1].0 - 4.0 / 3.0).abs() < 1e-9);
        // `%4` : quatre pas par cycle.
        let pattern = parse_pattern("{c3 e3 g3}%4", 0).unwrap();
        assert_eq!(pattern.cycles, 3);
        let first: Vec<u8> = pattern.notes.iter().take(4).map(|n| n.note).collect();
        assert_eq!(first, [48, 52, 55, 48]);
    }

    #[test]
    fn chance_drops_notes_and_picks_layers_the_same_way_every_time() {
        let pattern = parse_pattern("c3*8?", 0).unwrap();
        assert_eq!(pattern.cycles, RANDOM_CYCLES);
        let kept = pattern.notes.len();
        assert!((32..96).contains(&kept), "{kept} notes sur 128");
        assert_eq!(
            parse_pattern("c3*8?", 0).unwrap(),
            pattern,
            "même graine, même tirage"
        );
        assert_ne!(parse_pattern("c3*8?", 7).unwrap(), pattern, "autre graine");
        // Probabilité : rien ne reste à 1, presque tout à 0.1.
        assert!(parse_pattern("c3*8?1", 0).unwrap().notes.is_empty());
        let many = parse_pattern("c3*8?0.1", 0).unwrap().notes.len();
        assert!(many > 100, "{many}");
        // Deux `?` d'une même suite tirent chacun le leur.
        let pair = parse_pattern("c3? e3?", 0).unwrap();
        let firsts = pair.notes.iter().filter(|n| n.note == 48).count();
        let seconds = pair.notes.iter().filter(|n| n.note == 52).count();
        assert!(firsts > 0 && seconds > 0 && firsts + seconds < 32);

        let pattern = parse_pattern("[c3 | e3 | g3]", 0).unwrap();
        assert_eq!(pattern.cycles, RANDOM_CYCLES);
        assert_eq!(pattern.notes.len(), 16, "une note par cycle");
        let mut seen: Vec<u8> = pattern.notes.iter().map(|n| n.note).collect();
        seen.sort_unstable();
        seen.dedup();
        assert!(seen.len() >= 2, "le tirage varie d'un cycle à l'autre");
    }

    #[test]
    fn comments_and_empty_text() {
        assert_eq!(
            notes("c3 // la tonique\ne3"),
            [(0.0, 2.0, 48), (2.0, 2.0, 52)]
        );
        let empty = parse_pattern("  // rien\n", 0).unwrap();
        assert!(empty.notes.is_empty());
        assert_eq!(empty.cycles, 1);
    }

    #[test]
    fn the_playing_notes_are_found_in_the_text() {
        let text = "c3 [e3 g3]";
        let pattern = parse_pattern(text, 0).unwrap();
        assert_eq!(pattern.playing(0.5), vec![0..2]);
        assert_eq!(pattern.playing(3.5), vec![7..9]);
        assert_eq!(pattern.playing(4.5), vec![0..2], "la boucle recommence");
        let words: Vec<&str> = pattern
            .notes
            .iter()
            .map(|n| &text[n.span.clone()])
            .collect();
        assert_eq!(words, ["c3", "e3", "g3"]);
    }

    #[test]
    fn a_human_hand_plays_a_little_late_and_softer_always_the_same() {
        let pattern = parse_pattern("[c3,e3,g3] c3 c3 c3:v0.5, e4*8", 0).unwrap();
        let exact = pattern.clip_notes();
        assert_eq!(pattern.humanized(0.0, 3), exact);
        let human = pattern.humanized(1.0, 3);
        assert_eq!(human, pattern.humanized(1.0, 3), "reproductible");
        assert_ne!(
            human,
            pattern.humanized(1.0, 4),
            "une autre graine, d'autres écarts"
        );
        assert!(human.is_sorted_by(|a, b| a.start <= b.start));
        // Chaque note garde sa fin, part un peu plus tard et joue moins fort.
        let key = |n: &ClipNote| (n.note, ((n.start + n.length) * 1000.0).round() as i64);
        let mut moved = 0;
        for note in &human {
            let written = exact.iter().find(|n| key(n) == key(note)).unwrap();
            let late = f64::from(note.start - written.start);
            assert!((0.0..=HUMAN_DELAY + 1e-6).contains(&late), "{late}");
            let kept = f64::from(note.velocity / written.velocity);
            assert!(
                (1.0 - HUMAN_SOFTENING - 1e-6..=1.0).contains(&kept),
                "{kept}"
            );
            moved += usize::from(late > 0.001);
        }
        assert!(moved > human.len() / 2);
        // Les notes d'un accord ne tombent plus ensemble.
        let chord: Vec<f32> = human
            .iter()
            .filter(|n| n.start < 0.1 && n.note < 60)
            .map(|n| n.start)
            .collect();
        assert!(chord.len() == 3 && chord[0] != chord[2], "{chord:?}");
        // À moitié, les écarts sont moitié moindres.
        let half = pattern.humanized(0.5, 3);
        let late = |notes: &[ClipNote]| notes.iter().map(|n| f64::from(n.start)).sum::<f64>();
        let ratio = (late(&half) - late(&exact)) / (late(&human) - late(&exact));
        assert!((ratio - 0.5).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn velocity_and_duration_shape_each_note() {
        let shape = |text: &str| -> Vec<(f64, f64, u8, f32)> {
            parse_pattern(text, 0)
                .unwrap()
                .notes
                .iter()
                .map(|n| (n.start, n.length, n.note, n.velocity))
                .collect()
        };
        // Sans suffixe : pleine vélocité, toute la durée du pas.
        assert_eq!(shape("c3 e3"), [(0.0, 2.0, 48, 1.0), (2.0, 2.0, 52, 1.0)]);
        assert_eq!(
            shape("c3:v0.5 e3:d0.25"),
            [(0.0, 2.0, 48, 0.5), (2.0, 0.5, 52, 1.0)]
        );
        // Les deux ensemble, dans un sens ou dans l'autre.
        assert_eq!(shape("c3:v0.5:d0.5"), [(0.0, 2.0, 48, 0.5)]);
        assert_eq!(shape("c3:d0.5:v0.5"), [(0.0, 2.0, 48, 0.5)]);
        // Sur un groupe : pour les notes qui n'ont pas les leurs.
        assert_eq!(
            shape("[c3 e3:v1]:v0.25"),
            [(0.0, 2.0, 48, 0.25), (2.0, 2.0, 52, 1.0)]
        );
        // Au-delà de 1, la note chevauche la suivante : deux voix.
        let legato = parse_pattern("c3:d1.5 e3", 0).unwrap();
        assert_eq!(legato.notes[0].length, 3.0);
        assert_eq!(legato.voices(), 2);
        // Une note longue s'arrête à la fin de la boucle.
        assert_eq!(
            shape("c3 e3:d4"),
            [(0.0, 2.0, 48, 1.0), (2.0, 2.0, 52, 1.0)]
        );
        // Avec les autres modificateurs.
        assert_eq!(
            shape("c3:v0.5*2"),
            [(0.0, 2.0, 48, 0.5), (2.0, 2.0, 48, 0.5)]
        );
        assert_eq!(shape("c3:v0.5!2").len(), 2);
        assert_eq!(shape("60:v0.5"), [(0.0, 4.0, 60, 0.5)]);
        let clip = parse_pattern("c3:v0.5", 0).unwrap().clip_notes();
        assert_eq!(clip[0].velocity, 0.5);
    }

    #[test]
    fn free_controls_shape_each_note() {
        let controls = |text: &str| -> Vec<[f32; 3]> {
            let pattern = parse_pattern(text, 0).unwrap();
            pattern.notes.iter().map(|n| n.controls).collect()
        };
        assert_eq!(controls("c3"), [[0.0; 3]]);
        assert_eq!(
            controls("c3:x0.5 e3:y-1:z.25"),
            [[0.5, 0.0, 0.0], [0.0, -1.0, 0.25]]
        );
        // Sur un groupe, chaque réglage complète ceux que la note n'a pas.
        assert_eq!(
            controls("[c3:x1 e3:y0.5]:x0.2:y-0.2"),
            [[1.0, -0.2, 0.0], [0.2, 0.5, 0.0]]
        );
        // Avec les autres modificateurs, et un silence « - » juste après.
        assert_eq!(controls("c3:x-0.5*2 -"), [[-0.5, 0.0, 0.0]; 2]);
        let shaped = parse_pattern("c3:v0.5:x1:d0.5@3 e3", 0).unwrap();
        assert_eq!(shaped.notes[0].velocity, 0.5);
        assert_eq!(shaped.notes[0].length, 1.5);
        assert_eq!(shaped.clip_notes()[0].controls, [1.0, 0.0, 0.0]);
        for bad in ["c3:x2", "c3:y-1.5", "c3:z", "c3:x-", "c3:x--1", "c3:v-0.5"] {
            assert!(parse_pattern(bad, 0).is_err(), "{bad}");
        }
    }

    #[test]
    fn played_notes_are_written_back_as_a_pattern() {
        let note = |start: f32, length: f32, note: u8| ClipNote {
            start,
            length,
            note,
            velocity: 1.0,
            controls: [0.0; 3],
        };
        assert_eq!(write_pattern(&[]), "~");
        assert_eq!(
            write_pattern(&[note(0.0, 1.0, 48), note(2.0, 1.0, 52)]),
            "[c3 ~ e3 ~]"
        );
        // Calé sur la double croche, une mesure par cycle, un accord.
        let played = [note(0.02, 0.98, 60), note(0.0, 1.0, 64), note(4.5, 0.5, 62)];
        assert_eq!(write_pattern(&played), "<[[c4,e4] ~@3] [~ d4 ~@6]>");
        // Des notes qui se chevauchent : deux couches.
        let overlapping = [note(0.0, 4.0, 36), note(1.0, 1.0, 60)];
        assert_eq!(write_pattern(&overlapping), "c2,\n[~ c4 ~@2]");
        // Une note tenue sur deux mesures, une vélocité.
        let mut soft = note(2.0, 4.0, 48);
        soft.velocity = 0.5;
        assert_eq!(write_pattern(&[soft]), "<[~ c3:d2:v0.5] ~>");
        // Le texte relu redonne les notes.
        for notes in [&played[..], &overlapping[..], &[soft][..]] {
            let text = write_pattern(notes);
            let pattern = parse_pattern(&text, 0).unwrap();
            let mut read: Vec<(f32, f32, u8, f32)> = pattern
                .clip_notes()
                .iter()
                .map(|n| (n.start, n.length, n.note, n.velocity))
                .collect();
            let mut wanted: Vec<(f32, f32, u8, f32)> = notes
                .iter()
                .map(|n| {
                    (
                        (n.start * 4.0).round() / 4.0,
                        (n.length * 4.0).round() / 4.0,
                        n.note,
                        n.velocity,
                    )
                })
                .collect();
            read.sort_by(|a, b| a.partial_cmp(b).unwrap());
            wanted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(read, wanted, "{text}");
        }
        assert_eq!(note_name(61), "c#4");
        assert_eq!(note_name(5), "5");
    }

    #[test]
    fn mistakes_are_pointed_at() {
        let error = |text: &str| parse_pattern(text, 0).unwrap_err();
        let e = error("c3 h3");
        assert_eq!(
            (e.span, e.message.as_str()),
            (3..5, "« h3 » : note inconnue")
        );
        let e = error("c3 [e3 g3");
        assert_eq!(e.message, "« ] » manquant");
        let e = error("c3 e3]");
        assert_eq!(e.span, 5..6);
        let e = error("c3*x");
        assert_eq!(e.message, "« x » au lieu d'un nombre");
        let e = error("c10");
        assert_eq!(e.message, "« c10 » sort des notes MIDI (0 à 127)");
        let e = error("c3 e3:v2");
        assert_eq!(
            (e.span, e.message.as_str()),
            (5..8, "une vélocité va de 0 à 1")
        );
        assert!(error("c3:d0").message.starts_with("une durée"));
        assert!(error("c3:d20").message.starts_with("une durée"));
        assert!(error("c3:q").message.contains("« :v »"));
        assert!(error("c3:v").message.starts_with("une vélocité"));
        let e = error("c3(5,4)");
        assert!(e.message.starts_with("rythme euclidien"));
        assert!(error("c3*64*64*64").message.starts_with("motif trop dense"));
        assert!(
            error("<c d e f g a b>/64")
                .message
                .starts_with("motif trop long")
        );
        assert!(error("_ c3").message.contains("pas d'avant"));
        assert!(
            error("[c3, e3 | g3]")
                .message
                .contains("ne se mélangent pas")
        );
        assert!(error("{c3 | e3}").message.contains("{ }"));
        assert_eq!(error("c3?2").message, "une probabilité va de 0 à 1");
        assert_eq!(error("{c3 e3").message, "« } » manquant");
    }
}

#[cfg(test)]
mod section_tests {
    use super::*;
    use crate::parse_form;

    /// Notes d'un motif : début en temps, longueur, nom.
    fn notes(pattern: &Pattern) -> Vec<(f64, f64, String)> {
        pattern
            .notes
            .iter()
            .map(|n| (n.start, n.length, note_name(n.note)))
            .collect()
    }

    const SONG: &str = "c2 // partout ailleurs\nA: c3 e3\nB, pont:\n  <g3 a3>\nfin: ~\n";

    #[test]
    fn a_text_is_cut_at_each_section_line() {
        let sections = pattern_sections(SONG);
        assert_eq!(&SONG[sections.common.clone()], "c2 // partout ailleurs\n");
        let read: Vec<(Vec<&str>, &str, &str)> = sections
            .blocks
            .iter()
            .map(|block| {
                let names = block.names.iter().map(String::as_str).collect();
                (
                    names,
                    &SONG[block.header.clone()],
                    &SONG[block.body.clone()],
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (vec!["A"], "A:", " c3 e3\n"),
                (vec!["B", "pont"], "B, pont:", "\n  <g3 a3>\n"),
                (vec!["fin"], "fin:", " ~\n"),
            ]
        );
        // Une vélocité, une durée ou un commentaire ne sont pas des sections.
        for plain in [
            "c3:v0.5 e3",
            "c3:d2\ne3:v1",
            "// A: plus tard\nc3",
            "[c3 e3]:v0.5",
        ] {
            let sections = pattern_sections(plain);
            assert!(sections.blocks.is_empty(), "{plain}");
            assert_eq!(sections.common, 0..plain.len());
        }
    }

    #[test]
    fn without_a_form_a_sectioned_pattern_loops_on_its_common_text() {
        let pattern = parse_pattern(SONG, 0).unwrap();
        assert_eq!(notes(&pattern), [(0.0, 4.0, "c2".to_owned())]);
        // Sans texte commun : la première section.
        let pattern = parse_pattern("A: c3 e3\nB: g3", 0).unwrap();
        assert_eq!(pattern.cycles, 1);
        assert_eq!(notes(&pattern).len(), 2);
        // Un motif sans section ne change pas avec la forme.
        let form = parse_form("A@8 B@2").unwrap();
        assert_eq!(
            parse_pattern_in("c3 <e3 g3>", 0, &form),
            parse_pattern("c3 <e3 g3>", 0)
        );
    }

    #[test]
    fn each_section_plays_its_text_at_each_of_its_passages() {
        let form = parse_form("A@2 B@3 solo@1 A@1 fin@1").unwrap();
        let pattern = parse_pattern_in(SONG, 0, &form).unwrap();
        assert_eq!(pattern.cycles, 8);
        let note = |start: f64, length: f64, name: &str| (start, length, name.to_owned());
        assert_eq!(
            notes(&pattern),
            [
                // A, deux mesures : son texte d'une mesure tourne deux fois.
                note(0.0, 2.0, "c3"),
                note(2.0, 2.0, "e3"),
                note(4.0, 2.0, "c3"),
                note(6.0, 2.0, "e3"),
                // B, trois mesures : l'alternance repart du début.
                note(8.0, 4.0, "g3"),
                note(12.0, 4.0, "a3"),
                note(16.0, 4.0, "g3"),
                // « solo » n'a pas de texte : celui d'avant les sections.
                note(20.0, 4.0, "c2"),
                // A revient, une seule mesure ; « fin » est muette.
                note(24.0, 2.0, "c3"),
                note(26.0, 2.0, "e3"),
            ]
        );
        // Chaque note garde sa place dans le texte, pour s'allumer.
        assert_eq!(&SONG[pattern.notes[4].span.clone()], "g3");
        let a3 = SONG.find("a3").unwrap();
        let lit = a3..a3 + 2;
        assert_eq!(pattern.playing(13.0), [lit]);
        // Le morceau reboucle.
        assert_eq!(pattern.playing(32.0 + 1.0).len(), 1);
    }

    #[test]
    fn a_note_stops_where_its_section_ends() {
        // Deux mesures de texte dans une section d'une mesure et demie… de
        // trois mesures : le second tour est coupé.
        let form = parse_form("A@3 B@1").unwrap();
        let pattern = parse_pattern_in("A: <c3 e3:d2>\nB: g3", 0, &form).unwrap();
        let note = |start: f64, length: f64, name: &str| (start, length, name.to_owned());
        assert_eq!(
            notes(&pattern),
            [
                note(0.0, 4.0, "c3"),
                note(4.0, 4.0, "e3"),
                note(8.0, 4.0, "c3"),
                note(12.0, 4.0, "g3"),
            ]
        );
        // Sans texte commun, une section inconnue du motif est muette.
        let form = parse_form("intro@1 A@1").unwrap();
        let pattern = parse_pattern_in("A: c3", 0, &form).unwrap();
        assert_eq!(notes(&pattern), [note(4.0, 4.0, "c3")]);
    }

    #[test]
    fn mistakes_in_a_section_are_pointed_at_in_the_whole_text() {
        let text = "A: c3 e3\nB: c3 zz";
        let error = parse_pattern(text, 0).unwrap_err();
        assert_eq!(&text[error.span], "zz");
        let text = "A: c3\nB: e3\nA: g3";
        let error = parse_pattern(text, 0).unwrap_err();
        assert_eq!(error.span, 12..14);
        assert!(error.message.contains("deux fois"), "{}", error.message);
        // Les percussions se découpent de la même façon.
        let form = parse_form("A@1 B@1").unwrap();
        let drums = parse_percussion_in("A: bd sd\nB: hh*4", 0, &form).unwrap();
        assert_eq!(drums.notes.len(), 6);
        assert_eq!(drums.cycles, 2);
    }

    #[test]
    fn a_dense_pattern_stops_at_the_note_limit_instead_of_failing() {
        let form = parse_form("A@1024").unwrap();
        let pattern = parse_pattern_in("A: c3*64, e3*64", 0, &form).unwrap();
        assert_eq!(pattern.notes.len(), MAX_SONG_NOTES);
        assert_eq!(pattern.cycles, 1024);
    }
}

#[cfg(test)]
mod phrase_tests {
    use super::*;

    fn form(phrases: &str) -> Form {
        Form {
            phrases: Phrases::from_texts([phrases]),
            ..Form::default()
        }
    }

    /// (début, durée, note) de chaque note de `text`, en temps.
    fn notes(text: &str, form: &Form) -> Vec<(f64, f64, u8)> {
        let pattern = parse_pattern_in(text, 0, form).unwrap();
        let notes = pattern.notes.iter();
        notes.map(|n| (n.start, n.length, n.note)).collect()
    }

    #[test]
    fn a_phrase_plays_as_a_group_written_where_it_is_called() {
        let form = form("theme: c4 e4\nlong: <c3 d3>\nbasse: c2");
        // Seule, la phrase se joue telle qu'elle est écrite.
        assert_eq!(notes("$theme", &form), notes("c4 e4", &Form::default()));
        // Dans une suite, elle tient dans un pas ; les modificateurs d'un
        // groupe valent pour elle.
        assert_eq!(
            notes("$theme g4", &form),
            [(0.0, 1.0, 60), (1.0, 1.0, 64), (2.0, 2.0, 67)]
        );
        assert_eq!(notes("$theme*2", &form).len(), 4);
        assert_eq!(notes("[$theme, $basse]", &form).len(), 3);
        let soft = parse_pattern_in("$theme:v0.5", 0, &form).unwrap();
        assert!(soft.notes.iter().all(|n| n.velocity == 0.5));
        // Une phrase de plusieurs mesures garde sa longueur.
        let long = parse_pattern_in("$long", 0, &form).unwrap();
        assert_eq!(long.cycles, 2);
        assert_eq!(long.notes[1].start, 4.0);
        // Ses notes sont à la place de l'appel dans le texte.
        let text = "g4 $theme";
        let pattern = parse_pattern_in(text, 0, &form).unwrap();
        assert_eq!(&text[pattern.notes[1].span.clone()], "$theme");
        assert_eq!(pattern.playing(2.5), vec![3..9]);
    }

    #[test]
    fn in_an_alternation_a_phrase_holds_all_its_bars() {
        let form = form("couplet: <c4 d4 e4>\nrefrain: <g4 a4>\ncourt: c2 d2");
        let pitches = |text: &str| -> Vec<(f64, u8)> {
            let notes = notes(text, &form);
            // Au millième de temps : les poids ne tombent pas tous juste.
            let rounded = |beats: f64| (beats * 1000.0).round() / 1000.0;
            notes.iter().map(|n| (rounded(n.0), n.2)).collect()
        };
        // Les phrases s'enchaînent, chacune sur sa longueur.
        assert_eq!(
            pitches("<$couplet $refrain>"),
            [(0.0, 60), (4.0, 62), (8.0, 64), (12.0, 67), (16.0, 69)]
        );
        // Une note ou une phrase d'une mesure y tiennent une mesure.
        let mixed = pitches("<b3 $refrain+12!2 $court>");
        let starts: Vec<f64> = mixed.iter().map(|n| n.0).collect();
        assert_eq!(starts, [0.0, 4.0, 8.0, 12.0, 16.0, 20.0, 22.0]);
        assert_eq!(mixed[1].1, 79);
        // Sans les phrases, leur longueur n'est pas connue : le texte se
        // lit quand même, quitte à rester muet.
        let layers = "<$couplet!60>, <c3!61>";
        assert!(parse_pattern_in(layers, 0, &form).is_err());
        assert!(parse_pattern(layers, 0).unwrap().notes.is_empty());
        // « @ » lui donne une autre durée : tout le refrain en une mesure.
        assert_eq!(
            pitches("<$refrain@1 b3>"),
            [(0.0, 67), (2.0, 69), (4.0, 59)]
        );
    }

    #[test]
    fn a_phrase_is_transposed_where_it_is_called() {
        let form = form("theme: c4 e4");
        let pitches =
            |text: &str| -> Vec<u8> { notes(text, &form).into_iter().map(|n| n.2).collect() };
        assert_eq!(pitches("$theme+12"), [72, 76]);
        assert_eq!(pitches("$theme-5 $theme"), [55, 59, 60, 64]);
        // Un « - » détaché de l'appel reste un silence.
        assert_eq!(pitches("$theme - c3"), [60, 64, 48]);
        let text = "c3 $theme+70";
        let error = parse_pattern_in(text, 0, &form).unwrap_err();
        assert_eq!(&text[error.span.clone()], "$theme+70");
        assert!(error.message.contains("sort des notes MIDI"));
    }

    #[test]
    fn phrases_call_each_other_but_not_themselves() {
        let form = form("a: c4 $b\nb: e4 g4\nc: $d\nd: $c\nseule: $seule");
        assert_eq!(notes("$a", &form).len(), 3);
        for text in ["$c", "$seule"] {
            let error = parse_pattern_in(text, 0, &form).unwrap_err();
            assert_eq!(error.span, 0..text.len());
            assert!(
                error.message.contains("s'appelle elle-même"),
                "{}",
                error.message
            );
        }
        // Des appels en cascade ne font pas exploser la lecture.
        let mut doubling = String::new();
        for rank in 0..40 {
            doubling += &format!("p{rank}: $p{} $p{}\n", rank + 1, rank + 1);
        }
        doubling += "p40: c4";
        let error = parse_pattern_in("$p0", 0, &super::phrase_tests::form(&doubling)).unwrap_err();
        assert!(
            error.message.contains("trop d'appels de phrases"),
            "{}",
            error.message
        );
    }

    #[test]
    fn a_missing_or_broken_phrase_is_pointed_at_where_it_is_called() {
        let form = form("faux: c4 h4\nrythme: bd sd");
        let text = "c3 $absente e3";
        let error = parse_pattern_in(text, 0, &form).unwrap_err();
        assert_eq!(&text[error.span.clone()], "$absente");
        assert_eq!(error.message, "phrase « absente » inconnue");
        let error = parse_pattern_in("$faux", 0, &form).unwrap_err();
        assert_eq!(error.message, "phrase « faux » : « h4 » : note inconnue");
        let error = parse_pattern_in("c3 $", 0, &form).unwrap_err();
        assert_eq!(error.span, 3..4);
        // Une phrase de percussions se lit dans un rythme, pas dans un motif.
        assert!(parse_pattern_in("$rythme", 0, &form).is_err());
        let drums = parse_percussion_in("$rythme hh", 0, &form).unwrap();
        assert_eq!(drums.notes.len(), 3);
        let error = parse_percussion_in("$rythme+2", 0, &form).unwrap_err();
        assert_eq!(error.message, "une percussion ne se transpose pas");
        // Sans morceau, l'appel se lit et reste muet.
        assert_eq!(parse_pattern("c3 $absente+3", 0).unwrap().notes.len(), 1);
        let silent = parse_pattern_without_phrases("c3 $absente", 0, &form).unwrap();
        assert_eq!(silent.notes.len(), 1);
    }

    #[test]
    fn a_phrase_plays_in_the_sections_of_a_song() {
        let mut form = crate::parse_form("A@1 B@2").unwrap();
        form.phrases = Phrases::from_texts(["theme: c4 e4"]);
        let pattern = parse_pattern_in("A: $theme\nB: $theme+12", 0, &form).unwrap();
        let pitches: Vec<u8> = pattern.notes.iter().map(|n| n.note).collect();
        assert_eq!(pitches, [60, 64, 72, 76, 72, 76]);
    }
}

#[cfg(test)]
mod harmony_tests {
    use super::*;

    /// Morceau en `key`, de grille `chords` et de forme `form`.
    fn song(key: &str, chords: &str, form: &str) -> Form {
        crate::check_chords(chords).unwrap();
        let mut form = crate::parse_form(form).unwrap();
        form.harmony = Harmony::new(key.parse().unwrap(), chords, &form.parts, form.bar());
        form
    }

    /// (début, note) de chaque note de `text`, en temps.
    fn notes(text: &str, form: &Form) -> Vec<(f64, u8)> {
        let pattern = parse_pattern_in(text, 0, form).unwrap();
        pattern.notes.iter().map(|n| (n.start, n.note)).collect()
    }

    fn pitches(text: &str, form: &Form) -> Vec<u8> {
        notes(text, form)
            .into_iter()
            .map(|(_, note)| note)
            .collect()
    }

    #[test]
    fn roman_numerals_are_the_degrees_of_the_key() {
        let c = song("C", "", "");
        assert_eq!(pitches("I III V", &c), [48, 52, 55]);
        assert_eq!(
            pitches("i ii iii iv v vi vii", &c),
            [48, 50, 52, 53, 55, 57, 59]
        );
        // Altérés, et transposés comme une phrase.
        assert_eq!(pitches("bVII #IV V-12 I+12", &c), [58, 54, 43, 60]);
        // Les mêmes mots suivent la tonalité.
        assert_eq!(pitches("I III V", &song("D", "", "")), [50, 54, 57]);
        assert_eq!(pitches("I III V", &song("Am", "", "")), [57, 60, 64]);
        // Sans morceau : do majeur.
        let alone = parse_pattern("[I,V] ~ III*2", 0).unwrap();
        let alone: Vec<u8> = alone.notes.iter().map(|n| n.note).collect();
        assert_eq!(alone, [48, 55, 52, 52]);
        // Les modificateurs d'une note valent pour un degré.
        let shaped = parse_pattern_in("V:v0.5:d0.5 I(3,8)", 0, &c).unwrap();
        assert_eq!(shaped.notes[0].velocity, 0.5);
        assert_eq!(shaped.notes[0].length, 1.0);
        assert_eq!(shaped.notes.len(), 4);
        assert_eq!(&"V:v0.5:d0.5 I(3,8)"[shaped.notes[0].span.clone()], "V");
    }

    #[test]
    fn without_a_grid_the_chord_is_that_of_the_key() {
        let a_minor = song("Am", "", "");
        assert_eq!(pitches("°1 °3 °5 °8", &a_minor), [57, 60, 64, 69]);
        assert_eq!(pitches("°", &a_minor), [57, 60, 64]);
        assert_eq!(pitches("°1-12 °5+12", &a_minor), [45, 76]);
        // Rien ne dit quand le motif reprend : il garde sa boucle.
        assert_eq!(parse_pattern_in("<°1 °5>", 0, &a_minor).unwrap().cycles, 2);
    }

    #[test]
    fn the_notes_of_a_chord_follow_the_grid() {
        let grid = song("C", "C G", "");
        // Un motif d'une mesure se déroule sur les deux de la grille.
        assert_eq!(
            notes("°1 °5", &grid),
            [(0.0, 48), (2.0, 55), (4.0, 55), (6.0, 62)]
        );
        assert_eq!(parse_pattern_in("°1 °5", 0, &grid).unwrap().cycles, 2);
        // Trois mesures et deux : ils retombent ensemble au bout de six.
        let long = parse_pattern_in("<°1 °3 °5>", 0, &grid).unwrap();
        assert_eq!(long.cycles, 6);
        let long: Vec<u8> = long.notes.iter().map(|n| n.note).collect();
        assert_eq!(long, [48, 59, 55, 55, 52, 62]);
        // L'accord entier, et les notes écrites en toutes lettres avec lui.
        assert_eq!(
            notes("[°, c2]", &grid),
            [
                (0.0, 36),
                (0.0, 48),
                (0.0, 52),
                (0.0, 55),
                (4.0, 36),
                (4.0, 55),
                (4.0, 59),
                (4.0, 62)
            ]
        );
        // Deux accords dans la mesure : chaque note prend celui de son
        // instant.
        assert_eq!(
            pitches("°1*4", &song("C", "[F G] C", "")),
            [53, 53, 55, 55, 48, 48, 48, 48]
        );
        // Où la grille dit qu'il n'y a pas d'accord, elles se taisent.
        assert_eq!(
            notes("°1 c2", &song("C", "F ~", "")),
            [(0.0, 53), (2.0, 36), (6.0, 36)]
        );
        // Une mise en forme vaut pour toutes les notes de l'accord.
        let soft = parse_pattern_in("°:v0.5", 0, &grid).unwrap();
        assert!(soft.notes.iter().all(|note| note.velocity == 0.5));
        assert_eq!(soft.voices(), 3);
    }

    #[test]
    fn in_a_song_each_section_has_its_grid() {
        let form = song("C", "A: C Am\nB: F G7", "A@2 B@2 A@1");
        assert_eq!(
            notes("°1", &form),
            [(0.0, 48), (4.0, 57), (8.0, 53), (12.0, 55), (16.0, 48)]
        );
        // Un motif sans section tourne sur tout le morceau.
        assert_eq!(parse_pattern_in("°1", 0, &form).unwrap().cycles, 5);
        // Écrit par sections, chaque texte lit la grille où il joue.
        assert_eq!(
            notes("A: °1 °3\nB: °7", &form),
            [
                (0.0, 48),
                (2.0, 52),
                (4.0, 57),
                (6.0, 60),
                (8.0, 64),
                (12.0, 65),
                (16.0, 48),
                (18.0, 52)
            ]
        );
        // Écrite en degrés, la grille suit la tonalité, et le motif avec elle.
        let roman = |key| song(key, "I vi IV V", "A@4");
        assert_eq!(pitches("°1", &roman("C")), [48, 57, 53, 55]);
        assert_eq!(pitches("°1", &roman("D")), [50, 59, 55, 57]);
        assert_eq!(pitches("[°1 V]", &roman("D"))[..2], [50, 57]);
    }

    #[test]
    fn a_phrase_written_in_degrees_follows_the_grid_where_it_is_called() {
        let mut form = song("C", "C F", "");
        form.phrases = Phrases::from_texts(["basse: °1 °5\nair: I V"]);
        assert_eq!(pitches("$basse", &form), [48, 55, 53, 60]);
        assert_eq!(pitches("$basse-12", &form), [36, 43, 41, 48]);
        assert_eq!(pitches("$air+12", &form), [60, 67]);
        // Seule, elle joue l'accord de la tonalité.
        let alone = form.phrases.unfold("°1 °5", 4.0, "G".parse().unwrap());
        let alone: Vec<u8> = alone.unwrap().0.notes.iter().map(|n| n.note).collect();
        assert_eq!(alone, [55, 62]);
    }

    #[test]
    fn a_cued_pattern_reads_the_grid_from_the_start_of_its_text() {
        let form = song("C", "A: C Am\nB: F G7", "A@2 B@2");
        let (pattern, texts) = parse_cued("A: °1\nB: °1", 0, false, &form, true).unwrap();
        let played: Vec<(f64, u8)> = pattern.notes.iter().map(|n| (n.start, n.note)).collect();
        // Le texte commun, muet, puis celui de A et celui de B, bout à bout.
        assert_eq!(played, [(4.0, 48), (8.0, 53)]);
        assert_eq!(texts.len(), 3);
        // Sans section, il joue une fois depuis le début de la grille.
        let (pattern, _) = parse_cued("°1", 0, false, &form, true).unwrap();
        assert_eq!(pattern.cycles, 1);
        assert_eq!(pattern.notes[0].note, 48);
    }

    #[test]
    fn the_editor_shows_the_notes_the_grid_gives() {
        let form = song("C", "A: C Am\nB: F G7", "A@2 B@2");
        let text = "A: °1 V\nB: ° e4";
        let section = motif_section(text, 2, 0, &form).unwrap();
        let shown: Vec<u8> = section.notes.iter().map(|n| n.note).collect();
        assert_eq!(shown, [53, 57, 60, 64]);
        // Un degré ne se réécrit pas à la souris : il suit la grille.
        let span = |word: &str| text.find(word).map(|at| at..at + word.len()).unwrap();
        assert_eq!(set_motif_pitch(text, span("°1"), 60), None);
        assert_eq!(set_motif_pitch(text, span("V"), 60), None);
        assert_eq!(set_motif_duration(text, 1, span("V"), 0.5), None);
        assert!(set_motif_pitch(text, span("e4"), 60).is_some());
    }

    #[test]
    fn mistakes_are_pointed_at() {
        let error = |text: &str| parse_pattern(text, 0).unwrap_err();
        assert_eq!(error("c3 VIII").span, 3..7);
        assert!(error("c3 VIII").message.contains("degré inconnu"));
        assert_eq!(error("Iv").span, 0..2);
        assert_eq!(error("V2").span, 0..2);
        assert_eq!(error("c3 °x").span, 3..6);
        assert_eq!(error("°16").span, 2..4);
        assert!(error("I+127").message.contains("sort des notes MIDI"));
        // Des percussions n'ont ni degré ni accord.
        assert!(parse_percussion("bd °", 0).is_err());
        assert!(parse_percussion("bd V", 0).is_err());
        // Une note reste une note : si bémol, et non un degré abaissé.
        assert_eq!(parse_pattern("bb3 b", 0).unwrap().notes[0].note, 58);
    }
}

#[cfg(test)]
mod long_rest_tests {
    use super::*;

    #[test]
    fn a_long_silence_is_written_in_groups_the_reader_accepts() {
        // Une note, cent mesures de silence, puis la même mesure cent fois.
        let note = |bar: u32| ClipNote {
            start: (bar * 4) as f32,
            length: 1.0,
            note: 60,
            velocity: 1.0,
            controls: [0.0; 3],
        };
        let mut notes = vec![note(0)];
        notes.extend((101..201).map(note));
        let options = WriteOptions {
            bars: Some(201),
            lines: true,
            ..WriteOptions::default()
        };
        let text = write_pattern_with(&notes, options);
        assert!(text.contains("~@64") && text.contains("~@36"), "{text}");
        assert!(text.contains("!64") && text.contains("!36"), "{text}");
        let pattern = parse_pattern(&text, 0).unwrap();
        assert_eq!(pattern.cycles, 201);
        assert_eq!(pattern.notes.len(), 101);
        assert!((pattern.notes[1].start - 404.0).abs() < 1e-6);
    }
    #[test]
    fn the_editor_of_a_motif_unfolds_the_section_under_the_cursor() {
        let text = "c3 e3\nA: g3*2 [a3 b3]:d0.5\nB: $theme c4";
        assert_eq!(motif_section_at(text, 0), 0);
        assert_eq!(motif_section_at(text, 5), 0);
        assert_eq!(motif_section_at(text, 6), 1);
        assert_eq!(motif_section_at(text, 20), 1);
        assert_eq!(motif_section_at(text, text.len()), 2);
        let form = Form {
            phrases: Phrases::from_texts(["theme: d3 f3"]),
            ..Form::default()
        };
        let a = motif_section(text, 1, 0, &form).unwrap();
        assert_eq!(a.names, ["A"]);
        assert_eq!(a.cycles, 1);
        let seen: Vec<(f64, f64, f64, f64, u8, &str)> = a
            .notes
            .iter()
            .map(|n| {
                (
                    n.start,
                    n.length,
                    n.step,
                    n.duration,
                    n.note,
                    &text[n.span.clone()],
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (0.0, 1.0, 1.0, 1.0, 55, "g3"),
                (1.0, 1.0, 1.0, 1.0, 55, "g3"),
                (2.0, 0.5, 1.0, 0.5, 57, "a3"),
                (3.0, 0.5, 1.0, 0.5, 59, "b3"),
            ]
        );
        assert!(a.notes.iter().all(|n| n.origin.is_none()));
        // Les notes d'une phrase appelée ne s'écrivent pas ici.
        let b = motif_section(text, 2, 0, &form).unwrap();
        let called: Vec<(u8, bool)> = b
            .notes
            .iter()
            .map(|n| (n.note, n.origin.is_some()))
            .collect();
        assert_eq!(called, [(50, true), (53, true), (60, false)]);
        // Une note d'une phrase retient où elle y est écrite, et de combien
        // ses appels l'ont transposée, d'une phrase à l'autre.
        let form = Form {
            phrases: Phrases::from_texts(["theme: d3 f3\nrefrain: $theme+12 a3"]),
            ..Form::default()
        };
        let far = motif_section("$refrain-2", 0, 0, &form).unwrap();
        let origins: Vec<(u8, &str, Range<usize>, i32)> = far
            .notes
            .iter()
            .map(|n| {
                let origin = n.origin.as_ref().unwrap();
                (
                    n.note,
                    origin.phrase.as_str(),
                    origin.span.clone(),
                    origin.shift,
                )
            })
            .collect();
        assert_eq!(
            origins,
            [
                (60, "theme", 0..2, 10),
                (63, "theme", 3..5, 10),
                (55, "refrain", 10..12, -2),
            ]
        );
        // Des percussions n'ont rien à régler ici.
        assert!(motif_section("x: bd sd", 1, 0, &form).is_err());
        // Une phrase que le morceau n'a pas reste muette.
        let alone = motif_section(text, 2, 0, &Form::default()).unwrap();
        assert_eq!(alone.notes.len(), 1);
        // Un rang qui n'existe plus : ce qui précède la première section.
        assert_eq!(motif_section(text, 9, 0, &form).unwrap().notes.len(), 2);
    }

    #[test]
    fn a_note_of_a_motif_is_rewritten_alone_in_its_text() {
        let text = "c3 eb3*2 60 $theme";
        let pitch = |span, note| set_motif_pitch(text, span, note);
        assert_eq!(pitch(0..2, 50).as_deref(), Some("d3 eb3*2 60 $theme"));
        assert_eq!(pitch(0..2, 49).as_deref(), Some("c#3 eb3*2 60 $theme"));
        // Un bémol reste un bémol, un numéro un numéro.
        assert_eq!(pitch(3..6, 49).as_deref(), Some("c3 db3*2 60 $theme"));
        assert_eq!(pitch(3..6, 52).as_deref(), Some("c3 e3*2 60 $theme"));
        assert_eq!(pitch(9..11, 61).as_deref(), Some("c3 eb3*2 61 $theme"));
        // Une phrase appelée ne se réécrit pas ici.
        assert_eq!(pitch(12..18, 61), None);
    }

    #[test]
    fn the_duration_of_a_note_is_written_without_changing_the_rhythm() {
        let length = |text: &str, span, duration| set_motif_duration(text, 0, span, duration);
        assert_eq!(length("c3 e3", 0..2, 0.5).as_deref(), Some("c3:d0.5 e3"));
        assert_eq!(
            length("c3*2 e3", 0..2, 1.5).as_deref(),
            Some("c3:d1.5*2 e3")
        );
        // Le sien est changé, les autres réglages restent.
        assert_eq!(
            length("c3:v0.5:d0.3@2 e3", 0..2, 0.75).as_deref(),
            Some("c3:v0.5:d0.75@2 e3")
        );
        // À 1, rien n'est écrit…
        assert_eq!(length("c3:d0.5 e3", 0..2, 1.0).as_deref(), Some("c3 e3"));
        assert_eq!(length("c3 e3", 0..2, 1.0).as_deref(), Some("c3 e3"));
        // … sauf si le groupe donne une autre durée.
        assert_eq!(
            length("[c3 e3]:d0.5", 1..3, 1.0).as_deref(),
            Some("[c3:d1 e3]:d0.5")
        );
        // Dans une section, comme ailleurs.
        let text = "c3\nA: [c3:d2 e3]:d0.5";
        assert_eq!(
            set_motif_duration(text, 1, 7..9, 1.0).as_deref(),
            Some("c3\nA: [c3:d1 e3]:d0.5")
        );
        // Les débuts ne bougent pas.
        let starts = |text: &str| -> Vec<f64> {
            let pattern = parse_pattern(text, 0).unwrap();
            pattern.notes.iter().map(|n| n.start).collect()
        };
        let longer = length("c3 e3@2 g3", 3..5, 3.0).unwrap();
        assert_eq!(starts(&longer), starts("c3 e3@2 g3"));
        assert_eq!(length("$theme e3", 0..6, 0.5), None);
    }
}
