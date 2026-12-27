//! Two devices write one sermon: what each of them wrote stays, in its place.

use super::super::document::{Block, Document};
use super::super::place::Place;
use super::merged;
use super::side::{Id, Side};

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

/// The cases `(base, mine, theirs, both)` that do not end as `both`.
fn wrong(cases: &[(&str, &str, &str, &str)]) -> String {
    let result = |(base, mine, theirs, both): &(&str, &str, &str, &str)| {
        let now = merged(base, mine, theirs);
        (now != *both).then(|| {
            format!("{base}\n-- mine\n{mine}\n-- theirs\n{theirs}\n-- both\n{both}\n-- is\n{now}\n")
        })
    };
    cases.iter().filter_map(result).collect()
}

#[test]
fn the_first_line_stays_whichever_lines_were_deleted() {
    assert_eq!(
        wrong(&[
            ("a\nb\nc", "b\nc", "a\nc", "c"),
            ("a\n\nb", "b", "a\nb", "b"),
            (
                "Téma\nPodtéma\nJán 3:16 (SEB)\nLebo",
                "Podtéma\nJán 3:16 (SEB)\nLebo",
                "Téma\nJán 3:16 (SEB)\nLebo",
                "Ján 3:16 (SEB)\nLebo",
            ),
        ]),
        ""
    );
}

#[test]
fn an_empty_slide_stays_or_goes_by_itself_whatever_happens_beside_it() {
    let gap = "Ján 3:16\na\n\n\nx\ny\nz";
    assert_eq!(
        wrong(&[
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
        ]),
        ""
    );
}

#[test]
fn a_cut_between_two_lines_stays_with_one_of_them() {
    let cut = "Ján 3:16\na\n\nx\ny\nz";
    assert_eq!(
        wrong(&[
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
        ]),
        ""
    );
}

#[test]
fn what_was_added_under_a_deleted_or_reworded_line_stays() {
    assert_eq!(
        wrong(&[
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
        ]),
        ""
    );
}

#[test]
fn a_place_this_device_wrote_in_stays_whole() {
    let base = "Ján 3:16\na\n\nRimanom 8:1-5\n1 b\n\n\n5 c";
    let mine = format!("{base}!");
    assert_eq!(merged(base, &mine, "Ján 3:16\na"), mine);
    // Another translation there, another word here: one passage, as it is here.
    assert_eq!(
        wrong(&[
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
        ]),
        ""
    );
}

#[test]
fn one_passage_never_stands_there_twice() {
    let base = "Ján 3:16 (SEB)\na";
    let more = "Ján 3:16-17 (SEB)\n16 a\n17 b";
    let reworded = "Ján 3:16 (SEB)\nA";
    let both = "Ján 3:16-17 (SEB)\n16 A\n17 b";
    assert_eq!(
        wrong(&[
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
        ]),
        ""
    );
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
    assert_eq!(
        wrong(&[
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
        ]),
        ""
    );
}

/// Another pause, another change of the other device: a space is one space.
#[test]
fn a_space_at_the_end_never_grows() {
    let mut mine = "x\n\na slovo ".to_string();
    let mut base = "x\n\na".to_string();
    for word in ["X", "Y", "Z"] {
        let theirs = format!("{word}\n\na");
        mine = merged(&base, &mine, &theirs);
        assert_eq!(mine, format!("{word}\n\na slovo "));
        base = theirs;
    }
}

