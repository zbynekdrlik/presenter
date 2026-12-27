//! Two devices write one sermon: what each of them wrote stays, in its place.

use super::merged;

#[test]
fn the_changes_of_two_devices_both_stay() {
    let base = "Ján 3:16\na\n\nŽalm 1:1\nb";
    assert_eq!(
        merged(
            base,
            "Ján 3:16\nA\n\nŽalm 1:1\nb",
            "Ján 3:16\na\n\nŽalm 1:1\nB"
        ),
        "Ján 3:16\nA\n\nŽalm 1:1\nB"
    );
    // One wrote in the last line while the other added a place under it.
    assert_eq!(
        merged(
            base,
            "Ján 3:16\na\n\nŽalm 1:1\nb!",
            &format!("{base}\n\nJób 1:1\nc")
        ),
        "Ján 3:16\na\n\nŽalm 1:1\nb!\n\nJób 1:1\nc"
    );
    // Both added at the end.
    assert_eq!(merged("a", "a\nmine", "a\ntheirs"), "a\ntheirs\nmine");
    assert_eq!(merged("a\nb", "a", "a"), "a");
    assert_eq!(merged("a\nb\nc", "b\nc", "a\nb"), "b");
}

#[test]
fn of_two_changes_of_one_line_mine_stays() {
    assert_eq!(merged("a\nb", "a\nmine", "a\ntheirs"), "a\nmine");
    assert_eq!(merged("a\nb", "a\nsame", "a\nsame"), "a\nsame");
    assert_eq!(merged("a", "a", "b"), "b");
    assert_eq!(merged("", "mine", ""), "mine");
}

const ONE: &str = "Ján 3:16\na\naa";
const TWO: &str = "Žalm 1:1\nb\nbb";
const THREE: &str = "Job 1:1\nc\ncc";

/// Places under each other, each after an empty line.
fn all(places: &[&str]) -> String {
    places.join("\n\n")
}

#[test]
fn a_moved_place_takes_the_words_written_in_it_along() {
    let base = all(&[ONE, TWO, THREE]);
    let written = ONE.replace("aa", "AA");
    let longer = format!("{ONE}\n\nmore");
    let rewritten = "Ján 3:16\nnew";
    for new in [&*written, &*longer, rewritten] {
        let here = all(&[new, TWO, THREE]);
        for order in [[TWO, THREE, ONE], [THREE, TWO, ONE], [TWO, ONE, THREE]] {
            let moved = all(&order);
            let both = all(&order.map(|place| if place == ONE { new } else { place }));
            assert_eq!(merged(&base, &here, &moved), both);
            assert_eq!(merged(&base, &moved, &here), both);
        }
    }
}

#[test]
fn a_place_two_devices_moved_or_one_deleted_stands_there_once_or_not_at_all() {
    let base = all(&[ONE, TWO, THREE]);
    let last = all(&[TWO, THREE, ONE]);
    let middle = all(&[TWO, ONE, THREE]);
    let gone = all(&[TWO, THREE]);
    assert_eq!(merged(&base, &last, &last), last);
    assert_eq!(merged(&base, &last, &middle), last);
    assert_eq!(merged(&base, &middle, &last), middle);
    assert_eq!(merged(&base, &gone, &last), gone);
    // What was written beside it stays also where the move does not.
    let more = format!("{last}\n\nAmos 1:1\nd");
    assert_eq!(
        merged(&base, &gone, &more),
        format!("{gone}\n\nAmos 1:1\nd")
    );
}

#[test]
fn an_order_and_a_verse_added_elsewhere_are_both_kept() {
    let base = all(&[ONE, TWO, THREE]);
    let ordered = all(&[ONE, THREE, TWO]);
    let added = format!("{base}\n\nAmos 1:1\nd");
    let both = format!("{ordered}\n\nAmos 1:1\nd");
    assert_eq!(merged(&base, &ordered, &added), both);
    assert_eq!(merged(&base, &added, &ordered), both);
}

