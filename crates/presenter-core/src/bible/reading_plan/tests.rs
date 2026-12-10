use serde::Deserialize;

use super::*;
use crate::bible::resolver::BookStructure;

#[derive(Deserialize)]
struct BookDto {
    book: String,
    code: String,
    number: u16,
    chapters: Vec<ChapterDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    number: u16,
    verse_count: u16,
}

fn structure(json: &str) -> Versification {
    let books: Vec<BookDto> = serde_json::from_str(json).unwrap();
    Versification::new(
        books
            .into_iter()
            .map(|book| {
                let mut chapters = book.chapters;
                chapters.sort_by_key(|chapter| chapter.number);
                let mut verse_counts =
                    vec![0; usize::from(chapters.last().map_or(0, |c| c.number))];
                for chapter in chapters {
                    verse_counts[usize::from(chapter.number) - 1] = chapter.verse_count;
                }
                BookStructure {
                    code: book.code,
                    number: book.number,
                    name: book.book,
                    verse_counts,
                }
            })
            .collect(),
    )
}

/// SNV's `GET /bible/books?translation=slk-mil` (structure only: the Gospels).
fn mil() -> Versification {
    structure(include_str!("../resolver/testdata/structure-slk-mil.json"))
}

fn seb() -> Versification {
    structure(include_str!("../resolver/testdata/structure-slk-seb.json"))
}

fn plan() -> ReadingPlan {
    committed_plan("evanjelia-chronologicky").unwrap().unwrap()
}

fn bound() -> BoundPlan {
    let (mil, seb) = (mil(), seb());
    bind_plan(&plan(), &[("slk-mil", &mil), ("slk-seb", &seb)])
}

fn ch(chapter: u16, verse_start: u16, verse_end: u16) -> PassageChapter {
    PassageChapter {
        chapter,
        verse_start,
        verse_end,
    }
}

#[test]
fn the_committed_plan_has_59_days_in_date_order_and_8_weeks() {
    let plan = plan();
    assert_eq!(plan.source_codes(), ["slk-mil", "slk-seb"]);
    assert_eq!(plan.days.len(), 59);
    assert_eq!(plan.days[0].date.to_string(), "2027-01-01");
    assert_eq!(plan.days[58].date.to_string(), "2027-02-28");
    for (index, day) in plan.days.iter().enumerate() {
        assert_eq!(usize::from(day.day), index + 1);
        assert!(!day.refs.is_empty(), "day {} has no passage", day.day);
    }
    assert!(plan.days.windows(2).all(|w| w[0].date < w[1].date));
    assert_eq!(plan.weeks.len(), 8);
    assert_eq!((plan.weeks[0].first_day, plan.weeks[7].last_day), (1, 59));
    assert!(plan
        .weeks
        .windows(2)
        .all(|w| w[1].first_day == w[0].last_day + 1));
}

#[test]
fn every_reference_binds_in_mil_or_the_seb_with_no_leftover() {
    let (mil, seb) = (mil(), seb());
    let mut in_seb = Vec::new();
    for day in plan().days {
        for text in &day.refs {
            match bind_reference(text, &mil) {
                Ok(_) => {}
                Err(_) => {
                    let bound = bind_reference(text, &seb);
                    assert!(bound.is_ok(), "day {}: {text} → {bound:?}", day.day);
                    in_seb.push(text.clone());
                }
            }
        }
    }
    // Only the four passages outside the Gospels leave MIL.
    assert_eq!(
        in_seb,
        [
            "2Pt 1:16-18",
            "1Kor 11:23-25",
            "Skutky 1:3-12",
            "1Kor 15:5-8"
        ]
    );
}

#[test]
fn every_gospel_reference_also_binds_in_the_seb() {
    // A second structure: a typo that MIL's counts happen to allow would show here.
    let seb = seb();
    for day in plan().days {
        for text in &day.refs {
            assert!(
                bind_reference(text, &seb).is_ok(),
                "day {}: {text}",
                day.day
            );
        }
    }
}

