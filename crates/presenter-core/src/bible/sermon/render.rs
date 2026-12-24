//! What an item's text puts on the wall (#851 spec §7.3, #1111): its blocks,
//! parted by empty lines, each with its verses and its own label.
//!
//! The label stays truthful without marks: the words of the text are matched
//! with the verse's own. An edge whose words are gone is a cut (`16a`, `16b`);
//! words written in their place are no cut, the verse is reworded.

use super::label::{label_marks, verse_suffix, EdgeCuts, VerseMark};
use super::SourceVerse;
use crate::bible::running_text::{blocks, passage_text};

/// One verse as it goes on the wall. The slide line stays
/// `"{verse}. {text}"`: the integer verse prefixes it, the label carries the
/// letter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedVerse {
    pub verse: u16,
    pub text: String,
}

/// The verses that share slides: the next block starts a slide of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedBlock {
    pub verses: Vec<RenderedVerse>,
    pub suffix: String,
}

/// An item's text as shown. No `blocks` = no slides (an empty text); `suffix`
/// then names the whole source range, so the editor can still label it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedItem {
    pub blocks: Vec<RenderedBlock>,
    pub suffix: String,
}

impl RenderedItem {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// `"1. text 2. text"`: the slides' verse format — the verses continue in
    /// one text separated by ONE space, never a newline (#1039 ROZHODNUTÉ).
    pub fn numbered_text(&self) -> String {
        self.blocks
            .iter()
            .flat_map(|block| &block.verses)
            .map(|verse| format!("{}. {}", verse.verse, verse.text))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The Bible's own text of an item, as the preacher starts editing it.
#[must_use]
pub fn source_text(source: &[SourceVerse]) -> String {
    let lines: Vec<(u16, String)> = source
        .iter()
        .map(|verse| (verse.verse, verse.text.clone()))
        .collect();
    passage_text(source_range(source), &lines)
}

/// The item as `edited` (`None` = the Bible's own text) puts it on the wall.
#[must_use]
pub fn render_item(source: &[SourceVerse], edited: Option<&str>) -> RenderedItem {
    let pieces = match edited {
        Some(text) => pieces(text, source_range(source)),
        None => vec![source
            .iter()
            .map(|verse| RenderedVerse {
                verse: verse.verse,
                text: verse.text.clone(),
            })
            .collect()],
    };
    let cuts = cuts(source, &pieces);
    let whole: Vec<VerseMark> = if pieces.is_empty() {
        source.iter().map(|v| VerseMark::plain(v.verse)).collect()
    } else {
        label_marks(&joined(&cuts))
    };
    RenderedItem {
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

/// The first and the last verse of an item: the numbers its text may name.
#[must_use]
pub fn source_range(source: &[SourceVerse]) -> (u16, u16) {
    let verse = |verse: Option<&SourceVerse>| verse.map_or(0, |verse| verse.verse);
    (verse(source.first()), verse(source.last()))
}

/// The verses of each block. A line without a number continues the verse
/// before it, also over an empty line; before any number it is the first one.
fn pieces(text: &str, verses: (u16, u16)) -> Vec<Vec<RenderedVerse>> {
    let mut current = verses.0;
    let mut shown = Vec::new();
    for block in blocks(text, verses) {
        let mut held: Vec<RenderedVerse> = Vec::new();
        for line in block {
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
        if !held.is_empty() {
            shown.push(held);
        }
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

/// For every word of `text` the word of `own` it is: as many words as can be
/// matched in order; of those matches the one that breaks into the fewest runs
/// (a kept "a uzdravil" is the verse's end, not its first "a"), then the
/// earliest one.
fn matches(text: &[String], own: &[String]) -> Vec<Option<usize>> {
    let width = own.len() + 1;
    let at = |t: usize, o: usize| t * width + o;
    // A matched word outweighs every pair of neighbours together.
    let word = text.len() + 1;
    // The best score from (t, o) on, and the same where the words before both
    // are matched to each other: a match right there continues their run.
    let mut best = vec![0usize; (text.len() + 1) * width];
    let mut run = best.clone();
    for t in (0..text.len()).rev() {
        for o in (0..own.len()).rev() {
            let skip = best[at(t + 1, o)].max(best[at(t, o + 1)]);
            let taken = (text[t] == own[o]).then(|| word + run[at(t + 1, o + 1)]);
            best[at(t, o)] = taken.map_or(skip, |taken| taken.max(skip));
            run[at(t, o)] = taken.map_or(skip, |taken| (taken + 1).max(skip));
        }
    }
    let mut matched = vec![None; text.len()];
    let (mut t, mut o, mut in_run) = (0, 0, false);
    while t < text.len() && o < own.len() {
        let skip = best[at(t + 1, o)].max(best[at(t, o + 1)]);
        let taken = word + run[at(t + 1, o + 1)] + usize::from(in_run);
        in_run = text[t] == own[o] && taken >= skip;
        if in_run {
            matched[t] = Some(o);
            t += 1;
            o += 1;
        } else if best[at(t + 1, o)] > best[at(t, o + 1)] {
            t += 1;
        } else {
            o += 1;
        }
    }
    matched
}
