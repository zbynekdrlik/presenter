//! #1039 ROZHODNUTÉ (owner 6.12.2026, "defaultne to tak ma byt"): the verses
//! of one Bible slide are never separated by a newline. Consecutive verses
//! continue in the same text, separated by ONE space (`38. text 39. text`).
//! The space counts one character, like the newline did, so the slide splits
//! do not change.

use presenter_core::slide::{BibleSlideMetadata, BibleSlideVerseRef};
use presenter_core::{
    BiblePassage, BiblePresentationSlide, BibleReference, BibleSlideId, BibleTranslation, SlideText,
};
use std::collections::HashMap;

use super::repack::repack_bible_slides;
use super::{compose_bible_items_into_slides, compose_bible_slides, BibleItem};

fn translation(code: &str) -> BibleTranslation {
    BibleTranslation {
        code: code.to_string(),
        name: code.to_uppercase(),
        language: "test".to_string(),
        show_in_dashboard: true,
        source: None,
    }
}

fn passage(code: &str, verse: u16, text: &str) -> BiblePassage {
    BiblePassage::new(
        BibleReference::new("Ján", 1, verse, verse).unwrap(),
        translation(code),
        text.to_string(),
    )
}

fn compose(main: &[(u16, &str)], secondary: &[(u16, &str)], limit: u32) -> Vec<(String, String)> {
    let passages: Vec<BiblePassage> = main
        .iter()
        .map(|(v, text)| passage("slk-seb", *v, text))
        .collect();
    let lookup: HashMap<u16, BiblePassage> = secondary
        .iter()
        .map(|(v, text)| (*v, passage("eng-kjv", *v, text)))
        .collect();
    let first = main.first().map_or(1, |v| v.0);
    let last = main.last().map_or(1, |v| v.0);
    let kjv = translation("eng-kjv");
    compose_bible_slides(
        &translation("slk-seb"),
        (!secondary.is_empty()).then_some(&kjv),
        &passages,
        &lookup,
        limit,
        first,
        last,
    )
    .unwrap()
    .iter()
    .map(|slide| {
        (
            slide.content.main.value().to_string(),
            slide.content.translation.value().to_string(),
        )
    })
    .collect()
}

#[test]
fn a_composed_two_verse_slide_has_no_newline() {
    let slides = compose(
        &[(38, "Prvý verš."), (39, "Druhý verš.")],
        &[(38, "First verse."), (39, "Second verse.")],
        320,
    );
    assert_eq!(
        slides,
        vec![(
            "38. Prvý verš. 39. Druhý verš.".to_string(),
            "38. First verse. 39. Second verse.".to_string()
        )]
    );
}

#[test]
fn the_space_counts_like_the_newline_did_so_the_splits_stay() {
    // "1. aaaa 2. bbbb" = 15 characters: two verses fit 15, the third not.
    let verses = [(1, "aaaa"), (2, "bbbb"), (3, "cccc")];
    let mains = |limit| -> Vec<String> {
        compose(&verses, &[], limit)
            .into_iter()
            .map(|(main, _)| main)
            .collect()
    };
    assert_eq!(mains(15), vec!["1. aaaa 2. bbbb", "3. cccc"]);
    assert_eq!(mains(14), vec!["1. aaaa", "2. bbbb", "3. cccc"]);
    assert_eq!(mains(23), vec!["1. aaaa 2. bbbb 3. cccc"]);
}

fn item(number: u32, text: &str) -> BibleItem {
    BibleItem::Verse {
        number,
        text: text.to_string(),
        book: "Ján".to_string(),
        chapter: 1,
        translation: "SEB".to_string(),
    }
}

#[test]
fn the_ai_composer_joins_verses_with_one_space() {
    // 9 + 1 + 10 = 20 characters: at limit 20 one slide, at 19 two.
    let items = vec![item(1, "aaaaaa"), item(2, "bbbbbbb")];
    let at_limit = compose_bible_items_into_slides(&items, 20);
    assert_eq!(at_limit.len(), 1);
    assert_eq!(at_limit[0].main, "1. aaaaaa 2. bbbbbbb");
    assert_eq!(compose_bible_items_into_slides(&items, 19).len(), 2);
}

const REF: &str = "Ján 1:11-13 (SEB)";

fn stored(main: &str, secondary: &str, verses: &[u16]) -> BiblePresentationSlide {
    BiblePresentationSlide {
        id: BibleSlideId::new(),
        order: 0,
        main: SlideText::new(main).unwrap(),
        main_reference: REF.to_string(),
        secondary: SlideText::new(secondary).unwrap(),
        secondary_reference: if secondary.is_empty() {
            String::new()
        } else {
            "John 1:11-13 (KJV)".to_string()
        },
        metadata: Some(BibleSlideMetadata {
            translation_code: "slk-seb".to_string(),
            secondary_translation_code: Some("eng-kjv".to_string()),
            book: "Ján".to_string(),
            book_code: Some("JHN".to_string()),
            book_number: Some(43),
            chapter: 1,
            verses: verses
                .iter()
                .map(|v| BibleSlideVerseRef::new(*v, *v))
                .collect(),
            main_reference_label: Some(REF.to_string()),
            translation_reference_label: None,
        }),
    }
}

