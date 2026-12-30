//! Variations : le texte d'un motif, de percussions ou d'une phrase, récrit
//! par endroits pour en donner une autre version. Seuls les pas touchés
//! changent : le reste du texte, sa mise en page et sa façon d'écrire les
//! notes (par leur nom, en degrés de la tonalité, en notes de l'accord)
//! restent ceux de l'auteur.
//!
//! Trois façons de varier, chacune dosée de 0 à 1 :
//!
//! - les ornements : une note de passage ou une broderie glissée dans le pas
//!   d'une note (`c3` devient `[c3 d3]`), une note redite ; pour des
//!   percussions, un coup doublé ou une note fantôme ;
//! - le rythme : deux pas échangés, une note tenue sur le silence qui la
//!   suit, un silence à la place d'une note, deux notes égales devenues
//!   pointée et brève, une levée posée sur un silence ;
//! - les notes : des hauteurs retirées de proche en proche, par une chaîne
//!   de Markov apprise sur les mélodies du morceau ([`Learned`]).
//!
//! Rien n'est tiré pendant la lecture : une même graine donne toujours la
//! même variation.

use std::collections::HashSet;
use std::ops::Range;

use crate::generate::{Dice, LADDER, Scale};
use crate::harmony::Key;
use crate::module::ModuleKind;
use crate::pattern::{
    WrittenKind, WrittenRun, WrittenStep, check_phrase, written, written_degree, written_runs,
};
use crate::program::ProgramError;
use crate::{Patch, set_motif_pitch};

/// Dosage d'une variation, chaque réglage de 0 (rien) à 1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Variation {
    /// Notes de passage, broderies, notes redites.
    pub ornaments: f32,
    /// Pas échangés, notes tenues, silences, rythmes pointés, levées.
    pub rhythm: f32,
    /// Hauteurs retirées d'après les mélodies du morceau. Sans effet sur des
    /// percussions.
    pub notes: f32,
}

impl Default for Variation {
    fn default() -> Self {
        Self {
            ornaments: 0.3,
            rhythm: 0.3,
            notes: 0.3,
        }
    }
}

/// Pourquoi un texte n'a pas de variation.
#[derive(Clone, Debug, PartialEq)]
pub enum Unvaried {
    /// Rien n'est écrit.
    Empty,
    /// Le texte ne se lit pas.
    Unreadable(ProgramError),
    /// Aucune note écrite ici : le texte n'appelle que des phrases.
    Calls,
}

/// Nombre d'écarts que la chaîne distingue : de sept degrés vers le bas à
/// sept vers le haut.
const LEAPS: usize = 15;

/// Chaîne de Markov des mélodies d'un morceau : d'un degré de la gamme, de
/// combien de degrés la note suivante monte ou descend.
#[derive(Clone, Debug, PartialEq)]
pub struct Learned {
    /// Pour chaque degré (0 : la tonique), le poids de chaque écart, de -7
    /// à 7 degrés.
    weights: [[f64; LEAPS]; 7],
    /// Nombre d'enchaînements appris.
    learned: usize,
}

impl Default for Learned {
    /// Sans morceau : le mouvement conjoint d'abord, puis les tierces.
    fn default() -> Self {
        let mut row = [0.1; LEAPS];
        for (leap, weight) in [(0, 0.8), (1, 3.0), (2, 1.5), (3, 0.6), (4, 0.5), (7, 0.2)] {
            row[7 + leap] = weight;
            row[7 - leap] = weight;
        }
        Self {
            weights: [row; 7],
            learned: 0,
        }
    }
}

impl Learned {
    /// Retient les enchaînements de la mélodie `line` (des notes MIDI, dans
    /// l'ordre), jouée dans la tonalité `key`.
    pub fn learn(&mut self, key: Key, line: &[u8]) {
        let scale = Scale::of(key);
        let ranks: Vec<i32> = line
            .iter()
            .map(|&note| scale.rank_of(i32::from(note)).0)
            .collect();
        for pair in ranks.windows(2) {
            let leap = (pair[1] - pair[0]).clamp(-7, 7);
            let degree = pair[0].rem_euclid(7) as usize;
            self.weights[degree][(leap + 7) as usize] += 1.0;
            self.learned += 1;
        }
    }

    /// Ce que jouent les motifs du patch `patch`, groupes compris : la ligne
    /// de chacun, sa note la plus haute quand plusieurs tombent ensemble.
    pub fn of(patch: &Patch) -> Self {
        /// Assez de notes par motif pour en connaître la manière.
        const NOTES: usize = 2000;
        fn listen(level: &Patch, song: &Patch, learned: &mut Learned) {
            let form = song.form();
            for node in level.nodes() {
                if let Some(inner) = node.inner() {
                    listen(inner, song, learned);
                }
                if node.kind != ModuleKind::Pattern {
                    continue;
                }
                let pattern = node.pattern_in(&form);
                let mut line: Vec<(f64, u8)> = Vec::new();
                for note in pattern.notes.iter().take(NOTES) {
                    match line.last_mut() {
                        Some((start, top)) if (*start - note.start).abs() < 1e-6 => {
                            *top = (*top).max(note.note);
                        }
                        _ => line.push((note.start, note.note)),
                    }
                }
                let line: Vec<u8> = line.into_iter().map(|(_, note)| note).collect();
                learned.learn(song.key(), &line);
            }
        }
        let mut learned = Self::default();
        listen(patch, patch, &mut learned);
        learned
    }

