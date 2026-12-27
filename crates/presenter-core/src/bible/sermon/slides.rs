//! A sermon changed slide by slide, as Presenter's slide editor does it
//! (#1150). A slide is a block of the sermon's text or, where a block was too
//! long for one slide, a part of it. The change is made in the text, which
//! stays all there is of a sermon: marks, reworded verses and the slides that
//! were not touched stay as the preacher wrote them.

use std::collections::HashMap;
use std::iter::Peekable;
use std::ops::Range;

use super::document::{first_number, Block, Document, ShownBlock, ShownDocument};
use super::place::Place;
use super::render::RenderedVerse;
use crate::bible::running_text::{number_length, pieces};
use crate::bible::verse_text::{read_verse_text, KnownVerses};

/// The main text of a verse's part that has only a translation.
pub const NO_WORDS: &str = "…";

/// The slides of a sermon with the text each is made of.
#[derive(Debug, Clone)]
pub struct SermonSlides {
    document: Document,
    parts: Vec<Part>,
}

#[derive(Debug, Clone)]
struct Part {
    /// The stored slide; None = a block that shows nothing, or a new one.
    slide: Option<usize>,
    block: Block,
    /// Which words of which block of the document it is; no words = the slide
    /// has only the translation, longer than the words above it.
    of: Option<Slice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Slice {
    block: usize,
    words: Range<usize>,
}

/// One word of a block as it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    /// The byte it starts at; of a line's first word the line's start, so its
    /// verse number belongs to it.
    at: usize,
    shown: String,
    /// The word alone with hashtags of its own.
    written: String,
    /// It starts inside a mark that began before it.
    inside: bool,
}

/// What the slides show, word by word.
struct Expected<'a> {
    verse: u16,
    word: &'a str,
    first_of_verse: bool,
}

impl SermonSlides {
    /// `slides` are the main texts of the stored slides in order. `None` = they
    /// were not made from this text (the text rules changed since).
    #[must_use]
    pub fn new(document: Document, shown: &ShownDocument, slides: &[&str]) -> Option<Self> {
        let mut parts = Vec::with_capacity(slides.len());
        let mut left = slides.iter().copied().enumerate().peekable();
        for (index, (block, shown)) in document.blocks.iter().zip(&shown.blocks).enumerate() {
            let whole = |slide: Option<usize>| Part {
                slide,
                block: block.clone(),
                of: None,
            };
            match shown {
                None => parts.push(whole(None)),
                Some(ShownBlock::Empty) => {
                    let (slide, text) = left.next()?;
                    if !text.trim().is_empty() {
                        return None;
                    }
                    parts.push(whole(Some(slide)));
                }
                Some(ShownBlock::Own(own)) => {
                    let (slide, text) = left.next()?;
                    if !own.split_whitespace().eq(text.split_whitespace()) {
                        return None;
                    }
                    parts.push(whole(Some(slide)));
                }
                Some(ShownBlock::Verses { verses, .. }) => {
                    parts.extend(verse_parts(&document, index, verses, &mut left)?);
                }
            }
        }
        left.next().is_none().then_some(Self { document, parts })
    }

    /// The place every slide belongs to.
    #[must_use]
    pub fn places(&self) -> Vec<Option<usize>> {
        self.parts
            .iter()
            .filter(|part| part.slide.is_some())
            .map(|part| match part.block {
                Block::Verses { place, .. } => Some(place),
                _ => None,
            })
            .collect()
    }

    fn position(&self, slide: usize) -> Option<usize> {
        self.parts.iter().position(|part| part.slide == Some(slide))
    }

    /// The slide's text as it was typed; empty rows part it like the sermon's
    /// own text, no text = an empty slide.
    pub fn write(&mut self, slide: usize, typed: &str) {
        let Some(at) = self.position(slide) else {
            return;
        };
        let blocks = match self.parts.get(at) {
            Some(part) => typed_blocks(&self.document.places, &part.block, typed),
            None => return,
        };
        let new = blocks.into_iter().map(Part::new);
        self.parts.splice(at..=at, new);
    }

    pub fn remove(&mut self, slide: usize) {
        self.parts.retain(|part| part.slide != Some(slide));
    }

