//! A song copied into another library (#570): what the copy is, 404 for a song
//! that is not there and 422 for a library that is not.

use axum::http::{Method, StatusCode};
use presenter_api::library::songs::{CopySong, CopyTo};
use presenter_core::{LibraryId, PresentationId};
use serde_json::json;

use crate::router::asked::{asked, raw};
use crate::state::AppState;

/// A song of one slide in its library, and another library.
async fn seed(state: &AppState) -> (PresentationId, LibraryId) {
    let source_lib = state.songbook().libraries.add("Source Lib").await.unwrap();
    let target_lib = state.songbook().libraries.add("Target Lib").await.unwrap();
    let slides = vec![presenter_core::Slide::new(
        0,
        presenter_core::SlideContent::new(
            presenter_core::SlideText::new("verse").unwrap(),
            presenter_core::SlideText::new("").unwrap(),
            presenter_core::SlideText::new("").unwrap(),
            None,
        ),
    )];
    let song = state
        .songbook()
        .songs
        .add(source_lib.id, "Song", Some(slides))
        .await
        .unwrap()
        .presentation;
    (song.id, target_lib.id)
}

#[tokio::test]
async fn copy_returns_201_with_the_new_presentation_in_the_target_library() {
    let state = AppState::in_memory().await.unwrap();
    let (song, target) = seed(&state).await;

    let uri = format!("/presentations/{song}/copy");
    let to = json!({ "targetLibraryId": target });
    let (status, copy) = raw(&state, Method::POST, &uri, Some(to)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(copy["libraryId"], json!(target));
    assert_eq!(copy["libraryName"], "Target Lib");
    assert_eq!(copy["presentation"]["name"], "Song");
    assert_ne!(
        copy["presentation"]["id"],
        json!(song),
        "the copy must have its own id"
    );
}

#[tokio::test]
async fn copy_into_a_vanished_library_is_a_422() {
    let state = AppState::in_memory().await.unwrap();
    let (song, _) = seed(&state).await;
    let nowhere = CopyTo {
        target_library_id: LibraryId::new(),
    };
    let refused = asked(&state, CopySong, song, nowhere).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn copying_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let (_, target_library_id) = seed(&state).await;
    let to = CopyTo { target_library_id };
    let refused = asked(&state, CopySong, PresentationId::new(), to).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::NOT_FOUND);
}