    /// Nombre d'enchaînements appris du morceau.
    pub fn learned(&self) -> usize {
        self.learned
    }

    /// Un écart tiré depuis le degré `rank`, en degrés.
    fn leap(&self, rank: i32, dice: &mut Dice) -> i32 {
        let row = &self.weights[rank.rem_euclid(7) as usize];
        let choices: Vec<(i32, f64)> = (-7..=7).zip(row.iter().copied()).collect();
        dice.pick(&choices)
    }
}

/// Un morceau du texte à remplacer.
#[derive(Clone, Debug)]
struct Edit {
    range: Range<usize>,
    text: String,
}

/// Une note écrite, qu'une variation peut toucher.
#[derive(Clone, Debug)]
struct Leaf {
    /// Sa suite, et son rang dans celle-ci.
    run: usize,
    index: usize,
    step: WrittenStep,
    /// Sa note MIDI, quand son mot la dit ; elle suit les notes retirées.
    pitch: Option<i32>,
}

/// `text` avec ces remplacements, qui ne se chevauchent pas.
fn applied(text: &str, edits: &[Edit]) -> String {
    let mut edits: Vec<&Edit> = edits.iter().collect();
    edits.sort_by_key(|edit| std::cmp::Reverse((edit.range.start, edit.range.end)));
    let mut out = text.to_owned();
    for edit in edits {
        out.replace_range(edit.range.clone(), &edit.text);
    }
    out
}

/// Le texte se relit, et ne joue ni trop de notes ni hors des notes MIDI.
fn reads(text: &str, drums: bool, key: Key) -> bool {
    written_runs(text, drums, key).is_ok() && check_phrase(text, drums).is_ok()
}

/// Le mot `word`, récrit pour sonner `pitch` : un degré reste un degré, un
/// numéro un numéro, un nom de note un nom de note.
fn spelled(word: &str, pitch: i32, scale: &Scale) -> Option<String> {
    let note = u8::try_from(pitch).ok().filter(|note| *note <= 127)?;
    if written_degree(word) {
        let (rank, alter) = scale.rank_of(pitch);
        return Some(scale.word(rank, alter));
    }
    set_motif_pitch(word, 0..word.len(), note)
}

/// Note de l'accord écrite par `word` : son rang dans [`LADDER`] (aucun pour
/// `°` seul, l'accord entier, ou pour une note hors de l'échelle), et la
/// transposition écrite derrière.
fn tone(word: &str) -> (Option<usize>, &str) {
    let rest = word.strip_prefix('°').unwrap_or(word);
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let degree = rest[..digits].parse::<u8>().ok();
    let rung = degree.and_then(|degree| LADDER.iter().position(|&rung| rung == degree));
    (rung, &rest[digits..])
}

/// Les notes écrites de ces suites, dans l'ordre du texte.
fn leaves(runs: &[WrittenRun]) -> Vec<Leaf> {
    let mut leaves: Vec<Leaf> = Vec::new();
    for (run, written) in runs.iter().enumerate() {
        for (index, step) in written.steps.iter().enumerate() {
            if let WrittenKind::Note(note) = step.kind {
                leaves.push(Leaf {
                    run,
                    index,
                    step: step.clone(),
                    pitch: note.map(i32::from),
                });
            }
        }
    }
    leaves.sort_by_key(|leaf| leaf.step.span.start);
    leaves
}

/// Combien de notes un réglage `amount` touche, sur `count` : `share` d'entre
/// elles à 1, et au moins une dès qu'il n'est plus à zéro.
fn budget(amount: f32, count: usize, share: f64) -> usize {
    let amount = match amount.is_finite() {
        true => f64::from(amount.clamp(0.0, 1.0)),
        false => 0.0,
    };
    if amount < 0.02 {
        return 0;
    }
    ((amount * share * count as f64).round() as usize).max(1)
}