    /// The slides in the order of `order`; those it does not name follow in
    /// the order they had.
    pub fn order(&mut self, order: &[usize]) {
        let rank: HashMap<usize, usize> = order
            .iter()
            .enumerate()
            .rev()
            .map(|(rank, slide)| (*slide, rank))
            .collect();
        // A block that shows nothing goes with the slide before it.
        let mut place = 0;
        let ranks: Vec<usize> = self
            .parts
            .iter()
            .map(|part| {
                if let Some(slide) = part.slide {
                    place = rank.get(&slide).map_or(order.len() + 1, |rank| rank + 1);
                }
                place
            })
            .collect();
        let mut parts: Vec<(usize, Part)> = ranks.into_iter().zip(self.parts.drain(..)).collect();
        parts.sort_by_key(|(rank, _)| *rank);
        self.parts = parts.into_iter().map(|(_, part)| part).collect();
    }

    /// `document`'s blocks after the slide `after`; None = at the end.
    pub fn insert(&mut self, after: Option<usize>, document: Document) {
        let at = match after {
            Some(slide) => self.position(slide).map(|at| at + 1),
            None => None,
        };
        let new = self.document.adopt(document).into_iter().map(Part::new);
        let at = at.unwrap_or(self.parts.len());
        self.parts.splice(at..at, new);
    }

    /// The sermon's text after the changes.
    #[must_use]
    pub fn text(&self) -> String {
        let mut blocks: Vec<Block> = Vec::with_capacity(self.parts.len());
        let mut last: Option<Slice> = None;
        for part in &self.parts {
            if part.of.as_ref().is_some_and(|here| here.words.is_empty()) {
                continue;
            }
            // Parts of one block side by side are one text again.
            let joined = match (&last, &part.of) {
                (Some(above), Some(here))
                    if above.block == here.block && above.words.end == here.words.start =>
                {
                    let slice = Slice {
                        block: here.block,
                        words: above.words.start..here.words.end,
                    };
                    blocks.pop();
                    Some(slice)
                }
                _ => part.of.clone(),
            };
            let block = joined
                .as_ref()
                .and_then(|slice| self.document.slice(slice))
                .unwrap_or_else(|| part.block.clone());
            blocks.push(block);
            last = joined;
        }
        Document {
            places: self.document.places.clone(),
            blocks,
        }
        .text()
    }
}

impl Part {
    fn new(block: Block) -> Self {
        Self {
            slide: None,
            block,
            of: None,
        }
    }
}

impl Document {
    /// The words `slice` as a block of their own.
    fn slice(&self, slice: &Slice) -> Option<Block> {
        let Block::Verses { place, verse, text } = self.blocks.get(slice.block)? else {
            return None;
        };
        let verses = self.places.get(*place)?.verses;
        let words = words(text, verses);
        let first = words.get(slice.words.start)?;
        let end = words.get(slice.words.end);
        let written = text.get(first.at..end.map_or(text.len(), |word| word.at))?;
        let open = if first.inside { "#" } else { "" };
        let close = if end.is_some_and(|word| word.inside) {
            "#"
        } else {
            ""
        };
        // The verse a part starts in: the last number before it.
        let verse = text
            .get(..first.at)?
            .lines()
            .rev()
            .find_map(|line| first_number(line, verses))
            .unwrap_or(*verse);
        Some(Block::Verses {
            place: *place,
            verse: first_number(written, verses).unwrap_or(verse),
            text: format!("{open}{}{close}", written.trim()),
        })
    }
}

