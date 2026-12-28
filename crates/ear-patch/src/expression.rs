//! Variations écrites sur les notes d'un motif, qui les suivent quand on
//! déplace ou insère des mesures : la hauteur (`:b`), le vibrato (`:vib`),
//! le volume (`:vol`) et le panoramique (`:pan`).
//!
//! ```text
//! c5:b(0..2)             // glisse de 0 à +2 demi-tons pendant la note
//! c5:b(0@3 >2@1)         // reste droite aux trois quarts, puis monte
//! c5:vib0.3              // vibrato de 0,3 demi-ton, à 5,5 ondulations/s
//! c5:vib(0.3,6,0.25)     // 6 par seconde, après un quart de seconde
//! c5:vib(0..0.5,6)       // le vibrato grandit
//! [c5 d5 e5]:vol(0.5..1) // crescendo sur tout le groupe
//! c5:pan(-1..1)          // traverse la stéréo de gauche à droite
//! ```
//!
//! Une « forme » s'écrit comme dans le module « Tempo » : des valeurs qui se
//! suivent (`0@3 >2@1`, `90..140`), où `@` compte des parts de la durée.

use std::ops::Range;
use std::sync::Arc;

use crate::program::{ProgramError, parse_program_in};

/// Plus grand écart de `:b`, en demi-tons.
pub const MAX_BEND: f32 = 48.0;
/// Plus grande amplitude de `:vib`, en demi-tons.
pub const MAX_VIBRATO_DEPTH: f32 = 12.0;
/// Vitesse d'un vibrato qui n'en dit rien, en ondulations par seconde.
pub const VIBRATO_RATE: f32 = 5.5;
/// Vitesses permises à un vibrato.
pub const VIBRATO_RATES: Range<f32> = 0.1..20.0;
/// Plus grand retard d'un vibrato, en secondes.
pub const MAX_VIBRATO_DELAY: f32 = 10.0;
/// Plus grand facteur de `:vol`.
pub const MAX_VOLUME: f32 = 4.0;

/// Tracé d'une valeur sur la portion de motif qu'il couvre : des points
/// (place de 0 à 1, valeur) reliés par des droites. Deux points à la même
/// place font un saut.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour(Vec<(f32, f32)>);

impl Contour {
    /// Valeur à `place`, de 0 (début) à 1 (fin) ; au-delà, la première ou la
    /// dernière est tenue.
    pub fn at(&self, place: f32) -> f32 {
        let points = &self.0;
        let after = points.partition_point(|&(at, _)| at <= place);
        let Some(&(to_at, to)) = points.get(after) else {
            return points.last().map_or(0.0, |point| point.1);
        };
        let Some(&(from_at, from)) = after.checked_sub(1).and_then(|i| points.get(i)) else {
            return to;
        };
        from + (to - from) * ((place - from_at) / (to_at - from_at))
    }
}

/// Un tracé, et la portion de motif qu'il couvre.
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    pub contour: Arc<Contour>,
    /// Début de la portion, en temps comptés depuis le début de la note :
    /// nul pour la note même, négatif pour un groupe commencé avant elle.
    pub start: f64,
    /// Longueur de la portion, en temps.
    pub length: f64,
}

impl Gesture {
    /// Valeur à `beats` temps du début de la note.
    pub fn at(&self, beats: f64) -> f32 {
        let place = (beats - self.start) / self.length.max(f64::EPSILON);
        self.contour.at(place as f32)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Vibrato {
    /// Amplitude, en demi-tons de part et d'autre de la note.
    pub depth: Gesture,
    /// Ondulations par seconde.
    pub rate: f32,
    /// Secondes pendant lesquelles la note reste droite.
    pub delay: f32,
}

/// Variations d'une note.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expression {
    /// Écart à la note, en demi-tons.
    pub bend: Option<Gesture>,
    pub vibrato: Option<Vibrato>,
    /// Facteur du volume : 1 ne change rien.
    pub volume: Option<Gesture>,
    /// De -1 (gauche) à 1 (droite).
    pub pan: Option<Gesture>,
}

/// Vibrato tel qu'il est écrit, avant de savoir quelle portion il couvre.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WrittenVibrato {
    pub depth: Arc<Contour>,
    pub rate: f32,
    pub delay: f32,
}

