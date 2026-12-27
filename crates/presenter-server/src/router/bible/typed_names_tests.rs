//! #850 §5.8, S2: every form of a book and a translation works through the
//! server's entry points.

use axum::http::{Method, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BiblePreferences, BibleReference, BibleTranslation};
use serde_json::json;

use crate::router::asked::raw;
use crate::state::slides::ReferenceScope;
use crate::state::AppState;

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

#[tokio::test]
async fn legacy_trigger_takes_a_typed_name_and_a_short_code_and_shows_the_stored_name() {
    let state = seeded().await;
    let body = json!({ "translation": "KJV", "book": "zid", "chapter": 11, "verseStart": 1 });
    let (status, _) = raw(&state, Method::POST, "/bible/trigger", Some(body)).await;
    assert_eq!(status, StatusCode::OK);
    let (_, active) = raw(&state, Method::GET, "/bible/active-slide", None).await;
    let reference = active["mainReference"].as_str().unwrap_or_default();
    assert!(reference.starts_with("Hebrews 11:1"), "{active}");
    let (_, broadcast) = raw(&state, Method::GET, "/bible/active", None).await;
    assert_eq!(
        broadcast["passage"]["reference"]["book"], "Hebrews",
        "{broadcast}"
    );
}

#[tokio::test]
async fn slides_resolve_from_a_typed_name_with_the_stored_label() {
    let state = seeded().await;
    let at = BibleReference::new("Hebr", 11, 1, 2).unwrap();
    let seb = state.scripture().translation("SEB").await.unwrap();
    let generated = state
        .generate_bible_slides((&seb, None), &at, 320, ReferenceScope::Passage)
        .await
        .unwrap();
    assert_eq!(generated.slides.len(), 1);
    assert!(generated.slides[0].content.main.value().contains(VIERA));
}
