//! Slides pasted into a song, before the slide the page names (#554, #558).

use axum::http::{Method, StatusCode};
use presenter_api::library::slides::{Paste, PasteSlides};
use presenter_core::{PresentationId, SlideId};
use presenter_library::Edit;
use serde_json::json;

use crate::router::asked::{asked, raw};
use crate::state::AppState;

/// A song with the slides A and B.
async fn seed(state: &AppState) -> (PresentationId, [SlideId; 2]) {
    let library = state.songbook().libraries.add("Paste Lib").await.unwrap();
    let slide = |order: u32, main: &str| {
        presenter_core::Slide::new(
            order,
            presenter_core::SlideContent::new(
                presenter_core::SlideText::new(main).unwrap(),
                presenter_core::SlideText::new("").unwrap(),
                presenter_core::SlideText::new("").unwrap(),
                None,
            ),
        )
    };
    let slides = vec![slide(0, "A"), slide(1, "B")];
    let song = state
        .songbook()
        .songs
        .add(library.id, "P", Some(slides))
        .await
        .unwrap()
        .presentation;
    (song.id, [song.slides[0].id, song.slides[1].id])
}

fn paste(slide: SlideId, before: Option<SlideId>) -> Paste {
    Paste {
        slide_ids: vec![slide],
        anchor_slide_id: before,
    }
}

#[tokio::test]
async fn paste_valid_ids_returns_200_and_the_new_list() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [a, b]) = seed(&state).await;

    let pasted = asked(&state, PasteSlides, song, paste(a, Some(b))).await;
    let slides = pasted.unwrap();
    assert_eq!(slides.len(), 3, "one slide pasted → 3 total");
    assert_eq!(slides[0].id, a, "A stays first, untouched");
    assert_eq!(slides[2].id, b, "B stays last, untouched");
    assert!(
        slides[1].id != a && slides[1].id != b,
        "the middle slot is the CLONE (a fresh id), landing right before the anchor B"
    );
}

#[tokio::test]
async fn paste_with_no_anchor_appends_at_the_end() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [a, b]) = seed(&state).await;

    let pasted = asked(&state, PasteSlides, song, paste(a, None)).await;
    let ids: Vec<SlideId> = pasted.unwrap().iter().map(|slide| slide.id).collect();
    assert_eq!(ids.len(), 3, "one slide pasted → 3 total");
    assert_eq!(
        ids[..2],
        [a, b],
        "the originals are untouched and stay first"
    );
}

#[tokio::test]
async fn paste_unknown_id_returns_422() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [a, _]) = seed(&state).await;

    let stale = paste(SlideId::new(), Some(a));
    let refused = asked(&state, PasteSlides, song, stale).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::UNPROCESSABLE_ENTITY);
}

/// #558: a page from before a deploy still sends a `position`. Leaving it
/// unread would paste at the end and say nothing about the wrong place.
#[tokio::test]
async fn paste_with_a_legacy_position_field_returns_422() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [a, _]) = seed(&state).await;

    let uri = format!("/presentations/{song}/slides/paste");
    let old = json!({ "slideIds": [a], "position": 0 });
    let (status, _) = raw(&state, Method::POST, &uri, Some(old)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// #558: somebody else deleted the anchor meanwhile. The page reads the song
/// again; the server does not guess a place.
#[tokio::test]
async fn paste_with_a_vanished_anchor_returns_409() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [a, b]) = seed(&state).await;
    let slides = &state.songbook().slides;
    slides.edit(song, Edit::Delete(b)).await.unwrap();

    let refused = asked(&state, PasteSlides, song, paste(a, Some(b))).await;
    assert_eq!(refused.unwrap_err().0, StatusCode::CONFLICT);
}
