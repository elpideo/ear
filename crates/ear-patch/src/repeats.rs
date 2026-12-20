//! Passages répétés d'un morceau écrit mesure par mesure : ceux qui
//! reviennent deviennent des phrases, écrites une fois et appelées là où
//! ils étaient (voir [`crate::phrases`]).
//!
//! Chaque voix est une suite de mesures, comparées par leur texte : deux
//! passages sont les mêmes quand leurs mesures s'écrivent pareil. À chaque
//! tour, le passage qui économise le plus de texte devient une phrase ; les
//! phrases déjà faites comptent ensuite comme des mesures, si bien qu'une
//! phrase peut en appeler d'autres.

use std::cmp::Reverse;
use std::collections::HashMap;

/// Plus long passage cherché, en mesures ou en phrases déjà faites.
const LONGEST: usize = 32;
/// Nombre de phrases au plus : au-delà, le module « Phrases » ne se lit plus.
const MOST: usize = 48;
/// Ce que coûte un appel (`$nom`) et l'en-tête d'une phrase, en caractères.
const CALL: usize = 8;
const HEADER: usize = 12;
/// Économie en deçà de laquelle un passage reste écrit en toutes notes.
const LEAST_SAVING: usize = 60;
/// Une phrase qui en appelle une autre, qui en appelle une autre… : pas
/// plus profond.
const DEEPEST: u8 = 3;

/// Ce qu'une voix ou une phrase joue pendant une ou plusieurs mesures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    /// Une mesure, en texte de Motif.
    Bar(String),
    /// La phrase de ce rang.
    Call(usize),
}

/// Morceau où les passages répétés sont devenus des phrases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folded {
    /// Les voix données, dans leur ordre.
    pub voices: Vec<Vec<Piece>>,
    pub phrases: Vec<Vec<Piece>>,
}

/// Mesure ou appel, dans les suites où l'on cherche.
#[derive(Clone)]
struct Token {
    /// Texte de la mesure ; `None` : l'appel d'une phrase.
    text: Option<String>,
    cost: usize,
    /// Profondeur des appels : 0 pour une mesure.
    depth: u8,
}

/// Passage retenu : où le lire, sa longueur, ce qu'il économise.
struct Found {
    sequence: usize,
    at: usize,
    length: usize,
    saving: usize,
}

/// Coût d'un passage une fois écrit : des mesures pareilles qui se suivent
/// s'écrivent une fois.
fn cost(passage: &[u32], tokens: &[Token]) -> usize {
    let mut total = 0;
    let mut last = None;
    for &token in passage {
        if last != Some(token) {
            total += tokens[token as usize].cost;
        }
        last = Some(token);
    }
    total
}

/// Débuts de `passage` dans `sequence`, sans chevauchement, de gauche à
/// droite.
fn occurrences(sequence: &[u32], passage: &[u32]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + passage.len() <= sequence.len() {
        if sequence[at..at + passage.len()] == *passage {
            found.push(at);
            at += passage.len();
        } else {
            at += 1;
        }
    }
    found
}