/// Attribut lu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Attribute {
    Bend(Arc<Contour>),
    Vibrato(Arc<WrittenVibrato>),
    Volume(Arc<Contour>),
    Pan(Arc<Contour>),
}

/// Noms des attributs, les plus longs d'abord.
const NAMES: [&str; 4] = ["vib", "vol", "pan", "b"];

/// `text` commence par le nom d'un de ces attributs, suivi de sa valeur.
pub(crate) fn attribute_name(text: &str) -> Option<&'static str> {
    NAMES.into_iter().find(|name| {
        let after = text.strip_prefix(name).and_then(|rest| rest.chars().next());
        after.is_some_and(|c| c == '(' || c == '-' || c == '.' || c.is_ascii_digit())
    })
}

/// `text` avec ses commentaires remplacés par des blancs, octet pour octet.
fn blank_comments(text: &str) -> String {
    let lines = text.split_inclusive('\n');
    lines
        .map(|line| match line.find("//") {
            Some(at) => {
                let end = line.trim_end_matches('\n').len();
                format!("{}{}{}", &line[..at], " ".repeat(end - at), &line[end..])
            }
            None => line.to_owned(),
        })
        .collect()
}

/// Longueur en octets de ce qui suit le nom d'un attribut : sa parenthèse
/// entière, ou son nombre.
pub(crate) fn value_length(text: &str) -> usize {
    if text.starts_with('(') {
        let plain = blank_comments(text);
        plain.find(')').map_or(text.len(), |close| close + 1)
    } else {
        let sign = usize::from(text.starts_with('-'));
        text[sign..]
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .map_or(text.len(), |end| sign + end)
    }
}

fn error(span: Range<usize>, message: impl Into<String>) -> ProgramError {
    ProgramError {
        span,
        message: message.into(),
    }
}

/// Façon d'écrire l'attribut `name`, pour un message d'erreur.
fn usage(name: &str) -> &'static str {
    match name {
        "vib" => "« :vib » s'écrit « :vib0.3 » ou « :vib(0.3,6,0.25) »",
        "vol" => "« :vol » s'écrit « :vol0.5 » ou « :vol(0.5..1) »",
        "pan" => "« :pan » s'écrit « :pan-0.5 » ou « :pan(-1..1) »",
        _ => "« :b » s'écrit « :b2 » ou « :b(0..2) »",
    }
}

/// Lit une forme : `range` borne ses valeurs, `rest` est celle d'où part une
/// première rampe `>`.
fn contour(
    text: &str,
    range: Range<f32>,
    rest: f32,
    offset: usize,
) -> Result<Contour, ProgramError> {
    let span = offset..offset + text.len();
    if blank_comments(text).contains(|c: char| c.is_ascii_alphabetic()) {
        let message = "dans une forme, « @ » compte des parts de la durée, sans unité";
        return Err(error(span, message));
    }
    // Des mesures d'un temps : les longueurs sont les parts mêmes.
    let segments = parse_program_in(text, range, 1.0).map_err(|found| {
        error(
            found.span.start + offset..found.span.end + offset,
            found.message,
        )
    })?;
    let total: f32 = segments.iter().map(|segment| segment.length).sum();
    if segments.is_empty() || total <= 0.0 {
        return Err(error(span, "forme vide"));
    }
    let mut points = Vec::with_capacity(segments.len() * 2);
    let (mut at, mut previous) = (0.0, rest);
    for segment in &segments {
        let from = match segment.ramp {
            true => segment.from.unwrap_or(previous),
            false => segment.to,
        };
        points.push((at / total, from));
        at += segment.length;
        points.push((at / total, segment.to));
        previous = segment.to;
    }
    Ok(Contour(points))
}

/// Lit un nombre seul d'un vibrato (vitesse ou retard), dans `range`.
fn number(
    text: &str,
    range: Range<f32>,
    offset: usize,
    message: &str,
) -> Result<f32, ProgramError> {
    let value = text.trim().parse::<f32>().ok();
    value
        .filter(|&value| value >= range.start && value <= range.end)
        .ok_or_else(|| error(offset..offset + text.len(), message))
}

