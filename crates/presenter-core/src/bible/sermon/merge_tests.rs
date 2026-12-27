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
    // Deleted here: its words go, what was added to it there stays.
    assert_eq!(merged(&base, TWO, &longer), all(&["Ján 3:16\nmore", TWO]));
    assert_eq!(merged(&base, TWO, &new), all(&["own", TWO]));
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

/// `(base, mine, theirs, both)`.
fn assert_all(cases: &[(&str, &str, &str, &str)]) {
    for (base, mine, theirs, both) in cases {
        assert_eq!(
            merged(base, mine, theirs),
            *both,
            "{base}\n-- mine\n{mine}\n-- theirs\n{theirs}"
        );
    }
}

#[test]
fn the_first_line_stays_whichever_lines_were_deleted() {
    assert_all(&[
        ("a\nb\nc", "b\nc", "a\nc", "c"),
        ("a\n\nb", "b", "a\nb", "b"),
        (
            "Téma\nPodtéma\nJán 3:16 (SEB)\nLebo",
            "Podtéma\nJán 3:16 (SEB)\nLebo",
            "Téma\nJán 3:16 (SEB)\nLebo",
            "Ján 3:16 (SEB)\nLebo",
        ),
    ]);
}

#[test]
fn an_empty_slide_stays_or_goes_by_itself_whatever_happens_beside_it() {
    let gap = "Ján 3:16\na\n\n\nx\ny\nz";
    assert_all(&[
        // Put in there while the next line was reworded here.
        (
            "Ján 3:16\na\n\n—\nTéma",
            "Ján 3:16\na\n\n—\nTéma dňa",
            "Ján 3:16\na\n\n\nTéma",
            "Ján 3:16\na\n\n\nTéma dňa",
        ),
        // Both deleted a line under it, or one did and the other reworded it.
        (
            gap,
            "Ján 3:16\na\n\n\ny\nz",
            "Ján 3:16\na\n\n\nx\nz",
            "Ján 3:16\na\n\n\nz",
        ),
        (
            gap,
            "Ján 3:16\na\n\n\nX\ny\nz",
            "Ján 3:16\na\n\n\ny\nz",
            "Ján 3:16\na\n\n\nX\ny\nz",
        ),
        // Deleted here, or put in by both.
        (
            gap,
            "Ján 3:16\na\n\n—\nx\ny\nz",
            &gap.replace('a', "A"),
            "Ján 3:16\nA\n\n—\nx\ny\nz",
        ),
        ("a\n\nb", "a\n\n\nb", "A\n\n\nb", "A\n\n\nb"),
        ("a\n\n\nb", "a\n\n\n\nb", "a\n\n\n\nb\nc", "a\n\n\n\nb\nc"),
    ]);
}

#[test]
fn a_cut_between_two_lines_stays_with_one_of_them() {
    let cut = "Ján 3:16\na\n\nx\ny\nz";
    assert_all(&[
        (
            cut,
            "Ján 3:16\na\n\ny\nz",
            "Ján 3:16\na\n\nx\nz",
            "Ján 3:16\na\n\nz",
        ),
        (
            cut,
            "Ján 3:16\na\n\nX\ny\nz",
            "Ján 3:16\na\n\ny\nz",
            "Ján 3:16\na\n\nX\ny\nz",
        ),
        // Made here, taken away there.
        ("a\nb\n\nc", "a\n\nb\n\nc", "a\nb\nc", "a\n\nb\nc"),
    ]);
}

#[test]
fn what_was_added_under_a_deleted_or_reworded_line_stays() {
    assert_all(&[
        ("a\n\nb", "a", "a\n\nb\n\nc", "a\n\nc"),
        (
            "Ján 3:16 (SEB)\na",
            "Ján 3:16 (ROH)\nr",
            "Ján 3:16 (SEB)\na\n\nnote",
            "Ján 3:16 (ROH)\nr\n\nnote",
        ),
        (
            "Ján 3:16 (SEB)\na",
            "Ján 3:16-17 (SEB)\n16 a\n17 b",
            "Ján 3:16 (SEB)\na\n\nnote",
            "Ján 3:16-17 (SEB)\n16 a\n\nnote\n17 b",
        ),
        (
            "Téma\ndňa\n\nJán 3:16\na",
            "Nová téma\nroka\n\nJán 3:16\na",
            "Téma\ndňa\ndnes\n\nJán 3:16\na",
            "Nová téma\nroka\ndnes\n\nJán 3:16\na",
        ),
    ]);
}

