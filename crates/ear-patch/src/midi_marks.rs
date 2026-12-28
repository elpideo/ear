//! Ce que les contrôleurs d'un canal MIDI font à chaque note, écrit en
//! variations du Motif (voir [`crate::Expression`]) : le pitch bend et le
//! portamento en `:b`,
//! le vibrato (ses oscillations, la molette ou la pression) en `:vib`, le
//! volume en `:vol`, le panoramique en `:pan`. La note les emporte quand on
//! la déplace.

use crate::midi_file::MidiMix;
use crate::{ClipNote, VIBRATO_RATE};

/// Amplitude du vibrato à molette ou pression à fond, en demi-tons : celle
/// que General MIDI donne à la molette.
const MODULATION_DEPTH: f32 = 0.5;
/// Deux changements plus proches que cela, en temps : le contrôleur était en
/// mouvement, et la forme les relie par une pente.
const GLIDE: f64 = 0.26;
/// Un changement à ce point du début de la note compte comme son début, et à
/// ce point de sa fin, comme la suivante.
const SLACK: f64 = 1.0 / 48.0;
/// Écarts en deçà desquels une forme est simplifiée.
const BEND_TOLERANCE: f32 = 0.05;
const DEPTH_TOLERANCE: f32 = 0.02;
const VOLUME_TOLERANCE: f32 = 0.02;
const PAN_TOLERANCE: f32 = 0.03;
/// Retour en arrière du pitch bend qui fait une crête, en demi-tons.
const TURN: f32 = 0.06;
/// Vitesses auxquelles une oscillation est un vibrato, en par seconde.
const VIBRATO_SPEEDS: std::ops::RangeInclusive<f64> = 3.0..=12.0;

/// Points d'un contrôleur au fil du morceau : (temps, valeur), triés.
type Series = [(f64, f32)];

/// Valeur de `series` au temps `beat`.
fn value_at(series: &Series, beat: f64) -> f32 {
    let after = series.partition_point(|&(at, _)| at <= beat);
    let point = after
        .checked_sub(1)
        .map_or(series.first(), |i| series.get(i));
    point.map_or(0.0, |point| point.1)
}

/// Valeur au début d'une note qui dure de `start` à `end`, puis chacun de
/// ses changements pendant la note, comptés en temps depuis son début.
fn within(series: &Series, start: f64, end: f64) -> Vec<(f64, f32)> {
    let mut found = vec![(0.0, value_at(series, start + SLACK))];
    let from = series.partition_point(|&(at, _)| at <= start + SLACK);
    let changes = series[from..].iter();
    found.extend(
        changes
            .take_while(|&&(at, _)| at < end - SLACK)
            .map(|&(at, value)| (at - start, value)),
    );
    found
}

/// Ligne brisée d'un contrôleur pendant une note de `length` temps : des
/// changements serrés font une pente, les autres un saut.
fn outline(changes: &[(f64, f32)], length: f64) -> Vec<(f64, f32)> {
    let mut points: Vec<(f64, f32)> = Vec::with_capacity(changes.len() * 2);
    for &(at, value) in changes {
        if let Some(&(last, held)) = points.last()
            && at - last > GLIDE
        {
            points.push((at, held));
        }
        points.push((at, value));
    }
    if let Some(&(last, held)) = points.last()
        && last < length
    {
        points.push((length, held));
    }
    points
}

/// Retire les points dont la ligne brisée se passe, à `tolerance` près.
fn simplify(points: &[(f64, f32)], tolerance: f32) -> Vec<(f64, f32)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut kept = vec![false; points.len()];
    (kept[0], kept[points.len() - 1]) = (true, true);
    let mut spans = vec![(0, points.len() - 1)];
    while let Some((from, to)) = spans.pop() {
        let (a, b) = (points[from], points[to]);
        let off = |point: (f64, f32)| {
            let span = b.0 - a.0;
            let place = if span > 0.0 {
                ((point.0 - a.0) / span) as f32
            } else {
                0.0
            };
            (point.1 - (a.1 + (b.1 - a.1) * place)).abs()
        };
        let worst = (from + 1..to)
            .map(|i| (i, off(points[i])))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, distance)) = worst
            && distance > tolerance
        {
            kept[i] = true;
            spans.extend([(from, i), (i, to)]);
        }
    }
    let kept = points.iter().zip(kept);
    kept.filter_map(|(&point, kept)| kept.then_some(point))
        .collect()
}