fn mains(slides: &[BiblePresentationSlide]) -> Vec<&str> {
    slides.iter().map(|s| s.main.value()).collect()
}

#[test]
fn a_repack_writes_old_newline_slides_with_one_space() {
    let slides = vec![stored(
        "11. Prvý.\n12. Druhý.",
        "11. First.\n12. Second.",
        &[11, 12],
    )];
    let repacked = repack_bible_slides(&slides, 320);
    assert!(repacked.changed);
    assert_eq!(mains(&repacked.slides), vec!["11. Prvý. 12. Druhý."]);
    assert_eq!(
        repacked.slides[0].secondary.value(),
        "11. First. 12. Second."
    );
}

#[test]
fn a_repack_reads_the_verses_of_a_space_joined_slide() {
    let slides = vec![stored(
        "11. Prvý verš. 12. Druhý verš.",
        "11. First verse. 12. Second verse.",
        &[11, 12],
    )];
    let repacked = repack_bible_slides(&slides, 20);
    assert_eq!(
        mains(&repacked.slides),
        vec!["11. Prvý verš.", "12. Druhý verš."]
    );
    let secondaries: Vec<&str> = repacked
        .slides
        .iter()
        .map(|s| s.secondary.value())
        .collect();
    assert_eq!(secondaries, vec!["11. First verse.", "12. Second verse."]);
    let verses: Vec<_> = repacked
        .slides
        .iter()
        .map(|s| s.metadata.as_ref().unwrap().verses.clone())
        .collect();
    assert_eq!(
        verses,
        vec![
            vec![BibleSlideVerseRef::new(11, 11)],
            vec![BibleSlideVerseRef::new(12, 12)]
        ]
    );
    // Joined again at the old limit: the same text as before.
    let back = repack_bible_slides(&repacked.slides, 320);
    assert_eq!(mains(&back.slides), vec!["11. Prvý verš. 12. Druhý verš."]);
}

/// Every word of `texts` except the `12. ` / `12a. ` labels (a split renames
/// `12.` to `12a.` / `12b.`; the exact text, labels included, is checked by
/// the round trip back to one slide).
fn words<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let is_label = |t: &str| {
        t.ends_with('.')
            && t.chars().next().is_some_and(|c| c.is_ascii_digit())
            && t.trim_end_matches('.')
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    };
    texts
        .flat_map(str::split_whitespace)
        .filter(|t| !is_label(t))
        .collect()
}

#[test]
fn a_number_with_a_dot_inside_a_verse_keeps_every_word() {
    // "12. " appears inside verse 11 AND starts verse 12; "13. " inside
    // verse 12 is no verse at all (the slide holds 11-12).
    let main = "11. V 12. mesiaci prišli. 12. Na 13. deň odišli.";
    let slides = vec![stored(main, "", &[11, 12])];
    // The marker after punctuation starts verse 12 (verse_text.rs).
    assert_eq!(
        mains(&repack_bible_slides(&slides, 30).slides),
        vec!["11. V 12. mesiaci prišli.", "12. Na 13. deň odišli."]
    );
    // Limits where every word fits a part line: below that the character
    // splitter cuts inside a word (#1026), which no word comparison survives.
    for limit in [20, 26, 30, 49, 320] {
        let repacked = repack_bible_slides(&slides, limit);
        assert_eq!(
            words(mains(&repacked.slides).into_iter()),
            words([main].into_iter()),
            "limit {limit}"
        );
        for text in mains(&repacked.slides) {
            assert!(!text.contains('\n'), "{text}");
            assert!(text.chars().count() <= limit as usize, "{limit}: {text}");
        }
        let back = repack_bible_slides(&repacked.slides, 320);
        assert_eq!(mains(&back.slides), vec![main], "limit {limit}");
    }
}

#[test]
fn a_later_verse_number_inside_a_verse_keeps_the_real_next_verse() {
    // Review of f89e3c42: "13. " inside verse 11 must not swallow verse 12.
    let slides = vec![stored(
        "11. In the 13. year he came. 12. b 13. c",
        "",
        &[11, 12, 13],
    )];
    let repacked = repack_bible_slides(&slides, 30);
    assert_eq!(
        mains(&repacked.slides),
        vec!["11. In the 13. year he came.", "12. b 13. c"]
    );
    let verses: Vec<Vec<u16>> = repacked
        .slides
        .iter()
        .map(|s| {
            s.metadata
                .as_ref()
                .unwrap()
                .verses
                .iter()
                .map(|v| v.start)
                .collect()
        })
        .collect();
    assert_eq!(verses, vec![vec![11], vec![12, 13]]);
}
