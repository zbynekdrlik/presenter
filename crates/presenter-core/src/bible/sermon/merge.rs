//! One sermon's text written on two devices at once (#1150).

use crate::matching::matches;

/// One change of `base`: its lines `from..to` became `lines`.
struct Hunk<'a> {
    from: usize,
    to: usize,
    lines: &'a [&'a str],
}

fn hunks<'a>(base: &[&str], changed: &'a [&'a str]) -> Vec<Hunk<'a>> {
    let head = base
        .iter()
        .zip(changed)
        .take_while(|(old, new)| old == new)
        .count();
    let tail = base[head..]
        .iter()
        .rev()
        .zip(changed[head..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let (base_end, changed_end) = (base.len() - tail, changed.len() - tail);
    let matched = matches(&changed[head..changed_end], &base[head..base_end]);
    let mut hunks = Vec::new();
    let (mut from, mut start) = (head, head);
    let kept = matched
        .iter()
        .enumerate()
        .filter_map(|(new, old)| Some((new + head, (*old)? + head)));
    for (new, old) in kept.chain([(changed_end, base_end)]) {
        if new > start || old > from {
            hunks.push(Hunk {
                from,
                to: old,
                lines: &changed[start..new],
            });
        }
        (from, start) = (old + 1, new + 1);
    }
    hunks
}

/// The text two devices wrote at once from the same `base`: the changes of
/// both, line by line. Where both changed the same lines, `mine` stays.
#[must_use]
pub fn merged(base: &str, mine: &str, theirs: &str) -> String {
    let base: Vec<&str> = base.split('\n').collect();
    let mine: Vec<&str> = mine.split('\n').collect();
    let theirs: Vec<&str> = theirs.split('\n').collect();
    let my = hunks(&base, &mine);
    let mut all: Vec<(&Hunk, bool)> = my.iter().map(|hunk| (hunk, true)).collect();
    let their = hunks(&base, &theirs);
    all.extend(
        their
            .iter()
            .filter(|theirs| {
                !my.iter().any(|mine| {
                    let same =
                        (mine.from, mine.to, mine.lines) == (theirs.from, theirs.to, theirs.lines);
                    same || (mine.from < theirs.to && theirs.from < mine.to)
                })
            })
            .map(|hunk| (hunk, false)),
    );
    // An insertion stands before a change of the line it is put before; of two
    // at one place the one stored first is first.
    all.sort_by_key(|(hunk, mine)| (hunk.from, hunk.to, *mine));
    let mut merged: Vec<&str> = Vec::new();
    let mut at = 0;
    for (hunk, _) in all {
        merged.extend(base.get(at..hunk.from).unwrap_or_default());
        merged.extend(hunk.lines);
        at = hunk.to.max(at);
    }
    merged.extend(base.get(at..).unwrap_or_default());
    merged.join("\n")
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
