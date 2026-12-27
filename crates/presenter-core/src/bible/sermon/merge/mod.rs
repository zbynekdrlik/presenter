//! One sermon's text written on two devices at once (#1150).
//!
//! Where the two changed lines that do not touch, both changes stay to the letter
//! ([`lines`]). Where they meet, the texts are read into rows that know their
//! place ([`side`]), so every rule is one about rows, never about letters or
//! empty lines:
//!
//! - What either device wrote anew stays.
//! - A row one of them deleted goes, unless this device reworded it or the
//!   other one wrote something else over it.
//! - Of a row both reworded, or a place both changed, mine stays.
//! - The order is the one of the device that moved something, mine first; a
//!   row only the other one has stands under what it stood under.
//!
//! How the rows are written (references, verse numbers, empty lines) is the
//! document's work.

mod lines;
mod side;

use std::collections::{BTreeMap, BTreeSet};

use self::lines::{joined, Near};
use self::side::{source, Id, Row, Side};
use super::document::{Block, Document};
use super::place::Place;

/// `mine` with what `theirs` changed in `base`.
#[must_use]
pub fn merged(base: &str, mine: &str, theirs: &str) -> String {
    if theirs == base || mine == theirs {
        return mine.to_string();
    }
    if mine == base {
        return theirs.to_string();
    }
    let merge = Merge::new(base, mine, theirs);
    let both = joined(base, mine, theirs, Near::Apart);
    if let Some(both) = both.filter(|both| merge.is_meant(both)) {
        return both;
    }
    let rows = merge.text();
    let both = joined(base, mine, theirs, Near::Touching);
    if let Some(both) = both.filter(|both| is_same(both, &rows)) {
        return both;
    }
    as_typed(as_typed(rows, theirs), mine)
}

/// The two texts make the same slides.
fn is_same(a: &str, b: &str) -> bool {
    Document::read(a) == Document::read(b)
}

/// `rows`, with the spaces, the empty rows and the signs `typed` has beside its
/// own rows: a caret may stand there.
fn as_typed(rows: String, typed: &str) -> String {
    let plain = Document::read(typed).text();
    joined(&plain, typed, &rows, Near::Touching)
        .filter(|text| is_same(text, &rows))
        .unwrap_or(rows)
}

/// Of a thing both have, the changed one; changed in both: mine.
fn pick<T: PartialEq>(base: Option<T>, mine: Option<T>, theirs: Option<T>) -> Option<T> {
    match (mine, theirs) {
        (Some(mine), Some(theirs)) if base.as_ref() == Some(&mine) => Some(theirs),
        (mine, theirs) => mine.or(theirs),
    }
}

struct Merge {
    base: Side,
    mine: Side,
    theirs: Side,
}

impl Merge {
    fn new(base: &str, mine: &str, theirs: &str) -> Self {
        let base = Side::new(base, Id::Base);
        let mine = Side::read(mine, Id::Mine, &base);
        let mut theirs = Side::read(theirs, Id::Theirs, &base);
        theirs.share(&mine);
        Self { base, mine, theirs }
    }

    /// What either device wrote after an empty slide means the same in `both`:
    /// a number there is a verse of the passage above it, which may be the one
    /// the other device put in.
    fn is_meant(&self, both: &str) -> bool {
        let both = Side::new(both, Id::Base);
        let said: BTreeSet<_> = both.all_said().collect();
        [&self.mine, &self.theirs].into_iter().all(|side| {
            side.ids.windows(2).all(|rows| {
                let is_after_a_gap = side.row(rows[0]).is_some_and(|row| row.words.is_none());
                let new = Some(rows[1]).filter(|id| id.is_new() && is_after_a_gap);
                let new = new.and_then(|id| side.said(id));
                new.is_none_or(|row| said.contains(&row))
            })
        })
    }

    /// A place the other device deleted or gave another translation while this
    /// one wrote in it: it stays as it is here.
    fn is_held(&self, place: Id) -> bool {
        let (Some(was), Some(here)) = (self.base.places.get(&place), self.mine.places.get(&place))
        else {
            return false;
        };
        let there = self.theirs.places.get(&place);
        if there.is_some_and(|there| source(there) == source(was)) {
            return false;
        }
        let wrote = |id: &Id| {
            let row = self.mine.row(*id).filter(|row| row.place == Some(place));
            row.is_some_and(|row| {
                !row.is_line_alone() && self.base.row(*id).is_none_or(|was| was.words != row.words)
            })
        };
        source(here) != source(was) || self.mine.ids.iter().any(wrote)
    }

    /// The other device's row, unless it is in a place that stays as it is
    /// here.
    fn there(&self, id: Id) -> Option<&Row> {
        let row = self.theirs.row(id)?;
        let held = row.place.is_some_and(|place| self.is_held(place));
        (!held).then_some(row)
    }