/// Retire des hauteurs : celles de `chosen`, de proche en proche dans l'ordre
/// du texte, chacune d'après celle qui la précède.
fn redraw(
    text: &str,
    leaves: &mut [Leaf],
    chosen: &HashSet<usize>,
    scale: &Scale,
    learned: &Learned,
    dice: &mut Dice,
) -> Vec<(usize, Edit)> {
    let ranks: Vec<i32> = leaves
        .iter()
        .filter_map(|leaf| leaf.pitch)
        .map(|pitch| scale.rank_of(pitch).0)
        .collect();
    // La variation reste dans l'étendue du texte, à une tierce près.
    let low = ranks.iter().copied().min().unwrap_or(0) - 2;
    let high = ranks.iter().copied().max().unwrap_or(0) + 2;
    let mut before: Option<i32> = None;
    let mut edits = Vec::new();
    for (at, leaf) in leaves.iter_mut().enumerate() {
        let word = &text[leaf.step.term.clone()];
        let Some(pitch) = leaf.pitch else {
            // Une note de l'accord : sa voisine dans l'accord.
            if let (true, (Some(rung), shift)) = (chosen.contains(&at), tone(word)) {
                let size = 1 + usize::from(dice.chance(0.3));
                let up = dice.chance(0.5);
                let moved = match up && rung + size < LADDER.len() || rung < size {
                    true => (rung + size).min(LADDER.len() - 1),
                    false => rung - size,
                };
                if moved != rung {
                    let text = format!("°{}{shift}", LADDER[moved]);
                    let range = leaf.step.term.clone();
                    edits.push((at, Edit { range, text }));
                }
            }
            continue;
        };
        let rank = scale.rank_of(pitch).0;
        let Some(from) = before.filter(|_| chosen.contains(&at)) else {
            before = Some(rank);
            continue;
        };
        // Quelques tirages pour tomber dans l'étendue, ailleurs que sur sa
        // propre note ; à défaut, la voisine.
        let drawn = (0..12)
            .map(|_| from + learned.leap(from, dice))
            .find(|&to| to != rank && (low..=high).contains(&to));
        let to = drawn.unwrap_or(if rank < high { rank + 1 } else { rank - 1 });
        let sounding = scale.pitch(to);
        match spelled(word, sounding, scale) {
            Some(text) => {
                let range = leaf.step.term.clone();
                edits.push((at, Edit { range, text }));
                leaf.pitch = Some(sounding);
                before = Some(to);
            }
            None => before = Some(rank),
        }
    }
    edits
}

/// Façon de déplacer le rythme autour d'une note.
#[derive(Copy, Clone, PartialEq)]
enum Shift {
    /// Échanger le pas avec le suivant.
    Swap,
    /// Tenir la note sur le silence qui la suit.
    Hold,
    /// Un silence à sa place.
    Mute,
    /// Elle et la suivante : pointée, puis brève.
    Dotted,
    /// Brève, puis pointée.
    Snapped,
    /// La redire, plus douce, sur le silence qui la précède.
    Pickup,
}

/// Déplace le rythme autour de la note `leaf` ; `first` : elle ne doit ni se
/// taire ni quitter sa place ; `free` dit si un pas de sa suite est encore
/// libre. Rend les pas touchés et les remplacements.
fn displaced(
    text: &str,
    runs: &[WrittenRun],
    leaf: &Leaf,
    first: bool,
    free: impl Fn(usize) -> bool,
    dice: &mut Dice,
) -> Option<(Vec<usize>, Vec<Edit>)> {
    let run = &runs[leaf.run];
    if run.alternated || run.polymetric {
        return None;
    }
    let steps = &run.steps;
    let at = leaf.index;
    let said = |step: &WrittenStep| &text[step.span.clone()];
    let plain = |step: &WrittenStep| step.span == step.term;
    let note = |step: &WrittenStep| matches!(step.kind, WrittenKind::Note(_));
    let rest = |step: &WrittenStep| step.kind == WrittenKind::Rest && plain(step);
    let tied = |step: Option<&WrittenStep>| {
        step.is_some_and(|step| matches!(step.kind, WrittenKind::Hold | WrittenKind::Again))
    };
    let next = steps.get(at + 1).filter(|_| free(at + 1));
    let before = at
        .checked_sub(1)
        .filter(|&at| free(at))
        .map(|at| &steps[at]);
    let after = steps.get(at + 2);
    let weighed = |step: &WrittenStep| said(step).contains('@');
    let even = next
        .is_some_and(|next| note(next) && !weighed(next) && !weighed(&leaf.step) && !tied(after));
    // Un échange déplace une note : avec un silence, ou avec une note d'une
    // autre longueur.
    let swaps = next.is_some_and(|next| {
        let uneven = note(next) && weighed(next) != weighed(&leaf.step);
        (rest(next) || uneven) && !tied(after)
    });
    let choices = [
        (Shift::Swap, if swaps && !first { 2.0 } else { 0.0 }),
        (Shift::Hold, if next.is_some_and(rest) { 2.0 } else { 0.0 }),
        (
            Shift::Mute,
            if !first && !tied(steps.get(at + 1)) && steps.len() > 2 {
                1.0
            } else {
                0.0
            },
        ),
        (Shift::Dotted, if even { 2.0 } else { 0.0 }),
        (Shift::Snapped, if even { 1.0 } else { 0.0 }),
        (
            Shift::Pickup,
            if before.is_some_and(rest) && !weighed(&leaf.step) {
                1.5
            } else {
                0.0
            },
        ),
    ];
    if choices.iter().all(|(_, weight)| *weight == 0.0) {
        return None;
    }
    let edit = |range: &Range<usize>, text: &str| Edit {
        range: range.clone(),
        text: text.to_owned(),
    };
    let here = &leaf.step;
    Some(match dice.pick(&choices) {
        Shift::Swap => {
            let next = next?;
            let edits = vec![edit(&here.span, said(next)), edit(&next.span, said(here))];
            (vec![at, at + 1], edits)
        }
        Shift::Hold => (vec![at, at + 1], vec![edit(&next?.span, "_")]),
        Shift::Mute => (vec![at], vec![edit(&here.span, "~")]),
        shift @ (Shift::Dotted | Shift::Snapped) => {
            let next = next?;
            let (long, short) = match shift {
                Shift::Dotted => (here, next),
                _ => (next, here),
            };
            let edits = vec![
                edit(&(long.span.end..long.span.end), "@1.5"),
                edit(&(short.span.end..short.span.end), "@0.5"),
            ];
            (vec![at, at + 1], edits)
        }
        Shift::Pickup => {
            let soft = match said(here).contains(":v") {
                true => said(here).to_owned(),
                false => format!("{}:v0.6", said(here)),
            };
            (vec![at - 1, at], vec![edit(&before?.span, &soft)])
        }
    })
}

