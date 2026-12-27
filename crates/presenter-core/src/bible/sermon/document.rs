//! A sermon as the ONE text its preacher writes (#1150). The text is all that
//! is stored; the server makes the slides from it, the page colours it.
//!
//! - `Žalm 103:2-5 (SEB)` alone on a line starts a place, the lines under it
//!   are its text by the rules of [`crate::bible::running_text`].
//! - An empty line = the next slide, every further one = an empty slide.
//! - After an empty slide, and before the first place, a line is the
//!   preacher's OWN text, a slide with no reference, unless it starts with a
//!   verse number of the place above. [`OWN_TEXT`] alone on a line starts his
//!   own text anywhere.
//!
//! A slide changed in Presenter's slide editor changes its [`Block`], and
//! [`Document::text`] writes the blocks back.

use super::place::Place;
use super::render::{render_place, RenderedVerse};
use super::SourceVerse;
use crate::bible::running_text::{capitals, number_length, numbered, passage_text, Side};

/// The line before the preacher's own text where it would otherwise continue
/// a verse.
pub const OWN_TEXT: &str = "—";

/// What stands between two cuts of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// An empty slide.
    Empty,
    /// The preacher's own words, no reference.
    Own(String),
    /// Verses of `Document::places[place]`; no text = no slide. `verse` is
    /// the one it starts with, also where the text does not say it.
    Verses {
        place: usize,
        verse: u16,
        text: String,
    },
}

/// The text read: its places in the order of their lines, its blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub places: Vec<Place>,
    pub blocks: Vec<Block>,
}

/// What one row of the text is, for the page to colour it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Place,
    OwnText,
    /// The first `number` bytes are the verse number, with a space before it.
    Text {
        number: usize,
    },
    /// The next slide starts under this empty row.
    Cut,
    /// This empty row is an empty slide.
    EmptySlide,
    /// Nothing yet: the last rows while they are written.
    Blank,
}

/// The text's blocks as the slides show them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShownBlock {
    Empty,
    Own(String),
    Verses {
        place: usize,
        verses: Vec<RenderedVerse>,
        /// `2-3a`, the verses of this block.
        suffix: String,
    },
}

/// A block and what it shows (`None` = no words, no slide), and the verses
/// every place shows (`2-5a`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownDocument {
    pub blocks: Vec<Option<ShownBlock>>,
    pub places: Vec<String>,
}

impl Document {
    #[must_use]
    pub fn read(text: &str) -> Self {
        let mut reader = Reader::default();
        for row in text.lines() {
            reader.row(row);
        }
        reader.empty_slides();
        reader.document
    }

    /// `named` with `text` under it. An empty row of `text` is a cut, also
    /// where there are several.
    #[must_use]
    pub fn of_place(named: &Place, text: &str) -> Self {
        let rows: Vec<&str> = text.lines().map(str::trim).collect();
        let cuts: Vec<String> = rows
            .split(|row| row.is_empty())
            .filter(|rows| !rows.is_empty())
            .map(|rows| rows.join("\n"))
            .collect();
        Self::read(&format!("{}\n{}", named.line(), cuts.join("\n\n")))
    }

    /// `named` with the Bible's own text of it.
    #[must_use]
    pub fn of_passage(named: &Place, verses: &[SourceVerse]) -> Self {
        Self::of_place(named, &source_text(named.verses, verses))
    }

    /// `other` after this one.
    pub fn append(&mut self, other: Self) {
        let blocks = self.adopt(other);
        self.blocks.extend(blocks);
    }

    /// Takes the places of `other` over; its blocks, naming them.
    pub(super) fn adopt(&mut self, other: Self) -> Vec<Block> {
        let held = self.places.len();
        self.places.extend(other.places);
        let mut blocks = other.blocks;
        for block in &mut blocks {
            if let Block::Verses { place, .. } = block {
                *place += held;
            }
        }
        blocks
    }

