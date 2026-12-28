//! The libraries that were thrown away, and one brought back (#644).

use axum::http::StatusCode;
use presenter_api::library::libraries::{
    Filter, ListLibraries, ListTrashedLibraries, RestoreLibrary,
};
use presenter_core::LibraryId;

use crate::router::asked::asked;
use crate::state::AppState;

#[tokio::test]
async fn trash_route_is_not_shadowed_and_restore_round_trips() {
    let state = AppState::in_memory().await.unwrap();

    // Static route answers (not swallowed by /libraries/{id}).
    let trash = asked(&state, ListTrashedLibraries, (), ()).await;
    assert_eq!(trash, Ok(vec![]), "empty trash on a fresh DB");

    // Create + delete a library, see it in the trash, restore it, trash empties.
    let library = state.songbook().libraries.add("Songs").await.unwrap();
    state.songbook().libraries.delete(library.id).await.unwrap();

    let trash = asked(&state, ListTrashedLibraries, (), ()).await.unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].name, "Songs");

    let restored = asked(&state, RestoreLibrary, library.id, ()).await;
    assert_eq!(restored, Ok(()));

    let trash = asked(&state, ListTrashedLibraries, (), ()).await;
    assert_eq!(trash, Ok(vec![]), "restored library left the trash");

    // And it is reachable again in the ordinary listing.
    let listed = asked(&state, ListLibraries, (), Filter::default()).await;
    assert!(listed.unwrap().iter().any(|l| l.name == "Songs"));
}

#[tokio::test]
async fn restore_library_maps_missing_to_404_and_not_trashed_to_409() {
    let state = AppState::in_memory().await.unwrap();

    let refused = asked(&state, RestoreLibrary, LibraryId::new(), ()).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::NOT_FOUND);

    let library = state.songbook().libraries.add("Live One").await.unwrap();
    let refused = asked(&state, RestoreLibrary, library.id, ()).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::CONFLICT);
}