    fn is_kept(&self, id: Id) -> bool {
        match (self.mine.row(id), self.base.row(id)) {
            (Some(mine), Some(base)) => {
                self.theirs.row(id).is_some()
                    || mine.words != base.words
                    || mine.place.is_some_and(|place| self.is_held(place))
                    || self.is_after_a_deleted_place(id)
            }
            (Some(_), None) => true,
            (None, Some(base)) => self.there(id).is_some_and(|row| row.is_anew(base)),
            (None, None) => self.there(id).is_some(),
        }
    }

    /// An empty slide right after a place the other device deleted and that
    /// stays here: it went with the place.
    fn is_after_a_deleted_place(&self, id: Id) -> bool {
        let is_empty = |id: Id| self.mine.row(id).is_some_and(|row| row.words.is_none());
        let above = self.mine.at(id).and_then(|at| at.checked_sub(1));
        let place = above
            .and_then(|above| self.mine.ids.get(above))
            .and_then(|above| self.mine.place_of(*above));
        let deleted = |place: Id| !self.theirs.places.contains_key(&place) && self.is_held(place);
        is_empty(id) && place.is_some_and(deleted)
    }

    fn text(&self) -> String {
        self.document(&self.order()).text()
    }

    /// Some rows of the common text stand in another order.
    fn has_moved(&self, side: &Side) -> bool {
        let stayed = |id: &&Id| {
            let both = self.mine.at(**id).and(self.theirs.at(**id));
            both.is_some() && self.base.row(**id).is_some_and(|row| row.words.is_some())
        };
        !side.ids.iter().filter(stayed).is_sorted()
    }

    fn order(&self) -> Vec<Id> {
        let (first, other) = if self.has_moved(&self.theirs) && !self.has_moved(&self.mine) {
            (&self.theirs, &self.mine)
        } else {
            (&self.mine, &self.theirs)
        };
        let kept = |id: &Id| self.is_kept(*id);
        let mut order: Vec<Id> = first.ids.iter().copied().filter(kept).collect();
        for (at, id) in other.ids.iter().enumerate() {
            if kept(id) && !order.contains(id) {
                let to = spot(&order, first, other, at);
                order.insert(to, *id);
            }
        }
        // The line of a place needs no row of its own over its words.
        let words: Vec<Id> = order
            .iter()
            .filter_map(|id| self.now(*id))
            .filter(|row| row.words.is_some() && !row.is_line_alone())
            .filter_map(|row| row.place)
            .collect();
        order.retain(|id| {
            let alone = self.now(*id).filter(Row::is_line_alone);
            alone.is_none_or(|row| row.place.is_none_or(|place| !words.contains(&place)))
        });
        order
    }

    /// The row with what either device changed in it.
    fn now(&self, id: Id) -> Option<Row> {
        let (base, mine, theirs) = (self.base.row(id), self.mine.row(id), self.there(id));
        let whose = |row: &Row| (row.place, row.verse, row.numbered);
        let (mut place, mut verse, numbered) =
            pick(base.map(whose), mine.map(whose), theirs.map(whose))?;
        if base.is_none() {
            let side = if mine.is_some() {
                &self.mine
            } else {
                &self.theirs
            };
            if let Some(along) = self.taken_along(side, id) {
                verse = place.map_or(along.1, |_| verse);
                place = along.0;
            }
        }
        let words = |row: &Row| row.words.clone();
        Some(Row {
            words: pick(base.map(words), mine.map(words), theirs.map(words))?,
            place,
            verse,
            numbered,
            starts: mine.or(theirs)?.starts,
        })
    }

    /// The place (and verse) a new row of `side` has now because the row it was
    /// written under is in another place by now.
    fn taken_along(&self, side: &Side, id: Id) -> Option<(Option<Id>, u16)> {
        let place = side.place_of(id);
        let above = side.ids.get(..side.at(id)?)?.iter().rev();
        let mut block = above.take_while(|above| {
            let row = side.row(**above);
            row.is_some_and(|row| row.words.is_some() && row.place == place)
        });
        let anchor = *block.find(|above| self.base.row(**above).is_some())?;
        let whose = |row: &Row| (row.place, row.verse);
        let (base, mine) = (self.base.row(anchor), self.mine.row(anchor));
        let now = pick(
            base.map(whose),
            mine.map(whose),
            self.there(anchor).map(whose),
        )?;
        (now.0 != place).then_some(now)
    }

    /// A slide starts between two rows that stand under each other now.
    fn is_cut(&self, above: Option<Id>, id: Id) -> Option<bool> {
        let cut = |side: &Side| {
            let rows = side.ids.get(side.at(above?)? + 1..=side.at(id)?)?;
            let starts = |id: &Id| side.row(*id).is_some_and(|row| row.starts);
            Some(rows.iter().any(starts))
        };
        pick(cut(&self.base), cut(&self.mine), cut(&self.theirs))
    }

