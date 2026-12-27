//! What stayed the same between two versions of a list: the words of a verse,
//! the slides of a sermon, the lines of a text two devices wrote at once.

/// For every element of `new` the element of `old` it is: as many as can be
/// matched in order; of those matches the one that breaks into the fewest runs
/// (a kept "a uzdravil" is the verse's end, not its first "a"), then the
/// earliest one.
#[must_use]
pub fn matches<T: PartialEq>(new: &[T], old: &[T]) -> Vec<Option<usize>> {
    let width = old.len() + 1;
    let at = |n: usize, o: usize| n * width + o;
    // A matched element outweighs every pair of neighbours together.
    let one = new.len() + 1;
    // The best score from (n, o) on, and the same where the elements before
    // both are matched to each other: a match right there continues their run.
    let mut best = vec![0usize; (new.len() + 1) * width];
    let mut run = best.clone();
    for n in (0..new.len()).rev() {
        for o in (0..old.len()).rev() {
            let skip = best[at(n + 1, o)].max(best[at(n, o + 1)]);
            let taken = (new[n] == old[o]).then(|| one + run[at(n + 1, o + 1)]);
            best[at(n, o)] = taken.map_or(skip, |taken| taken.max(skip));
            run[at(n, o)] = taken.map_or(skip, |taken| (taken + 1).max(skip));
        }
    }
    let mut matched = vec![None; new.len()];
    let (mut n, mut o, mut in_run) = (0, 0, false);
    while n < new.len() && o < old.len() {
        let skip = best[at(n + 1, o)].max(best[at(n, o + 1)]);
        let taken = one + run[at(n + 1, o + 1)] + usize::from(in_run);
        in_run = new[n] == old[o] && taken >= skip;
        if in_run {
            matched[n] = Some(o);
            n += 1;
            o += 1;
        } else if best[at(n + 1, o)] > best[at(n, o + 1)] {
            n += 1;
        } else {
            o += 1;
        }
    }
    matched
}

/// For every element of `new` the element of `old` it was, also a moved or a
/// changed one: equal ones in order, then equal ones anywhere, then what
/// stands at the same place between two that stayed.
#[must_use]
pub fn followed<T: PartialEq>(new: &[T], old: &[T]) -> Vec<Option<usize>> {
    let mut found = matches(new, old);
    let kept = found.clone();
    let mut free: Vec<bool> = vec![true; old.len()];
    for index in found.iter().flatten() {
        free[*index] = false;
    }
    for (element, found) in new.iter().zip(&mut found) {
        if found.is_none() {
            *found = (0..old.len()).find(|index| free[*index] && old[*index] == *element);
            if let Some(index) = *found {
                free[index] = false;
            }
        }
    }
    let mut next_old = 0;
    for index in 0..new.len() {
        if let Some(old) = kept[index] {
            next_old = old + 1;
            continue;
        }
        if found[index].is_some() {
            continue;
        }
        let until = kept[index..].iter().flatten().next().copied();
        let gap = next_old..until.unwrap_or(old.len());
        found[index] = gap.into_iter().find(|index| free[*index]);
        if let Some(old) = found[index] {
            free[old] = false;
        }
    }
    found
}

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
pub fn merge_lines(base: &str, mine: &str, theirs: &str) -> String {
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
mod tests {
    use super::*;

    #[test]
    fn what_stayed_in_order_is_found_in_the_fewest_runs() {
        assert_eq!(
            matches(&["a", "c"], &["a", "b", "a", "c"]),
            [Some(2), Some(3)]
        );
        assert_eq!(matches(&["x"], &["a"]), [None]);
        assert!(matches::<u8>(&[], &[1]).is_empty());
    }

    #[test]
    fn a_moved_and_a_changed_element_are_followed() {
        // "b" moved to the end, "c" was changed to "C", "n" is new.
        let old = ["a", "b", "c", "d"];
        let new = ["a", "C", "n", "d", "b"];
        assert_eq!(
            followed(&new, &old),
            [Some(0), Some(2), None, Some(3), Some(1)]
        );
        // One became two: the first one is it.
        assert_eq!(followed(&["x", "y"], &["xy"]), [Some(0), None]);
        // Of equal ones each is followed once.
        assert_eq!(
            followed(&["", "a", "", ""], &["", "a", ""]),
            [Some(0), Some(1), Some(2), None]
        );
    }

    #[test]
    fn the_changes_of_two_devices_both_stay() {
        let base = "Ján 3:16\na\n\nŽalm 1:1\nb";
        assert_eq!(
            merge_lines(
                base,
                "Ján 3:16\nA\n\nŽalm 1:1\nb",
                "Ján 3:16\na\n\nŽalm 1:1\nB"
            ),
            "Ján 3:16\nA\n\nŽalm 1:1\nB"
        );
        // One wrote in the last line while the other added a place under it.
        assert_eq!(
            merge_lines(
                base,
                "Ján 3:16\na\n\nŽalm 1:1\nb!",
                &format!("{base}\n\nJób 1:1\nc")
            ),
            "Ján 3:16\na\n\nŽalm 1:1\nb!\n\nJób 1:1\nc"
        );
        // Both added at the end.
        assert_eq!(merge_lines("a", "a\nmine", "a\ntheirs"), "a\ntheirs\nmine");
        assert_eq!(merge_lines("a\nb", "a", "a"), "a");
        assert_eq!(merge_lines("a\nb\nc", "b\nc", "a\nb"), "b");
    }

    #[test]
    fn of_two_changes_of_one_line_mine_stays() {
        assert_eq!(merge_lines("a\nb", "a\nmine", "a\ntheirs"), "a\nmine");
        assert_eq!(merge_lines("a\nb", "a\nsame", "a\nsame"), "a\nsame");
        assert_eq!(merge_lines("a", "a", "b"), "b");
        assert_eq!(merge_lines("", "mine", ""), "mine");
    }
}
