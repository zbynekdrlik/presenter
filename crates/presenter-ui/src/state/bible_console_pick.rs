//! The verse console's passage selectors (#1025, owner 2.12.2026: "ked nejaky
//! vers spustim tak potrebujem upravit ho stale … kniha kapitola zaciatocny
//! vers a konciaci vers"): kniha · kapitola · od verša · do verša, always on
//! screen. They show the previewed passage, and right after a show the one on
//! the wall; a change makes a new PREVIEW target (only ZOBRAZIŤ sends). Pure —
//! host-tested over the core's structure fixtures.

use presenter_core::bible::resolver::{
    lookup, segment_label, BookRef, Resolution, Segment, Versification,
};
use presenter_core::BibleSlideOutput;

use super::bible_console::{on_air_parts, PreviewTarget};

/// What the four selectors show: one book of the main translation, one
/// chapter and a verse range inside it (`start <= end`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub code: String,
    pub chapter: u16,
    pub start: u16,
    pub end: u16,
}

/// One selector's change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickChange {
    /// Another book: its first chapter, verse 1.
    Book(String),
    /// Another chapter of the book: verse 1.
    Chapter(u16),
    /// The first verse; an end before it moves with it.
    Start(u16),
    /// The last verse; never before the first one.
    End(u16),
}

/// Which passage the selectors follow: right after a show the one on the
/// wall (the operator adjusts what he just showed), else the preview, else
/// the wall.
pub fn selector_source(
    after_show: bool,
    preview: Option<&PreviewTarget>,
    on_air: Option<&PreviewTarget>,
) -> Option<PreviewTarget> {
    let first = if after_show { on_air } else { preview };
    first.or(preview).or(on_air).cloned()
}

/// `target` as the selectors show it; a whole chapter is all its verses.
/// `None` when the main translation has no such chapter.
pub fn selection_of(target: &PreviewTarget, structure: &Versification) -> Option<Selection> {
    let book = structure.book(&target.book.code)?;
    let segment = target.segment;
    let count = book.verse_count(segment.chapter)?;
    let (start, end) = match segment.verse_start {
        Some(start) => {
            let start = start.clamp(1, count);
            (
                start,
                segment.verse_end.unwrap_or(start).clamp(start, count),
            )
        }
        None => (1, count),
    };
    Some(Selection {
        code: book.code.clone(),
        chapter: segment.chapter,
        start,
        end,
    })
}

/// The selection after `change`; `None` when it names nothing the main
/// translation has (or there is no selection to change a chapter or a verse of).
pub fn apply_change(
    current: Option<&Selection>,
    change: PickChange,
    structure: &Versification,
) -> Option<Selection> {
    match change {
        PickChange::Book(code) => {
            let book = structure.book(&code)?;
            let chapter = (1..=book.chapter_count()).find(|c| book.verse_count(*c).is_some())?;
            Some(Selection {
                code: book.code.clone(),
                chapter,
                start: 1,
                end: 1,
            })
        }
        PickChange::Chapter(chapter) => {
            let current = current?;
            structure.book(&current.code)?.verse_count(chapter)?;
            Some(Selection {
                chapter,
                start: 1,
                end: 1,
                ..current.clone()
            })
        }
        PickChange::Start(start) => {
            let current = current?;
            let count = verse_count(structure, current)?;
            (1..=count).contains(&start).then(|| Selection {
                start,
                end: current.end.max(start),
                ..current.clone()
            })
        }
        PickChange::End(end) => {
            let current = current?;
            let count = verse_count(structure, current)?;
            (1..=count).contains(&end).then(|| Selection {
                end: end.max(current.start),
                ..current.clone()
            })
        }
    }
}

fn verse_count(structure: &Versification, selection: &Selection) -> Option<u16> {
    structure
        .book(&selection.code)?
        .verse_count(selection.chapter)
}

/// The preview target of a selection, named in the main translation.
pub fn selection_target(selection: &Selection, structure: &Versification) -> Option<PreviewTarget> {
    let book = structure.book(&selection.code)?;
    let segment = Segment::verses(selection.chapter, selection.start, selection.end);
    Some(PreviewTarget {
        book: BookRef {
            code: book.code.clone(),
            number: book.number,
            name: book.name.clone(),
        },
        label: segment_label(&book.name, &segment),
        segment,
    })
}

