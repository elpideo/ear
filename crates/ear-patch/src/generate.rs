//! Générateurs : ils proposent une basse, des accords, un arpège, une
//! mélodie ou un rythme, et les écrivent en texte de Motif ou de Percussions
//! ordinaire, qu'on lit, qu'on corrige et qu'on garde comme n'importe quel
//! autre. Rien n'est tiré pendant la lecture : une même graine donne
//! toujours le même texte.
//!
//! La basse, les accords et l'arpège s'écrivent en notes de l'accord du
//! moment (`°1`, `°5-12`, `°`) : ils suivent la grille, même corrigée après
//! coup. La mélodie s'écrit en degrés de la tonalité (`III+12`), choisis
//! mesure par mesure sur les accords de la grille là où elle jouera : elle
//! suit la tonalité, pas une grille qu'on change ensuite.

use crate::form::{Form, TimeSignature};
use crate::harmony::{Chord, Key};
use crate::module::ModuleKind;
use crate::pattern::mix;

/// Ce qu'un générateur écrit.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Voice {
    Bass,
    Chords,
    Arpeggio,
    Melody,
    Drums,
}

impl Voice {
    pub const ALL: [Voice; 5] = [
        Voice::Bass,
        Voice::Chords,
        Voice::Arpeggio,
        Voice::Melody,
        Voice::Drums,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Voice::Bass => "Basse",
            Voice::Chords => "Accords",
            Voice::Arpeggio => "Arpège",
            Voice::Melody => "Mélodie",
            Voice::Drums => "Batterie",
        }
    }

    /// Son nom pour un assistant, tel qu'il le donne et le reçoit.
    pub fn id(self) -> &'static str {
        match self {
            Voice::Bass => "bass",
            Voice::Chords => "chords",
            Voice::Arpeggio => "arpeggio",
            Voice::Melody => "melody",
            Voice::Drums => "drums",
        }
    }

    /// La voix de ce nom : celui de [`Voice::id`], ou celui qu'elle porte à
    /// l'écran, sans égard aux majuscules.
    pub fn named(name: &str) -> Option<Voice> {
        let name = name.trim().to_lowercase();
        let named = |voice: &Voice| voice.id() == name || voice.label().to_lowercase() == name;
        Voice::ALL.into_iter().find(named)
    }

    /// Instrument de General MIDI qui fait entendre la voix quand rien ne
    /// dit lequel la jouera, par son rang dans [`crate::INSTRUMENTS`] : une
    /// basse pour la basse, un piano pour le reste.
    pub fn instrument(self) -> usize {
        match self {
            Voice::Bass => 33,
            _ => 0,
        }
    }

    /// Module qui joue le texte : « Percussions » pour la batterie,
    /// « Motif » pour le reste.
    pub fn module(self) -> ModuleKind {
        match self {
            Voice::Drums => ModuleKind::Percussion,
            _ => ModuleKind::Pattern,
        }
    }

    /// Voix qu'un module de ce type peut recevoir.
    pub fn of(kind: ModuleKind) -> Vec<Voice> {
        let voices = Voice::ALL.into_iter();
        voices.filter(|voice| voice.module() == kind).collect()
    }
}

/// Réglages d'une proposition, chacun de 0 à 1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Taste {
    /// Nombre de notes : de quelques-unes par mesure à des doubles croches.
    pub density: f32,
    /// Étendue des hauteurs ; pour la batterie, nombre de percussions.
    pub range: f32,
    /// Notes tenues et voisines, ou détachées et sautillantes.
    pub motion: f32,
    /// Contretemps, notes inattendues, mesures qui diffèrent, hasard gardé
    /// dans le texte (`?`).
    pub surprise: f32,
}

impl Default for Taste {
    fn default() -> Self {
        Self {
            density: 0.5,
            range: 0.5,
            motion: 0.5,
            surprise: 0.3,
        }
    }
}

/// Endroit du morceau où le texte jouera.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Place {
    /// Son début, en temps depuis le début du morceau.
    pub start: f64,
    /// Sa longueur, en mesures.
    pub bars: u64,
}

impl Place {
    /// Le premier passage de la section `section` ; sans section, ou si la
    /// forme ne la joue pas, le début du morceau, sur la longueur de la
    /// grille (quatre mesures sans grille).
    pub fn of(form: &Form, section: Option<&str>) -> Self {
        let part = section.and_then(|name| form.parts.iter().find(|part| part.name == name));
        match part {
            Some(part) => Self {
                start: form.span(part).0,
                bars: part.bars,
            },
            None => Self {
                start: 0.0,
                bars: match form.harmony.bars() {
                    0 => 4,
                    bars => bars,
                },
            },
        }
    }
}

/// Texte de Motif (de Percussions pour la batterie) proposé pour `voice`,
/// à jouer à `place` dans le morceau de forme `form`. Une même graine donne
/// toujours le même texte ; une autre, une autre proposition.
pub fn generate(voice: Voice, taste: Taste, seed: u64, form: &Form, place: Place) -> String {
    let mut dice = Dice::new(seed, voice);
    let taste = Wish::of(taste);
    let meter = Meter::of(form.signature);
    match voice {
        Voice::Bass => bass(&mut dice, taste, &meter),
        Voice::Chords => chords(&mut dice, taste, &meter),
        Voice::Arpeggio => arpeggio(&mut dice, taste, &meter),
        Voice::Melody => melody(&mut dice, taste, &meter, form, place),
        Voice::Drums => drums(&mut dice, taste, &meter),
    }
}

/// Notes du texte `text`, proposé à un module de type `kind`, telles
/// qu'elles sonneraient à `place` : un motif y suit les accords de cet
/// endroit, repris depuis le début ; des percussions ne les lisent pas. Les
/// phrases qu'il appelle sont celles du morceau.
pub fn proposal_pattern(
    kind: ModuleKind,
    text: &str,
    form: &Form,
    place: Place,
) -> Result<crate::Pattern, crate::ProgramError> {
    let drums = kind == ModuleKind::Percussion;
    let harmony = &form.harmony;
    let chords = match drums {
        true => String::new(),
        false => harmony.excerpt(place.start, place.bars),
    };
    let alone = Form {
        parts: Vec::new(),
        signature: form.signature,
        phrases: form.phrases.clone(),
        harmony: crate::Harmony::new(harmony.key(), &chords, &[], form.bar()),
    };
    match drums {
        true => crate::parse_percussion_in(text, 0, &alone),
        false => crate::parse_pattern_in(text, 0, &alone),
    }
}

/// Les réglages, bornés : densité, ambitus, mouvement, surprise.
#[derive(Copy, Clone)]
struct Wish {
    d: f64,
    r: f64,
    m: f64,
    s: f64,
}

impl Wish {
    fn of(taste: Taste) -> Self {
        let bound = |value: f32| match value.is_finite() {
            true => f64::from(value.clamp(0.0, 1.0)),
            false => 0.5,
        };
        Self {
            d: bound(taste.density),
            r: bound(taste.range),
            m: bound(taste.motion),
            s: bound(taste.surprise),
        }
    }
}