/// Orne la note `leaf` : son mot devient un petit groupe. `toward` : la note
/// qui la suit, vers laquelle va une note de passage.
fn ornamented(
    text: &str,
    leaf: &Leaf,
    toward: Option<i32>,
    drums: bool,
    scale: &Scale,
    dice: &mut Dice,
) -> Option<Edit> {
    let word = &text[leaf.step.term.clone()];
    let group = if drums {
        // Un coup doublé, une note fantôme avant ou après lui.
        match dice.pick(&[(0, 2.0), (1, 2.0), (2, 1.5), (3, 1.0)]) {
            0 => format!("[{word} {word}]"),
            1 => format!("[{word} {word}:v0.4]"),
            2 => format!("[{word}@3 {word}:v0.5]"),
            _ => format!("[{word}:v0.5 {word}]"),
        }
    } else if let Some(pitch) = leaf.pitch {
        let rank = scale.rank_of(pitch).0;
        let goal = toward.map(|pitch| scale.rank_of(pitch).0);
        // Vers la note suivante quand elle est à une tierce au moins ; sinon
        // une broderie, au-dessus ou en dessous.
        let side = match goal.map(|goal| goal - rank) {
            Some(leap) if leap.abs() >= 2 => leap.signum(),
            _ if dice.chance(0.5) => 1,
            _ => -1,
        };
        let other = spelled(word, scale.pitch(rank + side), scale)?;
        match dice.pick(&[(0, 3.0), (1, 2.0), (2, 1.0), (3, 1.0)]) {
            0 => format!("[{word} {other}]"),
            1 => format!("[{word}@3 {other}]"),
            2 => format!("[{word} {other} {word}]"),
            _ => format!("[{word} {word}]"),
        }
    } else {
        match tone(word) {
            // Une note de l'accord : sa voisine dans l'accord.
            (Some(rung), shift) => {
                let up = rung + 1 < LADDER.len() && (rung == 0 || dice.chance(0.6));
                let other = LADDER[if up { rung + 1 } else { rung - 1 }];
                match dice.pick(&[(0, 3.0), (1, 2.0), (2, 1.0)]) {
                    0 => format!("[{word} °{other}{shift}]"),
                    1 => format!("[{word}@3 °{other}{shift}]"),
                    _ => format!("[{word} {word}]"),
                }
            }
            // L'accord entier : redit, ou égrené.
            (None, shift) if word.strip_suffix(shift) == Some("°") => {
                match dice.pick(&[(0, 2.0), (1, 2.0), (2, 1.5)]) {
                    0 => format!("[{word} {word}]"),
                    1 => format!("[{word}@3 {word}]"),
                    _ => format!("[°1{shift} °3{shift} °5{shift}]"),
                }
            }
            _ => format!("[{word} {word}]"),
        }
    };
    Some(Edit {
        range: leaf.step.term.clone(),
        text: group,
    })
}