/// The passage on the wall, read back from its reference against the main
/// translation (whoever sent it: the console, Companion, the AI). A verse
/// list or a cross-chapter range becomes its first chapter's span.
pub fn on_air_target(
    output: &BibleSlideOutput,
    structure: &Versification,
) -> Option<PreviewTarget> {
    let (reference, _) = on_air_parts(output);
    let passage = match lookup(&reference, structure) {
        Resolution::Passage { passage, .. } => passage,
        Resolution::Ambiguous { default, .. } => default,
        _ => return None,
    };
    let first = *passage.segments.first()?;
    let last = passage
        .segments
        .iter()
        .filter(|s| s.chapter == first.chapter)
        .next_back()
        .copied()
        .unwrap_or(first);
    let segment = match (first.verse_start, last.verse_end.or(last.verse_start)) {
        (Some(start), Some(end)) => Segment::verses(first.chapter, start, end.max(start)),
        _ => first,
    };
    Some(PreviewTarget {
        label: segment_label(&passage.book.name, &segment),
        book: passage.book,
        segment,
    })
}

/// The book selector's options: (code, name) in canonical order.
pub fn book_options(structure: &Versification) -> Vec<(String, String)> {
    structure
        .books()
        .iter()
        .map(|book| (book.code.clone(), book.name.clone()))
        .collect()
}

/// The chapters of `code` that have verses.
pub fn chapter_options(structure: &Versification, code: &str) -> Vec<u16> {
    structure
        .book(code)
        .map(|book| {
            (1..=book.chapter_count())
                .filter(|c| book.verse_count(*c).is_some())
                .collect()
        })
        .unwrap_or_default()
}