/// The parts of the block `index` its slides show.
fn verse_parts<'a>(
    document: &Document,
    index: usize,
    verses: &[RenderedVerse],
    slides: &mut Peekable<impl Iterator<Item = (usize, &'a str)>>,
) -> Option<Vec<Part>> {
    let expected: Vec<Expected> = verses
        .iter()
        .flat_map(|verse| {
            verse
                .text
                .split_whitespace()
                .enumerate()
                .map(|(at, word)| Expected {
                    verse: verse.verse,
                    word,
                    first_of_verse: at == 0,
                })
        })
        .collect();
    let Some(Block::Verses { place, verse, text }) = document.blocks.get(index) else {
        return None;
    };
    let mut parts = Vec::new();
    let mut at = 0_usize;
    loop {
        // Only a verse all of whose words were shown has such slides.
        let above = at
            .checked_sub(1)
            .and_then(|at| expected.get(at))
            .filter(|_| expected.get(at).is_none_or(|next| next.first_of_verse));
        let only_translation = |slide: &(usize, &str)| {
            above.is_some_and(|above| is_only_translation(slide.1, above.verse))
        };
        while let Some((slide, _)) = slides.next_if(only_translation) {
            parts.push(Part {
                slide: Some(slide),
                block: Block::Verses {
                    place: *place,
                    verse: above.map_or(*verse, |above| above.verse),
                    text: String::new(),
                },
                of: Some(Slice {
                    block: index,
                    words: at..at,
                }),
            });
        }
        if at == expected.len() {
            break;
        }
        let (slide, text) = slides.next()?;
        let from = at;
        let mut tokens = text.split_whitespace();
        // `16. ` or `16b. ` before the first verse.
        let verse = expected.get(at)?.verse.to_string();
        let letter = tokens.next()?.strip_prefix(&verse)?.strip_suffix('.')?;
        if !letter.chars().all(|c| c.is_ascii_lowercase()) {
            return None;
        }
        let mut number = false;
        for token in tokens {
            let next = expected.get(at)?;
            if next.first_of_verse
                && at > from
                && !number
                && token.strip_suffix('.') == Some(next.verse.to_string().as_str())
            {
                number = true;
                continue;
            }
            if token != next.word {
                return None;
            }
            number = false;
            at += 1;
        }
        if at == from {
            return None;
        }
        let slice = Slice {
            block: index,
            words: from..at,
        };
        parts.push(Part {
            slide: Some(slide),
            block: document.slice(&slice)?,
            of: Some(slice),
        });
    }
    let written = words(text, document.places.get(*place)?.verses);
    (written.len() == expected.len()
        && written
            .iter()
            .zip(&expected)
            .all(|(word, expected)| word.shown == expected.word))
    .then_some(parts)
}

/// `16b. …`, a further part of `verse` that has no more words.
fn is_only_translation(slide: &str, verse: u16) -> bool {
    let letter = slide
        .strip_prefix(&verse.to_string())
        .and_then(|rest| rest.strip_suffix(&format!(". {NO_WORDS}")));
    letter.is_some_and(|letter| {
        !matches!(letter, "" | "a") && letter.chars().all(|c| c.is_ascii_lowercase())
    })
}

/// The words of a block's text, its verse numbers left out.
fn words(text: &str, verses: (u16, u16)) -> Vec<Word> {
    let mut words = Vec::new();
    let mut line_at = 0;
    for line in text.split('\n') {
        let number = number_length(line, verses);
        let first = words.len();
        // The word being read, and the hashtag state it was left in.
        let mut open = false;
        for piece in pieces(line) {
            if piece.at + piece.text.len() <= number {
                continue;
            }
            for (offset, c) in piece.text.char_indices() {
                let at = piece.at + offset;
                if at < number {
                    continue;
                }
                if c.is_whitespace() {
                    open = false;
                    continue;
                }
                if !open {
                    let before = piece.text.get(..offset).unwrap_or_default();
                    let starts_mark = piece.marked && before.trim().is_empty();
                    // Of a mark's first word its hashtag.
                    let from = if starts_mark { piece.at - 1 } else { at };
                    words.push(Word {
                        at: line_at + from,
                        shown: String::new(),
                        written: String::new(),
                        inside: piece.marked && !starts_mark,
                    });
                    open = true;
                }
                if let Some(word) = words.last_mut() {
                    word.push(c, piece.marked);
                }
            }
        }
        if let Some(word) = words.get_mut(first) {
            word.at = line_at;
        }
        line_at += line.len() + 1;
    }
    words
}

impl Word {
    fn push(&mut self, c: char, marked: bool) {
        if !marked {
            self.shown.push(c);
            self.written.push(c);
            return;
        }
        self.shown.extend(c.to_uppercase());
        // `#a#` + `b` = `#ab#`.
        if self.written.len() > 1 && self.written.ends_with('#') {
            self.written.pop();
        } else {
            self.written.push('#');
        }
        self.written.push(c);
        self.written.push('#');
    }
}

/// What the preacher typed on a slide instead of `held`.
fn typed_blocks(places: &[Place], held: &Block, typed: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut rows: Vec<&str> = Vec::new();
    let mut blanks = 0;
    let mut verse = match held {
        Block::Verses { verse, .. } => *verse,
        _ => 0,
    };
    for row in typed.trim().lines().chain([""]) {
        if !row.trim().is_empty() {
            for _ in 1..blanks {
                blocks.push(Block::Empty);
            }
            blanks = 0;
            rows.push(row);
            continue;
        }
        if !rows.is_empty() {
            blocks.extend(typed_block(places, held, &mut verse, &rows));
            rows.clear();
        }
        blanks += 1;
    }
    if blocks.is_empty() {
        blocks.push(Block::Empty);
    }
    blocks
}