/// Nombre court : au plus deux décimales, sans zéros inutiles.
fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        "-0" => "0".to_owned(),
        text => text.to_owned(),
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// La forme d'un contrôleur pendant une note, telle qu'elle s'écrit entre
/// parenthèses ; `None` quand il reste à `neutral`. Une valeur qui ne bouge
/// pas s'écrit seule.
fn shape(changes: &[(f64, f32)], length: f64, neutral: f32, tolerance: f32) -> Option<String> {
    if changes.iter().all(|c| (c.1 - neutral).abs() <= tolerance) {
        return None;
    }
    write_line(&outline(changes, length), neutral, tolerance)
}

/// Ajoute à une ligne brisée un glissement de `from` à 0 pendant ses `time`
/// premiers temps.
fn glided(points: &[(f64, f32)], from: f32, time: f64) -> Vec<(f64, f32)> {
    let mut points = points.to_vec();
    // Un point là où le glissement finit, sur la ligne telle qu'elle est.
    if let Some(after) = points.iter().position(|point| point.0 > time)
        && after > 0
        && points[after - 1].0 < time
    {
        let (a, b) = (points[after - 1], points[after]);
        let place = ((time - a.0) / (b.0 - a.0)) as f32;
        points.insert(after, (time, a.1 + (b.1 - a.1) * place));
    }
    for point in &mut points {
        point.1 += from * (1.0 - point.0 / time).max(0.0) as f32;
    }
    points
}

/// La forme d'une ligne brisée ; `None` quand elle reste à `neutral`.
fn write_line(line: &[(f64, f32)], neutral: f32, tolerance: f32) -> Option<String> {
    if line.iter().all(|c| (c.1 - neutral).abs() <= tolerance) {
        return None;
    }
    let points = simplify(line, tolerance);
    // Segments : (valeur de départ, d'arrivée, longueur en centièmes).
    let mut segments: Vec<(String, String, i64)> = Vec::new();
    for pair in points.windows(2) {
        let [(from_at, from), (to_at, to)] = [pair[0], pair[1]];
        let long = (to_at * 100.0).round() as i64 - (from_at * 100.0).round() as i64;
        if long <= 0 {
            continue;
        }
        let (mut from, mut to) = (number(from), number(to));
        if (pair[0].1 - pair[1].1).abs() <= tolerance {
            from.clone_from(&to);
        }
        match segments.last_mut() {
            // La même valeur tenue se prolonge.
            Some((a, b, held)) if *a == *b && from == to && *b == from => *held += long,
            _ => segments.push((std::mem::take(&mut from), std::mem::take(&mut to), long)),
        }
    }
    let unit = segments
        .iter()
        .fold(0, |unit, segment| gcd(unit, segment.2));
    match segments.as_slice() {
        [] => line.first().map(|point| number(point.1)),
        [(from, to, _)] if from == to => (*to != number(neutral)).then(|| to.clone()),
        [(from, to, _)] => Some(format!("{from}..{to}")),
        _ => {
            let mut previous: Option<&str> = None;
            let written: Vec<String> = segments
                .iter()
                .map(|(from, to, long)| {
                    let value = if from == to {
                        to.clone()
                    } else if previous == Some(from) {
                        format!(">{to}")
                    } else {
                        format!("{from}..{to}")
                    };
                    previous = Some(to);
                    match long / unit.max(1) {
                        1 => value,
                        weight => format!("{value}@{weight}"),
                    }
                })
                .collect();
            Some(written.join(" "))
        }
    }
}

/// `:nom` suivi de `shape`, entre parenthèses si ce n'est pas un nombre seul.
fn attribute(name: &str, shape: &str) -> String {
    if shape.parse::<f32>().is_ok() {
        format!(":{name}{shape}")
    } else {
        format!(":{name}({shape})")
    }
}

/// `:vib` d'amplitude `depth` (une forme), à `rate` par seconde après
/// `delay` secondes ; ce qui va de soi ne s'écrit pas.
fn vibrato(depth: &str, rate: f32, delay: f32) -> String {
    let (rate, delay) = (number(rate), number(delay));
    if delay != "0" {
        format!(":vib({depth},{rate},{delay})")
    } else if rate != number(VIBRATO_RATE) {
        format!(":vib({depth},{rate})")
    } else {
        attribute("vib", depth)
    }
}

