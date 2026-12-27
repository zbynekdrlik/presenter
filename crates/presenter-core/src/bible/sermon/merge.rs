//! One sermon's text written on two devices at once (#1150).
//!
//! A row with words is followed from the text both began with into each of
//! theirs, also when its place was moved; how many empty rows stand above it
//! is its property. So the order of one device, the words of the other and the
//! empty slides of both go together. Where both changed the same row, `mine`
//! stays.

use std::ops::Range;

use super::document::OWN_TEXT;
use super::place::Place;
use crate::matching::matches;

/// The text two devices wrote at once from the same `base`.
#[must_use]
pub fn merged(base: &str, mine: &str, theirs: &str) -> String {
    if theirs == base || theirs == mine {
        return mine.to_string();
    }
    if mine == base {
        return theirs.to_string();
    }
    let (base, base_end) = lines(base);
    let (mine, my_end) = Side::read(&base, mine);
    let (mut theirs, their_end) = Side::read(&base, theirs);
    theirs.give_way(&base, &mine);
    // The order of the device that moved something; of two orders mine.
    let rows = if mine.is_ordered() || !theirs.is_ordered() {
        joined(&base, &mine, &theirs, true)
    } else {
        joined(&base, &theirs, &mine, false)
    };
    text_of(
        &rows,
        if my_end == base_end {
            their_end
        } else {
            my_end
        },
    )
}

/// A row with words and the empty ones above it. The first one has one more,
/// as if another place ended there: so it can be moved down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line<'a> {
    above: usize,
    text: &'a str,
}

impl Line<'_> {
    /// It goes on with the place above it.
    fn goes_on(&self) -> bool {
        self.above < 2 && self.text.trim() != OWN_TEXT && Place::read(self.text).is_none()
    }
}

/// The rows with words, and the empty rows under the last one.
fn lines(text: &str) -> (Vec<Line<'_>>, usize) {
    let mut lines = Vec::new();
    let mut above = 1;
    for text in text.split('\n') {
        if text.trim().is_empty() {
            above += 1;
        } else {
            lines.push(Line { above, text });
            above = 0;
        }
    }
    (lines, above)
}

fn text_of(lines: &[Line<'_>], end: usize) -> String {
    let mut rows = Vec::new();
    for line in lines {
        rows.extend(std::iter::repeat_n("", line.above));
        rows.push(line.text);
    }
    rows.extend(std::iter::repeat_n("", end));
    // The one row more above the first one.
    rows.get(1..).unwrap_or_default().join("\n")
}

/// A line of one device's text.
#[derive(Debug, Clone, Copy)]
struct Row<'a> {
    line: Line<'a>,
    /// The line of the base it is; `None` = written here.
    of: Option<usize>,
    /// It stood elsewhere in the base.
    moved: bool,
}

/// Lines written at one spot and the base's lines gone from there. What goes
/// on with the place above and what starts with another one are two changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    new: Range<usize>,
    gone: Range<usize>,
}

/// What one device made of the base.
struct Side<'a> {
    rows: Vec<Row<'a>>,
    /// Where every line of the base stands now.
    stands: Vec<Option<usize>>,
    changes: Vec<Change>,
}