#[test]
fn day_one_reads_four_passages_in_order_with_their_gospel_named() {
    let day = &bound().days[0];
    let labels: Vec<_> = day.passages.iter().map(|p| p.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Lukáš 1:1-4",
            "Ján 1:1-5, 9-14, 16-18",
            "Matúš 1:1-17",
            "Lukáš 3:23-38"
        ]
    );
    assert!(day
        .passages
        .iter()
        .all(|p| p.translation.as_deref() == Some("slk-mil")));
    assert_eq!(day.passages[1].book_code.as_deref(), Some("JHN"));
    assert_eq!(
        day.passages[1].chapters,
        [ch(1, 1, 5), ch(1, 9, 14), ch(1, 16, 18)]
    );
}

#[test]
fn a_cross_chapter_range_reads_every_chapter_between() {
    let mil = mil();
    let (book, label, chapters) = bind_reference("Ján 1:19-4:42", &mil).unwrap();
    assert_eq!((book.as_str(), label.as_str()), ("JHN", "Ján 1:19-4:42"));
    let john = mil.book("JHN").unwrap();
    assert_eq!(
        chapters,
        [
            ch(1, 19, john.verse_count(1).unwrap()),
            ch(2, 1, john.verse_count(2).unwrap()),
            ch(3, 1, john.verse_count(3).unwrap()),
            ch(4, 1, 42)
        ]
    );
}

#[test]
fn a_half_verse_reads_the_whole_verse_and_keeps_its_label() {
    let (book, label, chapters) = bind_reference("Mk 10:1a", &mil()).unwrap();
    assert_eq!((book.as_str(), label.as_str()), ("MRK", "Marek 10:1a"));
    assert_eq!(chapters, [ch(10, 1, 1)]);
}

#[test]
fn a_passage_outside_the_gospels_comes_from_the_seb() {
    let last = &bound().days[58];
    let found: Vec<_> = last
        .passages
        .iter()
        .map(|p| (p.label.as_str(), p.translation.as_deref().unwrap()))
        .collect();
    assert_eq!(found[0].1, "slk-seb");
    assert!(found[0].0.ends_with(" 1:3-12"), "{found:?}");
    assert_eq!(found[1], ("Marek 16:19-20", "slk-mil"));
    assert_eq!(found[3].1, "slk-seb");
}

#[test]
fn a_reference_no_translation_has_is_kept_unbound() {
    let mil = mil();
    let passage = bind_passage("Skutky 1:3-12", &[("slk-mil", &mil)]);
    assert_eq!(passage.label, "Skutky 1:3-12");
    assert_eq!((passage.translation, passage.book_code), (None, None));
    assert!(passage.chapters.is_empty());
}

#[test]
fn refused_shapes() {
    let mil = mil();
    assert_eq!(bind_reference("Lk", &mil), Err(PlanRefError::Shape));
    assert_eq!(bind_reference("Lk 99:1", &mil), Err(PlanRefError::NotFound));
    assert!(matches!(
        bind_reference("Lk 4:15 poznámka", &mil),
        Err(PlanRefError::Leftover(_))
    ));
}

#[test]
fn the_trailing_semicolon_of_day_58_adds_no_passage() {
    assert_eq!(plan().days[57].refs.len(), 13);
    assert_eq!(bound().days[57].passages.len(), 13);
}

#[test]
fn the_bound_plan_is_camel_case_json() {
    let json = serde_json::to_value(bound()).unwrap();
    let first = &json["days"][0]["passages"][0];
    assert_eq!(first["bookCode"], "LUK");
    assert_eq!(first["chapters"][0]["verseStart"], 1);
    assert_eq!(json["weeks"][0]["firstDay"], 1);
    assert_eq!(json["days"][0]["date"], "2027-01-01");
}

#[test]
fn an_unknown_plan_id_is_none() {
    assert_eq!(committed_plan("nothing"), Ok(None));
}
