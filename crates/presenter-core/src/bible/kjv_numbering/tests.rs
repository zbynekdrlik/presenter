//! The real verse counts of the KJV, the SEB and Roháček (counts only, read
//! from the modules' structure, never their text) for the books where they
//! differ in each way the module handles.

use super::*;

const KJV_GEN: &[u16] = &[
    31, 25, 24, 26, 32, 22, 24, 22, 29, 32, 32, 20, 18, 24, 21, 16, 27, 33, 38, 18, 34, 24, 20, 67,
    34, 35, 46, 22, 35, 43, 55, 32, 20, 31, 29, 43, 36, 30, 23, 23, 57, 38, 34, 34, 28, 34, 31, 22,
    33, 26,
];
const SEB_GEN: &[u16] = &[
    31, 25, 24, 26, 32, 22, 24, 22, 29, 32, 32, 20, 18, 24, 21, 16, 27, 33, 38, 18, 34, 24, 20, 67,
    34, 35, 46, 22, 35, 43, 54, 33, 20, 31, 29, 43, 36, 30, 23, 23, 57, 38, 34, 34, 28, 34, 31, 22,
    33, 26,
];
const KJV_JOL: &[u16] = &[20, 32, 21];
const SEB_JOL: &[u16] = &[20, 27, 5, 21];
const KJV_MAL: &[u16] = &[14, 17, 18, 6];
const SEB_MAL: &[u16] = &[14, 17, 24];
const KJV_PSA: &[u16] = &[
    6, 12, 8, 8, 12, 10, 17, 9, 20, 18, 7, 8, 6, 7, 5, 11, 15, 50, 14, 9, 13, 31, 6, 10, 22, 12,
    14, 9, 11, 12, 24, 11, 22, 22, 28, 12, 40, 22, 13, 17, 13, 11, 5, 26, 17, 11, 9, 14, 20, 23,
    19, 9, 6, 7, 23, 13, 11, 11, 17, 12, 8, 12, 11, 10, 13, 20, 7, 35, 36, 5, 24, 20, 28, 23, 10,
    12, 20, 72, 13, 19, 16, 8, 18, 12, 13, 17, 7, 18, 52, 17, 16, 15, 5, 23, 11, 13, 12, 9, 9, 5,
    8, 28, 22, 35, 45, 48, 43, 13, 31, 7, 10, 10, 9, 8, 18, 19, 2, 29, 176, 7, 8, 9, 4, 8, 5, 6, 5,
    6, 8, 8, 3, 18, 3, 3, 21, 26, 9, 8, 24, 13, 10, 7, 12, 15, 21, 10, 20, 14, 9, 6,
];
const SEB_PSA: &[u16] = &[
    6, 12, 9, 9, 13, 11, 18, 10, 21, 18, 7, 9, 6, 7, 5, 11, 15, 51, 15, 10, 14, 32, 6, 10, 22, 12,
    14, 9, 11, 13, 25, 11, 22, 23, 28, 13, 40, 23, 14, 18, 14, 12, 5, 27, 18, 12, 10, 15, 21, 23,
    21, 11, 7, 9, 24, 14, 12, 12, 18, 14, 9, 13, 12, 11, 14, 20, 8, 36, 37, 6, 24, 20, 28, 23, 11,
    13, 21, 72, 13, 20, 17, 8, 19, 13, 14, 17, 7, 19, 53, 17, 16, 16, 5, 23, 11, 13, 12, 9, 9, 5,
    8, 29, 22, 35, 45, 48, 43, 14, 31, 7, 10, 10, 9, 8, 18, 19, 2, 29, 176, 7, 8, 9, 4, 8, 5, 6, 5,
    6, 8, 8, 3, 18, 3, 3, 21, 26, 9, 8, 24, 14, 10, 8, 12, 15, 21, 10, 20, 14, 9, 6,
];
/// Roháček's Psalms: the SEB's titles, and Ps 104 one verse longer (a split).
fn roh_psa() -> Vec<u16> {
    let mut counts = SEB_PSA.to_vec();
    counts[103] = 36;
    counts
}
const KJV_1SA: &[u16] = &[
    28, 36, 21, 22, 12, 21, 17, 22, 27, 27, 15, 25, 23, 52, 35, 23, 58, 30, 24, 42, 15, 23, 29, 22,
    44, 25, 12, 25, 11, 31, 13,
];
const SEB_1SA: &[u16] = &[
    28, 36, 21, 22, 12, 21, 17, 22, 27, 27, 15, 25, 23, 52, 35, 23, 58, 30, 24, 42, 16, 23, 28, 23,
    44, 25, 12, 25, 11, 31, 13,
];
const KJV_NUM: &[u16] = &[
    54, 34, 51, 49, 31, 27, 89, 26, 23, 36, 35, 16, 33, 45, 41, 50, 13, 32, 22, 29, 35, 41, 30, 25,
    18, 65, 23, 31, 40, 16, 54, 42, 56, 29, 34, 13,
];
const SEB_NUM: &[u16] = &[
    54, 34, 51, 49, 31, 27, 89, 26, 23, 36, 35, 16, 33, 45, 41, 35, 28, 32, 22, 29, 35, 41, 30, 25,
    19, 65, 23, 31, 39, 17, 54, 42, 56, 29, 34, 13,
];