/// One block of `rows` in the place of `held`; `None` = verse numbers without
/// words. A row without a number goes on with `verse`: a verse whose number was
/// deleted is still that verse.
fn typed_block(places: &[Place], held: &Block, verse: &mut u16, rows: &[&str]) -> Option<Block> {
    let own = |marks: &HashMap<String, String>| {
        let rows: Vec<String> = rows.iter().map(|row| marked_again(row, marks)).collect();
        Some(Block::Own(rows.join("\n")))
    };
    let (place, text) = match held {
        Block::Empty => return own(&HashMap::new()),
        Block::Own(text) => return own(&marks(text, (0, 0))),
        Block::Verses { place, text, .. } => (*place, text),
    };
    let Some(named) = places.get(place) else {
        return own(&HashMap::new());
    };
    let verses = named.verses;
    let marks = marks(text, verses);
    let known: Vec<u32> = verse_numbers(held, verses)
        .into_iter()
        .map(u32::from)
        .collect();
    let start = *verse;
    let mut lines = Vec::new();
    for row in rows {
        let row = without_empty_verses(row, &known);
        // Also a number at the end, whose words were deleted, is a number.
        let read = read_verse_text(&format!("{row} "), KnownVerses::MaySkip(&known));
        let read = read.filter(|read| {
            read.iter().all(|part| {
                u16::try_from(part.number)
                    .is_ok_and(|number| (verses.0..=verses.1).contains(&number))
            })
        });
        let Some(read) = read else {
            lines.push(marked_again(&row, &marks));
            continue;
        };
        for part in read.iter().filter(|part| !part.text.trim().is_empty()) {
            *verse = u16::try_from(part.number).unwrap_or(*verse);
            let text = marked_again(&part.text, &marks);
            lines.push(match verses.1 > verses.0 {
                true => format!("{verse} {text}"),
                false => text,
            });
        }
    }
    let text = lines.join("\n");
    (!text.is_empty()).then(|| Block::Verses {
        place,
        verse: first_number(&text, verses).unwrap_or(start),
        text,
    })
}

/// `row` without the numbers whose words were deleted: `4. 5. päť` is verse 5.
/// A number that is no further verse is a word (`2. 3. 1980`).
fn without_empty_verses(row: &str, known: &[u32]) -> String {
    let number = |word: &str| {
        let number = word.strip_suffix('.')?.parse().ok()?;
        known.contains(&number).then_some(number)
    };
    let mut kept: Vec<&str> = Vec::new();
    // The last verse, and whether its number is the last word so far.
    let mut verse: Option<u32> = None;
    let mut is_bare = false;
    for word in row.split_whitespace() {
        let next = number(word).filter(|next| verse.is_none_or(|verse| *next > verse));
        if next.is_some() && is_bare {
            kept.pop();
        }
        is_bare = next.is_some();
        verse = next.or(verse);
        kept.push(word);
    }
    kept.join(" ")
}

/// The verses a block names, first the one it starts with.
fn verse_numbers(block: &Block, verses: (u16, u16)) -> Vec<u16> {
    let Block::Verses { verse, text, .. } = block else {
        return Vec::new();
    };
    let mut numbers = vec![*verse];
    for line in text.lines() {
        if let Some(number) = first_number(line, verses) {
            if numbers.last() != Some(&number) {
                numbers.push(number);
            }
        }
    }
    numbers
}

/// Every word with a mark in it: how it is shown and how it is written.
fn marks(text: &str, verses: (u16, u16)) -> HashMap<String, String> {
    words(text, verses)
        .into_iter()
        .filter(|word| word.written != word.shown)
        .map(|word| (word.shown, word.written))
        .collect()
}

/// `row` with the hashtags of the words that kept their capitals.
fn marked_again(row: &str, marks: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(row.len());
    let mut open = false;
    for word in row.split_whitespace() {
        let written = marks.get(word);
        let word = written.map_or(word, String::as_str);
        let starts = written.is_some() && word.starts_with('#');
        // Two marked words side by side are one mark.
        let word = if open && starts {
            out.pop();
            out.push(' ');
            &word[1..]
        } else {
            if !out.is_empty() {
                out.push(' ');
            }
            word
        };
        out.push_str(word);
        open = written.is_some() && word.ends_with('#');
    }
    out
}

#[cfg(test)]
#[path = "slides_tests.rs"]
mod tests;