/// Le passage répété qui économise le plus de texte, s'il en vaut la peine.
fn best(pool: &[Vec<u32>], tokens: &[Token], rest: Option<u32>) -> Option<Found> {
    let mut best: Option<Found> = None;
    // Passages de la longueur en cours : leur numéro, et où ils commencent.
    let mut current: Vec<(u32, usize, usize)> = Vec::new();
    for (sequence, list) in pool.iter().enumerate() {
        current.extend(list.iter().enumerate().map(|(at, &id)| (id, sequence, at)));
    }
    for length in 1..=LONGEST {
        let mut groups: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
        for &(id, sequence, at) in &current {
            groups.entry(id).or_default().push((sequence, at));
        }
        groups.retain(|_, places| places.len() > 1);
        if groups.is_empty() {
            break;
        }
        for places in groups.values() {
            let (sequence, at) = places[0];
            let passage = &pool[sequence][at..at + length];
            let (first, last) = (passage[0], passage[length - 1]);
            // Un silence au bord reste dehors, où il se joint aux autres.
            if Some(first) == rest || Some(last) == rest {
                continue;
            }
            let uniform = passage.iter().all(|&token| token == first);
            let single = &tokens[first as usize];
            // La même mesure d'affilée s'écrit déjà une fois (`!4`), et une
            // phrase seule n'en fait pas une autre.
            if uniform && (length > 1 || single.text.is_none()) {
                continue;
            }
            if passage.iter().any(|&t| tokens[t as usize].depth >= DEEPEST) {
                continue;
            }
            // Les places sont rangées par suite, puis par début.
            let (mut times, mut runs) = (0, 0);
            let mut end: Option<(usize, usize)> = None;
            for &(sequence, at) in places {
                match end {
                    Some((before, until)) if before == sequence && at < until => continue,
                    Some(adjacent) if adjacent == (sequence, at) => {}
                    _ => runs += 1,
                }
                times += 1;
                end = Some((sequence, at + length));
            }
            // Une mesure seule répétée d'affilée ne compte qu'une fois.
            let repeats = if length == 1 { runs } else { times };
            if repeats < 2 {
                continue;
            }
            let written = (repeats - 1) * cost(passage, tokens);
            let saving = written.saturating_sub(runs * CALL + HEADER);
            // À économie égale, le plus long ; puis le premier du morceau,
            // pour que le même fichier donne toujours les mêmes phrases.
            let rank = (saving, length, Reverse((sequence, at)));
            let better = best.as_ref().is_none_or(|best| {
                rank > (best.saving, best.length, Reverse((best.sequence, best.at)))
            });
            if saving >= LEAST_SAVING && better {
                best = Some(Found {
                    sequence,
                    at,
                    length,
                    saving,
                });
            }
        }
        // Les passages plus longs d'une mesure : seuls ceux qui se répètent
        // déjà peuvent encore se répéter.
        let mut longer: HashMap<(u32, u32), u32> = HashMap::new();
        let mut next = Vec::new();
        for &(id, sequence, at) in &current {
            let Some(&token) = pool[sequence].get(at + length) else {
                continue;
            };
            if !groups.contains_key(&id) {
                continue;
            }
            let count = longer.len() as u32;
            let id = *longer.entry((id, token)).or_insert(count);
            next.push((id, sequence, at));
        }
        current = next;
    }
    best
}

