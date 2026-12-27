//! #1067: the reading plan over HTTP, bound to what the box has installed.

use crate::router::asked::raw;
use crate::state::AppState;
use axum::http::{Method, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};

/// A box with `slk-mil` holding Luke 1 (80 verses) only: no SEB installed.
async fn state() -> AppState {
    let state = AppState::in_memory().await.expect("state");
    let translation = BibleTranslation::new("slk-mil", "MIL", "sk");
    let passages = (1..=80)
        .map(|verse| {
            let reference = BibleReference::new_with_code("Lukáš", "LUK", 42, 1, verse, verse)
                .expect("reference");
            BiblePassage::new(reference, translation.clone(), format!("verš {verse}"))
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
    state
}

#[tokio::test]
async fn the_plan_binds_what_the_box_has_and_keeps_the_rest_unbound() {
    let (status, plan) = raw(
        &state().await,
        Method::GET,
        "/bible/study/plans/evanjelia-chronologicky",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(plan["translation"], "slk-mil");
    assert_eq!(plan["days"].as_array().map(Vec::len), Some(59));
    let first = &plan["days"][0]["passages"][0];
    assert_eq!(first["label"], "Lukáš 1:1-4");
    assert_eq!(first["translation"], "slk-mil");
    assert_eq!(first["bookCode"], "LUK");
    assert_eq!(first["chapters"][0]["verseEnd"], 4);
    // John is not installed here, nor is the SEB for Acts: kept, unbound.
    let john = &plan["days"][0]["passages"][1];
    assert_eq!(john["label"], "Ján 1:1-5, 9-14, 16-18");
    assert!(john["translation"].is_null());
    let acts = &plan["days"][58]["passages"][0];
    assert!(acts["translation"].is_null());
    assert_eq!(plan["weeks"][7]["lastDay"], 59);
}

#[tokio::test]
async fn an_unknown_plan_is_404() {
    let (status, _) = raw(&state().await, Method::GET, "/bible/study/plans/nic", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