/// Où `x` se trouve entre `from` (0) et `to` (1).
fn ramp(x: f64, from: f64, to: f64) -> f64 {
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

/// Tirages d'une proposition : la même suite pour une même graine.
pub(crate) struct Dice(u64);

impl Dice {
    fn new(seed: u64, voice: Voice) -> Self {
        Self(mix(seed ^ mix(voice as u64 + 1)))
    }

    /// Les tirages d'une graine, sans voix.
    pub(crate) fn seeded(seed: u64) -> Self {
        Self(mix(seed))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        mix(self.0)
    }

    /// Nombre de [0, 1).
    pub(crate) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub(crate) fn chance(&mut self, odds: f64) -> bool {
        self.unit() < odds
    }

    /// Entier de 0 à `count` exclu.
    pub(crate) fn below(&mut self, count: usize) -> usize {
        ((self.unit() * count as f64) as usize).min(count.saturating_sub(1))
    }

    /// Un des choix, chacun avec son poids.
    pub(crate) fn pick<T: Copy>(&mut self, choices: &[(T, f64)]) -> T {
        let total: f64 = choices.iter().map(|choice| choice.1.max(0.0)).sum();
        let mut at = self.unit() * total;
        for &(item, weight) in choices {
            let weight = weight.max(0.0);
            if at < weight {
                return item;
            }
            at -= weight;
        }
        choices[0].0
    }
}

/// La mesure, en doubles croches : ses temps, et le poids de chaque pas.
struct Meter {
    /// Longueur de chaque temps, en pas : 4 pour une noire, 6 pour une
    /// noire pointée.
    groups: Vec<usize>,
    /// Poids de chaque pas : 4 le premier temps, 3 le milieu de la mesure,
    /// 2 un temps, 1 une croche, 0 une double croche.
    strength: Vec<u8>,
}

impl Meter {
    fn of(signature: TimeSignature) -> Self {
        let count = usize::from(signature.count.max(1));
        let unit = usize::from(signature.unit.max(1));
        let steps = (count * 16 / unit).max(1);
        let groups = match unit {
            // Mesure composée : des noires pointées.
            8 if count >= 6 && count % 3 == 0 => vec![6; count / 3],
            // 5/8, 7/8 : des noires, la dernière pointée.
            8 => {
                let mut groups = vec![4; count / 2];
                match groups.last_mut() {
                    Some(last) if count % 2 == 1 => *last += 2,
                    None => groups.push(2),
                    _ => {}
                }
                groups
            }
            _ => {
                let mut groups = vec![4; steps / 4];
                if steps % 4 > 0 {
                    groups.push(steps % 4);
                }
                groups
            }
        };
        let middle = (groups.len() >= 4 && groups.len() % 2 == 0).then_some(groups.len() / 2);
        let mut strength = Vec::with_capacity(steps);
        for (rank, &length) in groups.iter().enumerate() {
            for offset in 0..length {
                strength.push(match offset {
                    0 if rank == 0 => 4,
                    0 if Some(rank) == middle => 3,
                    0 => 2,
                    offset if offset % 2 == 0 => 1,
                    _ => 0,
                });
            }
        }
        Self { groups, strength }
    }

    fn steps(&self) -> usize {
        self.strength.len()
    }

    /// Pas où commence chaque temps.
    fn starts(&self) -> Vec<usize> {
        let mut at = 0;
        let starts = self.groups.iter().map(|length| {
            at += length;
            at - length
        });
        starts.collect()
    }

    /// Pas où commence le dernier temps : c'est lui qu'une mesure variée
    /// rejoue autrement.
    fn last_start(&self) -> usize {
        self.steps() - self.groups.last().copied().unwrap_or(0)
    }

    /// Pas joués : chacun tiré selon son poids.
    fn draw(&self, dice: &mut Dice, odds: impl Fn(u8) -> f64) -> Vec<bool> {
        let strengths = self.strength.iter();
        strengths
            .map(|&strength| dice.chance(odds(strength)))
            .collect()
    }

    /// Pas d'un découpage régulier de chaque temps : par temps, par croche
    /// ou par double croche selon la densité.
    fn slots(&self, density: f64) -> Vec<usize> {
        let mut slots = Vec::new();
        let mut at = 0;
        for &length in &self.groups {
            let unit = match length {
                _ if density < 0.25 => length,
                4 if density < 0.7 => 2,
                6 if density < 0.8 => 2,
                2 | 3 if density < 0.5 => length,
                _ => 1,
            };
            slots.extend((at..at + length).step_by(unit));
            at += length;
        }
        slots
    }
}

/// Note posée sur un pas de la mesure.
#[derive(Clone, Debug, PartialEq)]
struct Cell {
    /// Son mot dans le texte, avec ses suffixes (`:v0.7`, `?0.3`).
    word: String,
    /// Durée au plus, en pas ; sans elle, la note tient jusqu'à la suivante.
    hold: Option<usize>,
}

impl Cell {
    fn held(word: impl Into<String>) -> Option<Self> {
        Some(Self {
            word: word.into(),
            hold: None,
        })
    }
}

/// Une mesure : ce qui commence à chaque pas.
type Bar = Vec<Option<Cell>>;

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// `text` est un seul élément du texte : aucune espace hors de ses groupes.
fn is_one_term(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '[' | '<' | '(' | '{' => depth += 1,
            ']' | '>' | ')' | '}' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => return false,
            _ => {}
        }
    }
    true
}

/// `text`, en un seul élément.
fn grouped(text: &str) -> String {
    match is_one_term(text) {
        true => text.to_owned(),
        false => format!("[{text}]"),
    }
}

/// `text` répété `times` fois dans sa durée.
fn repeated(text: &str, times: usize) -> String {
    let plain = !text.contains([':', '?', '@', '*', ' ']);
    match text {
        "~" => "~".to_owned(),
        _ if times < 2 => text.to_owned(),
        _ if plain || (text.starts_with('[') && text.ends_with(']') && is_one_term(text)) => {
            format!("{text}*{times}")
        }
        _ => format!("[{text}]*{times}"),
    }
}

/// Texte d'une mesure de notes tenues : chaque note dure jusqu'à la
/// suivante, ou sa durée au plus ; le reste est du silence. Les durées
/// inégales s'écrivent par des poids (`@3`).
fn bar_text(bar: &Bar) -> String {
    let steps = bar.len();
    let onsets: Vec<usize> = (0..steps).filter(|&step| bar[step].is_some()).collect();
    // (début, fin, mot) de chaque note.
    let mut notes = Vec::new();
    for (rank, &start) in onsets.iter().enumerate() {
        let cell = bar[start].as_ref().expect("pas joué");
        let next = onsets.get(rank + 1).copied().unwrap_or(steps);
        let end = match cell.hold {
            Some(hold) => next.min(start + hold.max(1)),
            None => next,
        };
        notes.push((start, end, cell.word.as_str()));
    }
    let unit = notes
        .iter()
        .fold(steps, |unit, &(start, end, _)| gcd(gcd(unit, start), end));
    let unit = unit.max(1);
    let weighted = |text: &str, length: usize| match length / unit {
        1 => text.to_owned(),
        weight => format!("{text}@{weight}"),
    };
    let mut tokens = Vec::new();
    let mut at = 0;
    for (start, end, word) in notes {
        if start > at {
            tokens.push(weighted("~", start - at));
        }
        tokens.push(weighted(word, end - start));
        at = end;
    }
    if at < steps {
        tokens.push(weighted("~", steps - at));
    }
    // Une cellule qui se répète s'écrit une fois.
    if tokens.len() > 4 {
        for size in 1..=tokens.len() / 2 {
            let cell = &tokens[..size];
            if tokens.len() % size == 0 && tokens.chunks(size).all(|chunk| chunk == cell) {
                return repeated(&cell.join(" "), tokens.len() / size);
            }
        }
    }
    tokens.join(" ")
}

