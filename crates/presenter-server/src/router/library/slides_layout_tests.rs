//! The stage layout a slide switches to (#515): given, read, taken back, refused.

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use presenter_core::{Presentation, SlideId};
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use tower::ServiceExt;

use crate::router::build_router;
use crate::state::{seed_sample_library, AppState};

async fn a_song() -> (AppState, Presentation) {
    let state = AppState::in_memory().await.unwrap();
    seed_sample_library(&state).await.unwrap();
    let song = state.libraries().await.unwrap()[0].presentations[0].clone();
    (state, song)
}

async fn send(state: &AppState, method: Method, uri: &str, ask: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(ask.to_string()))
        .unwrap();
    let response = build_router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn give(state: &AppState, song: impl ToString, slide: SlideId, layout: Value) -> StatusCode {
    let song = song.to_string();
    let uri = format!("/presentations/{song}/slides/{slide}/stage-layout");
    let ask = json!({ "layoutCode": layout });
    send(state, Method::PUT, &uri, ask).await.0
}

async fn given(state: &AppState, song: impl ToString) -> (StatusCode, Value) {
    let song = song.to_string();
    let uri = format!("/presentations/{song}/slide-stage-layouts");
    send(state, Method::GET, &uri, Value::Null).await
}

#[tokio::test]
async fn a_layout_is_given_and_taken_back() {
    let (state, song) = a_song().await;
    let slide = song.slides[0].id;

    let status = give(&state, song.id, slide, json!("fulltext")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, layouts) = given(&state, song.id).await;
    assert_eq!(layouts, json!({ slide.to_string(): "fulltext" }));

    let status = give(&state, song.id, slide, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(given(&state, song.id).await.1, json!({}));
}

/// An unknown layout is the page's mistake (#615), an unknown song or slide is
/// not found (#629), also when it is read (#652).
#[tokio::test]
async fn a_refusal_says_what_was_wrong() {
    let (state, song) = a_song().await;
    let slide = song.slides[0].id;
    let nobody = SlideId::new();

    let status = give(&state, song.id, slide, json!("no-such-layout")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let status = give(&state, nobody, slide, json!("fulltext")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no such song");
    let status = give(&state, song.id, nobody, json!("fulltext")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no such slide");
    assert_eq!(given(&state, nobody).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_failure_of_the_server_is_not_the_pages_mistake() {
    let (state, song) = a_song().await;
    let db = state.repository().connection();
    db.execute_unprepared("DROP TABLE slide_stage_layouts")
        .await
        .unwrap();
    let status = give(&state, song.id, song.slides[0].id, json!("fulltext")).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}