impl<'a> Side<'a> {
    fn read(base: &[Line<'_>], text: &'a str) -> (Self, usize) {
        let (lines, end) = lines(text);
        let mut rows: Vec<Row> = lines
            .into_iter()
            .map(|line| Row {
                line,
                of: None,
                moved: false,
            })
            .collect();
        keep(base, &mut rows);
        while follow_moved(base, &mut rows) {}
        (Self::new(base, rows), end)
    }

    fn new(base: &[Line<'_>], rows: Vec<Row<'a>>) -> Self {
        let mut stands = vec![None; base.len()];
        for (index, row) in rows.iter().enumerate() {
            if let Some(stand) = row.of.and_then(|of| stands.get_mut(of)) {
                *stand = Some(index);
            }
        }
        let changes = changes(base, &rows, &stands);
        Self {
            rows,
            stands,
            changes,
        }
    }

    fn is_ordered(&self) -> bool {
        self.rows.iter().any(|row| row.moved)
    }

    /// The change that took `line` of the base away.
    fn took(&self, line: usize) -> Option<&Change> {
        self.changes
            .iter()
            .find(|change| change.gone.contains(&line))
    }

    /// The line of the base the row `index` stands under; what was written over
    /// a line stands for it.
    fn above(&self, index: usize) -> Option<usize> {
        let above = index.checked_sub(1)?;
        if let Some(line) = self.rows.get(above)?.of {
            return Some(line);
        }
        let mut changes = self.changes.iter();
        let written = changes.find(|change| change.new.contains(&above))?;
        if written.gone.is_empty() {
            self.above(written.new.start)
        } else {
            Some(written.gone.end - 1)
        }
    }

    /// Under the line of the base, or where it stood; `None` = the start.
    fn under(&self, line: Option<usize>) -> usize {
        let Some(line) = line else {
            return 0;
        };
        if let Some(index) = self.stands.get(line).copied().flatten() {
            return index + 1;
        }
        match self.took(line) {
            Some(change) if !change.new.is_empty() => change.new.end,
            Some(change) => self.under(change.gone.start.checked_sub(1)),
            None => 0,
        }
    }

    /// Another place was put there instead of what is gone; no new text of it.
    fn is_another_place(&self, change: &Change) -> bool {
        change.gone.len() > 1 && !change.new.is_empty() && !goes_on(&self.rows, change.new.start)
    }

    /// The lines are gone and nothing was written over them.
    fn is_deletion(&self, change: &Change) -> bool {
        change.new.is_empty() || self.is_another_place(change)
    }

    fn texts(&self, change: &Change) -> impl Iterator<Item = &'a str> + '_ {
        let rows = self.rows.get(change.new.clone()).unwrap_or_default();
        rows.iter().map(|row| row.line.text)
    }

    /// Take back what cannot be joined with `mine`: changes of the same lines,
    /// a deletion of lines `mine` goes on writing under, and what goes on with
    /// lines `mine` deleted. Another place put there stays.
    fn give_way(&mut self, base: &[Line<'a>], mine: &Self) {
        let written_under: Vec<usize> = mine
            .changes
            .iter()
            .filter(|change| change.gone.is_empty() && goes_on(&mine.rows, change.new.start))
            .filter_map(|change| mine.above(change.new.start))
            .collect();
        let mut back = Vec::new();
        for change in &self.changes {
            let deletion = self.is_deletion(change);
            let both: Vec<&Change> = change.gone.clone().filter_map(|of| mine.took(of)).collect();
            let refused = if change.gone.is_empty() {
                let above = self.above(change.new.start);
                let gone = above.and_then(|line| mine.took(line));
                goes_on(&self.rows, change.new.start) && gone.is_some_and(|my| mine.is_deletion(my))
            } else {
                both.iter()
                    .any(|my| !(my.new.is_empty() && change.new.is_empty()))
                    || (deletion && change.gone.clone().any(|of| written_under.contains(&of)))
            };
            if !refused {
                continue;
            }
            let same = both.iter().any(|my| mine.texts(my).eq(self.texts(change)));
            let at = if deletion && !same {
                let mut at = self.under(change.gone.start.checked_sub(1));
                // Another place goes under what was written in the one above.
                if !base[change.gone.start].goes_on() {
                    while goes_on(&self.rows, at) {
                        at += 1;
                    }
                }
                at..at
            } else {
                change.new.clone()
            };
            back.push((at, change.gone.clone()));
        }
        back.sort_by_key(|(at, _)| at.start);
        for (at, gone) in back.into_iter().rev() {
            let old = gone.filter_map(|of| {
                Some(Row {
                    line: *base.get(of)?,
                    of: Some(of),
                    moved: false,
                })
            });
            self.rows.splice(at, old);
        }
        *self = Self::new(base, std::mem::take(&mut self.rows));
    }
}

fn goes_on(rows: &[Row<'_>], row: usize) -> bool {
    rows.get(row).is_some_and(|row| row.line.goes_on())
}

/// The lines that stayed in their order.
fn keep(base: &[Line<'_>], rows: &mut [Row<'_>]) {
    let same = |(row, line): &(&Row, &Line)| row.line.text == line.text;
    let head = rows.iter().zip(base).take_while(same).count();
    let (rest, left) = (&rows[head..], &base[head..]);
    let tail = rest
        .iter()
        .rev()
        .zip(left.iter().rev())
        .take_while(same)
        .count();
    let (end, base_end) = (rows.len() - tail, base.len() - tail);
    let new: Vec<&str> = rows[head..end].iter().map(|row| row.line.text).collect();
    let old: Vec<&str> = base[head..base_end].iter().map(|line| line.text).collect();
    let between = matches(&new, &old);
    for (index, row) in rows.iter_mut().enumerate() {
        row.of = match index {
            index if index < head => Some(index),
            index if index >= end => Some(index - end + base_end),
            index => between[index - head].map(|old| old + head),
        };
    }
}

/// The longest piece that was taken out of one spot and put into another;
/// `false` = there is none left.
fn follow_moved(base: &[Line<'_>], rows: &mut [Row<'_>]) -> bool {
    let mut free = vec![true; base.len()];
    for of in rows.iter().filter_map(|row| row.of) {
        free[of] = false;
    }
    let length = |row: usize, line: usize| {
        let pairs = rows[row..]
            .iter()
            .zip(base[line..].iter().zip(&free[line..]));
        pairs
            .take_while(|(row, (line, free))| {
                row.of.is_none() && **free && row.line.text == line.text
            })
            .count()
    };
    let mut longest = (0, 0, 0);
    for row in 0..rows.len() {
        for line in 0..base.len() {
            let length = length(row, line);
            // The mark of own words says nothing about whose they are.
            let words = base[line..line + length].iter();
            if length > longest.0 && words.clone().any(|line| line.text.trim() != OWN_TEXT) {
                longest = (length, row, line);
            }
        }
    }
    let (length, row, line) = longest;
    for step in 0..length {
        rows[row + step].of = Some(line + step);
        rows[row + step].moved = true;
    }
    length > 0
}

/// Lines written at one spot belong to the lines that are gone right there:
/// under the line above them, or above the one under them.
fn changes(base: &[Line<'_>], rows: &[Row<'_>], stands: &[Option<usize>]) -> Vec<Change> {
    let mut gone: Vec<bool> = stands.iter().map(Option::is_none).collect();
    let mut written: Vec<Change> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        match written.last_mut() {
            _ if row.of.is_some() => {}
            Some(run) if run.new.end == index => run.new.end += 1,
            _ => written.push(Change {
                new: index..index + 1,
                gone: 0..0,
            }),
        }
    }
    for run in &mut written {
        let above = run.new.start.checked_sub(1).and_then(|row| rows[row].of);
        let first = above.map_or(0, |above| above + 1);
        let length = gone[first..].iter().take_while(|gone| **gone).count();
        run.gone = first..first + length;
        gone[run.gone.clone()].fill(false);
    }
    for run in written.iter_mut().filter(|run| run.gone.is_empty()) {
        let below = rows.get(run.new.end).and_then(|row| row.of);
        let last = below.unwrap_or(base.len());
        let length = gone[..last].iter().rev().take_while(|gone| **gone).count();
        run.gone = last - length..last;
        gone[run.gone.clone()].fill(false);
    }
    let mut line = 0;
    while line < gone.len() {
        let end = line + gone[line..].iter().take_while(|gone| **gone).count();
        if end > line {
            written.push(Change {
                new: 0..0,
                gone: line..end,
            });
        }
        line = end + 1;
    }
    let parted = |change| parted(base, rows, change);
    written.into_iter().flat_map(parted).collect()
}

/// What goes on with the place above, and every place that starts there.
fn parted(base: &[Line<'_>], rows: &[Row<'_>], Change { new, gone }: Change) -> Vec<Change> {
    let written = new.clone().find(|row| !goes_on(rows, *row));
    let written = written.unwrap_or(new.end);
    let mut parts = vec![Change {
        new: new.start..written,
        gone: gone.start..gone.start,
    }];
    let mut others = written..new.end;
    for line in gone {
        if !base[line].goes_on() {
            parts.push(Change {
                new: std::mem::take(&mut others),
                gone: line..line,
            });
        }
        if let Some(part) = parts.last_mut() {
            part.gone.end = line + 1;
        }
    }
    parts.push(Change {
        new: others,
        gone: 0..0,
    });
    parts.retain(|part| !(part.new.is_empty() && part.gone.is_empty()));
    parts
}

/// The rows of `ordered`, with what the `other` device wrote and without what
/// it deleted.
fn joined<'a>(
    base: &[Line<'_>],
    ordered: &Side<'a>,
    other: &Side<'a>,
    ordered_is_mine: bool,
) -> Vec<Line<'a>> {
    let above = |of: usize, ordered: usize, other: usize| {
        let old = base[of].above;
        let (mine, theirs) = if ordered_is_mine {
            (ordered, other)
        } else {
            (other, ordered)
        };
        if mine == old {
            theirs
        } else {
            mine
        }
    };
    let mut put: Vec<((usize, bool), Vec<Line>)> = Vec::new();
    for change in other.changes.iter().filter(|change| !change.new.is_empty()) {
        let mut new: Vec<Line> = other.rows[change.new.clone()]
            .iter()
            .map(|row| row.line)
            .collect();
        let at = ordered.stands.get(change.gone.start).copied().flatten();
        let at = match at.filter(|_| !change.gone.is_empty()) {
            Some(at) => {
                let held = ordered.rows[at].line.above;
                new[0].above = above(change.gone.start, held, new[0].above);
                Some(at)
            }
            None => spot(ordered, other, &change.new, ordered_is_mine),
        };
        // Two of one spot: first what goes on with the place above.
        let another = !(change.gone.is_empty() && goes_on(&other.rows, change.new.start));
        put.extend(at.map(|at| ((at, another), new)));
    }
    put.sort_by_key(|(at, _)| *at);
    let mut put = put.into_iter().peekable();
    let mut joined = Vec::new();
    for index in 0..=ordered.rows.len() {
        while let Some((_, new)) = put.next_if(|((at, _), _)| *at == index) {
            joined.extend(new);
        }
        let Some(row) = ordered.rows.get(index) else {
            continue;
        };
        let mut line = row.line;
        if let Some(of) = row.of {
            let Some(there) = other.stands[of] else {
                continue;
            };
            line.above = above(of, line.above, other.rows[there].line.above);
        }
        joined.push(line);
    }
    joined
}

/// Where the lines `new` the `other` device put between two others go; `None`
/// = they are here already.
fn spot(
    ordered: &Side<'_>,
    other: &Side<'_>,
    new: &Range<usize>,
    ordered_is_mine: bool,
) -> Option<usize> {
    let goes_on = goes_on(&other.rows, new.start);
    let above = other.above(new.start);
    let mut at = ordered.under(above);
    let stands = above.and_then(|line| ordered.stands[line]);
    if !goes_on && stands.is_some_and(|row| !ordered.rows[row].moved) {
        // What was moved under this line stood in the text before.
        let mut moved = false;
        while let Some(row) = ordered.rows.get(at) {
            moved = row.moved || (moved && row.line.goes_on());
            if !moved {
                break;
            }
            at += 1;
        }
    }
    // What goes on with the place above is first, then what was stored first.
    let written = &other.rows[new.clone()];
    let beside = |at: usize| {
        let mut changes = ordered.changes.iter();
        changes.find(|by| by.gone.is_empty() && !by.new.is_empty() && by.new.start == at)
    };
    while let Some(beside) = beside(at) {
        let held = &ordered.rows[beside.new.clone()];
        let same = |held: &[Row]| {
            let mut pairs = held.iter().zip(written);
            pairs.all(|(held, new)| held.line.text == new.line.text)
        };
        if held.windows(written.len()).any(same) {
            return None;
        }
        let with_above = self::goes_on(&ordered.rows, at);
        if with_above == goes_on && ordered_is_mine || !with_above && goes_on {
            break;
        }
        at = beside.new.end;
    }
    Some(at)
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