/// Une variation du texte `text` d'un motif ou, avec `drums`, de
/// percussions : celui d'une section ou d'une phrase, sans sa ligne `nom:`.
/// Elle est écrite dans la tonalité `key`, et ses notes retirées suivent
/// `learned`. Une même graine donne toujours la même.
pub fn vary(
    text: &str,
    drums: bool,
    amount: Variation,
    seed: u64,
    key: Key,
    learned: &Learned,
) -> Result<String, Unvaried> {
    if text.trim().is_empty() {
        return Err(Unvaried::Empty);
    }
    let runs = written_runs(text, drums, key).map_err(Unvaried::Unreadable)?;
    let mut leaves = leaves(&runs);
    if leaves.is_empty() {
        let mut steps = runs.iter().flat_map(|run| &run.steps);
        return Err(match steps.any(|step| step.kind == WrittenKind::Call) {
            true => Unvaried::Calls,
            false => Unvaried::Empty,
        });
    }
    let scale = Scale::of(key);
    let mut dice = Dice::seeded(seed ^ 0x5641_5249_4552);
    let count = leaves.len();
    let mut order: Vec<usize> = (0..count).collect();
    for at in (1..count).rev() {
        order.swap(at, dice.below(at + 1));
    }
    // Chaque pas ne reçoit qu'un changement : ceux-ci ne se chevauchent pas.
    let mut used: HashSet<(usize, usize)> = HashSet::new();
    let mut edits: Vec<Edit> = Vec::new();

    // Les notes : ni la première, qui ancre le texte, ni des percussions.
    let wanted = match drums {
        true => 0,
        false => budget(amount.notes, count, 0.7),
    };
    let chosen: HashSet<usize> = order
        .iter()
        .copied()
        .filter(|&at| at > 0)
        .take(wanted)
        .collect();
    for (at, edit) in redraw(text, &mut leaves, &chosen, &scale, learned, &mut dice) {
        used.insert((leaves[at].run, leaves[at].index));
        edits.push(edit);
    }

    // Le rythme.
    let mut left = budget(amount.rhythm, count, 0.6);
    for &at in &order {
        if left == 0 {
            break;
        }
        let leaf = &leaves[at];
        if used.contains(&(leaf.run, leaf.index)) {
            continue;
        }
        let free = |index: usize| !used.contains(&(leaf.run, index));
        // La première note du texte, et celle qui ouvre un groupe, restent
        // où elles sont.
        let anchor = at == 0 || leaf.index == 0;
        let moved = displaced(text, &runs, leaf, anchor, free, &mut dice);
        if let Some((steps, changes)) = moved {
            used.extend(steps.into_iter().map(|index| (leaf.run, index)));
            edits.extend(changes);
            left -= 1;
        }
    }

    // Les ornements.
    let mut left = budget(amount.ornaments, count, 0.6);
    for &at in &order {
        if left == 0 {
            break;
        }
        let leaf = &leaves[at];
        if used.contains(&(leaf.run, leaf.index)) {
            continue;
        }
        let toward = leaves.get(at + 1).and_then(|next| next.pitch);
        if let Some(edit) = ornamented(text, leaf, toward, drums, &scale, &mut dice) {
            used.insert((leaf.run, leaf.index));
            edits.push(edit);
            left -= 1;
        }
    }

    let whole = applied(text, &edits);
    if reads(&whole, drums, key) {
        return Ok(whole);
    }
    // Un changement empêche de relire le texte : il est laissé de côté.
    let mut kept: Vec<Edit> = Vec::new();
    for edit in edits {
        kept.push(edit);
        if !reads(&applied(text, &kept), drums, key) {
            kept.pop();
        }
    }
    Ok(applied(text, &kept))
}

/// Le seul pas du premier niveau de `text`, quand c'est une alternance
/// `< … >` d'une seule couche, sans rien derrière : ce qu'elle contient.
fn alternation(text: &str, runs: &[WrittenRun]) -> Option<Range<usize>> {
    let mut top = runs.iter().filter(|run| run.depth == 0);
    let (only, None) = (top.next()?, top.next()) else {
        return None;
    };
    let [step] = only.steps.as_slice() else {
        return None;
    };
    let inside = |run: &&WrittenRun| {
        run.depth == 1
            && run.alternated
            && run
                .steps
                .first()
                .is_none_or(|first| step.term.contains(&first.span.start))
    };
    let whole = step.span == step.term && text[step.term.clone()].starts_with('<');
    (whole && runs.iter().filter(inside).count() == 1)
        .then(|| step.term.start + 1..step.term.end - 1)
}