/// Texte d'une mesure de coups, temps par temps : `bd [~ bd] sd ~`. Un coup
/// tient sa place, sans durée.
fn beats_text(bar: &Bar, meter: &Meter) -> String {
    let mut texts = Vec::new();
    let mut at = 0;
    for &length in &meter.groups {
        let beat = &bar[at..at + length];
        let unit = (0..length)
            .filter(|&offset| beat[offset].is_some())
            .fold(length, gcd);
        texts.push(match beat.iter().all(Option::is_none) {
            true => "~".to_owned(),
            false if unit == length => beat[0].as_ref().expect("coup").word.clone(),
            false => {
                let slots = (0..length).step_by(unit).map(|offset| match &beat[offset] {
                    Some(cell) => cell.word.as_str(),
                    None => "~",
                });
                let slots: Vec<&str> = slots.collect();
                let plain = !slots[0].contains([':', '?', '~']);
                // Le même coup sur tout le temps : `hh*4`.
                match plain && slots.iter().all(|slot| *slot == slots[0]) {
                    true => format!("{}*{}", slots[0], slots.len()),
                    false => format!("[{}]", slots.join(" ")),
                }
            }
        });
        at += length;
    }
    let even = meter.groups.iter().all(|&length| length == meter.groups[0]);
    if even && texts.iter().all(|text| *text == texts[0]) {
        return repeated(&texts[0], texts.len());
    }
    if even {
        return texts.join(" ");
    }
    // Des temps inégaux (7/8) : chacun son poids.
    let unit = meter.groups.iter().copied().fold(0, gcd).max(1);
    let weighted = texts.iter().zip(&meter.groups);
    let weighted = weighted.map(|(text, &length)| match length / unit {
        1 => text.clone(),
        weight => format!("{text}@{weight}"),
    });
    weighted.collect::<Vec<_>>().join(" ")
}

/// Texte de plusieurs mesures : une alternance, une mesure par ligne, les
/// mesures pareilles qui se suivent réunies. Une seule mesure, ou toutes
/// pareilles : elle-même.
fn alternate(bars: &[String]) -> String {
    let Some(first) = bars.first() else {
        return "~".to_owned();
    };
    if bars.iter().all(|bar| bar == first) {
        return first.clone();
    }
    let mut lines = Vec::new();
    let mut rest = bars;
    while let Some(bar) = rest.first() {
        let count = rest.iter().take_while(|other| *other == bar).count();
        lines.push(match (bar.as_str(), count) {
            (_, 1) => grouped(bar),
            ("~", _) => format!("~@{count}"),
            _ => format!("[{bar}]!{count}"),
        });
        rest = &rest[count..];
    }
    format!("<\n{}\n>", lines.join("\n"))
}

/// `bar`, sa fin rejouée autrement : chaque pas du dernier temps est
/// redonné par `again`.
fn varied(bar: &Bar, meter: &Meter, mut again: impl FnMut(usize) -> Option<Cell>) -> Bar {
    let mut varied = bar.clone();
    // Une mesure d'un seul temps garde son premier pas.
    let from = meter.last_start().max(1);
    for (step, cell) in varied.iter_mut().enumerate().skip(from) {
        *cell = again(step);
    }
    varied
}

/// Basse : la fondamentale sur le premier temps, puis fondamentale, quinte,
/// tierce et octave selon le mouvement.
fn bass(dice: &mut Dice, wish: Wish, meter: &Meter) -> String {
    let Wish { d, r, m, s } = wish;
    let odds = |strength: u8| match strength {
        4 => 1.0,
        3 => 0.5 + 0.5 * d - 0.25 * s,
        2 => ramp(d, 0.15, 0.65) - 0.3 * s,
        1 => 0.9 * ramp(d, 0.45, 0.95) + 0.3 * s,
        _ => 0.6 * ramp(d, 0.75, 1.0) + 0.15 * s * d,
    };
    let word = |dice: &mut Dice, step: usize, strength: u8| {
        if step == 0 {
            return "°1-12";
        }
        let strong = strength >= 3;
        let (weak, wide) = (if strong { 0.0 } else { 1.0 }, r > 0.25);
        dice.pick(&[
            ("°1-12", 1.0 - (0.5 + 0.2 * weak) * m),
            ("°5-12", 0.15 + 0.25 * weak + (0.5 - 0.2 * weak) * m),
            ("°1", if wide { (0.3 + 0.5 * weak) * r } else { 0.0 }),
            ("°3-12", (0.2 + 0.3 * weak) * m),
            ("°5-24", if r > 0.6 { 0.4 * weak * r } else { 0.0 }),
        ])
    };
    let mut first = Bar::new();
    for (step, &strength) in meter.strength.iter().enumerate() {
        let played = dice.chance(odds(strength)) || step == 0;
        first.push(match played {
            true => Cell::held(word(dice, step, strength)),
            false => None,
        });
    }
    if s < 0.3 {
        return bar_text(&first);
    }
    // Une seconde mesure, dont la fin s'anime.
    let second = varied(&first, meter, |step| {
        let strength = meter.strength[step];
        let played = dice.chance((odds(strength) + 0.3).min(1.0));
        played
            .then(|| Cell::held(word(dice, step, strength)))
            .flatten()
    });
    alternate(&[bar_text(&first), bar_text(&second)])
}

/// Accords : l'accord entier, tenu ou détaché selon le mouvement.
fn chords(dice: &mut Dice, wish: Wish, meter: &Meter) -> String {
    let Wish { d, r, m, s } = wish;
    if d < 0.2 {
        return "°".to_owned();
    }
    let odds = |strength: u8| match strength {
        4 => 1.0,
        3 => 0.3 + 0.7 * ramp(d, 0.2, 0.6),
        2 => 0.9 * ramp(d, 0.3, 0.8) - 0.3 * s,
        1 => 0.7 * ramp(d, 0.5, 1.0) + 0.35 * s,
        _ => 0.12 * s * d,
    };
    let cell = |dice: &mut Dice, step: usize, strength: u8| {
        let mut word = "°".to_owned();
        // Les temps faibles, parfois une octave plus haut.
        if strength <= 2 && dice.chance((r - 0.6) * 2.0) {
            word.push_str("+12");
        }
        if strength <= 1 && dice.chance(s - 0.5) {
            word.push_str("?0.3");
        }
        if strength <= 1 {
            word.push_str(":v0.7");
        }
        Some(Cell {
            word,
            // Détaché : une croche, ou une double croche hors des croches.
            hold: (m >= 0.5).then_some(if step % 2 == 0 { 2 } else { 1 }),
        })
    };
    let mut first = Bar::new();
    for (step, &strength) in meter.strength.iter().enumerate() {
        let played = dice.chance(odds(strength)) || step == 0;
        first.push(match played {
            true => cell(dice, step, strength),
            false => None,
        });
    }
    if s < 0.3 {
        return bar_text(&first);
    }
    let second = varied(&first, meter, |step| {
        let strength = meter.strength[step];
        let played = dice.chance((odds(strength) + 0.25).min(1.0));
        played.then(|| cell(dice, step, strength)).flatten()
    });
    alternate(&[bar_text(&first), bar_text(&second)])
}