    /// The document as text; reading it gives the same slides.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        // What a reader of `out` knows so far: which lines may be left out.
        let mut reader = Reader::default();
        let mut written: Option<usize> = None;
        let mut empty = 0;
        for block in &self.blocks {
            let own = reader.own || empty > 0;
            let text_with_number;
            let (lead, text) = match block {
                Block::Empty => {
                    empty += 1;
                    continue;
                }
                Block::Own(text) => {
                    let known = own && !reader.names_a_verse(text);
                    ((!known).then(|| OWN_TEXT.to_string()), text)
                }
                Block::Verses { place, verse, text } => {
                    let mut text = text;
                    let Some(named) = self.places.get(*place) else {
                        continue;
                    };
                    let same = written == Some(*place) && !text.trim().is_empty();
                    // Without a number it goes on with the verse above it, or
                    // under its place's line with the first one.
                    let taken_for = if same { reader.verse } else { named.verses.0 };
                    let silent = first_number(text, named.verses).is_none();
                    let several = named.verses.1 > named.verses.0;
                    if silent && several && (*verse != taken_for || (same && own)) {
                        text_with_number = format!("{verse} {}", text.trim_start());
                        text = &text_with_number;
                    }
                    let known = same && (!own || reader.names_a_verse(text));
                    written = Some(*place);
                    ((!known).then(|| named.line()), text)
                }
            };
            let blank_rows = match (out.is_empty(), empty) {
                (true, 0) => 0,
                (_, empty) => empty + 1,
            };
            let mut before = "\n".repeat(blank_rows + usize::from(!out.is_empty()));
            reader.blanks = blank_rows;
            reader.open = false;
            empty = 0;
            let rows = text.lines().filter(|row| !row.trim().is_empty());
            for row in lead.iter().map(String::as_str).chain(rows) {
                out.push_str(&before);
                out.push_str(row);
                reader.row(row);
                before = "\n".to_string();
            }
        }
        if empty > 0 {
            out.push_str(&"\n".repeat(empty + 1 + usize::from(!out.is_empty())));
        }
        out
    }

    /// The indexes of the blocks of `place`, in order.
    pub fn blocks_of(&self, place: usize) -> impl Iterator<Item = usize> + '_ {
        self.blocks
            .iter()
            .enumerate()
            .filter(
                move |(_, block)| matches!(block, Block::Verses { place: of, .. } if *of == place),
            )
            .map(|(index, _)| index)
    }

    /// The text of `place` with its cuts, the empty slides inside left out.
    #[must_use]
    pub fn place_text(&self, place: usize) -> String {
        let texts: Vec<&str> = self
            .blocks_of(place)
            .filter_map(|index| match self.blocks.get(index) {
                Some(Block::Verses { text, .. }) => Some(text.as_str()),
                _ => None,
            })
            .filter(|text| !text.trim().is_empty())
            .collect();
        texts.join("\n\n")
    }

    /// `place` becomes `named` with one uncut `text`; empty slides that stood
    /// inside it go.
    pub fn rewrite_place(&mut self, place: usize, named: Place, text: String) {
        let blocks: Vec<usize> = self.blocks_of(place).collect();
        let (Some(first), Some(last)) = (blocks.first().copied(), blocks.last().copied()) else {
            return;
        };
        let first_verse = named.verses.0;
        if let Some(held) = self.places.get_mut(place) {
            *held = named;
        }
        let mut text = Some(text);
        let mut index = 0;
        self.blocks.retain_mut(|block| {
            let at = index;
            index += 1;
            if !(first..=last).contains(&at) {
                return true;
            }
            match block {
                Block::Own(_) => true,
                Block::Empty => false,
                Block::Verses {
                    place: of,
                    verse,
                    text: held,
                } => {
                    if *of != place {
                        return true;
                    }
                    *verse = first_verse;
                    text.take().map(|text| *held = text).is_some()
                }
            }
        });
    }

    /// One more verse of the place, beside the ones it has.
    pub fn extend_place(&mut self, place: usize, side: Side, added: (u16, &str)) {
        let blocks: Vec<usize> = self.blocks_of(place).collect();
        let (Some(named), Some(first), Some(last)) =
            (self.places.get_mut(place), blocks.first(), blocks.last())
        else {
            return;
        };
        let verses = named.verses;
        named.verses = (verses.0.min(added.0), verses.1.max(added.0));
        let line = format!("{} {}", added.0, added.1.trim());
        if let Some(Block::Verses { verse, text, .. }) = self.blocks.get_mut(*first) {
            *text = numbered(text, verses);
            if side == Side::Before {
                (*verse, *text) = (added.0, joined(&line, text));
            }
        }
        if side == Side::After {
            if let Some(Block::Verses { text, .. }) = self.blocks.get_mut(*last) {
                *text = joined(text, &line);
            }
        }
    }

    /// The rows of a list to order: every place in one piece, own texts and
    /// empty slides one by one.
    #[must_use]
    pub fn pieces(&self) -> Vec<std::ops::Range<usize>> {
        let mut pieces: Vec<std::ops::Range<usize>> = Vec::new();
        for (index, block) in self.blocks.iter().enumerate() {
            let goes_on = index.checked_sub(1).is_some_and(|before| {
                matches!(
                    (self.blocks.get(before), block),
                    (Some(Block::Verses { place: above, .. }), Block::Verses { place, .. })
                        if above == place
                )
            });
            match pieces.last_mut() {
                Some(piece) if goes_on => piece.end = index + 1,
                _ => pieces.push(index..index + 1),
            }
        }
        pieces
    }

    /// The pieces in another order; `None` when `order` is not all of them.
    #[must_use]
    pub fn ordered(&self, order: &[usize]) -> Option<Self> {
        let pieces = self.pieces();
        let mut named = order.to_vec();
        named.sort_unstable();
        if named != (0..pieces.len()).collect::<Vec<_>>() {
            return None;
        }
        let blocks = order
            .iter()
            .filter_map(|piece| self.blocks.get(pieces.get(*piece)?.clone()))
            .flatten()
            .cloned()
            .collect();
        Some(Self {
            places: self.places.clone(),
            blocks,
        })
    }

    /// Without the pieces of `place`. Where only it stood between two empty
    /// slides one of them goes too.
    #[must_use]
    pub fn without_place(&self, place: usize) -> Self {
        let mut blocks: Vec<Block> = Vec::with_capacity(self.blocks.len());
        let mut gone = false;
        for block in &self.blocks {
            if matches!(block, Block::Verses { place: of, .. } if *of == place) {
                gone = true;
                continue;
            }
            let doubled = gone && *block == Block::Empty && blocks.last() == Some(&Block::Empty);
            gone = false;
            if !doubled {
                blocks.push(block.clone());
            }
        }
        Self {
            places: self.places.clone(),
            blocks,
        }
    }

    /// Every block as the wall shows it. `sources` is the Bible's text of
    /// every place: the labels of cut verses (`16a`) come from its words.
    #[must_use]
    pub fn shown(&self, sources: &[Vec<SourceVerse>]) -> ShownDocument {
        let mut blocks: Vec<Option<ShownBlock>> = self
            .blocks
            .iter()
            .map(|block| match block {
                Block::Empty => Some(ShownBlock::Empty),
                Block::Own(text) => own_text(text).map(ShownBlock::Own),
                Block::Verses { .. } => None,
            })
            .collect();
        let mut suffixes = Vec::with_capacity(self.places.len());
        for (place, named) in self.places.iter().enumerate() {
            let source = sources.get(place).map_or(&[][..], Vec::as_slice);
            let indexes: Vec<usize> = self.blocks_of(place).collect();
            let texts: Vec<(u16, &str)> = indexes
                .iter()
                .filter_map(|index| match self.blocks.get(*index) {
                    Some(Block::Verses { verse, text, .. }) => Some((*verse, text.as_str())),
                    _ => None,
                })
                .collect();
            let rendered = render_place(source, named.verses, &texts);
            for (index, block) in indexes.into_iter().zip(rendered.blocks) {
                if let Some(shown) = blocks.get_mut(index).filter(|_| !block.verses.is_empty()) {
                    *shown = Some(ShownBlock::Verses {
                        place,
                        verses: block.verses,
                        suffix: block.suffix,
                    });
                }
            }
            suffixes.push(rendered.suffix);
        }
        ShownDocument {
            blocks,
            places: suffixes,
        }
    }
}