/// Lit l'attribut `name` (voir [`attribute_name`]) dont la valeur commence
/// `text` ; les places des erreurs comptent depuis le début de `text`.
/// Renvoie l'attribut et la longueur lue.
pub(crate) fn read(name: &str, text: &str) -> Result<(Attribute, usize), ProgramError> {
    let length = value_length(text);
    let whole = 0..length;
    // Les arguments, et la place de chacun.
    let mut arguments: Vec<(String, usize)> = Vec::new();
    if text.starts_with('(') {
        if !text[..length].ends_with(')') {
            return Err(error(0..1, "« ( » sans « ) »"));
        }
        let inner = blank_comments(&text[1..length - 1]);
        let mut offset = 1;
        for argument in inner.split(',') {
            arguments.push((argument.to_owned(), offset));
            offset += argument.len() + 1;
        }
    } else {
        // Un nombre seul : ni rampe ni suite.
        if text[..length].parse::<f32>().is_err() {
            return Err(error(whole, usage(name)));
        }
        arguments.push((text[..length].to_owned(), 0));
    }
    let most = if name == "vib" { 3 } else { 1 };
    if arguments.len() > most {
        return Err(error(whole, usage(name)));
    }
    let (first, offset) = &arguments[0];
    let shape = |range, rest| contour(first, range, rest, *offset).map(Arc::new);
    let attribute = match name {
        "b" => Attribute::Bend(shape(-MAX_BEND..MAX_BEND, 0.0)?),
        "vol" => Attribute::Volume(shape(0.0..MAX_VOLUME, 1.0)?),
        "pan" => Attribute::Pan(shape(-1.0..1.0, 0.0)?),
        _ => {
            let depth = shape(0.0..MAX_VIBRATO_DEPTH, 0.0)?;
            let rate = match arguments.get(1) {
                Some((text, offset)) => number(
                    text,
                    VIBRATO_RATES,
                    *offset,
                    "la vitesse d'un vibrato va de 0.1 à 20 ondulations par seconde",
                )?,
                None => VIBRATO_RATE,
            };
            let delay = match arguments.get(2) {
                Some((text, offset)) => number(
                    text,
                    0.0..MAX_VIBRATO_DELAY,
                    *offset,
                    "le retard d'un vibrato va de 0 à 10 secondes",
                )?,
                None => 0.0,
            };
            Attribute::Vibrato(Arc::new(WrittenVibrato { depth, rate, delay }))
        }
    };
    Ok((attribute, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(text: &str) -> Contour {
        contour(text, -48.0..48.0, 0.0, 0).unwrap()
    }

    #[test]
    fn a_shape_is_written_like_a_program() {
        let ramp = shape("0..2");
        assert_eq!([ramp.at(0.0), ramp.at(0.5), ramp.at(1.0)], [0.0, 1.0, 2.0]);
        let late = shape("0@3 >2@1");
        assert_eq!(late.at(0.5), 0.0);
        assert_eq!(late.at(0.875), 1.0);
        assert_eq!(late.at(2.0), 2.0, "la dernière valeur est tenue");
        // Des valeurs qui se suivent sautent de l'une à l'autre.
        let steps = shape("1 -1");
        assert_eq!([steps.at(0.49), steps.at(0.5)], [1.0, -1.0]);
        // Une première rampe part de la valeur au repos.
        assert_eq!(shape(">4").at(0.5), 2.0);
        assert!(contour("0@2s", -1.0..1.0, 0.0, 0).is_err());
        assert!(contour("", -1.0..1.0, 0.0, 0).is_err());
    }

    #[test]
    fn a_vibrato_has_a_speed_and_a_delay() {
        let read = |text| read("vib", text);
        let (Attribute::Vibrato(vibrato), length) = read("0.3 d5").unwrap() else {
            panic!("un vibrato attendu");
        };
        assert_eq!(
            (vibrato.rate, vibrato.delay, length),
            (VIBRATO_RATE, 0.0, 3)
        );
        let (Attribute::Vibrato(vibrato), _) = read("(0..0.5, 6, 0.25)").unwrap() else {
            panic!("un vibrato attendu");
        };
        assert_eq!((vibrato.rate, vibrato.delay), (6.0, 0.25));
        assert_eq!(vibrato.depth.at(1.0), 0.5);
        assert!(read("(0.3,100)").is_err());
        assert!(read("(0.3,6,0,1)").is_err());
        assert!(read("(0.3").is_err());
        assert!(read("0..1").is_err());
    }
}
