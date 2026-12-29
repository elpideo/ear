//! Phrases du morceau : des suites de notes écrites une fois dans un module
//! « Phrases », que les motifs appellent par leur nom.
//!
//! ```text
//! theme:
//!   <[c4 e4 g4 c5] [b3 d4 g4 b4]>
//! basse: c2 ~ g2 ~
//! ```
//!
//! Chaque ligne `nom:` ouvre une phrase, jusqu'à la suivante ; son texte est
//! celui d'un motif (voir [`crate::pattern`]), de notes ou de percussions.
//! Dans un « Motif » ou un module « Percussions », `$theme` joue la phrase
//! comme un groupe écrit à cet endroit : `$theme*2`, `$theme:v0.5`,
//! `[$theme, $basse]`. `$theme+12` la transpose de douze demi-tons vers le
//! haut, `$theme-5` de cinq vers le bas. Une phrase peut en appeler une
//! autre, pas elle-même.

use std::collections::BTreeMap;
use std::ops::Range;

use crate::harmony::Key;
use crate::pattern::{Pattern, check_phrase, pattern_sections, unfold_phrase};
use crate::program::ProgramError;

/// Phrases d'un morceau, par leur nom.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Phrases {
    texts: BTreeMap<String, String>,
}

impl Phrases {
    /// Phrases écrites dans les textes `modules`, ceux des modules
    /// « Phrases » du morceau. D'un nom écrit deux fois, la première phrase
    /// reste.
    pub fn from_texts<'a>(modules: impl IntoIterator<Item = &'a str>) -> Self {
        let mut texts = BTreeMap::new();
        for text in modules {
            for (name, body) in phrase_blocks(text) {
                texts
                    .entry(name)
                    .or_insert_with(|| text[body].trim().to_owned());
            }
        }
        Self { texts }
    }

    /// Texte de la phrase `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }

    /// Noms des phrases, dans l'ordre alphabétique.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.texts.keys().map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.texts.is_empty()
    }

    /// Les mêmes phrases, la phrase `name` ayant le texte `text` : ce que
    /// donnerait une modification, avant qu'elle soit écrite.
    pub fn replaced(&self, name: &str, text: &str) -> Self {
        let mut texts = self.texts.clone();
        texts.insert(name.to_owned(), text.trim().to_owned());
        Self { texts }
    }

    /// Déroule `text`, le texte d'une phrase, comme si elle jouait seule :
    /// ses notes sur sa longueur, les mesures faisant `bar` temps, et si ce
    /// sont des percussions. Les phrases qu'elle appelle sont celles du
    /// morceau, écrit en `key` ; une phrase absente ou illisible est une
    /// erreur.
    pub fn unfold(&self, text: &str, bar: f64, key: Key) -> Result<(Pattern, bool), ProgramError> {
        let notes = match unfold_phrase(text, false, bar, key, self) {
            Ok(pattern) => return Ok((pattern, false)),
            Err(error) => error,
        };
        match unfold_phrase(text, true, bar, key, self) {
            Ok(pattern) => Ok((pattern, true)),
            // L'erreur de la lecture qui est allée le plus loin.
            Err(drums) if drums.span.start > notes.span.start => Err(drums),
            Err(_) => Err(notes),
        }
    }
}

/// Phrases du texte d'un module, dans l'ordre : nom et place du texte. Un
/// en-tête à plusieurs noms (`a, b:`) donne la même phrase sous chacun.
fn phrase_blocks(text: &str) -> Vec<(String, Range<usize>)> {
    let sections = pattern_sections(text);
    let blocks = sections.blocks.into_iter();
    blocks
        .flat_map(|block| {
            let body = block.body;
            block
                .names
                .into_iter()
                .map(move |name| (name, body.clone()))
        })
        .collect()
}

