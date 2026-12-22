use super::{chapter_years, span, years_label, Years, TABLE};
use crate::bible::canonical_book_by_code;

fn label(book: &str, chapter: u16) -> Option<String> {
    chapter_years(book, chapter).map(years_label)
}

#[test]
fn known_chapters_have_their_years() {
    assert_eq!(label("GEN", 12).as_deref(), Some("okolo 2091 pred Kr."));
    assert_eq!(
        label("JOS", 9).as_deref(),
        Some("okolo 1406 – 1400 pred Kr.")
    );
    assert_eq!(label("1KI", 1).as_deref(), Some("okolo 970 pred Kr."));
    assert_eq!(
        label("LUK", 2).as_deref(),
        Some("okolo 5 pred Kr. – 8 po Kr.")
    );
    assert_eq!(label("MAT", 28).as_deref(), Some("okolo 30 po Kr."));
}

#[test]
fn no_year_is_guessed_where_the_bible_gives_no_hold() {
    for (book, chapter) in [("GEN", 6), ("JOB", 1), ("PSA", 60), ("JOL", 3), ("XXX", 1)] {
        assert_eq!(chapter_years(book, chapter), None, "{book} {chapter}");
    }
    assert_eq!(chapter_years("JOS", 25), None, "no such chapter");
    assert_eq!(chapter_years("JOS", 0), None);
}

#[test]
fn a_span_runs_from_the_first_to_the_last_mention() {
    let gibeon = [("JOS", 9), ("PSA", 60), ("2SA", 2), ("NEH", 7)];
    let years = span(gibeon).expect("years");
    assert_eq!(years_label(years), "okolo 1406 – 444 pred Kr.");
    assert_eq!(span([("PSA", 60)]), None);
    assert_eq!(span([]), None);
}

#[test]
fn the_table_is_whole_and_in_order() {
    let mut last: Option<(&str, u16)> = None;
    for &(book, from, to, years) in TABLE {
        assert!(canonical_book_by_code(book).is_some(), "{book}");
        assert!(from >= 1 && from <= to, "{book} {from}-{to}");
        let before = last
            .filter(|(code, _)| *code == book)
            .map_or(0, |(_, to)| to);
        assert_eq!(from, before + 1, "{book} {from}: a gap or an overlap");
        last = Some((book, to));
        if let Some((start, end)) = years {
            assert!(start <= end && start != 0 && end != 0, "{book} {from}");
        }
    }
    for book in 1..=66 {
        let code = crate::bible::canonical_book_by_number(book)
            .expect("book")
            .code;
        assert!(TABLE.iter().any(|row| row.0 == code), "{code} is missing");
    }
}

#[test]
fn one_year_says_it_once() {
    assert_eq!(years_label(Years { from: 57, to: 57 }), "okolo 57 po Kr.");
}