/// What every row of the text is; the rows are `text.split('\n')`.
#[must_use]
pub fn rows(text: &str) -> Vec<Row> {
    let mut reader = Reader::default();
    let mut rows: Vec<Row> = text
        .split('\n')
        .map(|row| {
            if row.trim().is_empty() {
                reader.row(row);
                return if reader.blanks > 1 {
                    Row::EmptySlide
                } else {
                    Row::Cut
                };
            }
            reader.row(row)
        })
        .collect();
    // The row the caret waits on is no slide yet.
    if let Some(last) = rows
        .last_mut()
        .filter(|last| matches!(last, Row::Cut | Row::EmptySlide))
    {
        *last = Row::Blank;
    }
    // A cut only where something follows it.
    for index in 0..rows.len() {
        let next = rows.get(index + 1);
        if rows.get(index) == Some(&Row::Cut)
            && matches!(next, None | Some(Row::EmptySlide | Row::Blank))
        {
            rows[index] = Row::Blank;
        }
    }
    rows
}

/// One more empty slide after the block the caret (a byte index) is in: what
/// to insert, and where. The text after it stays with its verse: where nothing
/// would say whose it is, the verse number or the line of the place comes too.
#[must_use]
pub fn empty_slide_after(text: &str, caret: usize) -> (usize, String) {
    let rows: Vec<&str> = text.split('\n').collect();
    let blank = |row: usize| rows.get(row).is_some_and(|row| row.trim().is_empty());
    let named = |row: &str| row.trim() == OWN_TEXT || Place::read(row).is_some();
    let start_of = |row: usize| {
        rows.iter()
            .take(row)
            .map(|row| row.len() + 1)
            .sum::<usize>()
    };
    let caret_row = (0..rows.len())
        .rev()
        .find(|row| start_of(*row) <= caret)
        .unwrap_or(0);
    // The last row of the block; none = the empty rows the text starts with.
    let mut last = (0..=caret_row).rev().find(|row| !blank(*row));
    while let Some(next) = last.map(|row| row + 1) {
        if next >= rows.len() || blank(next) || rows.get(next).is_some_and(|row| named(row)) {
            break;
        }
        last = Some(next);
    }
    let after = last.map_or(0, |row| row + 1);
    let next = (after..rows.len()).find(|row| !blank(*row));
    // The row the caret waits on at the end is no empty row yet.
    let blanks = match next {
        Some(next) => next - after,
        None => (rows.len() - after).saturating_sub(usize::from(last.is_some())),
    };
    let more = "\n".repeat(blanks.max(1) + 1 - blanks);
    let at = last.map_or(0, |row| {
        start_of(row) + rows.get(row).map_or(0, |row| row.len())
    });
    let ended = match (last, next) {
        // Its own line end is still missing.
        (Some(_), None) if rows.len() == after => "\n",
        _ => "",
    };
    let mut reader = Reader::default();
    for row in rows.iter().take(after) {
        reader.row(row);
    }
    let follows = next.and_then(|row| Some((row, rows.get(row)?)));
    if let Some((row, words)) = follows.filter(|_| !reader.own && blanks < 2) {
        if !named(words) && !reader.names_a_verse(words) {
            if let Some(place) = reader.above() {
                let whose = match place.verses {
                    (first, last) if last > first => format!("{} ", reader.verse),
                    _ => format!("{}\n", place.line()),
                };
                return (start_of(row), format!("{more}{whose}"));
            }
        }
    }
    (at, format!("{ended}{more}"))
}

