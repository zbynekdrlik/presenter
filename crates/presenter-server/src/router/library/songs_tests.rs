//! A song that is renamed, and one that is not in the trash.

use axum::http::StatusCode;
use presenter_api::library::libraries::{Name, ReadLibraries};
use presenter_api::library::songs::{ReadSong, RenameSong, RestoreSong};
use presenter_core::PresentationId;

use crate::router::asked::asked;
use crate::state::AppState;

async fn a_song() -> (AppState, PresentationId) {
    let state = AppState::in_memory().await.unwrap();
    let library = state.songbook().libraries.add("Songs").await.unwrap();
    let songs = &state.songbook().songs;
    let song = songs.add(library.id, "Original Name", None).await.unwrap();
    (state, song.presentation.id)
}

#[tokio::test]
async fn a_new_name_is_read_with_the_song_and_with_its_library() {
    let (state, id) = a_song().await;
    let name = Name {
        name: "Renamed Song".to_string(),
    };
    asked(&state, RenameSong, id, name).await.unwrap();

    let song = asked(&state, ReadSong, id, ()).await.unwrap();
    assert_eq!(song.presentation.name, "Renamed Song");
    let libraries = asked(&state, ReadLibraries, (), ()).await.unwrap();
    let library = libraries.iter().find(|one| one.id == song.library_id);
    let songs = &library.expect("its library").presentations;
    assert!(songs.iter().any(|one| one.name == "Renamed Song"));
}

/// The song is there, but not in the trash (#608).
#[tokio::test]
async fn a_song_that_was_not_deleted_is_not_restored() {
    let (state, id) = a_song().await;
    let refused = asked(&state, RestoreSong, id, ()).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::NOT_FOUND);
}