fn book<'a>(book_code: &'a str, kjv: &'a [u16], other: &'a [u16]) -> BookCounts<'a> {
    BookCounts {
        book_code,
        kjv,
        other,
    }
}

fn at(chapter: u16, verse: u16) -> Option<Mapped> {
    Some(Mapped::verse(chapter, verse))
}

#[test]
fn joel_3_of_the_kjv_is_joel_4_of_the_seb() {
    let joel = book("JOL", KJV_JOL, SEB_JOL);
    assert_eq!(joel.kjv_to_other((1, 20)), at(1, 20));
    assert_eq!(joel.kjv_to_other((2, 27)), at(2, 27));
    assert_eq!(joel.kjv_to_other((2, 28)), at(3, 1));
    assert_eq!(joel.kjv_to_other((2, 32)), at(3, 5));
    assert_eq!(joel.kjv_to_other((3, 8)), at(4, 8));
    assert_eq!(joel.kjv_to_other((3, 21)), at(4, 21));
    assert_eq!(joel.other_to_kjv((3, 1)), Some((2, 28)));
    assert_eq!(joel.other_to_kjv((4, 8)), Some((3, 8)));
}

#[test]
fn malachi_4_of_the_kjv_ends_malachi_3_of_the_seb() {
    let malachi = book("MAL", KJV_MAL, SEB_MAL);
    assert_eq!(malachi.kjv_to_other((3, 18)), at(3, 18));
    assert_eq!(malachi.kjv_to_other((4, 1)), at(3, 19));
    assert_eq!(malachi.kjv_to_other((4, 6)), at(3, 24));
    assert_eq!(malachi.other_to_kjv((3, 24)), Some((4, 6)));
}

#[test]
fn a_moved_chapter_boundary_keeps_the_verse() {
    let genesis = book("GEN", KJV_GEN, SEB_GEN);
    assert_eq!(genesis.kjv_to_other((31, 54)), at(31, 54));
    assert_eq!(genesis.kjv_to_other((31, 55)), at(32, 1));
    assert_eq!(genesis.kjv_to_other((32, 1)), at(32, 2));
    assert_eq!(genesis.kjv_to_other((32, 32)), at(32, 33));
    assert_eq!(genesis.kjv_to_other((33, 1)), at(33, 1));
    let numbers = book("NUM", KJV_NUM, SEB_NUM);
    assert_eq!(numbers.kjv_to_other((16, 36)), at(17, 1));
    assert_eq!(numbers.kjv_to_other((29, 40)), at(30, 1));
    assert_eq!(numbers.other_to_kjv((17, 1)), Some((16, 36)));
}

#[test]
fn a_titled_psalm_shifts_by_its_title_and_verse_1_takes_the_title() {
    let psalms = book("PSA", KJV_PSA, SEB_PSA);
    // Ps 60: a two-verse title.
    assert_eq!(
        psalms.kjv_to_other((60, 1)),
        Some(Mapped {
            chapter: 60,
            verse: 1,
            verse_end: Some(3),
        })
    );
    assert_eq!(psalms.kjv_to_other((60, 8)), at(60, 10));
    assert_eq!(psalms.kjv_to_other((60, 12)), at(60, 14));
    // Ps 3: a one-verse title.
    assert_eq!(psalms.kjv_to_other((3, 8)), at(3, 9));
    // Ps 23: the title is inside verse 1 in both.
    assert_eq!(psalms.kjv_to_other((23, 4)), at(23, 4));
    assert_eq!(psalms.other_to_kjv((60, 10)), Some((60, 8)));
    assert_eq!(psalms.other_to_kjv((60, 2)), Some((60, 1)));
    assert_eq!(psalms.other_to_kjv((60, 1)), Some((60, 1)));
}