/// Remplace dans `voices` les passages répétés par des appels de phrases.
/// Chaque voix est la suite de ses mesures, en texte de Motif ; `"~"` est
/// une mesure de silence.
pub(crate) fn fold(voices: &[Vec<String>]) -> Folded {
    let mut tokens: Vec<Token> = Vec::new();
    let mut known: HashMap<&str, u32> = HashMap::new();
    let mut pool: Vec<Vec<u32>> = voices
        .iter()
        .map(|voice| {
            voice
                .iter()
                .map(|bar| {
                    *known.entry(bar.as_str()).or_insert_with(|| {
                        tokens.push(Token {
                            text: Some(bar.clone()),
                            cost: bar.len() + 1,
                            depth: 0,
                        });
                        tokens.len() as u32 - 1
                    })
                })
                .collect()
        })
        .collect();
    let rest = known.get("~").copied();
    // Phrases : le jeton de leur appel ; leur texte est à la suite des voix
    // dans `pool`.
    let mut calls: Vec<u32> = Vec::new();
    while calls.len() < MOST {
        let Some(found) = best(&pool, &tokens, rest) else {
            break;
        };
        let passage = pool[found.sequence][found.at..found.at + found.length].to_vec();
        let depth = passage.iter().map(|&t| tokens[t as usize].depth).max();
        let call = tokens.len() as u32;
        tokens.push(Token {
            text: None,
            cost: CALL,
            depth: depth.unwrap_or(0) + 1,
        });
        for sequence in &mut pool {
            let places = occurrences(sequence, &passage);
            for &at in places.iter().rev() {
                sequence.splice(at..at + passage.len(), [call]);
            }
        }
        calls.push(call);
        pool.push(passage);
    }

    // Une phrase que d'autres ont absorbée n'est plus appelée qu'une fois :
    // elle retourne là où elle l'est.
    let mut alive = vec![true; calls.len()];
    loop {
        let uses = |call: u32| {
            let live = pool.iter().enumerate();
            let live = live.filter(|(index, _)| {
                index
                    .checked_sub(voices.len())
                    .is_none_or(|rank| alive[rank])
            });
            live.flat_map(|(_, sequence)| sequence)
                .filter(|&&token| token == call)
                .count()
        };
        let lone = (0..calls.len()).find(|&rank| alive[rank] && uses(calls[rank]) < 2);
        let Some(rank) = lone else {
            break;
        };
        alive[rank] = false;
        let body = pool[voices.len() + rank].clone();
        for sequence in &mut pool {
            while let Some(at) = sequence.iter().position(|&token| token == calls[rank]) {
                sequence.splice(at..=at, body.iter().copied());
            }
        }
    }

    let ranks: HashMap<u32, usize> = (0..calls.len())
        .filter(|&rank| alive[rank])
        .enumerate()
        .map(|(new, rank)| (calls[rank], new))
        .collect();
    let pieces = |sequence: &Vec<u32>| -> Vec<Piece> {
        let sequence = sequence.iter();
        sequence
            .map(|token| match &tokens[*token as usize].text {
                Some(text) => Piece::Bar(text.clone()),
                None => Piece::Call(ranks[token]),
            })
            .collect()
    };
    Folded {
        voices: pool[..voices.len()].iter().map(pieces).collect(),
        phrases: (0..calls.len())
            .filter(|&rank| alive[rank])
            .map(|rank| pieces(&pool[voices.len() + rank]))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(bars: &str) -> Vec<String> {
        // Une lettre par mesure, allongée pour valoir d'être une phrase.
        let bars = bars.split_whitespace();
        bars.map(|bar| match bar {
            "~" => "~".to_owned(),
            bar => format!("[{bar}3 {bar}4 {bar}3:v0.5 {bar}4:v0.5 {bar}5 {bar}2]"),
        })
        .collect()
    }

    /// Une voix ou une phrase, en lettres : `$1` appelle la phrase de rang 1.
    fn letters(pieces: &[Piece]) -> String {
        let pieces = pieces.iter();
        let words: Vec<String> = pieces
            .map(|piece| match piece {
                Piece::Bar(text) if text == "~" => "~".to_owned(),
                Piece::Bar(text) => text[1..2].to_owned(),
                Piece::Call(rank) => format!("${rank}"),
            })
            .collect();
        words.join(" ")
    }

    /// Les voix une fois les phrases remises à leur place.
    fn unfolded(folded: &Folded) -> Vec<String> {
        fn spread(pieces: &[Piece], folded: &Folded, out: &mut Vec<Piece>) {
            for piece in pieces {
                match piece {
                    Piece::Call(rank) => spread(&folded.phrases[*rank], folded, out),
                    bar => out.push(bar.clone()),
                }
            }
        }
        let voices = folded.voices.iter();
        voices
            .map(|voice| {
                let mut out = Vec::new();
                spread(voice, folded, &mut out);
                letters(&out)
            })
            .collect()
    }

    #[test]
    fn a_passage_that_comes_back_becomes_a_phrase() {
        let voices = [voice("a b c d e f a b c d g a b c d")];
        let folded = fold(&voices);
        assert_eq!(letters(&folded.voices[0]), "$0 e f $0 g $0");
        assert_eq!(letters(&folded.phrases[0]), "a b c d");
        assert_eq!(unfolded(&folded), ["a b c d e f a b c d g a b c d"]);
    }

    #[test]
    fn voices_share_their_phrases_and_phrases_call_each_other() {
        let voices = [
            voice("a b c d e f g h ~ ~ a b c d e f g h"),
            voice("~ ~ a b c d ~ ~ a b c d i"),
        ];
        let folded = fold(&voices);
        assert_eq!(letters(&folded.voices[0]), "$1 ~ ~ $1");
        assert_eq!(letters(&folded.voices[1]), "~ ~ $0 ~ ~ $0 i");
        assert_eq!(letters(&folded.phrases[0]), "a b c d");
        assert_eq!(letters(&folded.phrases[1]), "$0 e f g h");
        assert_eq!(unfolded(&folded)[0], "a b c d e f g h ~ ~ a b c d e f g h");
    }

    #[test]
    fn what_is_already_short_is_left_as_it_is() {
        // La même mesure d'affilée s'écrit déjà une fois.
        let folded = fold(&[voice("a a a a a a a a b a a a a a a a a")]);
        assert!(folded.phrases.is_empty(), "{:?}", folded.phrases);
        // Rien ne revient, ou trop peu pour valoir une phrase.
        let folded = fold(&[voice("a b c d e f"), vec!["c3".to_owned(); 3]]);
        assert!(folded.phrases.is_empty());
        let short = ["c3", "~", "d3", "c3", "~", "e3", "c3"].map(str::to_owned);
        assert!(fold(&[short.to_vec()]).phrases.is_empty());
        // Deux mesures qui alternent : une phrase, répétée.
        let folded = fold(&[voice("a b a b a b a b c")]);
        assert_eq!(letters(&folded.voices[0]), "$0 $0 $0 $0 c");
        assert_eq!(letters(&folded.phrases[0]), "a b");
    }
}
