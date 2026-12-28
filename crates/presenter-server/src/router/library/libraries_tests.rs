//! A library that was deleted, and what the search finds.

use axum::http::StatusCode;
use presenter_api::library::libraries::{DeleteLibrary, ReadLibraries, Search, SearchAsk};
use presenter_api::library::slides::SlideTexts;
use presenter_core::{SearchMatchField, SearchResult, SearchResultKind};
use presenter_library::Edit;

use crate::router::asked::asked;
use crate::state::AppState;

/// The second deletion was a 500 (#578).
#[tokio::test]
async fn a_deleted_library_is_gone_and_is_not_deleted_again() {
    let state = AppState::in_memory().await.unwrap();
    let library = state.songbook().libraries.add("Disposable").await.unwrap();
    asked(&state, DeleteLibrary, library.id, ()).await.unwrap();

    let left = asked(&state, ReadLibraries, (), ()).await.unwrap();
    assert!(left.iter().all(|other| other.id != library.id));
    let again = asked(&state, DeleteLibrary, library.id, ()).await;
    assert_eq!(again.unwrap_err().0, StatusCode::NOT_FOUND);
}

/// What `query` finds in a library with one song of one slide, on which are the
/// `texts`: main, translation, stage.
async fn found(query: &str, library: &str, song: &str, texts: [&str; 3]) -> Vec<SearchResult> {
    let state = AppState::in_memory().await.unwrap();
    let library = state.songbook().libraries.add(library).await.unwrap();
    let song = state.songbook().songs.add(library.id, song, None).await;
    let song = song.unwrap().presentation;
    let [main, translation, stage] = texts.map(str::to_string);
    let edit = Edit::Write {
        slide: song.slides[0].id,
        texts: SlideTexts {
            main,
            translation,
            stage,
            group: None,
        },
    };
    state.songbook().slides.edit(song.id, edit).await.unwrap();
    let query = SearchAsk {
        query: query.to_string(),
        limit: None,
    };
    asked(&state, Search, (), query).await.unwrap()
}

fn songs(found: &[SearchResult]) -> Vec<&SearchResult> {
    let songs = found.iter();
    songs
        .filter(|result| result.kind == SearchResultKind::Presentation)
        .collect()
}

#[tokio::test]
async fn a_word_finds_the_library_and_the_song_with_it_in_the_name() {
    let texts = ["Search line main", "Search translation", "Stage"];
    let found = found("Search", "Search Library", "Search Anthem", texts).await;
    for kind in [SearchResultKind::Library, SearchResultKind::Presentation] {
        assert!(found.iter().any(|result| result.kind == kind), "{found:?}");
    }
}

#[tokio::test]
async fn a_word_on_a_slide_finds_the_song_once_and_says_in_which_text_it_is() {
    const LINE: &str = "test283-marker is in this text";
    for (texts, field) in [
        ([LINE, "", ""], SearchMatchField::MainText),
        (["", LINE, ""], SearchMatchField::TranslationText),
        (["", "", LINE], SearchMatchField::StageText),
    ] {
        let found = found("test283-marker", "Worship Library", "Some Anthem", texts).await;
        let songs = songs(&found);
        assert_eq!(songs.len(), 1, "{found:?}");
        assert_eq!(songs[0].presentation_name.as_deref(), Some("Some Anthem"));
        assert_eq!(songs[0].match_field, field);
    }
}

#[tokio::test]
async fn a_song_with_the_word_in_its_name_and_on_a_slide_is_found_once() {
    let texts = ["the marker is also here", "", ""];
    let found = found("marker", "Dedupe Library", "Marker Song", texts).await;
    assert_eq!(songs(&found).len(), 1, "{found:?}");
}