/// Vibrato reconnu dans un pitch bend.
#[derive(Debug)]
struct Swing {
    /// Hauteur autour de laquelle il bat, en demi-tons.
    center: f32,
    depth: f32,
    rate: f32,
    delay: f32,
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Reconnaît dans le pitch bend d'une note de `length` temps une oscillation
/// régulière ; `second` : temps par seconde à cet endroit.
fn swing(changes: &[(f64, f32)], length: f64, second: f64) -> Option<Swing> {
    // Crêtes et creux : (secondes, valeur), au milieu de leur palier.
    let mut turns: Vec<(f64, f32)> = Vec::new();
    let mut rising = None;
    let first = *changes.first()?;
    // Extrême en cours : sa valeur, et le début et la fin de son palier.
    let (mut extreme, mut since, mut until) = (first.1, 0.0, 0.0);
    for (index, &(at, value)) in changes.iter().enumerate() {
        let next = changes.get(index + 1).map_or(length, |next| next.0);
        let beyond = match rising {
            Some(true) => value > extreme,
            Some(false) => value < extreme,
            None => false,
        };
        let back = match rising {
            Some(true) => extreme - value > TURN,
            Some(false) => value - extreme > TURN,
            None => (value - extreme).abs() > TURN,
        };
        if beyond || back {
            if back {
                if rising.is_some() {
                    turns.push(((since + until) / 2.0 / second, extreme));
                }
                rising = Some(value > extreme);
            }
            (extreme, since, until) = (value, at, next);
        } else if value == extreme {
            until = next;
        }
    }
    if turns.len() < 4 {
        return None;
    }
    let halves: Vec<f64> = turns.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let swings: Vec<f64> = turns
        .windows(2)
        .map(|w| f64::from((w[1].1 - w[0].1).abs()))
        .collect();
    let (half, wide) = (median(halves.clone()), median(swings.clone()));
    let regular = halves.iter().all(|h| (h - half).abs() <= 0.35 * half)
        && swings.iter().all(|s| (s - wide).abs() <= 0.5 * wide);
    // La vitesse, sur la moyenne : le grain des messages brouille chaque
    // demi-période.
    let last = turns[turns.len() - 1].0;
    let rate = 0.5 * halves.len() as f64 / (last - turns[0].0).max(1e-6);
    if !regular || !VIBRATO_SPEEDS.contains(&rate) || !(0.1..=4.0).contains(&wide) {
        return None;
    }
    let centers: Vec<f32> = turns.windows(2).map(|w| (w[0].1 + w[1].1) / 2.0).collect();
    let center = centers.iter().sum::<f32>() / centers.len() as f32;
    if centers.iter().any(|c| (c - center).abs() > 0.25) {
        return None;
    }
    let depth = (wide / 2.0) as f32;
    // La première crête vient un quart de période après le départ.
    let delay = (turns[0].0 - half / 2.0).max(0.0);
    // Avant, la note est droite ; après, elle reste dans l'oscillation.
    let straight = changes
        .iter()
        .all(|&(at, value)| at / second >= delay - half / 2.0 || (value - center).abs() <= 0.15);
    let settled = length / second - last <= 3.0 * half
        && changes
            .iter()
            .all(|&(at, value)| at / second <= last || (value - center).abs() <= depth + 0.15);
    (straight && settled).then_some(Swing {
        center,
        depth,
        rate: ((rate * 10.0).round() / 10.0) as f32,
        delay: if delay < 0.05 { 0.0 } else { delay as f32 },
    })
}

/// Ce que les réglages d'un canal écrivent sur les notes d'une partie.
#[derive(Clone, Copy)]
pub(crate) struct Marks<'a> {
    pub mix: &'a MidiMix,
    /// Tempos du morceau : (temps, battements par minute).
    pub tempos: &'a [(f64, f32)],
    /// Les percussions ne suivent ni le pitch bend ni le vibrato.
    pub drums: bool,
}