/// The preacher's own words as they are shown; `None` = none.
fn own_text(text: &str) -> Option<String> {
    let rows: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|row| !row.is_empty())
        .map(capitals)
        .collect();
    (!rows.is_empty()).then(|| rows.join("\n"))
}

/// The verse number the text starts with.
pub(super) fn first_number(text: &str, verses: (u16, u16)) -> Option<u16> {
    let row = text.trim_start().lines().next()?;
    row.get(..number_length(row, verses))?.parse().ok()
}

fn joined(above: &str, below: &str) -> String {
    match (above.trim(), below.trim()) {
        ("", only) | (only, "") => only.to_string(),
        (above, below) => format!("{above}\n{below}"),
    }
}

/// The Bible's own text of a place, as its blocks hold it.
#[must_use]
pub fn source_text(verses: (u16, u16), source: &[SourceVerse]) -> String {
    let lines: Vec<(u16, String)> = source
        .iter()
        .map(|verse| (verse.verse, verse.text.clone()))
        .collect();
    passage_text(verses, &lines)
}

/// Reads the text row by row.
struct Reader {
    document: Document,
    /// Empty rows since the last block.
    blanks: usize,
    /// The next row goes on with the block above it.
    open: bool,
    /// What starts now is the preacher's own text.
    own: bool,
    /// [`OWN_TEXT`] was the row above: numbers mean nothing.
    marked: bool,
    /// The verse a row without a number goes on with.
    verse: u16,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            document: Document::default(),
            blanks: 0,
            open: false,
            own: true,
            marked: false,
            verse: 0,
        }
    }
}