/// Notes de l'accord qu'un arpège parcourt, de la fondamentale à sa double
/// octave.
pub(crate) const LADDER: [u8; 7] = [1, 3, 5, 8, 10, 12, 15];

/// Dessin d'un arpège.
#[derive(Copy, Clone)]
enum Shape {
    Up,
    Down,
    UpDown,
    /// Grave, aigu, milieu, aigu.
    Alberti,
    /// La fondamentale, une note sur deux.
    Pedal,
    /// De proche en proche, au hasard.
    Walk,
}

/// Arpège : les notes de l'accord l'une après l'autre, à pas réguliers.
fn arpeggio(dice: &mut Dice, wish: Wish, meter: &Meter) -> String {
    let Wish { d, r, m, s } = wish;
    let slots = meter.slots(d);
    let count = 3 + (r * 4.0).round() as usize;
    let shape = dice.pick(&[
        (Shape::Up, 1.0),
        (Shape::Down, 0.5),
        (Shape::UpDown, 0.9),
        (Shape::Alberti, 1.0 - m),
        (Shape::Pedal, 0.5),
        (Shape::Walk, 1.6 * m),
    ]);
    let bars = if s < 0.3 { 1 } else { 2 };
    let mut walk = 0usize;
    let mut texts = Vec::new();
    for bar in 0..bars {
        let mut cells: Bar = vec![None; meter.steps()];
        for (slot, &step) in slots.iter().enumerate() {
            // Le dessin se poursuit d'une mesure à l'autre.
            let rank = bar * slots.len() + slot;
            let mut tone = match shape {
                Shape::Up => rank % count,
                Shape::Down => count - 1 - rank % count,
                Shape::UpDown => {
                    let at = rank % (2 * count - 2);
                    at.min(2 * count - 2 - at)
                }
                Shape::Alberti => [0, count - 1, count / 2, count - 1][rank % 4],
                Shape::Pedal if rank % 2 == 0 => 0,
                Shape::Pedal => 1 + (rank / 2) % (count - 1),
                Shape::Walk => {
                    if rank > 0 {
                        let size = 1 + dice.below(2);
                        let up = dice.chance(0.5) && walk + size < count;
                        walk = match up || walk < size {
                            true => (walk + size).min(count - 1),
                            false => walk - size,
                        };
                    }
                    walk
                }
            };
            // La surprise : un silence, ou une autre note de l'accord.
            if slot > 0 && dice.chance(0.2 * s) {
                continue;
            }
            if slot > 0 && dice.chance(0.25 * s) {
                tone = dice.below(count);
            }
            cells[step] = Cell::held(format!("°{}", LADDER[tone]));
        }
        texts.push(bar_text(&cells));
    }
    alternate(&texts)
}

/// Les degrés de la tonalité, comptés de proche en proche : 0 la tonique de
/// l'octave 3, 7 celle de l'octave 4, -1 la sensible sous la première.
#[derive(Copy, Clone)]
pub(crate) struct Scale {
    key: Key,
}

impl Scale {
    pub(crate) fn of(key: Key) -> Self {
        Self { key }
    }

    /// Note MIDI du degré `rank`.
    pub(crate) fn pitch(&self, rank: i32) -> i32 {
        self.key.note(rank.rem_euclid(7) as u8 + 1) + 12 * rank.div_euclid(7)
    }

    /// Degré de la note MIDI `pitch`, et son altération quand elle n'est pas
    /// de la gamme : le degré juste en dessous, haussé.
    pub(crate) fn rank_of(&self, pitch: i32) -> (i32, i32) {
        let tonic = self.pitch(0);
        let octave = (pitch - tonic).div_euclid(12);
        let ranks = (7 * octave..7 * octave + 7).rev();
        let below = ranks.map(|rank| (rank, pitch - self.pitch(rank)));
        let found = below.into_iter().find(|(_, above)| *above >= 0);
        found.unwrap_or((7 * octave, 0))
    }

    /// Ce que le degré `rank` devient sur `chord` : son altération, et s'il
    /// est une note de l'accord. En la mineur, sur un accord de mi, le sol
    /// devient sol dièse.
    fn on(&self, rank: i32, chord: Option<&Chord>) -> (i32, bool) {
        let spelled = chord.map(|chord| chord.spelled(self.key));
        match spelled.and_then(|spelled| spelled[rank.rem_euclid(7) as usize]) {
            Some(alter) => (alter, true),
            None => (0, false),
        }
    }

    /// Mot du degré `rank` dans un Motif : `III`, `#VII+12`, `V-12`.
    pub(crate) fn word(&self, rank: i32, alter: i32) -> String {
        const NUMERALS: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
        let sign = match alter {
            1 => "#",
            -1 => "b",
            _ => "",
        };
        let numeral = NUMERALS[rank.rem_euclid(7) as usize];
        match 12 * rank.div_euclid(7) {
            0 => format!("{sign}{numeral}"),
            shift => format!("{sign}{numeral}{shift:+}"),
        }
    }
}

/// Rôle d'une mesure dans la phrase d'une mélodie.
#[derive(Copy, Clone, PartialEq)]
enum Role {
    /// Le motif de la phrase.
    Motif,
    /// Sa réponse.
    Answer,
    /// La fin de la phrase : elle se pose sur une note longue.
    Close,
}

/// Rôles des mesures d'une mélodie de `bars` mesures : des phrases de deux
/// à quatre mesures, chacune finie par une note longue.
fn roles(bars: usize, dice: &mut Dice) -> Vec<Role> {
    use Role::{Answer, Close, Motif};
    let phrase: Vec<Role> = match bars {
        bars if bars >= 4 && bars % 4 == 0 => match dice.chance(0.5) {
            true => vec![Motif, Answer, Motif, Close],
            false => vec![Motif, Motif, Answer, Close],
        },
        bars if bars % 3 == 0 => vec![Motif, Answer, Close],
        bars if bars % 2 == 0 => vec![Motif, Close],
        bars => {
            let mut phrase: Vec<Role> = [Motif, Answer].into_iter().cycle().take(bars).collect();
            phrase[bars - 1] = Close;
            phrase
        }
    };
    phrase.into_iter().cycle().take(bars).collect()
}

