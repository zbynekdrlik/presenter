//! #1028: the reference a console preview's slides carry. A whole chapter
//! loaded without an end verse ("neh 4") must label each slide with the
//! verses ON it ("Nehemiáš 4:14 (SEB)"), never the whole chapter
//! ("Nehemiáš 4:1-23"), main and secondary alike; an explicit passage
//! (start AND end) keeps its start-end label on every slide.

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::{json, Value};
use tower::ServiceExt;

use crate::router::build_router;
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
    let translation = BibleTranslation::new(code, &code.to_uppercase(), "test");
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

/// POST /bible/resolve and return every slide's (main, secondary) reference.
async fn references(state: AppState, verse_end: Option<u16>, limit: u32) -> Vec<(String, String)> {
    let mut body = json!({
        "mainTranslation": "slk-seb",
        "secondaryTranslation": "eng-kjv",
        "book": "Nehemiáš",
        "bookCode": "NEH",
        "chapter": 4,
        "verseStart": 1,
        "characterLimit": limit,
    });
    if let Some(end) = verse_end {
        body["verseEnd"] = json!(end);
    }
    let request = Request::builder()
        .method("POST")
        .uri("/bible/resolve")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = build_router(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    json["slides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|slide| {
            (
                slide["bibleMainReference"].as_str().unwrap().to_string(),
                slide["bibleTranslationReference"]
                    .as_str()
                    .unwrap()
                    .to_string(),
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