/// `one` and `other` changed `base` in different topics: whichever of them is
/// this device, both texts stay to the letter.
#[test]
fn what_two_devices_type_in_different_topics_stays_to_the_letter() {
    let own = "Ján 3:16 (SEB)\nLebo\n\n—\nTéma dva\nprvá myšlienka\ndruhá";
    let psalm = "x\n\nŽalm 2:1-3 (SEB)\n1 Prečo\n\n2 Králi\n3 Potrhajme\n\nKoniec";
    let topics = "A\n\n\nB\n\n\nC";
    type Change = (&'static str, &'static str);
    let cases: &[(&str, Change, Change)] = &[
        // The caret waits behind a space or on an empty row.
        ("x\n\na", ("a", "a slovo "), ("x", "X")),
        ("x\n\na", ("a", "a\n"), ("x", "X")),
        ("x\n\na", ("a", "a\n\n\n"), ("x", "X")),
        ("x\n\na\n\nb", ("a", "a slovo "), ("b", "B")),
        ("Úvod\n\nb", ("Úvod", "\nÚvod"), ("b", "B")),
        // The sign of own words, its topic not written yet.
        (own, ("Lebo\n", "Lebo\n\n\n"), ("druhá", "tretia")),
        (own, ("Lebo\n", "Lebo\n\n"), ("druhá", "tretia")),
        (own, ("Lebo\n", "Lebo\n\n—\n\n"), ("druhá", "tretia")),
        // A verse emptied to be written anew, and its number left there.
        (psalm, ("1 Prečo\n", "\n"), ("x", "X")),
        (psalm, ("1 Prečo\n", "1 \n"), ("x", "X")),
        (psalm, ("(SEB)\n", "(SEB)\n\n"), ("x", "X")),
        // A reference in the middle of being written, or its line deleted.
        (psalm, ("2:1-3", "2:1-"), ("Králi", "Králi zeme")),
        (
            psalm,
            ("2:1-3", "2:1-"),
            ("Potrhajme", "Potrhajme\npoznámka"),
        ),
        (psalm, ("Žalm 2:1-3 (SEB)\n", ""), ("Králi", "Králi zeme")),
        // The same words, or the same passage, in two topics.
        (topics, ("A", "A\nAmen"), ("C", "C\nAmen")),
        (
            topics,
            ("A", "A\n\nJán 3:16 (SEB)\nLebo"),
            ("C", "C\n\nJán 3:16 (SEB)\nLebo"),
        ),
    ];
    for (base, (was, one), (held, other)) in cases {
        let one = |text: &str| text.replacen(was, one, 1);
        let other = |text: &str| text.replacen(held, other, 1);
        let both = one(&other(base));
        assert_eq!(
            merged(base, &one(base), &other(base)),
            both,
            "{base}\n--\n{both}"
        );
        assert_eq!(
            merged(base, &other(base), &one(base)),
            both,
            "{base}\n--\n{both}"
        );
    }
}

/// One slide of a passage was moved away or parted from it and has its own
/// reference now; the words written under it meanwhile are its words.
#[test]
fn words_written_in_a_slide_go_where_the_slide_goes() {
    let base = "Žalm 1:1-9\n1 a\n\n\n2 b\n\nJób 1:1\nc";
    let written = base.replace("2 b", "2 b\nnew");
    let moved = "Žalm 1:1-9\n1 a\n\nJób 1:1\nc\n\nŽalm 1:1-9\n2 b";
    let both = format!("{moved}\nnew");
    assert_eq!(merged(base, &written, moved), both);
    assert_eq!(merged(base, moved, &written), both);
    // Späť of the move.
    assert_eq!(merged(moved, base, &both), written);
}

/// The other device deleted a topic with its empty slide, here a word was
/// written in it: the topic stays as it is here.
#[test]
fn the_empty_slide_after_a_topic_that_stays_stays_too() {
    let base = "T1\n\n\nJán 3:16 (SEB)\nLebo\n\n\nT3";
    let mine = base.replace("Lebo", "Lebo tak");
    assert_eq!(merged(base, &mine, "T1\n\n\nT3"), mine);
}

/// A verse written under own words, away from its passage, stays there
/// whatever the other device does elsewhere, and is the same verse.
#[test]
fn a_verse_written_in_another_topic_stays_in_it() {
    let topics =
        "Žalm 1:1-5 (SEB)\n1 prvý\n\n\nTéma\n\n\nJán 3:16 (SEB)\nverš\n\n\nMarek 1:1 (SEB)\niný";
    let written = |text: &str| text.replace("Téma", "Téma\n\n\n3 tretí");
    let away = |text: &str| text.replace("Téma", "Téma\n\n\nŽalm 1:1-5 (SEB)\n3 tretí");
    let spaced = topics.replace("verš", "verš ");
    let ordered =
        "Žalm 1:1-5 (SEB)\n1 prvý\n\n\nTéma\n\n\nMarek 1:1 (SEB)\niný\n\n\nJán 3:16 (SEB)\nverš";
    let above = topics.replace("Téma", "Ján 3:1-4 (SEB)\n1 iný\n\n\nTéma");
    let gone = topics.replace("Žalm 1:1-5 (SEB)\n1 prvý\n\n\n", "");
    let more = topics.replace("Žalm 1:1-5 (SEB)", "Žalm 1:1 (SEB)");
    let own = more.replace("Téma", "Téma\n\n\n2 veci");
    let next = more.replace(
        "Žalm 1:1 (SEB)\n1 prvý",
        "Žalm 1:1-2 (SEB)\n1 prvý\n2 druhý",
    );
    assert_eq!(
        wrong(&[
            // Only a space here, or another order of other topics.
            (topics, &spaced, &written(topics), &written(&spaced)),
            (topics, ordered, &written(topics), &written(ordered)),
            // Another passage put in above it, or its own one deleted.
            (topics, &above, &written(topics), &away(&above)),
            (topics, &gone, &written(topics), &away(&gone)),
            // Own words that begin with a number are no verse.
            (
                &more,
                &next,
                &own,
                &next.replace("Téma", "Téma\n\n\n—\n2 veci"),
            ),
        ]),
        ""
    );
}

