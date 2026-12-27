//! A verse on the wall, and the line that every show leaves in the log.

use axum::http::{HeaderValue, Method, StatusCode};
use presenter_api::bible::wall::{
    ClearWall, ReadBroadcast, ShowSlide, ShowVerse, SlideAsk, TapAsk, VerseAsk,
};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::json;

use crate::router::asked::{asked, request, sent};
use crate::state::AppState;
use presenter_kit::capture::{quoted, Capture};

#[tokio::test]
async fn a_verse_is_on_the_wall_until_it_is_cleared() {
    let state = AppState::in_memory().await.unwrap();
    let translation = BibleTranslation::new("test", "Test", "en");
    let reference = BibleReference::new("John", 3, 16, 16).unwrap();
    let passage = BiblePassage::new(reference, translation.clone(), "Text".to_string());
    let batch = BibleIngestionBatch::new(translation, vec![passage]).unwrap();
    let repository = state.repository();
    let stored = repository.replace_bible_translation_passages(&batch).await;
    stored.unwrap();

    let verse = VerseAsk {
        translation: "test".to_string(),
        book: "John".to_string(),
        chapter: 3,
        verse_start: 16,
        ..VerseAsk::default()
    };
    let shown = asked(&state, ShowVerse, (), verse).await.unwrap();
    assert_eq!(shown.passage.reference.book, "John");
    let on_the_wall = asked(&state, ReadBroadcast, (), ()).await.unwrap();
    assert!(on_the_wall.is_some());

    let cleared = asked(&state, ClearWall, (), TapAsk::default()).await;
    cleared.unwrap();
    let on_the_wall = asked(&state, ReadBroadcast, (), ()).await.unwrap();
    assert!(on_the_wall.is_none());
}

/// #850: the handlers read the headers and, where the router was served with
/// it, the address of the other side. Here it was not: the show is taken all
/// the same, and its line has the address the tunnel forwarded.
#[tokio::test]
async fn a_show_logs_one_line_with_who_sent_it_and_the_reference() {
    let capture = Capture::install();
    let state = AppState::in_memory().await.unwrap();
    let slide = json!({
        "mainText": "Viera je podstatou toho, v čo dúfame",
        "mainReference": "Hebrejom 11:1 (SEB)"
    });
    let slide = Some(slide.to_string());
    let mut show = request(Method::POST, "/bible/trigger-slide", slide);
    let sender = HeaderValue::from_static("203.0.113.9");
    show.headers_mut().insert("x-forwarded-for", sender);
    assert_eq!(sent(&state, show).await.0, StatusCode::OK);
    let active = state.active_bible_slide_output().await.unwrap();
    assert_eq!(active.main_reference, "Hebrejom 11:1 (SEB)");

    let lines = capture.events("presenter::bible::show");
    assert_eq!(lines.len(), 1, "exactly one show line per show: {lines:?}");
    let line = &lines[0];
    assert_eq!(line.level, tracing::Level::INFO);
    assert_eq!(line.field("message"), Some("bible show"));
    assert_eq!(line.field("source"), Some(quoted("api").as_str()));
    assert_eq!(line.field("device"), Some(quoted("-").as_str()));
    assert_eq!(
        line.field("client_ip"),
        Some(quoted("203.0.113.9").as_str())
    );
    assert_eq!(
        line.field("reference"),
        Some(quoted("Hebrejom 11:1 (SEB)").as_str())
    );
    assert_eq!(line.field("secondary"), Some(quoted("-").as_str()));
}

#[tokio::test]
async fn a_show_of_the_console_logs_its_device_and_nothing_else_claims_to_be_it() {
    let capture = Capture::install();
    let state = AppState::in_memory().await.unwrap();
    for (source, device) in [("console", "touch"), ("prepared", "x\" injected=\"1")] {
        let slide = SlideAsk {
            main_text: "Viera je podstatou toho, v čo dúfame".to_string(),
            main_reference: "Hebrejom 11:1 (SEB)".to_string(),
            source: Some(source.to_string()),
            device: Some(device.to_string()),
            ..SlideAsk::default()
        };
        asked(&state, ShowSlide, (), slide).await.unwrap();
    }
    let lines = capture.events("presenter::bible::show");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0].field("source"), Some(quoted("console").as_str()));
    assert_eq!(lines[0].field("device"), Some(quoted("touch").as_str()));
    assert_eq!(lines[1].field("source"), Some(quoted("api").as_str()));
    assert_eq!(lines[1].field("device"), Some(quoted("-").as_str()));
}
