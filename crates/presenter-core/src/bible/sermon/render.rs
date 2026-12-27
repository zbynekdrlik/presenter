//! What the text of one place puts on the wall (#851 spec §7.3, #1111): its
//! blocks, each with its verses and its own label.
//!
//! The label stays truthful without marks: the words of the text are matched
//! with the verse's own. An edge whose words are gone is a cut (`16a`, `16b`);
//! words written in their place are no cut, the verse is reworded.

use super::label::{label_marks, verse_suffix, EdgeCuts, VerseMark};
use super::SourceVerse;
use crate::bible::running_text::blocks;
use crate::matching::matches;

/// One verse as it goes on the wall. The slide line stays
/// `"{verse}. {text}"`: the integer verse prefixes it, the label carries the
/// letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedVerse {
    pub verse: u16,
    pub text: String,
}

/// The verses that share slides; none = the block has no words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedBlock {
    pub verses: Vec<RenderedVerse>,
    pub suffix: String,
}

/// A place as shown, one block for every text of it. Without any words its
/// `suffix` names the whole passage, so it still has a label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPlace {
    pub blocks: Vec<RenderedBlock>,
    pub suffix: String,
}

/// The place `verses` (first, last) whose Bible text is `source`, as the
/// blocks `texts` put it on the wall, each with the verse it starts with.
#[must_use]
pub fn render_place(
    source: &[SourceVerse],
    verses: (u16, u16),
    texts: &[(u16, &str)],
) -> RenderedPlace {
    let pieces = pieces(texts, verses);
    let cuts = cuts(source, &pieces);
    let shown = joined(&cuts);
    let whole: Vec<VerseMark> = if shown.is_empty() {
        (verses.0..=verses.1).map(VerseMark::plain).collect()
    } else {
        label_marks(&shown)
    };
    RenderedPlace {
        blocks: pieces
            .into_iter()
            .zip(&cuts)
            .map(|(verses, cuts)| RenderedBlock {
                verses,
                suffix: verse_suffix(&label_marks(cuts)),
            })
            .collect(),
        suffix: verse_suffix(&whole),
    }
}

/// The verses of each text. A line without a number continues the verse
/// before it.
fn pieces(texts: &[(u16, &str)], verses: (u16, u16)) -> Vec<Vec<RenderedVerse>> {
    let mut shown = Vec::with_capacity(texts.len());
    for (first, text) in texts {
        let mut current = *first;
        let mut held: Vec<RenderedVerse> = Vec::new();
        for line in blocks(text, verses).into_iter().flatten() {
            current = line.number.unwrap_or(current);
            if line.text.is_empty() {
                continue;
            }
            match held.last_mut() {
                Some(last) if last.verse == current => {
                    last.text.push(' ');
                    last.text.push_str(&line.text);
                }
                _ => held.push(RenderedVerse {
                    verse: current,
                    text: line.text,
                }),
            }
        }
        shown.push(held);
    }
    shown
}

/// The cut edges of every piece. A verse parted over several blocks is matched
/// as one text, so its parts read `a` and `b`.
fn cuts(source: &[SourceVerse], pieces: &[Vec<RenderedVerse>]) -> Vec<Vec<EdgeCuts>> {
    let mut cuts: Vec<Vec<EdgeCuts>> = pieces
        .iter()
        .map(|block| {
            let whole = |piece: &RenderedVerse| EdgeCuts {
                verse: piece.verse,
                start: false,
                end: false,
            };
            block.iter().map(whole).collect()
        })
        .collect();
    for verse in source {
        let own = words(&verse.text);
        let mut places = Vec::new();
        let mut text = Vec::new();
        for (block, held) in pieces.iter().enumerate() {
            for (at, piece) in held.iter().enumerate() {
                if piece.verse == verse.verse {
                    let from = text.len();
                    text.extend(words(&piece.text));
                    places.push((block, at, from..text.len()));
                }
            }
        }
        let matched = matches(&text, &own);
        for (block, at, words) in places {
            let piece = matched.get(words).unwrap_or_default();
            if let Some(cut) = cuts.get_mut(block).and_then(|block| block.get_mut(at)) {
                // An edge word that is none of the verse's own stands for what
                // was there.
                cut.start = piece.first().is_some_and(|m| m.is_some_and(|i| i > 0));
                cut.end = piece
                    .last()
                    .is_some_and(|m| m.is_some_and(|i| i + 1 < own.len()));
            }
        }
    }
    cuts
}

/// The blocks as one run of verses: a parted verse is there once, cut only
/// where its first part starts and its last one ends.
fn joined(cuts: &[Vec<EdgeCuts>]) -> Vec<EdgeCuts> {
    let mut joined: Vec<EdgeCuts> = Vec::new();
    for cut in cuts.iter().flatten() {
        match joined.last_mut() {
            Some(last) if last.verse == cut.verse => last.end = cut.end,
            _ => joined.push(*cut),
        }
    }
    joined
}

/// The words of a text as they are compared: no case, no punctuation (a lone
/// `…` or dash is no word).
fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect()
}
