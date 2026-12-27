//! #1028: the reference a console preview's slides carry. A whole chapter
//! loaded without an end verse ("neh 4") must label each slide with the
//! verses ON it ("Nehemiáš 4:14 (SEB)"), never the whole chapter
//! ("Nehemiáš 4:1-23"), main and secondary alike; an explicit passage
//! (start AND end) keeps its start-end label on every slide.

use presenter_api::bible::console::{PassageAsk, ResolvePassage};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};

use crate::router::asked::asked;
use crate::state::AppState;

/// Synthetic verses (the repo is public: no licensed text).
const SEB: [&str; 3] = [
    "Prvý verš tejto kapitoly.",
    "Druhý verš tejto kapitoly.",
    "Tretí verš je oveľa dlhší, lebo má veľa slov, aby sa nevošiel na jeden slajd.",
];
const KJV: [&str; 3] = [
    "The first verse here.",
    "The second verse here.",
    "The third verse is longer.",
];

async fn seed(state: &AppState, code: &str, book: &str, texts: &[&str]) {
    let translation = BibleTranslation::new(code, code.to_uppercase(), "test");
    let passages = texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let verse = u16::try_from(index + 1).unwrap();
            let reference =
                BibleReference::new_with_code(book, "NEH", 16, 4, verse, verse).unwrap();
            BiblePassage::new(reference, translation.clone(), (*text).to_string())
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation, passages).unwrap();
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();
}

async fn nehemiah() -> AppState {
    let state = AppState::in_memory().await.unwrap();
    seed(&state, "slk-seb", "Nehemiáš", &SEB).await;
    seed(&state, "eng-kjv", "Nehemiah", &KJV).await;
    state
}

/// Every slide's (main, secondary) reference.
async fn references(state: AppState, verse_end: Option<u16>, limit: u32) -> Vec<(String, String)> {
    references_in(state, ("slk-seb", "eng-kjv"), verse_end, limit).await
}

async fn references_in(
    state: AppState,
    (main, secondary): (&str, &str),
    verse_end: Option<u16>,
    limit: u32,
) -> Vec<(String, String)> {
    let passage = PassageAsk {
        main_translation: main.to_string(),
        secondary_translation: Some(secondary.to_string()),
        book: "Nehemiáš".to_string(),
        book_code: Some("NEH".to_string()),
        chapter: 4,
        verse_start: 1,
        verse_end,
        character_limit: Some(limit),
        ..PassageAsk::default()
    };
    let resolved = asked(&state, ResolvePassage, (), passage).await.unwrap();
    let slides = resolved.slides.into_iter();
    slides
        .map(|slide| {
            (
                slide.bible_main_reference,
                slide.bible_translation_reference,
            )
        })
        .collect()
}

fn pair(main: &str, secondary: &str) -> (String, String) {
    (main.to_string(), secondary.to_string())
}

#[tokio::test]
async fn a_whole_chapter_labels_each_slide_with_its_own_verses() {
    // Limit 40: one verse per slide; verse 3 (81 characters) is split (#1026).
    let refs = references(nehemiah().await, None, 40).await;
    assert_eq!(
        refs,
        vec![
            pair("Nehemiáš 4:1 (SEB)", "Nehemiah 4:1 (KJV)"),
            pair("Nehemiáš 4:2 (SEB)", "Nehemiah 4:2 (KJV)"),
            pair("Nehemiáš 4:3a (SEB)", "Nehemiah 4:3a (KJV)"),
            pair("Nehemiáš 4:3b (SEB)", "Nehemiah 4:3b (KJV)"),
            pair("Nehemiáš 4:3c (SEB)", "Nehemiah 4:3c (KJV)"),
        ]
    );
}

#[tokio::test]
async fn a_whole_chapter_reaches_its_end_also_by_the_short_codes() {
    let named = references_in(nehemiah().await, (" seb ", "KJV"), None, 40).await;
    assert_eq!(named, references(nehemiah().await, None, 40).await);
}

#[tokio::test]
async fn a_whole_chapter_slide_holding_several_verses_names_their_range() {
    // Limit 60: verses 1 and 2 share a slide (28 + 1 + 29 = 58 characters).
    let refs = references(nehemiah().await, None, 60).await;
    assert_eq!(
        refs[0],
        pair("Nehemiáš 4:1-2 (SEB)", "Nehemiah 4:1-2 (KJV)")
    );
}

#[tokio::test]
async fn an_explicit_passage_keeps_its_start_end_label_on_every_slide() {
    let refs = references(nehemiah().await, Some(3), 40).await;
    assert!(refs.len() > 2, "{refs:?}");
    for reference in &refs {
        assert_eq!(
            reference,
            &pair("Nehemiáš 4:1-3 (SEB)", "Nehemiah 4:1-3 (KJV)")
        );
    }
}
