//! What a playlist refuses.

use axum::http::StatusCode;
use presenter_api::library::playlists::{
    AddPlaylist, EditPlaylist, Entries, Entry, NewPlaylist, PlaylistEdit, WriteEntries,
};

use crate::router::asked::asked;
use crate::state::AppState;

/// #652: the second of two entries with one id broke a key of the database,
/// which was a 500.
#[tokio::test]
async fn two_entries_with_one_id_are_refused() {
    let state = AppState::in_memory().await.unwrap();
    let playlist = state.create_playlist("Sunday", false).await.unwrap();
    let entry = Entry::Separator {
        entry_id: Some(presenter_core::PlaylistEntryId::new()),
        name: "A".to_string(),
    };
    let entries = vec![entry.clone(), entry];
    let refused = asked(&state, WriteEntries, playlist.id, Entries { entries }).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::UNPROCESSABLE_ENTITY);
}

/// SNV 30.11.2026: a PATCH of a playlist ended in a 500 that named no reason.
#[tokio::test]
async fn a_rename_to_a_taken_name_is_a_conflict_that_says_why() {
    let state = AppState::in_memory().await.unwrap();
    state.create_playlist("Sunday", false).await.unwrap();
    let other = state.create_playlist("Wednesday", false).await.unwrap();

    // The star comes in the same request: neither change may land.
    let edit = PlaylistEdit {
        name: Some("Sunday".to_string()),
        show_in_dashboard: Some(true),
    };
    let refused = asked(&state, EditPlaylist, other.id, edit).await;
    let (status, words) = refused.unwrap_err();
    assert_eq!(status, StatusCode::CONFLICT, "{words}");
    assert!(
        words.contains("Playlist s týmto názvom už existuje"),
        "{words}"
    );
    let kept = state.get_playlist(other.id).await.unwrap().unwrap();
    assert_eq!(kept.name, "Wednesday");
    assert!(!kept.show_in_dashboard);

    // its own name and a free one still work
    for name in ["Wednesday", "Thursday"] {
        let edit = PlaylistEdit {
            name: Some(name.to_string()),
            ..PlaylistEdit::default()
        };
        let edited = asked(&state, EditPlaylist, other.id, edit).await;
        assert_eq!(edited.unwrap().name, name);
    }
}

#[tokio::test]
async fn creating_a_playlist_with_a_taken_name_is_a_conflict_that_says_why() {
    let state = AppState::in_memory().await.unwrap();
    state.create_playlist("Sunday", false).await.unwrap();
    let new = NewPlaylist {
        name: " Sunday ".to_string(),
        show_in_dashboard: true,
    };
    let refused = asked(&state, AddPlaylist, (), new).await;
    let (status, words) = refused.unwrap_err();
    assert_eq!(status, StatusCode::CONFLICT, "{words}");
    assert!(
        words.contains("Playlist s týmto názvom už existuje"),
        "{words}"
    );
    assert_eq!(state.playlists().await.unwrap().len(), 1);
}