impl Marks<'_> {
    /// Niveau le plus fort du canal : celui que garde l'instrument, `:vol`
    /// ne faisant que baisser.
    pub fn loudest(mix: &MidiMix) -> f32 {
        let levels = mix.level.iter().map(|point| point.1);
        levels.fold(0.0, f32::max).max(0.001)
    }

    /// Temps par seconde à `beat`.
    fn second(&self, beat: f64) -> f64 {
        let after = self.tempos.partition_point(|&(at, _)| at <= beat + SLACK);
        let tempo = after.checked_sub(1).map_or(120.0, |i| self.tempos[i].1);
        f64::from(tempo.max(1.0)) / 60.0
    }

    /// Portamento de `note` : son écart au départ, et la durée du glissement
    /// en temps.
    fn glide(&self, note: &ClipNote, length: f64) -> Option<(f32, f64)> {
        let glides = &self.mix.glides;
        let from = glides.partition_point(|glide| glide.beat < note.start);
        let glide = glides[from..]
            .iter()
            .take_while(|glide| glide.beat == note.start)
            .find(|glide| glide.note == note.note)?;
        let time = f64::from(glide.seconds) * self.second(f64::from(note.start));
        // Une note plus courte que le glissement arrive quand même.
        Some((glide.from, time.min(length).max(0.01)))
    }

    /// Variations de la note qui dure de `start` à `end`, en temps du
    /// morceau, telle que le fichier la joue dans `note` ; vide quand rien ne
    /// la touche.
    pub fn of(&self, start: f64, end: f64, note: &ClipNote) -> String {
        let length = end - start;
        let mix = self.mix;
        let mut marks = String::new();
        if !self.drums {
            // Un pitch bend qui ne bouge pas de tout le morceau accorde
            // l'instrument, sans rien écrire.
            let bent = (mix.bend.len() > 1).then(|| within(&mix.bend, start, end));
            let swing = bent
                .as_ref()
                .and_then(|bent| swing(bent, length, self.second(start)));
            let modulated = within(&mix.modulation, start, end);
            let scale = value_at(&mix.vibrato_depth, start + SLACK) * MODULATION_DEPTH;
            let modulated: Vec<(f64, f32)> = modulated
                .into_iter()
                .map(|(at, amount)| (at, amount * scale))
                .collect();
            // La hauteur : le pitch bend, ou le milieu du vibrato qu'il fait,
            // et le portamento par-dessus.
            let mut line = match (&swing, &bent) {
                (Some(swing), _) => vec![(0.0, swing.center), (length, swing.center)],
                (None, Some(bent)) => outline(bent, length),
                (None, None) => vec![(0.0, 0.0), (length, 0.0)],
            };
            if let Some((from, time)) = self.glide(note, length) {
                line = glided(&line, from, time);
            }
            if let Some(bend) = write_line(&line, 0.0, BEND_TOLERANCE) {
                marks += &attribute("b", &bend);
            }
            match &swing {
                Some(swing) => {
                    marks += &vibrato(&number(swing.depth), swing.rate, swing.delay);
                }
                None => {
                    if let Some(depth) = shape(&modulated, length, 0.0, DEPTH_TOLERANCE) {
                        marks += &vibrato(
                            &depth,
                            value_at(&mix.vibrato_rate, start + SLACK),
                            value_at(&mix.vibrato_delay, start + SLACK),
                        );
                    }
                }
            }
        }
        if mix.level.len() > 1 {
            let loudest = Self::loudest(mix);
            let level: Vec<(f64, f32)> = within(&mix.level, start, end)
                .into_iter()
                .map(|(at, level)| (at, level / loudest))
                .collect();
            if let Some(volume) = shape(&level, length, 1.0, VOLUME_TOLERANCE) {
                marks += &attribute("vol", &volume);
            }
        }
        if mix.pan.len() > 1
            && let Some(pan) = shape(&within(&mix.pan, start, end), length, 0.0, PAN_TOLERANCE)
        {
            marks += &attribute("pan", &pan);
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_is_written_as_a_shape() {
        let read = |changes: &[(f64, f32)]| shape(changes, 4.0, 0.0, 0.05);
        assert_eq!(read(&[(0.0, 0.0)]), None);
        assert_eq!(read(&[(0.0, 2.0)]).as_deref(), Some("2"));
        // Un saut tardif : tenu, puis l'autre valeur.
        assert_eq!(read(&[(0.0, 0.0), (3.0, 2.0)]).as_deref(), Some("0@3 2"));
        // Des changements serrés : une pente.
        let ramp: Vec<(f64, f32)> = (0..=20)
            .map(|i| (f64::from(i) * 0.2, i as f32 * 0.1))
            .collect();
        assert_eq!(read(&ramp).as_deref(), Some("0..2"));
    }

    #[test]
    fn a_regular_oscillation_is_a_vibrato() {
        // 6 par seconde, 0,4 demi-ton, après une demi-seconde, à 120 (deux
        // temps par seconde).
        let changes: Vec<(f64, f32)> = std::iter::once((0.0, 0.0))
            .chain((0..150).map(|i| {
                let seconds = 0.5 + f64::from(i) * 0.01;
                let phase = (seconds - 0.5) * 6.0 * std::f64::consts::TAU;
                (seconds * 2.0, 0.4 * phase.sin() as f32)
            }))
            .collect();
        let found = swing(&changes, 4.0, 2.0).expect("un vibrato");
        assert!((found.rate - 6.0).abs() < 0.2, "{found:?}");
        assert!((found.depth - 0.4).abs() < 0.02, "{found:?}");
        assert!((found.delay - 0.5).abs() < 0.05, "{found:?}");
        assert!(found.center.abs() < 0.02, "{found:?}");
        // Une montée n'en est pas un.
        let rising: Vec<(f64, f32)> = (0..40)
            .map(|i| (f64::from(i) * 0.1, i as f32 * 0.05))
            .collect();
        assert!(swing(&rising, 4.0, 2.0).is_none());
    }
}