/// The verses `from..=last` of one chapter (the end selector starts at the
/// first verse, so an end before the start cannot be picked).
pub fn verse_options(structure: &Versification, code: &str, chapter: u16, from: u16) -> Vec<u16> {
    structure
        .book(code)
        .and_then(|book| book.verse_count(chapter))
        .map(|count| (from.max(1)..=count).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::bible::BibleBookDto;
    use crate::state::bible_console::{console_view, versification};

    fn structure(json: &str) -> Versification {
        let books: Vec<BibleBookDto> =
            serde_json::from_str(json).expect("a /bible/books structure fixture");
        versification(&books)
    }

    fn seb() -> Versification {
        structure(include_str!(
            "../../../presenter-core/src/bible/resolver/testdata/structure-slk-seb.json"
        ))
    }

    fn typed(input: &str, s: &Versification) -> PreviewTarget {
        console_view(&lookup(input, s), "slk-seb")
            .default_target()
            .cloned()
            .expect("a preview target")
    }

    fn output(reference: &str) -> BibleSlideOutput {
        BibleSlideOutput::new("text", reference, "", "", chrono::Utc::now())
    }

    fn sel(code: &str, chapter: u16, start: u16, end: u16) -> Selection {
        Selection {
            code: code.to_string(),
            chapter,
            start,
            end,
        }
    }

    #[test]
    fn a_typed_verse_a_range_and_a_chapter_fill_the_selectors() {
        let s = seb();
        assert_eq!(
            selection_of(&typed("jan 3 16", &s), &s),
            Some(sel("JHN", 3, 16, 16))
        );
        assert_eq!(
            selection_of(&typed("mt 5,3-12", &s), &s),
            Some(sel("MAT", 5, 3, 12))
        );
        // A whole chapter: every verse of it (Hebrejom 11 has 40).
        assert_eq!(
            selection_of(&typed("zid 11", &s), &s),
            Some(sel("HEB", 11, 1, 40))
        );
    }

    #[test]
    fn after_a_show_the_wall_wins_else_the_preview_else_the_wall() {
        let s = seb();
        let preview = typed("jan 3 17", &s);
        let wall = typed("jan 3 16", &s);
        assert_eq!(
            selector_source(true, Some(&preview), Some(&wall)),
            Some(wall.clone())
        );
        assert_eq!(
            selector_source(false, Some(&preview), Some(&wall)),
            Some(preview.clone())
        );
        assert_eq!(
            selector_source(false, None, Some(&wall)),
            Some(wall.clone())
        );
        assert_eq!(selector_source(true, Some(&preview), None), Some(preview));
        assert_eq!(selector_source(true, None, None), None);
    }

    #[test]
    fn the_wall_is_read_back_from_its_reference() {
        let s = seb();
        let single = on_air_target(&output("Ján 3:16 (SEB)"), &s).expect("Ján 3:16");
        assert_eq!(
            (single.book.code.as_str(), single.segment),
            ("JHN", Segment::verses(3, 16, 16))
        );
        let range = on_air_target(&output("Ján 3:16-18 (SEB)"), &s).expect("a range");
        assert_eq!(range.segment, Segment::verses(3, 16, 18));
        assert_eq!(range.label, "Ján 3:16-18");
        // Another translation's name for the book still finds it.
        let kjv = on_air_target(&output("Hebrews 11:1 (KJV)"), &s).expect("Hebrews");
        assert_eq!(
            (kjv.book.code.as_str(), kjv.book.name.as_str()),
            ("HEB", "Hebrejom")
        );
        assert_eq!(on_air_target(&output(""), &s), None);
        assert_eq!(on_air_target(&output("Oznamy"), &s), None);
    }

    #[test]
    fn the_end_never_comes_before_the_start() {
        let s = seb();
        let shown = sel("JHN", 3, 16, 16);
        // A wider end.
        assert_eq!(
            apply_change(Some(&shown), PickChange::End(18), &s),
            Some(sel("JHN", 3, 16, 18))
        );
        // A start past the end moves the end with it; one before keeps it.
        let range = sel("JHN", 3, 16, 18);
        assert_eq!(
            apply_change(Some(&range), PickChange::Start(20), &s),
            Some(sel("JHN", 3, 20, 20))
        );
        assert_eq!(
            apply_change(Some(&range), PickChange::Start(14), &s),
            Some(sel("JHN", 3, 14, 18))
        );
        // An end before the start is the start (the list never offers it).
        assert_eq!(
            apply_change(Some(&range), PickChange::End(10), &s),
            Some(sel("JHN", 3, 16, 16))
        );
        // Ján 3 has 36 verses: nothing past it.
        assert_eq!(apply_change(Some(&range), PickChange::End(37), &s), None);
        assert_eq!(apply_change(Some(&range), PickChange::Start(0), &s), None);
    }

    #[test]
    fn a_book_or_a_chapter_starts_at_verse_one() {
        let s = seb();
        let shown = sel("JHN", 3, 16, 18);
        assert_eq!(
            apply_change(Some(&shown), PickChange::Chapter(4), &s),
            Some(sel("JHN", 4, 1, 1))
        );
        assert_eq!(
            apply_change(Some(&shown), PickChange::Chapter(22), &s),
            None
        );
        assert_eq!(
            apply_change(Some(&shown), PickChange::Book("HEB".to_string()), &s),
            Some(sel("HEB", 1, 1, 1))
        );
        // A book needs no selection yet; a chapter or a verse does.
        assert_eq!(
            apply_change(None, PickChange::Book("GEN".to_string()), &s),
            Some(sel("GEN", 1, 1, 1))
        );
        assert_eq!(apply_change(None, PickChange::Chapter(2), &s), None);
        assert_eq!(apply_change(None, PickChange::End(2), &s), None);
        assert_eq!(
            apply_change(None, PickChange::Book("XYZ".to_string()), &s),
            None
        );
    }

    #[test]
    fn a_selection_becomes_a_preview_target_in_the_main_translation() {
        let s = seb();
        let target = selection_target(&sel("JHN", 3, 16, 18), &s).expect("a target");
        assert_eq!(target.label, "Ján 3:16-18");
        assert_eq!(target.book.code, "JHN");
        assert_eq!(target.segment, Segment::verses(3, 16, 18));
        // Round trip: the selectors show what they made.
        assert_eq!(selection_of(&target, &s), Some(sel("JHN", 3, 16, 18)));
        let single = selection_target(&sel("HEB", 11, 1, 1), &s).expect("one verse");
        assert_eq!(single.label, "Hebrejom 11:1");
    }

    #[test]
    fn the_options_follow_the_book_and_the_chapter() {
        let s = seb();
        let books = book_options(&s);
        assert_eq!(books.first().map(|b| b.0.as_str()), Some("GEN"));
        assert!(books
            .iter()
            .any(|(code, name)| code == "JHN" && name == "Ján"));
        assert_eq!(chapter_options(&s, "JHN").len(), 21);
        assert_eq!(chapter_options(&s, "XYZ"), Vec::<u16>::new());
        assert_eq!(verse_options(&s, "JHN", 3, 1).len(), 36);
        assert_eq!(
            verse_options(&s, "JHN", 3, 16),
            (16..=36).collect::<Vec<u16>>()
        );
        assert_eq!(verse_options(&s, "JHN", 99, 1), Vec::<u16>::new());
    }
}
