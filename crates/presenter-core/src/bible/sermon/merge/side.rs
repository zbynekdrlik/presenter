//! One of the three texts, in rows that know which row of the common text
//! they are.

use std::collections::{BTreeMap, BTreeSet};

use super::super::document::{first_number, Block, Document};
use super::super::place::Place;
use crate::bible::running_text::number_length;
use crate::matching::matches;

/// A row or a place: one of the common text, or a new one of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Id {
    Base(usize),
    Mine(usize),
    Theirs(usize),
}

impl Id {
    pub fn is_new(self) -> bool {
        !matches!(self, Self::Base(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Without the verse number; `None` = an empty slide.
    pub words: Option<String>,
    /// `None` = the preacher's own words. An empty slide between two verses of
    /// a place is in that place.
    pub place: Option<Id>,
    pub verse: u16,
    pub numbered: bool,
    /// A slide starts with it.
    pub starts: bool,
}

impl Row {
    fn empty_slide() -> Self {
        Self {
            words: None,
            place: None,
            verse: 0,
            numbered: false,
            starts: true,
        }
    }

    /// The line of a place with no words under it yet.
    pub fn is_line_alone(&self) -> bool {
        self.words.as_deref() == Some("") && !self.numbered
    }

    fn has_words(&self) -> bool {
        self.words.as_deref().is_some_and(|words| !words.is_empty())
    }

    /// Own words that have less than half of the letters of `was` in common with
    /// them are not those words any more.
    pub fn is_anew(&self, was: &Self) -> bool {
        let (Some(now), Some(then)) = (&self.words, &was.words) else {
            return false;
        };
        let shorter = now.chars().count().min(then.chars().count());
        let is_own = self.place.is_none() && was.place.is_none();
        is_own && 2 * common_ends(now, then) < shorter
    }

    /// The two are in one place, or in one block of the preacher's own words.
    pub fn goes_on(&self, above: &Self) -> bool {
        let words = self.words.is_some() && above.words.is_some();
        words && self.place == above.place && (self.place.is_some() || !self.starts)
    }
}

pub struct Side {
    pub places: BTreeMap<Id, Place>,
    /// The rows in their order.
    pub ids: Vec<Id>,
    rows: BTreeMap<Id, Row>,
    at: BTreeMap<Id, usize>,
}

/// Which row (or place) of another text is this one, each at most once.
#[derive(Default)]
struct Names {
    known: BTreeMap<Id, Id>,
    taken: BTreeSet<Id>,
}

impl Names {
    fn has(&self, new: Id) -> bool {
        self.known.contains_key(&new)
    }

    fn is_free(&self, old: Id) -> bool {
        !self.taken.contains(&old)
    }

    fn set(&mut self, new: Id, old: Id) {
        self.known.insert(new, old);
        self.taken.insert(old);
    }

    /// The first free one that is `same`, in the order of `old`.
    fn find(&mut self, new: &[Id], old: &[Id], same: impl Fn(Id, Id) -> bool) {
        for new in new.iter().copied() {
            if self.has(new) {
                continue;
            }
            let free = |old: &Id| self.is_free(*old) && same(new, *old);
            if let Some(old) = old.iter().copied().find(free) {
                self.set(new, old);
            }
        }
    }

    /// The same, but only what stands between the same two known ones, and of
    /// those the most alike first.
    fn find_between(&mut self, new: &[Id], old: &[Id], alike: impl Fn(Id, Id) -> Option<usize>) {
        let mut from = 0;
        let mut rest = new;
        while !rest.is_empty() {
            let unknown = rest.iter().take_while(|new| !self.has(**new)).count();
            let (run, after) = rest.split_at(unknown);
            let position = |names: &Self, new: &Id| {
                let known = names.known.get(new)?;
                old.iter().position(|old| old == known)
            };
            let until = after.iter().find_map(|new| position(self, new));
            self.pair(run, old.get(from..until.unwrap_or(old.len())), &alike);
            let known = after.iter().take_while(|new| self.has(**new)).count();
            let last = after[..known]
                .iter()
                .rev()
                .find_map(|new| position(self, new));
            from = last.map_or(from, |last| last + 1);
            rest = &after[known..];
        }
    }

    /// The rows of a gap, in their order, so that the pairs have the most in
    /// common; as many pairs as can be.
    fn pair(&mut self, new: &[Id], old: Option<&[Id]>, alike: &impl Fn(Id, Id) -> Option<usize>) {
        let free = old.unwrap_or_default().iter().copied();
        let old: Vec<Id> = free.filter(|old| self.is_free(*old)).collect();
        let width = old.len() + 1;
        // What the pairs from (n, o) on have in common, and what these two do.
        let mut best = vec![0_usize; (new.len() + 1) * width];
        let mut both = vec![None; new.len() * width];
        for (n, new) in new.iter().enumerate().rev() {
            for (o, old) in old.iter().enumerate().rev() {
                let skip = best[(n + 1) * width + o].max(best[n * width + o + 1]);
                let below = best[(n + 1) * width + o + 1];
                let taken = alike(*new, *old).map(|alike| alike + 1 + below);
                both[n * width + o] = taken;
                best[n * width + o] = taken.map_or(skip, |taken| taken.max(skip));
            }
        }
        let (mut n, mut o) = (0, 0);
        while n < new.len() && o < old.len() {
            let here = best[n * width + o];
            if both[n * width + o] == Some(here) {
                self.set(new[n], old[o]);
                (n, o) = (n + 1, o + 1);
            } else if best[(n + 1) * width + o] == here {
                n += 1;
            } else {
                o += 1;
            }
        }
    }
}

/// How many letters two rows have in common at both ends.
fn common_ends(a: &str, b: &str) -> usize {
    let same = |(a, b): &(char, char)| a == b;
    let head = a.chars().zip(b.chars()).take_while(same).count();
    let shorter = a.chars().count().min(b.chars().count());
    let tail = a
        .chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(same)
        .count();
    head + tail.min(shorter - head)
}

/// Another translation of a passage has other words.
type Source<'a> = (&'static str, u16, Option<&'a str>);

pub fn source(place: &Place) -> Source<'_> {
    (place.book_code, place.chapter, place.translation.as_deref())
}

impl Side {
    /// The text by itself: every row and place is a new one, named by `id`.
    pub fn new(text: &str, id: fn(usize) -> Id) -> Self {
        let document = Document::read(text);
        let mut rows = Vec::new();
        for block in &document.blocks {
            let (place, first_verse, text) = match block {
                Block::Empty => {
                    rows.push(Row::empty_slide());
                    continue;
                }
                Block::Own(text) => (None, 0, text),
                Block::Verses { place, verse, text } => (Some(*place), *verse, text),
            };
            let named = place.and_then(|place| document.places.get(place));
            let verses = named.map_or((0, 0), |place| place.verses);
            let mut verse = first_verse;
            for (index, line) in text
                .lines()
                .chain(text.is_empty().then_some(""))
                .enumerate()
            {
                let number = first_number(line, verses);
                verse = number.unwrap_or(verse);
                let words = line.get(number_length(line, verses)..).unwrap_or_default();
                rows.push(Row {
                    words: Some(words.trim().to_string()),
                    place: place.map(id),
                    verse,
                    numbered: number.is_some(),
                    starts: index == 0,
                });
            }
        }
        let mut side = Self {
            places: (0..).map(id).zip(document.places).collect(),
            ids: (0..rows.len()).map(id).collect(),
            rows: (0..).map(id).zip(rows).collect(),
            at: BTreeMap::new(),
        };
        side.index();
        for id in side.empty_slides() {
            let [above, below] = [false, true].map(|below| side.beside(id, below, |_| true).0);
            let place = |id: Option<Id>| side.rows.get(&id?)?.place;
            let inside = place(above).filter(|above| place(below) == Some(*above));
            if let Some(row) = side.rows.get_mut(&id) {
                row.place = inside;
            }
        }
        side
    }

    /// The text with the names its rows and places have in `base`.
    pub fn read(text: &str, id: fn(usize) -> Id, base: &Self) -> Self {
        let mut side = Self::new(text, id);
        let (rows, places) = side.names_in(base);
        side.rename(&rows, &places);
        side.name_empty_slides(base, false);
        side
    }

    pub fn row(&self, id: Id) -> Option<&Row> {
        self.rows.get(&id)
    }

    pub fn at(&self, id: Id) -> Option<usize> {
        self.at.get(&id).copied()
    }

    pub fn place_of(&self, id: Id) -> Option<Id> {
        self.row(id)?.place
    }

    fn index(&mut self) {
        self.at = self.ids.iter().copied().zip(0..).collect();
    }

    fn rename(&mut self, rows: &Names, places: &Names) {
        let named = |names: &Names, id: Id| names.known.get(&id).copied().unwrap_or(id);
        self.places = std::mem::take(&mut self.places)
            .into_iter()
            .map(|(id, place)| (named(places, id), place))
            .collect();
        self.rows = std::mem::take(&mut self.rows)
            .into_iter()
            .map(|(id, mut row)| {
                row.place = row.place.map(|place| named(places, place));
                (named(rows, id), row)
            })
            .collect();
        for id in &mut self.ids {
            *id = named(rows, *id);
        }
        self.index();
    }

    fn with_words(&self) -> Vec<Id> {
        let is = |id: &Id| self.row(*id).is_some_and(|row| row.words.is_some());
        self.ids.iter().copied().filter(is).collect()
    }

    fn empty_slides(&self) -> Vec<Id> {
        let is = |id: &Id| self.row(*id).is_some_and(|row| row.words.is_none());
        self.ids.iter().copied().filter(is).collect()
    }

    /// What a row says, for finding it again.
    pub fn said(&self, id: Id) -> Option<(Option<Source<'_>>, u16, &str)> {
        let row = self.row(id)?;
        let place = row.place.and_then(|place| self.places.get(&place));
        Some((place.map(source), row.verse, row.words.as_deref()?))
    }

    pub fn all_said(&self) -> impl Iterator<Item = (Option<Source<'_>>, u16, &str)> {
        self.ids.iter().filter_map(|id| self.said(*id))
    }

    fn passage(&self, id: Id) -> Option<(&'static str, u16)> {
        let place = self.places.get(&self.place_of(id)?)?;
        Some((place.book_code, place.chapter))
    }

    /// The rows of `base` found again, and by them the places: what stayed,
    /// what moved, then what was reworded.
    fn names_in(&self, base: &Self) -> (Names, Names) {
        let (new, old) = (self.with_words(), base.with_words());
        let mut rows = Names::default();
        let said = |side: &Self, ids: &[Id]| -> Vec<_> {
            let said = ids.iter().filter_map(|id| side.said(*id));
            said.map(|(place, verse, words)| {
                let place =
                    place.map(|(book, chapter, code)| (book, chapter, code.map(str::to_string)));
                (place, verse, words.to_string())
            })
            .collect()
        };
        for (new, found) in new
            .iter()
            .zip(matches(&said(self, &new), &said(base, &old)))
        {
            if let Some(old) = found.and_then(|found| old.get(found)) {
                rows.set(*new, *old);
            }
        }
        rows.find(&new, &old, |new, old| self.said(new) == base.said(old));
        let same_words = |new: Id, old: Id| match (self.row(new), base.row(old)) {
            (Some(new), Some(old)) => new.has_words() && new.words == old.words,
            _ => false,
        };
        // Its reference was corrected, or an empty slide made it own words.
        rows.find_between(&new, &old, |new, old| same_words(new, old).then_some(0));
        rows.find(&new, &old, |new, old| {
            let (passage, held) = (self.passage(new), base.passage(old));
            same_words(new, old) && (passage.is_none() || held.is_none() || passage == held)
        });
        // A reworded verse is the same verse, also in another translation; own
        // words are the same between the same rows.
        let same_verse = |new: Id, old: Id| {
            let (row, was) = (self.row(new)?, base.row(old)?);
            let same = self.passage(new) == base.passage(old)
                && row.verse == was.verse
                && row.is_line_alone() == was.is_line_alone();
            same.then_some(common_ends(row.words.as_deref()?, was.words.as_deref()?))
        };
        rows.find_between(&new, &old, same_verse);
        let places = self.places_in(base, &rows);
        // The verses of a place that moved.
        for (new_place, old_place) in &places.known {
            let of = |side: &Self, ids: &[Id], place: Id| -> Vec<Id> {
                let is = |id: &Id| side.place_of(*id) == Some(place);
                ids.iter().copied().filter(is).collect()
            };
            let (new, old) = (of(self, &new, *new_place), of(base, &old, *old_place));
            rows.find_between(&new, &old, same_verse);
        }
        (rows, places)
    }

    /// The places of `base` found again: by the rows they hold, then by their
    /// verses.
    fn places_in(&self, base: &Self, rows: &Names) -> Names {
        let mut places = Names::default();
        let (new, old): (Vec<Id>, Vec<Id>) = (
            self.places.keys().copied().collect(),
            base.places.keys().copied().collect(),
        );
        for new in &new {
            let mut held: BTreeMap<Id, usize> = BTreeMap::new();
            for (row, was) in &rows.known {
                if self.place_of(*row) == Some(*new) {
                    if let Some(place) = base.place_of(*was) {
                        *held.entry(place).or_default() += 1;
                    }
                }
            }
            let free = held.into_iter().filter(|(old, _)| places.is_free(*old));
            if let Some((old, _)) =
                free.max_by_key(|(old, count)| (*count, std::cmp::Reverse(*old)))
            {
                places.set(*new, old);
            }
        }
        for same_translation in [true, false] {
            places.find(&new, &old, |new, old| {
                match (self.places.get(&new), base.places.get(&old)) {
                    (Some(new), Some(old)) => {
                        let ((first, last), (from, until)) = (new.verses, old.verses);
                        (new.book_code, new.chapter) == (old.book_code, old.chapter)
                            && (first <= until && from <= last)
                            && (!same_translation || new.translation == old.translation)
                    }
                    _ => false,
                }
            });
        }
        places
    }

    /// The nearest row above or below an empty slide which has words and is
    /// `known`, and how many empty slides are between.
    fn beside(&self, empty: Id, below: bool, known: impl Fn(Id) -> bool) -> (Option<Id>, usize) {
        let (above, rest) = self.ids.split_at(self.at(empty).unwrap_or_default());
        let has_words = |id: Id| self.row(id).is_some_and(|row| row.words.is_some());
        let mut between = 0;
        let mut look = |id: &Id| {
            between += usize::from(!has_words(*id));
            (has_words(*id) && known(*id)).then_some(*id)
        };
        let found = if below {
            rest.iter().skip(1).find_map(&mut look)
        } else {
            above.iter().rev().find_map(&mut look)
        };
        (found, between)
    }

    /// An empty slide of `other` is the one after the same row both have, or
    /// before it. Two `added` ones are one only right after the same row.
    fn name_empty_slides(&mut self, other: &Self, added: bool) {
        let mut names = Names::default();
        let (mut new, mut old) = (self.empty_slides(), other.empty_slides());
        new.retain(|id| id.is_new());
        old.retain(|id| self.at(*id).is_none());
        for below in [false, true].into_iter().filter(|below| !(added && *below)) {
            names.find(&new, &old, |new, old| {
                self.beside(new, below, |id| added || other.at(id).is_some())
                    == other.beside(old, below, |id| added || self.at(id).is_some())
            });
        }
        self.rename(&names, &Names::default());
    }

    /// The rows both devices added are one.
    pub fn share(&mut self, mine: &Self) {
        let (mut rows, mut places) = (Names::default(), Names::default());
        {
            let new = |side: &Self, other: &Self| -> Vec<Id> {
                let ids = side.with_words().into_iter();
                ids.filter(|id| id.is_new() && other.at(*id).is_none())
                    .collect()
            };
            let (theirs, mine_new) = (new(self, mine), new(mine, self));
            let said = |side: &Self, ids: &[Id]| -> Vec<String> {
                ids.iter()
                    .map(|id| format!("{:?}", side.said(*id)))
                    .collect()
            };
            let found = matches(&said(self, &theirs), &said(mine, &mine_new));
            for (new, found) in theirs.iter().zip(found) {
                if let Some(old) = found.and_then(|found| mine_new.get(found)) {
                    rows.set(*new, *old);
                    if let (Some(new), Some(old)) = (self.place_of(*new), mine.place_of(*old)) {
                        if new.is_new() && old.is_new() && !places.has(new) && places.is_free(old) {
                            places.set(new, old);
                        }
                    }
                }
            }
        }
        self.rename(&rows, &places);
        self.name_empty_slides(mine, true);
    }
}