/// Où la phrase `name` est écrite dans le texte `text` d'un module
/// « Phrases » : son rang parmi les textes du module (1 pour la première,
/// comme [`crate::motif_section_at`]) et la place de son texte, sans les
/// blancs qui l'entourent. C'est de là que se comptent les places de ses
/// notes ([`crate::PhraseOrigin`]).
pub fn phrase_place(text: &str, name: &str) -> Option<(usize, Range<usize>)> {
    let sections = pattern_sections(text);
    let named = |block: &crate::SectionBlock| block.names.iter().any(|other| other == name);
    let rank = sections.blocks.iter().position(named)?;
    let body = sections.blocks[rank].body.clone();
    let written = &text[body.clone()];
    let start = body.start + written.len() - written.trim_start().len();
    Some((rank + 1, start..start + written.trim().len()))
}

/// Transposition du premier appel `$name` de la phrase `name` dans le texte
/// `text` d'un motif (`$theme+12` : 12) ; `None` s'il ne l'appelle pas.
pub fn phrase_call(text: &str, name: &str) -> Option<i32> {
    let call = format!("${name}");
    text.match_indices(&call).find_map(|(at, _)| {
        let after = &text[at + call.len()..];
        if after.starts_with(crate::form::is_name_char) {
            return None;
        }
        let digits = after.get(1..).unwrap_or("");
        let length = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        let amount = digits[..length].parse::<i32>().ok();
        Some(match (after.chars().next(), amount) {
            (Some('+'), Some(amount)) => amount,
            (Some('-'), Some(amount)) => -amount,
            _ => 0,
        })
    })
}

/// Noms des phrases écrites dans le texte d'un module « Phrases », dans
/// l'ordre.
pub fn phrase_names(text: &str) -> Vec<String> {
    let blocks = phrase_blocks(text).into_iter();
    blocks.map(|(name, _)| name).collect()
}