/// New words over a line the other device deleted are new words. The empty
/// slide it deleted goes.
#[test]
fn what_was_written_over_a_deleted_line_stays() {
    let base = "Úvod\n\n\nTéma";
    let anew = "Úvod\n\n\nCelkom nový bod";
    let both = "Úvod\n\nCelkom nový bod";
    assert_eq!(
        wrong(&[(base, "Úvod", anew, both), (base, anew, "Úvod", both)]),
        ""
    );
}

/// One row of a random sermon.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Line {
    /// The row it is, whatever it says now.
    name: String,
    /// The device that reworded it last.
    by: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Words { cut: bool },
    EmptySlide,
}

impl Line {
    fn new(name: String, kind: Kind) -> Self {
        Self { name, by: "", kind }
    }

    fn says(&self) -> String {
        format!("{}{}", self.name, self.by)
    }

    fn has_words(&self) -> bool {
        self.kind != Kind::EmptySlide
    }
}

/// A chapter of the Psalms (`None` = own words) and its lines.
type Piece = (Option<u16>, Vec<Line>);

struct Random(u32);

/// Enough for every kind of change to meet every other; millions were tried when
/// the merge was written.
const ROUNDS: usize = 5_000;

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.0 >> 16) as usize % below
    }

    fn words(&mut self) -> Kind {
        Kind::Words {
            cut: self.next(3) == 0,
        }
    }

    fn sermon(&mut self) -> Vec<Piece> {
        let mut sermon = Vec::new();
        for at in 1..=2 + self.next(4) as u16 {
            let mut lines = Vec::new();
            for row in 1..=1 + self.next(3) {
                if row > 1 && self.next(5) == 0 {
                    lines.push(Line::new(format!("gap{at}{row}"), Kind::EmptySlide));
                }
                lines.push(Line::new(format!("r{at}{row}"), self.words()));
            }
            if self.next(3) == 0 {
                lines.push(Line::new(format!("gap{at}"), Kind::EmptySlide));
            }
            sermon.push(((self.next(4) > 0).then_some(at), lines));
        }
        sermon
    }

    /// What one device does; `side` is in the names of its new rows. `true` =
    /// it moved something.
    fn change(&mut self, side: &'static str, sermon: &mut Vec<Piece>) -> bool {
        let mut moved = false;
        for step in 0..=self.next(4) {
            let at = self.next(sermon.len());
            let name = format!("{side}{step}");
            let several = sermon.len() > 1;
            let lines = &mut sermon[at].1;
            let row = self.next(lines.len());
            match self.next(8) {
                0 => {
                    let piece = sermon.remove(at);
                    sermon.insert(self.next(sermon.len() + 1), piece);
                    moved = true;
                }
                1 if several => drop(sermon.remove(at)),
                2 => {
                    let chapter = if side == "a" { 100 } else { 110 } + step as u16;
                    let place = (self.next(3) > 0).then_some(chapter);
                    sermon.insert(at, (place, vec![Line::new(name, self.words())]));
                }
                3 => lines.insert(row + 1, Line::new(name, self.words())),
                4 => lines.insert(row + 1, Line::new(name, Kind::EmptySlide)),
                5 if lines.iter().filter(|line| line.has_words()).count() > 1 => {
                    lines.remove(row);
                }
                _ => lines[row].by = side,
            }
        }
        moved
    }
}

/// Every second chapter has several verses: its first rows are numbered.
fn text(sermon: &[Piece]) -> String {
    let mut document = Document::default();
    for (chapter, lines) in sermon {
        let several = chapter.is_some_and(|chapter| chapter % 2 == 0);
        let place = chapter.map(|chapter| {
            let last = if several { 9 } else { 1 };
            let place = Place::read(&format!("Žalm {chapter}:1-{last}")).unwrap();
            document.places.push(place);
            document.places.len() - 1
        });
        let mut open = false;
        let mut verse = 1;
        for line in lines {
            let Kind::Words { cut } = line.kind else {
                document.blocks.push(Block::Empty);
                open = false;
                continue;
            };
            let number = line.name.strip_prefix('r').and_then(|name| name.get(1..));
            let mut words = line.says();
            if let Some(number) = number.filter(|_| several) {
                verse = number.parse().unwrap();
                words = format!("{number} {words}");
            }
            match document.blocks.last_mut() {
                Some(Block::Own(text) | Block::Verses { text, .. }) if open && !cut => {
                    text.push('\n');
                    text.push_str(&words);
                }
                _ => document.blocks.push(match place {
                    Some(place) => Block::Verses {
                        place,
                        verse,
                        text: words,
                    },
                    None => Block::Own(words),
                }),
            }
            open = true;
        }
    }
    document.text()
}