#[test]
fn words_stay_in_the_place_they_were_written_in() {
    let base = all(&[ONE, TWO]);
    let longer = all(&[&format!("{ONE}\n\nmore"), TWO]);
    let new = all(&[ONE, "—\nown", TWO]);
    let both = all(&[&format!("{ONE}\n\nmore"), "—\nown", TWO]);
    assert_eq!(merged(&base, &longer, &new), both);
    assert_eq!(merged(&base, &new, &longer), both);
    // The place deleted there is written in here: it stays.
    assert_eq!(merged(&base, &longer, TWO), longer);
    // Deleted here: what was written in it there goes with it.
    assert_eq!(merged(&base, TWO, &longer), TWO);
    assert_eq!(merged(&base, TWO, &new), all(&["—\nown", TWO]));
}

#[test]
fn an_empty_slide_put_in_here_stays_with_every_change_there() {
    let base = all(&[ONE, TWO, THREE]);
    let gap = format!("{ONE}\n\n\n{TWO}\n\n{THREE}");
    let written = base.replace("aa", "AA").replace("bb", "BB");
    let both = gap.replace("aa", "AA").replace("bb", "BB");
    assert_eq!(merged(&base, &gap, &written), both);
    assert_eq!(merged(&base, &written, &gap), both);
    let gone = all(&[ONE, TWO]);
    assert_eq!(merged(&base, &gap, &gone), format!("{ONE}\n\n\n{TWO}"));
}

struct Random(u32);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.0 >> 16) as usize % below
    }

    /// What one device does with the places: every line says whose it is.
    fn change(&mut self, side: &str, places: &mut Vec<Vec<String>>) {
        for step in 0..=self.next(4) {
            let name = format!("{side}{step}");
            let at = self.next(places.len());
            let row = self.next(places[at].len());
            let whose = places[at][0].replace(":1", "");
            match self.next(6) {
                0 => {
                    let place = places.remove(at);
                    places.insert(self.next(places.len() + 1), place);
                }
                1 if places.len() > 1 => drop(places.remove(at)),
                2 => places.insert(at, vec![format!("Žalm {name}:1"), format!("Žalm {name} x")]),
                // One more row, some of them after a cut.
                3 => {
                    let cut = if self.next(2) == 0 { "\n" } else { "" };
                    places[at].insert(row + 1, format!("{cut}{whose} {name}"));
                }
                _ if row > 0 => places[at][row] = format!("{whose} {name}"),
                _ => {}
            }
        }
    }
}

/// Whatever two devices do, no line is there twice, none of `mine` is lost,
/// every one stays in its place and no empty slide comes or goes.
#[test]
fn no_line_is_doubled_lost_or_moved_into_another_place() {
    let mut random = Random(7);
    for round in 0..5_000 {
        let base: Vec<Vec<String>> = (1..5)
            .map(|at| ["{}:1", "{} a", "{} b"].map(|row| row.replace("{}", &format!("Žalm {at}"))))
            .map(Vec::from)
            .collect();
        let mut sides = [base.clone(), base.clone()];
        random.change("1", &mut sides[0]);
        random.change("2", &mut sides[1]);
        let text = |places: &[Vec<String>]| {
            let places: Vec<String> = places.iter().map(|rows| rows.join("\n")).collect();
            places.join("\n\n")
        };
        let [base, mine, theirs] = [&base, &sides[0], &sides[1]].map(|side| text(side));
        let merged = merged(&base, &mine, &theirs);

        let all = format!("{round}\n{base}\n--\n{mine}\n--\n{theirs}\n==\n{merged}");
        let mut above = None;
        let mut place = "";
        let mut seen = std::collections::HashSet::new();
        for row in merged.split('\n').filter(|_| !merged.is_empty()) {
            if let Some(name) = row.strip_suffix(":1") {
                assert!(matches!(above, None | Some("")), "glued: {all}");
                place = name;
            } else if row.is_empty() {
                assert!(!matches!(above, None | Some("")), "an empty slide: {all}");
            } else {
                assert_eq!(row.rsplit_once(' ').unwrap().0, place, "strayed: {all}");
            }
            assert!(row.is_empty() || seen.insert(row), "twice: {all}");
            above = Some(row);
        }
        assert_ne!(above, Some(""), "an empty end: {all}");
        for row in mine
            .lines()
            .filter(|row| !base.lines().any(|old| old == *row))
        {
            assert!(seen.contains(row), "{row} lost: {all}");
        }
    }
}