/// Longueur d'une mélodie, en mesures : celle de l'endroit où elle joue
/// jusqu'à huit mesures ; au-delà, huit, douze ou seize mesures si les
/// accords y reviennent pareils, seize au plus sinon.
fn melody_bars(form: &Form, place: Place) -> usize {
    let bar = form.bar();
    // Les accords de `place` reviennent toutes les `length` mesures.
    let repeats = |length: u64| {
        let steps = (place.bars - length) * (bar * 4.0).round() as u64;
        (0..steps).all(|step| {
            let at = place.start + step as f64 / 4.0;
            form.harmony.chord_at(at) == form.harmony.chord_at(at + length as f64 * bar)
        })
    };
    match place.bars {
        0 => 4,
        bars @ 1..=8 => bars as usize,
        bars => {
            let mut lengths = [8, 12, 16].into_iter();
            let length = lengths.find(|&length| bars % length == 0 && repeats(length));
            length.unwrap_or(bars.min(16)) as usize
        }
    }
}

/// Mélodie : un motif rythmique, sa réponse et une fin de phrase ; des
/// notes voisines ou des sauts selon le mouvement, posées sur les notes de
/// l'accord aux temps forts.
fn melody(dice: &mut Dice, wish: Wish, meter: &Meter, form: &Form, place: Place) -> String {
    let Wish { d, r, m, s } = wish;
    let scale = Scale::of(form.harmony.key());
    let steps = meter.steps();
    let bars = melody_bars(form, place);
    // L'ambitus, autour du sol de l'octave 4.
    let center = (0..28)
        .min_by_key(|&rank| (scale.pitch(rank) - 67).abs())
        .unwrap_or(7);
    let span = 4 + (r * 8.0).round() as i32;
    let (low, high) = (center - span / 2, center - span / 2 + span);
    // Les rythmes : le motif, sa réponse, et la fin de phrase, qui reprend
    // le début du motif puis se pose.
    let odds = |strength: u8| match strength {
        4 => 1.0,
        3 => 0.5 + 0.5 * d,
        2 => 0.2 + 0.8 * ramp(d, 0.0, 0.6) - 0.25 * s,
        1 => 0.85 * ramp(d, 0.25, 0.85) + 0.25 * s,
        _ => 0.6 * ramp(d, 0.7, 1.0) + 0.1 * s * d,
    };
    let motif = meter.draw(dice, odds);
    let answer = meter.draw(dice, odds);
    let landing = meter.starts()[meter.groups.len() / 2];
    let close: Vec<bool> = (0..steps)
        .map(|step| step == landing || (step < landing && motif[step]))
        .collect();
    let roles = roles(bars, dice);
    // Ce que chaque rôle a joué la première fois : ses mouvements, repris
    // ensuite.
    let mut memory: [Option<Vec<i32>>; 2] = [None, None];
    // Elle part près du centre, d'une note de l'accord.
    let mut at = center + dice.below(5) as i32 - 2;
    let mut last = 0;
    let mut texts = Vec::new();
    for (bar, &role) in roles.iter().enumerate() {
        let rhythm = match role {
            Role::Motif => &motif,
            Role::Answer => &answer,
            Role::Close => &close,
        };
        let known = match role {
            Role::Motif => memory[0].clone(),
            Role::Answer => memory[1].clone(),
            Role::Close => None,
        };
        let onsets: Vec<usize> = (0..steps)
            .filter(|&step| rhythm[step] || step == 0)
            .collect();
        let mut moves = Vec::new();
        let mut cells: Bar = vec![None; steps];
        for (rank, &step) in onsets.iter().enumerate() {
            let beats = place.start + bar as f64 * form.bar() + step as f64 / 4.0;
            let chord = form.harmony.chord_at(beats);
            let strength = meter.strength[step];
            let opening = bar == 0 && rank == 0;
            let closing = role == Role::Close && rank + 1 == onsets.len();
            let repeated = known.as_ref().and_then(|moves| moves.get(rank).copied());
            let step_move = match repeated {
                _ if opening => 0,
                Some(known) if rank > 0 && !dice.chance(0.5 * s) => known,
                _ => {
                    let size = dice.pick(&[
                        (0, 0.15 * (1.0 - m)),
                        (1, 0.6 - 0.25 * m),
                        (2, 0.2 + 0.1 * m),
                        (3, 0.05 + 0.15 * m),
                        (4, 0.1 * m),
                        (5, 0.06 * m * s),
                        (7, 0.05 * m * s),
                    ]);
                    // Après un saut, la ligne revient ; sinon elle
                    // continue, et le centre la rappelle.
                    let onward = match last {
                        last if last >= 3 => 0.2,
                        last if last <= -3 => 0.8,
                        last if last > 0 => 0.6,
                        last if last < 0 => 0.4,
                        _ => 0.5,
                    };
                    let pull = f64::from(center - at) / f64::from(span);
                    match dice.chance((onward + 0.8 * pull).clamp(0.05, 0.95)) {
                        true => size,
                        false => -size,
                    }
                }
            };
            let mut next = at + step_move;
            if next > high || next < low {
                next = at - step_move;
            }
            let mut next = next.clamp(low, high);
            // Aux temps forts, une note de l'accord : la plus proche.
            let settled =
                opening || closing || strength >= 3 || (strength == 2 && !dice.chance(0.3 * s));
            if settled {
                let lean = if step_move < 0 { -1 } else { 1 };
                let near = [0, lean, -lean, 2 * lean, -2 * lean, 3 * lean, -3 * lean];
                let found = near
                    .into_iter()
                    .map(|offset| next + offset)
                    .find(|&rank| (low..=high).contains(&rank) && scale.on(rank, chord).1);
                next = found.unwrap_or(next);
            }
            // La dernière note du texte : la fondamentale, si elle est là.
            if closing && bar + 1 == bars {
                let root = chord.map(|chord| i32::from(chord.root()));
                let home = (next - 3..=next + 3).filter(|rank| (low..=high).contains(rank));
                let home = home
                    .filter(|&rank| Some(scale.pitch(rank).rem_euclid(12)) == root)
                    .min_by_key(|&rank| (rank - next).abs());
                next = home.unwrap_or(next);
            }
            moves.push(next - at);
            (last, at) = (next - at, next);
            let (alter, _) = scale.on(at, chord);
            // Une respiration : une note longue s'arrête parfois avant la
            // suivante.
            let gap = onsets.get(rank + 1).copied().unwrap_or(steps) - step;
            let breath = gap >= 8 && dice.chance(0.15 + 0.2 * (1.0 - d));
            cells[step] = Some(Cell {
                word: scale.word(at, alter),
                hold: breath.then_some(gap - gap / 4),
            });
        }
        match role {
            Role::Motif if memory[0].is_none() => memory[0] = Some(moves),
            Role::Answer if memory[1].is_none() => memory[1] = Some(moves),
            _ => {}
        }
        texts.push(bar_text(&cells));
    }
    match texts.as_slice() {
        [only] => only.clone(),
        // Chaque mesure sur sa ligne, même celles qui se ressemblent.
        _ => {
            let lines: Vec<String> = texts.iter().map(|bar| grouped(bar)).collect();
            format!("<\n{}\n>", lines.join("\n"))
        }
    }
}

/// `layer`, joué à la vélocité `velocity`.
fn at_velocity(layer: &str, velocity: &str) -> String {
    format!("{}:v{velocity}", grouped(layer))
}