    /// The line of the place over `rows`.
    fn place(&self, id: Id, rows: &[Row]) -> Option<Place> {
        let theirs = self.theirs.places.get(&id).filter(|_| !self.is_held(id));
        let (base, mine) = (self.base.places.get(&id), self.mine.places.get(&id));
        let verses = |place: &Place| place.verses;
        let (first, last) = pick(base.map(verses), mine.map(verses), theirs.map(verses))?;
        let held = rows.iter().filter(|row| row.place == Some(id));
        let held: Vec<u16> = held
            .filter(|row| row.words.is_some())
            .map(|row| row.verse)
            .collect();
        let whole = |place: &Place| Place {
            verses: (
                held.iter().copied().fold(first, u16::min),
                held.iter().copied().fold(last, u16::max),
            ),
            ..place.clone()
        };
        pick(base.map(whole), mine.map(whole), theirs.map(whole))
    }

    fn document(&self, order: &[Id]) -> Document {
        let rows: Vec<Row> = order.iter().filter_map(|id| self.now(*id)).collect();
        let mut document = Document::default();
        let mut places: BTreeMap<Id, usize> = BTreeMap::new();
        let mut above: Option<(Id, &Row)> = None;
        for (id, row) in order.iter().zip(&rows) {
            let last = above.replace((*id, row));
            let Some(words) = &row.words else {
                document.blocks.push(Block::Empty);
                continue;
            };
            let place = row.place.and_then(|place| {
                if let Some(index) = places.get(&place) {
                    return Some(*index);
                }
                document.places.push(self.place(place, &rows)?);
                places.insert(place, document.places.len() - 1);
                Some(document.places.len() - 1)
            });
            let same = last.filter(|(_, last)| last.words.is_some() && last.place == row.place);
            let cut = self
                .is_cut(last.map(|(id, _)| id), *id)
                .unwrap_or(row.starts);
            let starts = same.is_none() || cut;
            let several = place
                .and_then(|place| document.places.get(place))
                .is_some_and(|place| place.verses.1 > place.verses.0);
            let goes_on = starts || same.is_some_and(|(_, last)| last.verse == row.verse);
            let line = if several && (row.numbered || !goes_on) {
                format!("{} {words}", row.verse)
            } else {
                words.clone()
            };
            match document.blocks.last_mut() {
                Some(Block::Own(text) | Block::Verses { text, .. }) if !starts => {
                    text.push('\n');
                    text.push_str(&line);
                }
                _ => document.blocks.push(match place {
                    Some(place) => Block::Verses {
                        place,
                        verse: row.verse,
                        text: line,
                    },
                    None => Block::Own(line),
                }),
            }
        }
        document
    }
}

/// Where the row `at` of `other` goes in `order`, which has the order of
/// `first`: under what it stands under, in its place where it has one and was
/// not written away from it.
fn spot(order: &[Id], first: &Side, other: &Side, at: usize) -> usize {
    let id = other.ids[at];
    let Some(row) = other.row(id) else {
        return order.len();
    };
    let find = |id: &Id| order.iter().position(|held| held == id);
    let in_place = |id: &&Id| row.place.is_some() && other.place_of(**id) == row.place;
    let (above, below) = (&other.ids[..at], &other.ids[at + 1..]);
    let has_words = |id: &&Id| other.row(**id).is_some_and(|row| row.words.is_some());
    let is_beside = above
        .iter()
        .rev()
        .find(has_words)
        .is_some_and(|id| in_place(&id));
    let mut near = above.iter().rev().filter(in_place);
    let is_away = !is_beside && near.clone().next().is_some();
    let mut under = near.find_map(find).filter(|_| !is_away);
    if under.is_none() {
        let in_place = |id: &&Id| !is_away && in_place(id);
        if let Some(over) = below.iter().filter(in_place).find_map(find) {
            return over;
        }
        under = above.iter().rev().find_map(find);
    }
    let Some(under) = under else {
        return 0;
    };
    let Some(anchor) = other.row(order[under]) else {
        return under + 1;
    };
    let goes_on = row.goes_on(anchor);
    // What was added at the end stands at the end.
    if !goes_on && below.iter().find_map(find).is_none() {
        return order.len();
    }
    // Past what `first` has new there: verses before this one, and what goes
    // on with the row above when this one does not.
    let passes = |next: &&Id| {
        let next = first.row(**next).filter(|_| other.at(**next).is_none());
        next.is_some_and(|next| next.goes_on(anchor) && (!goes_on || next.verse < row.verse))
    };
    under + 1 + order[under + 1..].iter().take_while(passes).count()
}

#[cfg(test)]
mod tests;
