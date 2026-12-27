//! What the verse console keeps in the server, and what its previews leave in
//! the log.

use axum::http::{Method, StatusCode};
use presenter_api::bible::console::{PassageAsk, ResolvePassage};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::json;

use crate::router::asked::{asked, raw};
use crate::state::AppState;
use presenter_kit::capture::{quoted, Capture};

/// #921: the preferred translations are the same on every device.
#[tokio::test]
async fn the_preferred_translations_of_each_row_are_kept() {
    let state = AppState::in_memory().await.unwrap();
    let preferences = "/bible/preferences";

    // Never chosen: not in the answer, the browser shows the defaults.
    let (status, fresh) = raw(&state, Method::GET, preferences, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fresh.get("preferredMain"), None);

    let chosen = json!({
        "preferredMain": ["slk-mil", "ces-csp", "slk-mil"],
        "preferredSecondary": ["eng-ampc"],
    });
    // The console's own auto-save (no lists) keeps them.
    let auto_save = json!({ "mainTranslation": "slk-roh", "characterLimit": 320 });
    for saved in [chosen, auto_save] {
        let (status, _) = raw(&state, Method::PUT, preferences, Some(saved)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    let (_, stored) = raw(&state, Method::GET, preferences, None).await;
    assert_eq!(stored["preferredMain"], json!(["slk-mil", "ces-csp"]));
    assert_eq!(stored["preferredSecondary"], json!(["eng-ampc"]));
    assert_eq!(stored["mainTranslation"], "slk-roh");
    let (_, start) = raw(&state, Method::GET, "/bible/console-start", None).await;
    let start = &start["preferences"];
    assert_eq!(start["preferredMain"], json!(["slk-mil", "ces-csp"]));
}

async fn with_hebrews_11_1() -> AppState {
    let translation = BibleTranslation::new("slk-seb", "SEB", "sk");
    let reference = BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, 1, 1).unwrap();
    let text = "Viera je podstatou toho, v čo dúfame".to_string();
    let passage = BiblePassage::new(reference, translation.clone(), text);
    let batch = BibleIngestionBatch::new(translation, vec![passage]).unwrap();
    let state = AppState::in_memory().await.unwrap();
    let repository = state.repository();
    let stored = repository.replace_bible_translation_passages(&batch).await;
    stored.unwrap();
    state
}

/// The console finds the verse itself, so what was `typed` reaches the log only
/// through the preview (#850).
fn hebrews_11_1(typed: Option<&str>) -> PassageAsk {
    PassageAsk {
        main_translation: "slk-seb".to_string(),
        book: "Hebrejom".to_string(),
        book_code: Some("HEB".to_string()),
        chapter: 11,
        verse_start: 1,
        verse_end: Some(1),
        character_limit: Some(320),
        query: typed.map(str::to_string),
        device: Some("touch".to_string()),
        ..PassageAsk::default()
    }
}

#[tokio::test]
async fn a_preview_logs_one_lookup_line_with_the_typed_text() {
    let capture = Capture::install();
    let state = with_hebrews_11_1().await;
    let verse = hebrews_11_1(Some("zid 11 1"));
    asked(&state, ResolvePassage, (), verse).await.unwrap();

    let lines = capture.events("presenter::bible::lookup");
    assert_eq!(lines.len(), 1, "one lookup line per preview: {lines:?}");
    let line = &lines[0];
    assert_eq!(line.level, tracing::Level::INFO);
    assert_eq!(line.field("q"), Some(quoted("zid 11 1").as_str()));
    assert_eq!(line.field("book"), Some(quoted("HEB").as_str()));
    assert_eq!(line.field("chapter"), Some("11"));
    assert_eq!(line.field("verses"), Some(quoted("1-1").as_str()));
    assert_eq!(line.field("translation"), Some(quoted("slk-seb").as_str()));
    assert_eq!(line.field("device"), Some(quoted("touch").as_str()));
    assert!(line.field("ms").is_some());
}

#[tokio::test]
async fn a_preview_without_typed_text_logs_no_lookup_line() {
    let capture = Capture::install();
    let state = with_hebrews_11_1().await;
    let verse = hebrews_11_1(None);
    asked(&state, ResolvePassage, (), verse).await.unwrap();
    assert!(capture.events("presenter::bible::lookup").is_empty());
}
