//! The star of a playlist, and what a playlist refuses.

use axum::http::StatusCode;
use presenter_api::library::playlists::{
    AddPlaylist, EditPlaylist, Entries, Entry, ListPlaylists, NewPlaylist, PlaylistEdit,
    WriteEntries,
};
use presenter_core::{Playlist, PlaylistId, PresentationId};

use crate::router::asked::asked;
use crate::state::AppState;

/// The playlist as the list has it.
async fn listed(state: &AppState, id: PlaylistId) -> Playlist {
    let playlists = asked(state, ListPlaylists, (), ()).await.unwrap();
    let mut playlists = playlists.into_iter();
    let listed = playlists.find(|playlist| playlist.id == id);
    listed.expect("in the list")
}

#[tokio::test]
async fn a_new_playlist_is_stored_with_its_star() {
    let state = AppState::in_memory().await.unwrap();
    let new = NewPlaylist {
        name: "Root".to_string(),
        show_in_dashboard: true,
    };
    let added = asked(&state, AddPlaylist, (), new).await.unwrap();
    for playlist in [listed(&state, added.id).await, added] {
        assert_eq!(playlist.name, "Root");
        assert!(playlist.show_in_dashboard);
    }
}

#[tokio::test]
async fn a_new_name_and_a_star_are_stored_together() {
    let state = AppState::in_memory().await.unwrap();
    let playlist = state
        .songbook()
        .playlists
        .add("Original", false)
        .await
        .unwrap();
    let edit = PlaylistEdit {
        name: Some("Updated Name".to_string()),
        show_in_dashboard: Some(true),
    };
    let edited = asked(&state, EditPlaylist, playlist.id, edit).await;
    for playlist in [edited.unwrap(), listed(&state, playlist.id).await] {
        assert_eq!(playlist.name, "Updated Name");
        assert!(playlist.show_in_dashboard);
    }
}

/// The star is stored on a way of its own, which knew no 404 (#586).
#[tokio::test]
async fn a_star_for_a_vanished_playlist_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let star = PlaylistEdit {
        name: None,
        show_in_dashboard: Some(true),
    };
    let refused = asked(&state, EditPlaylist, PlaylistId::new(), star).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::NOT_FOUND);
}

async fn a_song(state: &AppState) -> PresentationId {
    let library = state.songbook().libraries.add("Songs").await.unwrap();
    let song = state.songbook().songs.add(library.id, "A Song", None).await;
    song.unwrap().presentation.id
}

fn only(song: PresentationId) -> Entries {
    Entries {
        entries: vec![Entry::song(song)],
    }
}

/// With an entry, so that one is written: that broke a key of the database,
/// which was a 500 (#610).
#[tokio::test]
async fn a_song_for_a_vanished_playlist_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let entries = only(a_song(&state).await);
    let refused = asked(&state, WriteEntries, PlaylistId::new(), entries).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::NOT_FOUND);
}

/// A page that does not know of the deletion yet would bring the song back into
/// the playlist (#652).
#[tokio::test]
async fn a_song_in_the_trash_is_not_written_into_a_playlist() {
    let state = AppState::in_memory().await.unwrap();
    let playlist = state
        .songbook()
        .playlists
        .add("Sunday", false)
        .await
        .unwrap();
    let song = a_song(&state).await;
    state.songbook().songs.delete(song).await.unwrap();
    let refused = asked(&state, WriteEntries, playlist.id, only(song)).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::UNPROCESSABLE_ENTITY);
}

/// #652: the second of two entries with one id broke a key of the database,
/// which was a 500.
#[tokio::test]
async fn two_entries_with_one_id_are_refused() {
    let state = AppState::in_memory().await.unwrap();
    let playlist = state
        .songbook()
        .playlists
        .add("Sunday", false)
        .await
        .unwrap();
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
    state
        .songbook()
        .playlists
        .add("Sunday", false)
        .await
        .unwrap();
    let other = state
        .songbook()
        .playlists
        .add("Wednesday", false)
        .await
        .unwrap();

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
    let kept = state
        .songbook()
        .playlists
        .read(other.id)
        .await
        .unwrap()
        .unwrap();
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
    state
        .songbook()
        .playlists
        .add("Sunday", false)
        .await
        .unwrap();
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
    assert_eq!(state.songbook().playlists.list().await.unwrap().len(), 1);
}
