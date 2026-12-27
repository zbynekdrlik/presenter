//! #850 §5.8, S2: every form of a book and a translation works through the
//! server's entry points.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BiblePreferences, BibleReference, BibleTranslation};
use serde_json::{json, Value};
use tower::ServiceExt;

use crate::router::build_router;
use crate::state::AppState;
use crate::tracing_capture::{quoted, Capture};

const VIERA: &str = "Viera je podstatou toho, v čo dúfame";

async fn seed_book(state: &AppState, code: &str, name: &str, chapters: &[u16]) {
    let translation = BibleTranslation::new(code, code, "sk");
    let passages = chapters
        .iter()
        .flat_map(|chapter| (1..=3u16).map(move |verse| (*chapter, verse)))
        .map(|(chapter, verse)| {
            let reference =
                BibleReference::new_with_code(name, "HEB", 58, chapter, verse, verse).unwrap();
            let text = format!("{VIERA} {chapter}:{verse}");
            BiblePassage::new(reference, translation.clone(), text)
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation.clone(), passages).unwrap();
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();
}

async fn seeded() -> AppState {
    let state = AppState::in_memory().await.unwrap();
    seed_book(&state, "slk-seb", "Hebrejom", &[1, 11, 13]).await;
    seed_book(&state, "eng-kjv", "Hebrews", &[1, 11, 13]).await;
    state
        .set_bible_preferences(BiblePreferences {
            main_translation: Some("slk-seb".to_string()),
            secondary_translation: None,
            character_limit: 320,
            ..BiblePreferences::default()
        })
        .await
        .unwrap();
    state
}

async fn get(state: &AppState, uri: &str) -> (StatusCode, Value) {
    let response = build_router(state.clone())
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn verse(state: &AppState, translation: &str, book: &str) -> Option<BiblePassage> {
    let code = state.resolve_translation(translation).await.unwrap();
    let named = BibleReference::new(book, 11, 1, 1).unwrap();
    state.find_bible_passage(&code, &named).await.unwrap()
}

#[tokio::test]
async fn every_form_of_the_name_finds_the_verse_on_seb() {
    let state = seeded().await;
    for form in ["Hebrejom", "Židom", "zid", "Hebr", "Hebrews", "HEB"] {
        let found = verse(&state, "SEB", form).await;
        let found = found.map(|passage| passage.reference.book);
        assert_eq!(found.as_deref(), Some("Hebrejom"), "{form}");
    }
    assert_eq!(verse(&state, "SEB", "qqqqqqqq").await, None);
    assert!(state.resolve_translation("nope").await.is_err());
}

#[tokio::test]
async fn a_typed_name_logs_what_it_meant_and_the_stored_name_logs_nothing() {
    let state = seeded().await;
    let capture = Capture::install();
    verse(&state, "slk-seb", "Hebrejom").await;
    assert!(capture.events("presenter::bible::name").is_empty());

    verse(&state, "slk-seb", "zid").await;
    let lines = capture.events("presenter::bible::name");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].level, tracing::Level::INFO);
    assert_eq!(lines[0].field("name"), Some(quoted("zid").as_str()));
    assert_eq!(lines[0].field("code"), Some(quoted("HEB").as_str()));
    assert!(lines[0].field("match").is_some());
}

#[tokio::test]
async fn legacy_trigger_takes_a_typed_name_and_a_short_code_and_shows_the_stored_name() {
    let state = seeded().await;
    let body = json!({ "translation": "KJV", "book": "zid", "chapter": 11, "verseStart": 1 });
    let response = build_router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/bible/trigger")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let (_, active) = get(&state, "/bible/active-slide").await;
    let reference = active["mainReference"].as_str().unwrap_or_default();
    assert!(reference.starts_with("Hebrews 11:1"), "{active}");
    let (_, broadcast) = get(&state, "/bible/active").await;
    assert_eq!(
        broadcast["passage"]["reference"]["book"], "Hebrews",
        "{broadcast}"
    );
}

#[tokio::test]
async fn slides_resolve_from_a_typed_name_with_the_stored_label() {
    let state = seeded().await;
    let generated = state
        .generate_bible_slides("slk-seb", None, "Hebr", None, 11, 1, 2, 320)
        .await
        .unwrap();
    assert_eq!(generated.slides.len(), 1);
    assert!(generated.slides[0].content.main.value().contains(VIERA));
}