/// Batterie : grosse caisse, caisse claire et charleston, puis d'autres
/// percussions à mesure que l'ambitus s'ouvre.
fn drums(dice: &mut Dice, wish: Wish, meter: &Meter) -> String {
    let Wish { d, r, m, s } = wish;
    let steps = meter.steps();
    let starts = meter.starts();
    let hit = |word: &str| Cell::held(word);
    // La caisse claire, sur les temps faibles.
    let backbeats: Vec<usize> = match starts.len() {
        1 if steps >= 4 => vec![steps / 2],
        1 => Vec::new(),
        3 if d < 0.5 => vec![starts[2]],
        3 => vec![starts[1], starts[2]],
        _ => starts.iter().copied().skip(1).step_by(2).collect(),
    };
    let snare_name = if dice.chance(0.3 * r) { "cp" } else { "sd" };
    let mut snare: Bar = vec![None; steps];
    for (step, &strength) in meter.strength.iter().enumerate() {
        snare[step] = match strength {
            _ if backbeats.contains(&step) => hit(snare_name),
            // Notes fantômes.
            0 if dice.chance(0.3 * s * m) => hit("sd:v0.3"),
            1 if step >= meter.last_start() && dice.chance(0.25 * s) => hit("sd:v0.6"),
            _ => None,
        };
    }
    // La grosse caisse : le premier temps, puis les autres à mesure que la
    // densité monte ; la surprise ajoute des contretemps.
    let kick_odds = |strength: u8| match strength {
        4 => 1.0,
        3 => 0.3 + 0.7 * ramp(d, 0.0, 0.5),
        2 => ramp(d, 0.6, 0.9),
        1 => 0.1 * d + 0.35 * s,
        _ => 0.12 * s * (0.5 + d),
    };
    let kick_at = |dice: &mut Dice, step: usize| {
        let played = dice.chance(kick_odds(meter.strength[step])) || step == 0;
        // Elle laisse la caisse claire seule, sauf à battre tous les temps.
        let free = d >= 0.85 || !backbeats.contains(&step);
        (played && free).then(|| hit("bd")).flatten()
    };
    let kick: Bar = (0..steps).map(|step| kick_at(dice, step)).collect();
    let mut layers = Vec::new();
    layers.push(match s >= 0.4 {
        true => {
            let second = varied(&kick, meter, |step| kick_at(dice, step));
            alternate(&[beats_text(&kick, meter), beats_text(&second, meter)])
        }
        false => beats_text(&kick, meter),
    });
    layers.push(beats_text(&snare, meter));
    // Le charleston, à pas réguliers ; ouvert sur quelques contretemps.
    let slots = meter.slots(d);
    let mut hats: Bar = vec![None; steps];
    let mut open = false;
    for &step in &slots {
        let opened = meter.strength[step] == 1 && dice.chance(0.35 * m);
        open |= opened;
        hats[step] = hit(if opened { "oh" } else { "hh" });
    }
    let sixteenths = slots.len() == steps;
    let even = slots.len() % meter.groups.len() == 0
        && meter.groups.iter().all(|&length| length == meter.groups[0]);
    layers.push(match open || !even {
        true => at_velocity(&beats_text(&hats, meter), "0.6"),
        // Tous pareils : `hh*8`, et quelques-uns sautés par surprise.
        false if s > 0.5 && slots.len() >= 8 => format!("hh*{}?0.2:v0.6", slots.len()),
        false => format!("hh*{}:v0.6", slots.len()),
    });
    // Une percussion de plus : un rythme euclidien, ou un shaker.
    if r >= 0.4 {
        let pulses = if steps % 2 == 0 { steps / 2 } else { steps };
        // Ni trop serré, ni régulier : il ne ferait que battre les temps.
        let hits = [2, 3, 4, 5, 7].into_iter();
        let hits = hits.filter(|&hits| hits * 3 <= pulses * 2 && gcd(hits, pulses) == 1);
        let hits: Vec<(usize, f64)> = hits.map(|hits| (hits, 1.0)).collect();
        let name = dice.pick(&[
            ("rim", 1.0),
            ("cb", 0.6),
            ("tb", 0.6),
            ("sh", if sixteenths { 0.0 } else { 1.0 }),
        ]);
        layers.push(match name {
            "sh" => format!("sh*{steps}:v0.4"),
            _ if hits.is_empty() => format!("{name}:v0.5"),
            _ => {
                let hits = dice.pick(&hits);
                match s > 0.5 {
                    true => format!(
                        "{name}({hits},{pulses},{}):v0.5",
                        1 + dice.below(pulses - 1)
                    ),
                    false => format!("{name}({hits},{pulses}):v0.5"),
                }
            }
        });
    }
    // Un roulement de toms à la fin d'une mesure sur quatre.
    if r >= 0.7 {
        let mut fill: Bar = vec![None; steps];
        let from = meter.last_start();
        let toms = if dice.chance(0.5) {
            ["ht", "mt", "lt"]
        } else {
            ["lt", "mt", "ht"]
        };
        let length = steps - from;
        for offset in (0..length).step_by(if d < 0.5 { 2 } else { 1 }) {
            fill[from + offset] = hit(toms[(offset * 3 / length.max(1)).min(2)]);
        }
        let rest = "~".to_owned();
        let bars = [rest.clone(), rest.clone(), rest, beats_text(&fill, meter)];
        layers.push(alternate(&bars));
    }
    // Une cymbale pour ouvrir chaque groupe de quatre mesures.
    if r >= 0.85 {
        layers.push("<cr:v0.7 ~@3>".to_owned());
    }
    layers.join(",\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::{Pattern, parse_pattern_in, parse_percussion_in};
    use crate::{Harmony, parse_form};

    /// Un morceau : sa forme, sa tonalité, sa grille et son chiffrage.
    fn song(form: &str, key: &str, chords: &str, signature: &str) -> Form {
        let mut form = parse_form(form).unwrap();
        form.signature = signature.parse().unwrap();
        form.harmony = Harmony::new(key.parse().unwrap(), chords, &form.parts, form.bar());
        form
    }

    fn taste(density: f32, range: f32, motion: f32, surprise: f32) -> Taste {
        Taste {
            density,
            range,
            motion,
            surprise,
        }
    }

    /// Les notes que le texte joue dans le morceau.
    fn played(voice: Voice, text: &str, form: &Form) -> Pattern {
        let parse = match voice {
            Voice::Drums => parse_percussion_in,
            _ => parse_pattern_in,
        };
        parse(text, 0, form).unwrap_or_else(|error| panic!("{voice:?} : {error:?}\n{text}"))
    }

    const LEVELS: [f32; 3] = [0.0, 0.5, 1.0];

    /// Tous les réglages aux bornes et au milieu.
    fn tastes() -> Vec<Taste> {
        let mut tastes = Vec::new();
        for density in LEVELS {
            for range in LEVELS {
                for motion in LEVELS {
                    for surprise in LEVELS {
                        tastes.push(taste(density, range, motion, surprise));
                    }
                }
            }
        }
        tastes
    }

    #[test]
    fn a_seed_always_gives_the_same_text_and_another_seed_another() {
        let form = song("A@4 B@4", "C", "A: C Am F G\nB: F G Em Am", "4/4");
        let place = Place::of(&form, Some("A"));
        for voice in Voice::ALL {
            let texts: Vec<String> = (0..12)
                .map(|seed| generate(voice, Taste::default(), seed, &form, place))
                .collect();
            for (seed, text) in texts.iter().enumerate() {
                let again = generate(voice, Taste::default(), seed as u64, &form, place);
                assert_eq!(*text, again);
            }
            let mut different = texts.clone();
            different.sort();
            different.dedup();
            assert!(different.len() >= 6, "{voice:?} : {texts:#?}");
        }
    }

    #[test]
    fn every_text_is_read_whatever_the_settings_and_the_time_signature() {
        for signature in [
            "4/4", "3/4", "6/8", "7/8", "5/4", "12/8", "2/2", "7/16", "1/8",
        ] {
            let form = song(
                "A@4 B@3",
                "F#m",
                "A: i VI III VII\nB: [iv V] i E7",
                signature,
            );
            for section in [Some("A"), Some("B"), None] {
                let place = Place::of(&form, section);
                for voice in Voice::ALL {
                    for taste in tastes() {
                        for seed in 0..4 {
                            let text = generate(voice, taste, seed, &form, place);
                            let pattern = played(voice, &text, &form);
                            assert!(!pattern.notes.is_empty(), "{voice:?} {signature}\n{text}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_text_fits_in_a_section_of_a_module() {
        // Le texte s'écrit tel quel derrière « A: ».
        let form = song("A@4 B@4", "C", "A: C Am F G\nB: F G Em Am", "4/4");
        for voice in Voice::ALL {
            for seed in 0..8 {
                let a = generate(
                    voice,
                    taste(0.6, 0.9, 0.6, 0.8),
                    seed,
                    &form,
                    Place::of(&form, Some("A")),
                );
                let b = generate(
                    voice,
                    taste(0.6, 0.9, 0.6, 0.8),
                    seed + 1,
                    &form,
                    Place::of(&form, Some("B")),
                );
                played(voice, &format!("A:\n{a}\nB:\n{b}"), &form);
            }
        }
    }

    #[test]
    fn the_density_sets_the_number_of_notes() {
        let form = song("A@4", "C", "C Am F G", "4/4");
        let place = Place::of(&form, Some("A"));
        for voice in Voice::ALL {
            let count = |density: f32| -> usize {
                (0..16)
                    .map(|seed| {
                        let text =
                            generate(voice, taste(density, 0.5, 0.5, 0.2), seed, &form, place);
                        played(voice, &text, &form).notes.len()
                    })
                    .sum()
            };
            let (few, some, many) = (count(0.0), count(0.5), count(1.0));
            assert!(few < some && some < many, "{voice:?} : {few} {some} {many}");
        }
    }

    #[test]
    fn the_bass_plays_low_and_the_root_on_every_first_beat() {
        let form = song("A@4", "C", "C Am F G", "4/4");
        let place = Place::of(&form, Some("A"));
        for taste in tastes() {
            for seed in 0..4 {
                let text = generate(Voice::Bass, taste, seed, &form, place);
                let pattern = played(Voice::Bass, &text, &form);
                for (bar, root) in [0u8, 9, 5, 7].into_iter().enumerate() {
                    let first = pattern
                        .notes
                        .iter()
                        .find(|note| note.start == bar as f64 * 4.0);
                    assert_eq!(first.map(|note| note.note % 12), Some(root), "{text}");
                }
                assert!(pattern.notes.iter().all(|note| note.note < 60), "{text}");
            }
        }
    }

    #[test]
    fn chords_and_arpeggios_only_play_the_notes_of_the_chord() {
        let form = song("A@4", "C", "C Am F G", "4/4");
        let place = Place::of(&form, Some("A"));
        for voice in [Voice::Chords, Voice::Arpeggio] {
            for taste in tastes() {
                let text = generate(voice, taste, 7, &form, place);
                for note in &played(voice, &text, &form).notes {
                    let chord = form.harmony.chord_at(note.start).unwrap();
                    let tones = chord.notes();
                    assert!(
                        tones
                            .iter()
                            .any(|tone| tone.rem_euclid(12) == i32::from(note.note % 12)),
                        "{voice:?} : {} sur {}\n{text}",
                        note.note,
                        chord.name()
                    );
                }
            }
        }
    }

    #[test]
    fn a_melody_stays_in_the_key_and_lands_on_the_chords() {
        let form = song("A@8", "Am", "Am F C G Am Dm E7 Am", "4/4");
        let place = Place::of(&form, Some("A"));
        // La gamme de la mineur, par demi-tons depuis do.
        let scale = [9, 11, 0, 2, 4, 5, 7];
        let (mut roots, mut wide) = (0, 0);
        for taste in tastes() {
            for seed in 0..4 {
                let text = generate(Voice::Melody, taste, seed, &form, place);
                // Seule altération : le sol dièse de l'accord de mi.
                assert!(!text.contains('b'), "{text}");
                assert_eq!(
                    text.matches('#').count(),
                    text.matches("#VII").count(),
                    "{text}"
                );
                let pattern = played(Voice::Melody, &text, &form);
                assert_eq!(
                    pattern.notes.first().map(|note| note.start),
                    Some(0.0),
                    "{text}"
                );
                for note in &pattern.notes {
                    let chord = form.harmony.chord_at(note.start).unwrap();
                    let pitch = i32::from(note.note);
                    let in_chord = chord.notes().iter().any(|tone| (tone - pitch) % 12 == 0);
                    let in_key = scale.contains(&(pitch % 12));
                    assert!(
                        in_key || in_chord,
                        "{} sur {}\n{text}",
                        note.note,
                        chord.name()
                    );
                    // Les premiers temps et le milieu de la mesure.
                    if note.start % 2.0 == 0.0 {
                        assert!(in_chord, "{} sur {}\n{text}", note.note, chord.name());
                    }
                }
                // L'ambitus : au plus douze degrés, autour du sol 4.
                let lowest = pattern.notes.iter().map(|note| note.note).min().unwrap();
                let highest = pattern.notes.iter().map(|note| note.note).max().unwrap();
                assert!(lowest >= 55 && highest <= 80, "{lowest} {highest}\n{text}");
                // Elle finit sur une note du dernier accord : sa
                // fondamentale, dès que l'ambitus la met à portée.
                let last = pattern.notes.last().unwrap().note % 12;
                assert!([9, 0, 4].contains(&last), "{text}");
                if taste.range >= 0.5 {
                    roots += usize::from(last == 9);
                    wide += 1;
                }
            }
        }
        assert!(roots * 4 >= wide * 3, "{roots} sur {wide}");
    }

    #[test]
    fn the_range_opens_the_melody() {
        let form = song("A@8", "C", "C Am F G C F G C", "4/4");
        let place = Place::of(&form, Some("A"));
        let span = |range: f32| -> i32 {
            (0..16)
                .map(|seed| {
                    let text = generate(
                        Voice::Melody,
                        taste(0.7, range, 0.7, 0.3),
                        seed,
                        &form,
                        place,
                    );
                    let notes = played(Voice::Melody, &text, &form).notes;
                    let lowest = notes.iter().map(|note| note.note).min().unwrap();
                    let highest = notes.iter().map(|note| note.note).max().unwrap();
                    i32::from(highest - lowest)
                })
                .sum()
        };
        assert!(span(0.0) < span(0.5) && span(0.5) < span(1.0));
    }

    #[test]
    fn a_melody_has_one_line_per_bar_of_its_section() {
        let form = song("A@4 B@16 C@1", "C", "C Am F G", "4/4");
        let lines_of = |form: &Form, section: &str| {
            let place = Place::of(form, Some(section));
            let text = generate(Voice::Melody, Taste::default(), 3, form, place);
            text.lines()
                .filter(|line| !matches!(*line, "<" | ">"))
                .count()
        };
        let lines = |section: &str| lines_of(&form, section);
        assert_eq!((lines("A"), lines("B"), lines("C")), (4, 8, 1));
        // Seize mesures d'accords qui ne reviennent pas : seize lignes.
        let form = song("B@16", "C", "C@8 F@4 G@4", "4/4");
        assert_eq!(lines_of(&form, "B"), 16);
    }

    #[test]
    fn the_drums_keep_the_kick_on_the_first_beat_and_the_snare_on_the_backbeat() {
        let form = song("A@4", "C", "", "4/4");
        let place = Place::of(&form, Some("A"));
        for taste in tastes() {
            for seed in 0..4 {
                let text = generate(Voice::Drums, taste, seed, &form, place);
                let pattern = played(Voice::Drums, &text, &form);
                let hit = |beats: f64, notes: &[u8]| {
                    let mut at = pattern.notes.iter().filter(|note| note.start == beats);
                    at.any(|note| notes.contains(&note.note))
                };
                // Les notes sont celles de General MIDI : 36 la grosse
                // caisse, 38 la caisse claire, 39 les claquements de mains.
                assert!(hit(0.0, &[36]), "{text}");
                assert!(hit(1.0, &[38, 39]) && hit(3.0, &[38, 39]), "{text}");
            }
        }
    }

    #[test]
    fn the_range_adds_percussions_to_the_drums() {
        let form = song("A@4", "C", "", "4/4");
        let place = Place::of(&form, Some("A"));
        let kinds = |range: f32| -> usize {
            (0..8)
                .map(|seed| {
                    let text = generate(
                        Voice::Drums,
                        taste(0.5, range, 0.5, 0.3),
                        seed,
                        &form,
                        place,
                    );
                    let mut notes: Vec<u8> = played(Voice::Drums, &text, &form)
                        .notes
                        .iter()
                        .map(|note| note.note)
                        .collect();
                    notes.sort_unstable();
                    notes.dedup();
                    notes.len()
                })
                .sum()
        };
        assert!(kinds(0.0) < kinds(0.5) && kinds(0.5) < kinds(1.0));
    }

    #[test]
    fn the_bars_are_counted_in_the_time_signature() {
        let beats = |signature: &str| {
            let meter = Meter::of(signature.parse().unwrap());
            (meter.groups.clone(), meter.strength.clone())
        };
        assert_eq!(beats("3/4").0, [4, 4, 4]);
        assert_eq!(beats("6/8").0, [6, 6]);
        assert_eq!(beats("7/8").0, [4, 4, 6]);
        assert_eq!(beats("12/8").0, [6, 6, 6, 6]);
        assert_eq!(
            beats("4/4").1,
            [4, 0, 1, 0, 2, 0, 1, 0, 3, 0, 1, 0, 2, 0, 1, 0]
        );
    }

    #[test]
    fn a_bar_is_written_with_weights_rests_and_repeats() {
        let bar = |cells: &[(usize, &str, Option<usize>)], steps: usize| {
            let mut bar: Bar = vec![None; steps];
            for &(step, word, hold) in cells {
                bar[step] = Some(Cell {
                    word: word.to_owned(),
                    hold,
                });
            }
            bar_text(&bar)
        };
        assert_eq!(bar(&[(0, "°", None)], 16), "°");
        assert_eq!(bar(&[(0, "°1", None), (8, "°5", None)], 16), "°1 °5");
        assert_eq!(bar(&[(0, "°1", None), (12, "°5", None)], 16), "°1@3 °5");
        assert_eq!(bar(&[(4, "°", Some(2))], 16), "~@2 ° ~@5");
        let eighths: Vec<_> = (0..8)
            .map(|rank| (rank * 2, ["°1", "°5"][rank % 2], None))
            .collect();
        assert_eq!(bar(&eighths, 16), "[°1 °5]*4");
        let same: Vec<_> = (0..8).map(|rank| (rank * 2, "°", None)).collect();
        assert_eq!(bar(&same, 16), "°*8");
        assert_eq!(
            alternate(&["a b".to_owned(), "a b".to_owned(), "c".to_owned()]),
            "<\n[a b]!2\nc\n>"
        );
    }

    #[test]
    fn a_place_is_the_first_passage_of_a_section() {
        let form = song("intro@2 A@8 B@4 A", "C", "C Am F G", "3/4");
        assert_eq!(
            Place::of(&form, Some("A")),
            Place {
                start: 6.0,
                bars: 8
            }
        );
        assert_eq!(
            Place::of(&form, Some("B")),
            Place {
                start: 30.0,
                bars: 4
            }
        );
        assert_eq!(Place::of(&form, Some("pont")).start, 0.0);
        // Sans forme ni grille : quatre mesures.
        assert_eq!(
            Place::of(&Form::default(), None),
            Place {
                start: 0.0,
                bars: 4
            }
        );
    }

    #[test]
    fn a_proposal_is_unfolded_as_it_will_sound_at_its_place() {
        let form = song("intro@2 A@4", "Am", "Am\nA: F G", "4/4");
        let place = Place::of(&form, Some("A"));
        for voice in Voice::ALL {
            let text = generate(voice, Taste::default(), 3, &form, place);
            let alone = proposal_pattern(voice.module(), &text, &form, place).unwrap();
            // Sur la longueur de sa boucle, ce que le morceau en jouera.
            let length = (alone.cycles as f64 * alone.bar).min(16.0);
            let notes = |pattern: &Pattern, from: f64| -> Vec<(i64, u8)> {
                let inside = |note: &&crate::PatternNote| {
                    (from - 1e-9..from + length - 1e-9).contains(&note.start)
                };
                let notes = pattern.notes.iter().filter(inside);
                notes
                    .map(|note| (((note.start - from) * 1e6).round() as i64, note.note))
                    .collect()
            };
            let whole = played(voice, &format!("A:\n{text}"), &form);
            assert!(!alone.notes.is_empty(), "{voice:?}");
            assert_eq!(notes(&alone, 0.0), notes(&whole, place.start), "{voice:?}");
        }
        // La basse suit les accords de la section, pas ceux du début.
        let bass = proposal_pattern(ModuleKind::Pattern, "°1-12", &form, place).unwrap();
        let notes: Vec<u8> = bass.notes.iter().map(|note| note.note).collect();
        assert_eq!((notes, bass.cycles), (vec![41, 43, 41, 43], 4));
        assert!(proposal_pattern(ModuleKind::Pattern, "[c3", &form, place).is_err());
    }

    #[test]
    fn each_module_has_its_voices() {
        assert_eq!(Voice::of(ModuleKind::Percussion), [Voice::Drums]);
        assert_eq!(Voice::of(ModuleKind::Pattern).len(), 4);
        assert!(Voice::of(ModuleKind::Oscillator).is_empty());
    }
}