/// Texte qui joue `text` en entier, puis `variation`, à tour de rôle : les
/// deux dans une alternance `< … >`. `drums` : ce sont des percussions.
/// `None` si l'un des deux ne se lit pas.
pub fn followed(text: &str, variation: &str, drums: bool, key: Key) -> Option<String> {
    let (first, second) = (text.trim(), variation.trim());
    let (runs, cycles) = written(first, drums, key).ok()?;
    let (other_runs, other_cycles) = written(second, drums, key).ok()?;
    let lines = first.contains('\n') || second.contains('\n');
    let joined = match (alternation(first, &runs), alternation(second, &other_runs)) {
        // Deux alternances : leurs mesures à la suite, dans une seule.
        (Some(a), Some(b)) => {
            let (a, b) = (first[a].trim(), second[b].trim());
            match lines {
                true => format!("<\n{a}\n{b}\n>"),
                false => format!("<{a} {b}>"),
            }
        }
        _ => {
            // Un texte de plusieurs mesures les tient toutes avant de céder
            // sa place.
            let held = |text: &str, cycles: u64| match cycles {
                0 | 1 => format!("[{text}]"),
                cycles => format!("[{text}]*{cycles}@{cycles}"),
            };
            let (a, b) = (held(first, cycles), held(second, other_cycles));
            match lines {
                true => format!("<\n{a}\n{b}\n>"),
                false => format!("<{a} {b}>"),
            }
        }
    };
    reads(&joined, drums, key).then_some(joined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse_pattern, parse_percussion};

    fn all(amount: f32) -> Variation {
        Variation {
            ornaments: amount,
            rhythm: amount,
            notes: amount,
        }
    }

    fn only(ornaments: f32, rhythm: f32, notes: f32) -> Variation {
        Variation {
            ornaments,
            rhythm,
            notes,
        }
    }

    const TEXTS: [&str; 7] = [
        "c3 e3 g3 e3",
        "c3 [e3 g3] <a3 b3> ~",
        "<\n[I III V III]\n[IV@2 V VI:v0.6 ~]\n>",
        "°1 ~ °5 °1+12:d0.5",
        "<[° ~ °:v0.7 ~] [°@3 °]>",
        "c2(3,8) e2*2 g2? [a2 | b2]",
        "60 62 _ 64 ! 65:d0.5:v0.8",
    ];

    const DRUMS: [&str; 3] = [
        "[bd ~ ~ bd] sd [~ ~ bd ~] [sd ~ ~ bd:v0.6],\nhh*8:v0.6",
        "bd sd bd sd",
        "<[bd ~ sd ~] [bd bd sd ~]>, hh*4",
    ];

    fn varied(text: &str, drums: bool, amount: Variation, seed: u64) -> String {
        vary(
            text,
            drums,
            amount,
            seed,
            Key::default(),
            &Learned::default(),
        )
        .unwrap()
    }

    #[test]
    fn the_steps_of_a_text_are_found_where_they_are_written() {
        let text = "c3:v0.5 [e3 ~]*2 <$theme g3@2> _ !";
        let runs = written_runs(text, false, Key::default()).unwrap();
        // Les suites des groupes viennent avant celle qui les contient.
        let said = |run: &WrittenRun| -> Vec<&str> {
            let steps = run.steps.iter();
            steps.map(|step| &text[step.span.clone()]).collect()
        };
        assert_eq!(said(&runs[0]), ["e3", "~"]);
        assert_eq!(said(&runs[1]), ["$theme", "g3@2"]);
        assert_eq!(
            said(&runs[2]),
            ["c3:v0.5", "[e3 ~]*2", "<$theme g3@2>", "_", "!"]
        );
        let depths: Vec<usize> = runs.iter().map(|run| run.depth).collect();
        assert_eq!(depths, [1, 1, 0]);
        assert!(runs[1].alternated && !runs[0].alternated && !runs[2].alternated);
        let kinds: Vec<WrittenKind> = runs[2].steps.iter().map(|step| step.kind).collect();
        let expected = [
            WrittenKind::Note(Some(48)),
            WrittenKind::Group,
            WrittenKind::Group,
            WrittenKind::Hold,
            WrittenKind::Again,
        ];
        assert_eq!(kinds, expected);
        assert_eq!(runs[1].steps[0].kind, WrittenKind::Call);
        assert_eq!(runs[0].steps[1].kind, WrittenKind::Rest);
        // Le mot d'un pas, sans ce qui le règle.
        let first = &runs[2].steps[0];
        assert_eq!(&text[first.term.clone()], "c3");
        let weighed = &runs[1].steps[1];
        assert_eq!(&text[weighed.term.clone()], "g3");
    }

    #[test]
    fn a_variation_is_read_and_differs_from_its_text() {
        for (texts, drums) in [(&TEXTS[..], false), (&DRUMS[..], true)] {
            for text in texts {
                for amount in [0.1, 0.3, 0.6, 1.0] {
                    for seed in 0..40 {
                        let out = varied(text, drums, all(amount), seed);
                        let read = match drums {
                            true => parse_percussion(&out, 0),
                            false => parse_pattern(&out, 0),
                        };
                        assert!(read.is_ok(), "{text:?} -> {out:?} : {read:?}");
                        assert_ne!(&out, text, "{text:?}, {amount}, graine {seed}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_seed_always_gives_the_same_variation_and_another_seed_another() {
        let text = "c3 e3 g3 e3 d3 f3 a3 f3";
        let first = varied(text, false, all(0.5), 7);
        assert_eq!(first, varied(text, false, all(0.5), 7));
        let others: HashSet<String> = (0..20)
            .map(|seed| varied(text, false, all(0.5), seed))
            .collect();
        assert!(others.len() > 10, "{others:?}");
    }

    #[test]
    fn nothing_changes_at_zero_and_more_changes_with_more() {
        let text = "c3 e3 g3 e3 d3 f3 a3 f3 c3 e3 g3 e3 d3 f3 a3 f3";
        assert_eq!(varied(text, false, all(0.0), 3), text);
        // Les mots qui restent où ils étaient, et tels quels.
        let same = |out: &str| {
            let (before, after) = (text.split(' '), out.split(' '));
            before.zip(after).filter(|(a, b)| a == b).count()
        };
        let mean = |amount: f32| -> f64 {
            let kept = (0..30).map(|seed| same(&varied(text, false, only(0.0, 0.0, amount), seed)));
            kept.sum::<usize>() as f64 / 30.0
        };
        assert!(mean(0.2) > mean(0.6) && mean(0.6) > mean(1.0));
    }

    #[test]
    fn ornaments_keep_the_rhythm_and_add_notes() {
        let text = "c3 e3 g3 e3";
        let before = parse_pattern(text, 0).unwrap();
        for seed in 0..40 {
            let out = varied(text, false, only(1.0, 0.0, 0.0), seed);
            let after = parse_pattern(&out, 0).unwrap();
            assert!(after.notes.len() > before.notes.len(), "{out}");
            // Chaque note d'origine sonne toujours à sa place.
            for note in &before.notes {
                let kept = |other: &&crate::PatternNote| {
                    (other.start - note.start).abs() < 1e-6 && other.note == note.note
                };
                assert!(after.notes.iter().any(|other| kept(&other)), "{out}");
            }
            // Et ce qui s'ajoute reste dans la gamme de do majeur.
            for note in &after.notes {
                assert!([0, 2, 4, 5, 7, 9, 11].contains(&(note.note % 12)), "{out}");
            }
        }
    }

    #[test]
    fn the_rhythm_moves_without_changing_the_notes() {
        let text = "c3 ~ e3 g3 ~ a3 b3 c4";
        let pitches = |text: &str| -> Vec<u8> {
            let mut notes: Vec<u8> = parse_pattern(text, 0)
                .unwrap()
                .notes
                .iter()
                .map(|n| n.note)
                .collect();
            notes.sort_unstable();
            notes.dedup();
            notes
        };
        let starts = |text: &str| -> Vec<i64> {
            let notes = parse_pattern(text, 0).unwrap().notes;
            notes
                .iter()
                .map(|n| (n.start * 1000.0).round() as i64)
                .collect()
        };
        let mut moved = 0;
        for seed in 0..40 {
            let out = varied(text, false, only(0.0, 1.0, 0.0), seed);
            // Aucune hauteur nouvelle, et la première note reste en place.
            assert!(
                pitches(&out)
                    .iter()
                    .all(|note| pitches(text).contains(note)),
                "{out}"
            );
            assert!(out.starts_with("c3"), "{out}");
            moved += usize::from(starts(&out) != starts(text));
        }
        assert!(moved > 20, "{moved}");
    }

    #[test]
    fn redrawn_notes_keep_the_rhythm_the_key_and_the_spelling() {
        let key: Key = "Am".parse().unwrap();
        let learned = Learned::default();
        let cases = [
            ("a3 c4 e4 c4 b3 d4 f4 d4", "abcdefg"),
            ("I III V III II IV VI IV", "IV"),
            ("57 60 64 60 59 62 65 62", "0123456789"),
        ];
        for (text, letters) in cases {
            let before = parse_pattern_in_key(text, key);
            for seed in 0..40 {
                let out = vary(text, false, only(0.0, 0.0, 1.0), seed, key, &learned).unwrap();
                let after = parse_pattern_in_key(&out, key);
                let starts = |notes: &[crate::PatternNote]| -> Vec<f64> {
                    notes.iter().map(|n| n.start).collect()
                };
                assert_eq!(starts(&before), starts(&after), "{out}");
                assert_ne!(out, text);
                // La première note ne bouge pas ; toutes restent en la mineur.
                assert_eq!(before[0].note, after[0].note, "{out}");
                for note in &after {
                    assert!([9, 11, 0, 2, 4, 5, 7].contains(&(note.note % 12)), "{out}");
                }
                // Écrit comme l'auteur écrit : noms, degrés ou numéros.
                let words = out.split(' ');
                assert!(
                    words
                        .clone()
                        .all(|word| word.starts_with(|c| letters.contains(c))),
                    "{out}"
                );
                assert_eq!(words.count(), 8, "{out}");
            }
        }
    }

    fn parse_pattern_in_key(text: &str, key: Key) -> Vec<crate::PatternNote> {
        let mut patch = Patch::new();
        patch.set_key(key);
        crate::parse_pattern_in(text, 0, &patch.form())
            .unwrap()
            .notes
    }

    #[test]
    fn chord_notes_stay_chord_notes() {
        for seed in 0..40 {
            let out = varied("°1 °3 °5 °3 °1 °5 °8 °5", false, all(0.8), seed);
            let words = out.split(|c: char| c.is_whitespace() || "[]".contains(c));
            for word in words.filter(|word| !word.is_empty() && *word != "~" && *word != "_") {
                assert!(word.starts_with('°'), "{out}");
            }
        }
    }

    #[test]
    fn drums_keep_their_instruments() {
        for seed in 0..40 {
            let out = varied(DRUMS[0], true, all(1.0), seed);
            let before = parse_percussion(DRUMS[0], 0).unwrap();
            let after = parse_percussion(&out, 0).unwrap();
            let kinds = |notes: &[crate::PatternNote]| -> HashSet<u8> {
                notes.iter().map(|note| note.note).collect()
            };
            assert!(
                kinds(&after.notes).is_subset(&kinds(&before.notes)),
                "{out}"
            );
            // La grosse caisse du premier temps reste.
            assert!(
                after
                    .notes
                    .iter()
                    .any(|n| n.start == 0.0 && n.note == before.notes[0].note)
            );
        }
    }

    #[test]
    fn the_rest_of_the_text_is_left_as_written() {
        // Les commentaires, la mise en page et les réglages des notes.
        let text = "// le thème\n<\n  [c3:v0.5 e3:d0.3 g3 e3]   // première mesure\n  [d3 f3 a3:b(0..2) f3]\n>";
        for seed in 0..20 {
            let out = varied(text, false, all(0.4), seed);
            assert!(out.starts_with("// le thème\n<\n  ["), "{out}");
            assert!(out.contains("// première mesure\n  ["), "{out}");
            assert!(out.ends_with("]\n>"), "{out}");
        }
    }

    #[test]
    fn a_text_with_nothing_to_vary_says_why() {
        let (key, learned) = (Key::default(), Learned::default());
        let amount = Variation::default();
        assert_eq!(
            vary("  \n", false, amount, 0, key, &learned),
            Err(Unvaried::Empty)
        );
        assert_eq!(
            vary("~ ~", false, amount, 0, key, &learned),
            Err(Unvaried::Empty)
        );
        assert_eq!(
            vary("<$theme $refrain>", false, amount, 0, key, &learned),
            Err(Unvaried::Calls)
        );
        let broken = vary("c3 [e3", false, amount, 0, key, &learned);
        assert!(matches!(broken, Err(Unvaried::Unreadable(_))));
        // Des notes autour d'un appel : elles seules changent.
        for seed in 0..20 {
            let out = vary("c3 $theme e3 g3", false, all(0.6), seed, key, &learned).unwrap();
            assert!(out.contains("$theme"), "{out}");
        }
    }

    #[test]
    fn the_chain_learns_the_melodies_of_the_song() {
        let key = Key::default();
        let mut learned = Learned::default();
        // Une mélodie qui ne fait que monter d'un degré.
        let line: Vec<u8> = [60, 62, 64, 65, 67, 69, 71, 72].repeat(100);
        learned.learn(key, &line);
        assert!(learned.learned() > 100);
        let mut dice = Dice::seeded(1);
        // Du ré, elle ne connaît plus guère que le mi.
        let leaps: Vec<i32> = (0..200).map(|_| learned.leap(1, &mut dice)).collect();
        let up = leaps.iter().filter(|&&leap| leap == 1).count();
        assert!(up > 150, "{up}");

        // Apprise d'un patch : les motifs, groupes compris, pas les percussions.
        let mut patch = Patch::new();
        let motif = patch.add_node(ModuleKind::Pattern, [0.0, 0.0]);
        patch
            .set_program(motif, "c3 d3 e3 f3 g3 a3 b3 c4".to_owned())
            .unwrap();
        let drums = patch.add_node(ModuleKind::Percussion, [0.0, 200.0]);
        patch.set_program(drums, "bd sd bd sd".to_owned()).unwrap();
        let learned = Learned::of(&patch);
        assert_eq!(learned.learned(), 7);
        assert_ne!(learned, Learned::default());
    }

    #[test]
    fn a_variation_follows_its_text_in_one_alternation() {
        let key = Key::default();
        let notes = |text: &str| -> Vec<(i64, u8)> {
            let pattern = parse_pattern(text, 0).unwrap();
            let at = |note: &crate::PatternNote| ((note.start * 1000.0).round() as i64, note.note);
            pattern.notes.iter().map(at).collect()
        };
        let after = |text: &str, bars: i64| -> Vec<(i64, u8)> {
            let shifted = |(start, note): (i64, u8)| (start + bars * 4000, note);
            notes(text).into_iter().map(shifted).collect()
        };
        // Une mesure, puis l'autre.
        let joined = followed("c3 e3 g3 e3", "c3 [e3 f3] g3 e3", false, key).unwrap();
        assert_eq!(joined, "<[c3 e3 g3 e3] [c3 [e3 f3] g3 e3]>");
        let both = [notes("c3 e3 g3 e3"), after("c3 [e3 f3] g3 e3", 1)].concat();
        assert_eq!(notes(&joined), both);

        // Deux alternances : leurs mesures dans une seule.
        let (a, b) = ("<\n[c3 e3]\n[g3 e3]\n>", "<\n[c3 d3]\n[g3 e3]\n>");
        let joined = followed(a, b, false, key).unwrap();
        assert_eq!(joined, "<\n[c3 e3]\n[g3 e3]\n[c3 d3]\n[g3 e3]\n>");
        assert_eq!(notes(&joined), [notes(a), after(b, 2)].concat());
        assert_eq!(
            followed("<c3 e3>", "<c3 d3>", false, key).unwrap(),
            "<c3 e3 c3 d3>"
        );

        // Un texte de deux mesures qui n'est pas une simple alternance les
        // tient toutes les deux.
        let (a, b) = ("<c3 e3> g3", "<c3 d3> g3:v0.5");
        let joined = followed(a, b, false, key).unwrap();
        assert_eq!(joined, "<[<c3 e3> g3]*2@2 [<c3 d3> g3:v0.5]*2@2>");
        assert_eq!(notes(&joined), [notes(a), after(b, 2)].concat());

        // Des percussions, avec leurs couches.
        let (a, b) = ("bd sd,\nhh*4", "bd [sd sd],\nhh*4");
        let joined = followed(a, b, true, key).unwrap();
        let drums = |text: &str| parse_percussion(text, 0).unwrap().notes.len();
        assert_eq!(drums(&joined), drums(a) + drums(b));
        assert_eq!(followed("c3 [e3", "c3", false, key), None);
    }
}