impl Reader {
    /// The place whose verses may go on.
    fn above(&self) -> Option<&Place> {
        self.document.places.last()
    }

    /// The first row of `text` starts with a verse number of the place above.
    fn names_a_verse(&self, text: &str) -> bool {
        self.above()
            .is_some_and(|place| first_number(text, place.verses).is_some())
    }

    fn empty_slides(&mut self) {
        for _ in 1..self.blanks {
            self.document.blocks.push(Block::Empty);
            self.own = true;
        }
        self.blanks = 0;
    }

    fn row(&mut self, row: &str) -> Row {
        if row.trim().is_empty() {
            self.blanks += 1;
            self.open = false;
            return Row::Blank;
        }
        self.empty_slides();
        if row.trim() == OWN_TEXT {
            (self.open, self.own, self.marked) = (false, true, true);
            return Row::OwnText;
        }
        if let Some(place) = Place::read(row) {
            self.verse = place.verses.0;
            self.document.blocks.push(Block::Verses {
                place: self.document.places.len(),
                verse: self.verse,
                text: String::new(),
            });
            self.document.places.push(place);
            (self.open, self.own, self.marked) = (true, false, false);
            return Row::Place;
        }
        if !self.open {
            self.start(row);
        }
        let own = matches!(self.document.blocks.last(), Some(Block::Own(_)));
        let verses = self.above().map(|place| place.verses).filter(|_| !own);
        let before = row.len() - row.trim_start().len();
        let row = row.trim();
        let number = match verses.map_or(0, |verses| number_length(row, verses)) {
            0 => 0,
            number => before + number,
        };
        if let Some(verse) = verses.and_then(|verses| first_number(row, verses)) {
            self.verse = verse;
        }
        let held = match self.document.blocks.last_mut() {
            Some(Block::Verses { verse, text, .. }) => {
                if text.is_empty() {
                    *verse = self.verse;
                }
                Some(text)
            }
            Some(Block::Own(text)) => Some(text),
            _ => None,
        };
        if let Some(text) = held {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(row);
        }
        (self.open, self.marked) = (true, false);
        Row::Text { number }
    }

    /// A new block for `row`.
    fn start(&mut self, row: &str) {
        self.own = self.marked || (self.own && !self.names_a_verse(row));
        if self.own {
            self.document.blocks.push(Block::Own(String::new()));
            return;
        }
        // The line of the place alone, its text under an empty row.
        let waits = matches!(
            self.document.blocks.last(),
            Some(Block::Verses { text, .. }) if text.is_empty()
        );
        if !waits {
            self.document.blocks.push(Block::Verses {
                place: self.document.places.len().saturating_sub(1),
                verse: self.verse,
                text: String::new(),
            });
        }
    }
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