#[test]
fn a_psalm_without_a_title_keeps_its_numbers_when_longer() {
    let roh = roh_psa();
    let psalms = book("PSA", KJV_PSA, &roh);
    assert_eq!(psalms.kjv_to_other((104, 1)), at(104, 1));
    assert_eq!(psalms.kjv_to_other((104, 35)), at(104, 35));
    assert_eq!(psalms.kjv_to_other((60, 8)), at(60, 10));
}

#[test]
fn an_unbalanced_split_keeps_the_chapter_and_the_next_pair_still_moves() {
    // SEB 1 Sam 21 has a verse more (KJV 20:42b), 22 is equal, 23/24 move.
    let samuel = book("1SA", KJV_1SA, SEB_1SA);
    assert_eq!(samuel.kjv_to_other((21, 15)), at(21, 15));
    assert_eq!(samuel.kjv_to_other((22, 1)), at(22, 1));
    assert_eq!(samuel.kjv_to_other((23, 29)), at(24, 1));
    assert_eq!(samuel.kjv_to_other((24, 22)), at(24, 23));
}

#[test]
fn identical_books_and_bad_input() {
    let joel = book("JOL", KJV_JOL, KJV_JOL);
    assert_eq!(joel.kjv_to_other((2, 28)), at(2, 28));
    assert_eq!(joel.other_to_kjv((2, 28)), Some((2, 28)));
    let joel = book("JOL", KJV_JOL, SEB_JOL);
    assert_eq!(joel.kjv_to_other((0, 1)), None);
    assert_eq!(joel.kjv_to_other((2, 0)), None);
    assert_eq!(joel.kjv_to_other((2, 33)), None);
    assert_eq!(joel.kjv_to_other((4, 1)), None);
    assert_eq!(joel.other_to_kjv((3, 6)), None);
    let empty = book("JOL", KJV_JOL, &[]);
    assert_eq!(empty.kjv_to_other((1, 1)), None);
}

#[test]
fn a_missing_chapter_on_the_other_side_has_no_counterpart() {
    // A partial translation: its Joel 3 has no verses.
    let joel = book("JOL", KJV_JOL, &[20, 32, 0]);
    assert_eq!(joel.kjv_to_other((3, 1)), None);
    assert_eq!(joel.kjv_to_other((2, 1)), at(2, 1));
}

#[test]
fn the_exact_mapping_never_clamps_a_verse_into_its_neighbour() {
    // A join no count locates: the other side's chapter is a verse shorter.
    let joined = book("ACT", &[41, 30], &[40, 30]);
    assert_eq!(joined.kjv_to_other((1, 41)), at(1, 40), "a chip clamps");
    assert_eq!(
        joined.kjv_to_other_exact((1, 41)),
        None,
        "a reader does not"
    );
    assert_eq!(joined.kjv_to_other_exact((1, 40)), at(1, 40));
    assert_eq!(joined.kjv_to_other_exact((2, 30)), at(2, 30));
    // Every shape that places a verse exactly maps as the clamping one does.
    let joel = book("JOL", KJV_JOL, SEB_JOL);
    assert_eq!(joel.kjv_to_other_exact((2, 28)), at(3, 1));
    assert_eq!(joel.kjv_to_other_exact((3, 8)), at(4, 8));
    let malachi = book("MAL", KJV_MAL, SEB_MAL);
    assert_eq!(malachi.kjv_to_other_exact((4, 6)), at(3, 24));
    let psalms = book("PSA", KJV_PSA, SEB_PSA);
    assert_eq!(
        psalms.kjv_to_other_exact((60, 1)),
        Some(Mapped {
            chapter: 60,
            verse: 1,
            verse_end: Some(3),
        })
    );
    assert_eq!(psalms.kjv_to_other_exact((60, 8)), at(60, 10));
}
