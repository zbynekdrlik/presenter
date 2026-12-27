//! What stayed the same between two versions of a list: the words of a verse,
//! the slides of a sermon, the lines of a text.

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
/// changed one: the equal ones at both ends, equal ones between them in order,
/// then equal ones anywhere, then what stands at the same place between two
/// that stayed.
#[must_use]
pub fn followed<T: PartialEq>(new: &[T], old: &[T]) -> Vec<Option<usize>> {
    let same = |(new, old): &(&T, &T)| new == old;
    let start = new.iter().zip(old).take_while(same).count();
    let (between, was) = (&new[start..], &old[start..]);
    let ends = between.iter().rev().zip(was.iter().rev());
    let end = ends.take_while(same).count();
    let (between, was) = (&between[..between.len() - end], &was[..was.len() - end]);
    let mut found: Vec<Option<usize>> = (0..start).map(Some).collect();
    let inner = matches(between, was);
    found.extend(inner.into_iter().map(|at| at.map(|at| start + at)));
    found.extend((old.len() - end..old.len()).map(Some));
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
        // The one between two that stand where they stood is it, also when it
        // looks like its neighbour now.
        assert_eq!(
            followed(&["a", "", ""], &["a", "b", ""]),
            [Some(0), Some(1), Some(2)]
        );
        assert_eq!(
            followed(&["", "", "a"], &["", "b", "a"]),
            [Some(0), Some(1), Some(2)]
        );
        // Of equal ones each is followed once.
        assert_eq!(
            followed(&["", "a", "", ""], &["", "a", ""]),
            [Some(0), Some(1), Some(2), None]
        );
    }
}