#[test]
fn a_place_this_device_wrote_in_stays_whole() {
    let base = "Ján 3:16\na\n\nRimanom 8:1-5\n1 b\n\n\n5 c";
    let mine = format!("{base}!");
    assert_eq!(merged(base, &mine, "Ján 3:16\na"), mine);
    // Another translation there, another word here: one passage, as it is here.
    assert_all(&[
        (
            "Ján 3:16 (SEB)\na",
            "Ján 3:16 (SEB)\nA",
            "Ján 3:16 (ROH)\nr",
            "Ján 3:16 (SEB)\nA",
        ),
        (
            "Ján 3:16-17 (SEB)\n16 a\n17 b",
            "Ján 3:16-17 (SEB)\n16 a\n17 B",
            "Ján 3:16-17 (ROH)\n16 r\n17 s\n\nJób 1:1\nc",
            "Ján 3:16-17 (SEB)\n16 a\n17 B\n\nJób 1:1\nc",
        ),
    ]);
}

#[test]
fn one_passage_never_stands_there_twice() {
    let base = "Ján 3:16 (SEB)\na";
    let more = "Ján 3:16-17 (SEB)\n16 a\n17 b";
    let reworded = "Ján 3:16 (SEB)\nA";
    let both = "Ján 3:16-17 (SEB)\n16 A\n17 b";
    assert_all(&[
        (base, more, reworded, both),
        (base, reworded, more, both),
        // Both added the next verse, or one of them the verse before.
        (
            base,
            more,
            &format!("{more}\n\nJób 1:1\nc"),
            &format!("{more}\n\nJób 1:1\nc"),
        ),
        (
            base,
            more,
            "Ján 3:15-16 (SEB)\n15 z\n16 a",
            "Ján 3:15-17 (SEB)\n15 z\n16 a\n17 b",
        ),
        // Another translation there, another passage reworded here.
        (
            "Ján 3:16 (SEB)\na\n\nJób 1:1\nc",
            "Ján 3:16 (SEB)\na\n\nJób 1:1\nC",
            "Ján 3:16 (ROH)\nr\n\nJób 1:1\nc",
            "Ján 3:16 (ROH)\nr\n\nJób 1:1\nC",
        ),
        // Its reference was corrected here, its words there.
        (
            "Ján 3:1\na\n\nJób 1:1\nc",
            "Ján 3:16\na\n\nJób 1:1\nc",
            "Ján 3:1\nA\n\nJób 1:1\nc",
            "Ján 3:16\nA\n\nJób 1:1\nc",
        ),
        // Both put the same in, one of them more.
        ("a", "a\nx", "a\nx\ny", "a\nx\ny"),
    ]);
}

#[test]
fn words_are_never_taken_for_the_same_words_of_another_place() {
    assert_eq!(
        merged(
            "Ján 3:16\namen\n\nŽalm 1:1\namen",
            "Žalm 1:1\namen\n\nJán 3:16\namen",
            "Ján 3:16\namen\n\nŽalm 1:1\nAMEN"
        ),
        "Žalm 1:1\nAMEN\n\nJán 3:16\namen"
    );
}

#[test]
fn what_is_being_typed_is_left_as_it_is() {
    assert_all(&[
        // A space, a new line, an empty slide, the sign of own words.
        ("a\n\nb", "a slovo \n\nb", "a\n\nB", "a slovo \n\nB"),
        ("a\n\nb", "a\n\nb\n", "A\n\nb", "A\n\nb\n"),
        ("a\n\nb", "a\n\nb\n\n\n", "A\n\nb", "A\n\nb\n\n\n"),
        (
            "Ján 3:16\nb",
            "Ján 3:16\nb\n\n—\n",
            "Ján 3:16\nB",
            "Ján 3:16\nB\n\n—\n",
        ),
        // The other device wrote under it.
        ("a", "a\n\n\n", "a\n\nb", "a\n\n\nb"),
    ]);
}