/// A row that says something: its words, chapter and verse.
type Said = (String, Option<u16>, u16);

/// The rows of a text, and how many empty slides it has.
fn said(text: &str) -> (Vec<Said>, usize) {
    let side = Side::new(text, Id::Base);
    let rows = side.ids.iter().filter_map(|id| side.row(*id));
    let said = rows.filter_map(|row| {
        let chapter = row.place.map(|place| side.places[&place].chapter);
        Some((row.words.clone()?, chapter, row.verse))
    });
    let said: Vec<Said> = said.collect();
    let gaps = side.ids.len() - said.len();
    (said, gaps)
}

fn lines(sermon: &[Piece]) -> impl Iterator<Item = &Line> {
    sermon.iter().flat_map(|(_, lines)| lines)
}

fn find(sermon: &[Piece], name: &str) -> Option<Line> {
    lines(sermon).find(|line| line.name == name).cloned()
}

/// Whatever two devices do: nothing either of them wrote is lost, unless both
/// changed the same row; no row is there twice, none stands under another
/// reference or verse, and empty slides neither appear nor get lost.
#[test]
fn nothing_is_lost_doubled_or_moved_into_another_place() {
    let mut random = Random(7);
    for round in 0..ROUNDS {
        let base = random.sermon();
        let (mut mine, mut theirs) = (base.clone(), base.clone());
        let moved = random.change("a", &mut mine) | random.change("b", &mut theirs);
        let [was, here, there] = [&base, &mine, &theirs].map(|side| text(side));
        let both = merged(&was, &here, &there);
        let all = format!("{round}\n{was}\n-- mine\n{here}\n-- theirs\n{there}\n==\n{both}");
        let (rows, gaps) = said(&both);
        let count = |says: &str| rows.iter().filter(|(row, ..)| row == says).count();

        // Rows both devices changed: theirs may be lost, one for each.
        let mut both_changed = 0;
        // Beside a deleted row, or own words written anew, two readings of an
        // empty slide are right.
        let mut unsure = 0;
        for line in lines(&base) {
            let sides = [&mine, &theirs].map(|side| find(side, &line.name));
            let [here, there] = sides.each_ref().map(|side| side.as_ref() != Some(line));
            unsure += usize::from(here || there);
            if !line.has_words() {
                continue;
            }
            both_changed += usize::from(here && there);
            if !here && !there {
                assert_eq!(
                    count(&line.says()),
                    1,
                    "{} lost or doubled: {all}",
                    line.name
                );
            }
            // Moved and written anew it may be taken for another row; both stay.
            let most = 1 + usize::from(moved && there);
            let forms = ["", "a", "b"].map(|by| count(&format!("{}{by}", line.name)));
            assert!(
                forms.iter().sum::<usize>() <= most,
                "{} twice: {all}",
                line.name
            );
        }
        let changed =
            |line: &&Line| line.has_words() && find(&base, &line.name).as_ref() != Some(line);
        let mut lost = 0;
        for (side, text, is_mine) in [(&mine, &here, true), (&theirs, &there, false)] {
            let (written, _) = said(text);
            for line in lines(side).filter(changed) {
                let row = written
                    .iter()
                    .find(|(words, ..)| *words == line.says())
                    .unwrap();
                match count(&row.0) {
                    0 if !is_mine => lost += 1,
                    1 => assert!(rows.contains(row), "{row:?} is elsewhere: {all}"),
                    count => panic!("{row:?} {count} times: {all}"),
                }
            }
        }
        assert!(lost <= both_changed, "{lost} lost of {both_changed}: {all}");

        let new_gaps = |side: &[Piece]| {
            let gaps = lines(side).filter(|line| !line.has_words());
            gaps.filter(|line| find(&base, &line.name).is_none())
                .count()
        };
        let stayed = lines(&base).filter(|line| {
            !line.has_words()
                && [&mine, &theirs]
                    .iter()
                    .all(|side| find(side, &line.name).is_some())
        });
        let (stayed, here, there) = (stayed.count(), new_gaps(&mine), new_gaps(&theirs));
        let range =
            (stayed + here.max(there)).saturating_sub(unsure)..=stayed + here + there + unsure;
        assert!(
            range.contains(&gaps),
            "{gaps} empty slides, not {range:?}: {all}"
        );
    }
}
