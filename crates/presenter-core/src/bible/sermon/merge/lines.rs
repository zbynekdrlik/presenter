//! The three texts line by line, to the letter: what somebody is typing (a
//! space, an empty row, half a reference) is no row of a sermon yet and must
//! not be lost.

use std::cmp::Ordering;

use crate::matching::{changes, Change};

/// How near two changes of two devices may be to stand side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Near {
    /// Words that stayed are between them, or both only reword their lines,
    /// and nothing was moved: neither can be about what the other one changed.
    Apart,
    /// They may touch. Only a text whose slides were checked may be taken.
    Touching,
}

/// `base` with the changes of both; `None` where they meet.
pub fn joined(base: &str, mine: &str, theirs: &str, near: Near) -> Option<String> {
    let [base, mine, theirs] = [base, mine, theirs].map(|text| text.split('\n').collect());
    let (base, mine, theirs): (Vec<&str>, Vec<&str>, Vec<&str>) = (base, mine, theirs);
    let (here, there) = (changes(&base, &mine), changes(&base, &theirs));
    if near == Near::Apart && (has_moved(&base, &mine, &here) || has_moved(&base, &theirs, &there))
    {
        return None;
    }
    let meet = |above: &Change, under: &Change| {
        let reworded = is_reworded(above) && is_reworded(under);
        let has_words = |line: &&str| !line.trim().is_empty();
        match base.get(above.was.end..under.was.start) {
            None => true,
            Some(between) => near == Near::Apart && !reworded && !between.iter().any(has_words),
        }
    };
    let mut here = here.iter().peekable();
    let mut there = there.iter().peekable();
    let mut out: Vec<&str> = Vec::with_capacity(base.len());
    let mut at = 0;
    let mut above: [Option<&Change>; 2] = [None, None];
    loop {
        let from = |change: &&Change| (change.was.start, change.was.end);
        let order = match (here.peek(), there.peek()) {
            (None, None) => break,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(here), Some(there)) => from(here).cmp(&from(there)),
        };
        let (change, lines, side) = match order {
            Ordering::Greater => (there.next()?, &theirs, 1),
            _ => (here.next()?, &mine, 0),
        };
        let now = lines.get(change.now.clone())?;
        if order == Ordering::Equal {
            // Both did the same; a deleted line may stand elsewhere in both.
            let same = theirs.get(there.next()?.now.clone())? == now;
            if !same || (near == Near::Apart && !is_reworded(change)) {
                return None;
            }
            above[1] = Some(change);
        } else if above[1 - side].is_some_and(|other| meet(other, change)) {
            return None;
        }
        out.extend(base.get(at..change.was.start)?);
        out.extend(now);
        at = change.was.end;
        above[side] = Some(change);
    }
    out.extend(base.get(at..)?);
    Some(out.join("\n"))
}

/// Its lines say something else, and are as many as before.
fn is_reworded(change: &Change) -> bool {
    change.was.len() == change.now.len()
}

/// Words that went from one place of the text to another.
fn has_moved(old: &[&str], new: &[&str], changes: &[Change]) -> bool {
    let words = |lines: Option<&[&str]>| -> Vec<String> {
        let lines = lines.unwrap_or_default().iter().map(|line| line.trim());
        lines
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    };
    let gone: Vec<Vec<String>> = changes
        .iter()
        .map(|change| words(old.get(change.was.clone())))
        .collect();
    // In its own change a line only got a space, or a neighbour.
    let from_another = |at: usize, line: &String| {
        let mut others = gone.iter().enumerate().filter(|(gone, _)| *gone != at);
        others.any(|(_, gone)| gone.contains(line))
    };
    changes.iter().enumerate().any(|(at, change)| {
        let came = words(new.get(change.now.clone()));
        came.iter().any(|line| from_another(at, line))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_changes_stay_unless_they_meet() {
        let near = |mine: &str, theirs: &str| {
            [Near::Apart, Near::Touching].map(|near| joined("a\nb\nc\nd", mine, theirs, near))
        };
        let both = |text: &str| [Some(text.to_string()), Some(text.to_string())];
        let touching = |text: &str| [None, Some(text.to_string())];
        assert_eq!(near("A\nb\nc\nd", "a\nb\nc\nd\n "), both("A\nb\nc\nd\n "));
        // Lines reworded side by side, and one both reworded alike.
        assert_eq!(near("A\nb\nc\nd", "a\nB\nc\nd"), both("A\nB\nc\nd"));
        assert_eq!(near("A\nb\nc\nD", "A\nb\nc\nd"), both("A\nb\nc\nD"));
        // A line put in beside a reworded one, deleted by both, put in by both.
        assert_eq!(
            near("a\nx\nb\nc\nd", "A\nb\nc\nd"),
            touching("A\nx\nb\nc\nd")
        );
        assert_eq!(near("a\nc\nd", "a\nc\nD"), touching("a\nc\nD"));
        assert_eq!(
            near("a\nb\nc\nd\nx", "a\nb\nc\nd\nx"),
            touching("a\nb\nc\nd\nx")
        );
        // The same line changed in two ways; a moved line.
        assert_eq!(near("A\nb\nc\nd", "x\nb\nc\nd"), [None, None]);
        assert_eq!(near("b\nc\na\nd", "a\nb\nc\nD")[0], None);
    }
}
