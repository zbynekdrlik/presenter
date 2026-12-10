//! #1067: the reading plan over HTTP, bound to what the box has installed.

use crate::router::build_router;
use crate::state::AppState;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::Value;
use tower::ServiceExt;

/// A box with `slk-mil` holding Luke 1 (80 verses) only: no SEB installed.
async fn app() -> Router {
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
    build_router(state)
}

async fn get(app: Router, uri: &str) -> (StatusCode, Value) {
    let response = app
        .oneshot(Request::get(uri).body(Body::empty()).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_plan_binds_what_the_box_has_and_keeps_the_rest_unbound() {
    let (status, plan) = get(app().await, "/bible/study/plans/evanjelia-chronologicky").await;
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
    let (status, _) = get(app().await, "/bible/study/plans/nic").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