/// Vérifie le texte d'un module « Phrases » : tout y appartient à une
/// phrase, aucun nom n'y revient, et chaque phrase se lit comme un motif, de
/// notes ou de percussions. Les appels à d'autres phrases ne sont pas
/// suivis : elles peuvent être écrites ailleurs, ou plus tard.
pub fn read_phrases(text: &str) -> Result<(), ProgramError> {
    let sections = pattern_sections(text);
    let shifted = |error: ProgramError, by: usize| ProgramError {
        span: error.span.start + by..error.span.end + by,
        message: error.message,
    };
    // Avant la première phrase : des commentaires, rien d'autre.
    let common = &text[sections.common.clone()];
    let stray = common
        .lines()
        .scan(0, |offset, line| {
            let at = *offset;
            *offset += line.len() + 1;
            Some((at, line))
        })
        .find(|(_, line)| !line.trim().is_empty() && !line.trim_start().starts_with("//"));
    if let Some((at, line)) = stray {
        let indent = line.len() - line.trim_start().len();
        return Err(ProgramError {
            span: at + indent..at + line.trim_end().len(),
            message: "une phrase commence par son nom : « theme: »".to_owned(),
        });
    }
    let mut seen: Vec<&String> = Vec::new();
    for block in &sections.blocks {
        if let Some(name) = block.names.iter().find(|name| seen.contains(name)) {
            return Err(ProgramError {
                span: block.header.clone(),
                message: format!("la phrase « {name} » est écrite deux fois"),
            });
        }
        seen.extend(&block.names);
        let body = &text[block.body.clone()];
        let notes = check_phrase(body, false);
        if let Err(error) = notes
            && let Err(drums) = check_phrase(body, true)
        {
            // L'erreur de la lecture qui est allée le plus loin.
            let further = if drums.span.start > error.span.start {
                drums
            } else {
                error
            };
            return Err(shifted(further, block.body.start));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_are_read_by_name_from_every_module() {
        let first = "// thèmes\ntheme:\n  c4 e4 g4\nbasse, grave: c2 ~";
        let second = "theme: a4\nrythme: bd sd";
        let phrases = Phrases::from_texts([first, second]);
        let names: Vec<&str> = phrases.names().collect();
        assert_eq!(names, ["basse", "grave", "rythme", "theme"]);
        // La première phrase d'un nom reste.
        assert_eq!(phrases.get("theme").unwrap().trim(), "c4 e4 g4");
        assert_eq!(phrases.get("grave"), phrases.get("basse"));
        assert_eq!(phrases.get("absente"), None);
        assert_eq!(phrase_names(first), ["theme", "basse", "grave"]);
        assert!(Phrases::from_texts([""]).is_empty());
    }

    #[test]
    fn a_phrase_is_unfolded_alone_with_the_phrases_it_calls() {
        let phrases =
            Phrases::from_texts(["theme: <[c4 e4] [g4 c5]>\nrythme: bd sd\nboucle: $boucle"]);
        // Deux mesures de notes, la phrase appelée une octave plus haut.
        let (pattern, drums) = phrases.unfold("$theme+12", 4.0, Key::default()).unwrap();
        assert!(!drums);
        assert_eq!(pattern.cycles, 2);
        let notes: Vec<(f64, u8)> = pattern.notes.iter().map(|n| (n.start, n.note)).collect();
        assert_eq!(notes, [(0.0, 72), (2.0, 76), (4.0, 79), (6.0, 84)]);
        // Des percussions, écrites ou appelées, en mesures de trois temps.
        let (pattern, drums) = phrases.unfold("$rythme hh", 3.0, Key::default()).unwrap();
        assert!(drums);
        assert_eq!(pattern.length(), 3.0);
        assert_eq!(pattern.notes.len(), 3);
        // Ce qui manque ou tourne en rond est dit.
        let error = phrases
            .unfold("c4 $absente", 4.0, Key::default())
            .unwrap_err();
        assert_eq!(error.message, "phrase « absente » inconnue");
        assert_eq!(error.span, 3..11);
        let error = phrases.unfold("$boucle", 4.0, Key::default()).unwrap_err();
        assert!(
            error.message.contains("s'appelle elle-même"),
            "{}",
            error.message
        );
    }

    #[test]
    fn the_text_of_a_phrases_module_is_checked() {
        assert!(read_phrases("").is_ok());
        assert!(read_phrases("// rien encore\n").is_ok());
        assert!(
            read_phrases("theme: c4 [e4 g4]\nrythme: bd sd:2\nappel: $theme+12 $autre").is_ok()
        );
        // Du texte hors de toute phrase.
        let error = read_phrases("// thèmes\n  c4 e4\ntheme: c4").unwrap_err();
        assert_eq!(error.span, 13..18);
        assert!(error.message.contains("commence par son nom"));
        // Un nom écrit deux fois.
        let error = read_phrases("a: c4\nb, a: e4").unwrap_err();
        assert_eq!(error.span, 6..11);
        assert_eq!(error.message, "la phrase « a » est écrite deux fois");
        // Une phrase illisible : l'erreur est à sa place dans le texte.
        let text = "a: c4\nb: c4 h4";
        let error = read_phrases(text).unwrap_err();
        assert_eq!(&text[error.span.clone()], "h4");
    }

    #[test]
    fn a_phrase_is_found_in_its_module_and_in_the_motifs_that_call_it() {
        let text = "// deux phrases\ntheme:\n  c4 e4 \nbasse, fond: c2";
        assert_eq!(phrase_place(text, "theme"), Some((1, 25..30)));
        assert_eq!(&text[25..30], "c4 e4");
        assert_eq!(phrase_place(text, "fond"), Some((2, 45..47)));
        assert_eq!(phrase_place(text, "absente"), None);
        // L'appel d'un motif, et sa transposition.
        assert_eq!(phrase_call("c3 $theme+12 $theme", "theme"), Some(12));
        assert_eq!(phrase_call("[$basse-5 c3]", "basse"), Some(-5));
        assert_eq!(phrase_call("$theme*2", "theme"), Some(0));
        assert_eq!(phrase_call("$themes", "theme"), None);
        assert_eq!(phrase_call("$themes $theme", "theme"), Some(0));
        // Une phrase réécrite, avant d'être appliquée.
        let phrases = Phrases::from_texts([text]);
        let changed = phrases.replaced("theme", " d4 e4\n");
        assert_eq!(changed.get("theme"), Some("d4 e4"));
        assert_eq!(changed.get("basse"), Some("c2"));
    }
}
