//! What a playlist refuses.

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use tower::ServiceExt;

use crate::router::build_router;
use crate::state::AppState;

async fn send(state: &AppState, method: Method, uri: &str, body: &str) -> (StatusCode, String) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = build_router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// #652: the second of two entries with one id broke a key of the database,
/// which was a 500.
#[tokio::test]
async fn two_entries_with_one_id_are_refused() {
    let state = AppState::in_memory().await.unwrap();
    let playlist = state.create_playlist("Sunday", false).await.unwrap();
    let id = presenter_core::PlaylistEntryId::new();
    let entry = format!(r#"{{"type":"separator","entryId":"{id}","name":"A"}}"#);
    let body = format!(r#"{{"entries":[{entry},{entry}]}}"#);
    let uri = format!("/playlists/{}/entries", playlist.id);
    let (status, body) = send(&state, Method::PUT, &uri, &body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}

/// SNV 30.11.2026: a PATCH of a playlist ended in a 500 that named no reason.
#[tokio::test]
async fn a_rename_to_a_taken_name_is_a_conflict_that_says_why() {
    let state = AppState::in_memory().await.unwrap();
    state.create_playlist("Sunday", false).await.unwrap();
    let other = state.create_playlist("Wednesday", false).await.unwrap();
    let uri = format!("/playlists/{}", other.id);

    // The star comes in the same request: neither change may land.
    let body = r#"{"name":"Sunday","showInDashboard":true}"#;
    let (status, body) = send(&state, Method::PATCH, &uri, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.contains("Playlist s týmto názvom už existuje"),
        "{body}"
    );
    let kept = state.get_playlist(other.id).await.unwrap().unwrap();
    assert_eq!(kept.name, "Wednesday");
    assert!(!kept.show_in_dashboard);

    // its own name and a free one still work
    for name in ["Wednesday", "Thursday"] {
        let body = format!(r#"{{"name":"{name}"}}"#);
        let (status, body) = send(&state, Method::PATCH, &uri, &body).await;
        assert_eq!(status, StatusCode::OK, "{name}: {body}");
    }
}

#[tokio::test]
async fn creating_a_playlist_with_a_taken_name_is_a_conflict_that_says_why() {
    let state = AppState::in_memory().await.unwrap();
    state.create_playlist("Sunday", false).await.unwrap();
    let body = r#"{"name":" Sunday ","showInDashboard":true}"#;
    let (status, body) = send(&state, Method::POST, "/playlists", body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        body.contains("Playlist s týmto názvom už existuje"),
        "{body}"
    );
    assert_eq!(state.playlists().await.unwrap().len(), 1);
}
