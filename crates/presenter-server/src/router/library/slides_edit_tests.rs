//! What an edit stores. A change of a slide that is not there any more, or of a
//! song that is not there, is refused and not a failure of the server (#611):
//! 404 for what the address names, 422 for a slide the body names.

use axum::http::StatusCode;
use presenter_api::library::slides::{
    AddSlide, DeleteSlide, DuplicateSlide, EditSlide, OrderSlides, Paste, PasteSlides, Position,
    SlideOrder, SlideTexts,
};
use presenter_api::Endpoint;
use presenter_core::{PresentationId, SlideId};

use crate::live::LiveEvent;
use crate::router::asked::asked;
use crate::state::AppState;

/// A song with two slides.
async fn seed(state: &AppState) -> (PresentationId, [SlideId; 2]) {
    let library = state
        .songbook()
        .libraries
        .add("Edit Refusal Lib")
        .await
        .unwrap();
    let mk = |main: &str| {
        presenter_core::Slide::new(
            0,
            presenter_core::SlideContent::new(
                presenter_core::SlideText::new(main).unwrap(),
                presenter_core::SlideText::new("").unwrap(),
                presenter_core::SlideText::new("").unwrap(),
                None,
            ),
        )
    };
    let song = state
        .songbook()
        .songs
        .add(
            library.id,
            "Edit Refusal Song",
            Some(vec![mk("A"), mk("B")]),
        )
        .await
        .unwrap()
        .presentation;
    (song.id, [song.slides[0].id, song.slides[1].id])
}

async fn refusal<E: Endpoint>(state: &AppState, request: E, at: E::At, ask: E::Ask) -> StatusCode {
    match asked(state, request, at, ask).await {
        Ok(_) => panic!("not refused"),
        Err((status, _)) => status,
    }
}

fn texts() -> SlideTexts {
    SlideTexts {
        main: "x".to_string(),
        ..SlideTexts::default()
    }
}

#[tokio::test]
async fn an_edit_is_answered_with_what_is_stored() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [first, _]) = seed(&state).await;
    let texts = SlideTexts {
        main: "API main".to_string(),
        translation: "API translation".to_string(),
        stage: "API stage".to_string(),
        group: Some("API Group".to_string()),
    };
    let edited = asked(&state, EditSlide, (song, first), texts)
        .await
        .unwrap();
    let song = state
        .songbook()
        .songs
        .read(song)
        .await
        .unwrap()
        .unwrap()
        .presentation;
    let stored = song.slides.into_iter().find(|slide| slide.id == first);
    for slide in [edited, stored.unwrap()] {
        assert_eq!(slide.id, first);
        assert_eq!(slide.content.main.value(), "API main");
        assert_eq!(slide.content.translation.value(), "API translation");
        assert_eq!(slide.content.stage.value(), "API stage");
        let group = slide.content.group.as_ref();
        assert_eq!(group.map(|group| group.name()), Some("API Group"));
    }
}

/// #1142: the page is closed right after the edit was sent. What was stored
/// without the rest stayed old on the stage until the next slide.
#[tokio::test]
async fn an_edit_is_stored_and_told_also_when_the_page_leaves_at_once() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [first, _]) = seed(&state).await;
    let mut events = state.live_hub().subscribe();
    let request = asked(&state, EditSlide, (song, first), texts());
    tokio::select! {
        biased;
        _ = request => panic!("answered before the page left"),
        () = std::future::ready(()) => {}
    }
    let told = async {
        loop {
            if let Ok(LiveEvent::BibleSlidesChanged { presentation_id }) = events.recv().await {
                return presentation_id;
            }
        }
    };
    let told = tokio::time::timeout(std::time::Duration::from_secs(5), told).await;
    assert_eq!(told, Ok(song.to_string()));
    let song = state
        .songbook()
        .songs
        .read(song)
        .await
        .unwrap()
        .unwrap()
        .presentation;
    assert_eq!(song.slides[0].content.main.value(), "x");
}

#[tokio::test]
async fn duplicate_on_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let nowhere = (PresentationId::new(), SlideId::new());
    let status = refusal(&state, DuplicateSlide, nowhere, ()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn duplicate_of_a_vanished_slide_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let (song, _) = seed(&state).await;
    let status = refusal(&state, DuplicateSlide, (song, SlideId::new()), ()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_on_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let nowhere = (PresentationId::new(), SlideId::new());
    let status = refusal(&state, DeleteSlide, nowhere, ()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_of_a_vanished_slide_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let (song, _) = seed(&state).await;
    let status = refusal(&state, DeleteSlide, (song, SlideId::new()), ()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_content_on_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let nowhere = (PresentationId::new(), SlideId::new());
    let status = refusal(&state, EditSlide, nowhere, texts()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn update_content_of_a_vanished_slide_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let (song, _) = seed(&state).await;
    let status = refusal(&state, EditSlide, (song, SlideId::new()), texts()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reorder_on_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let order = SlideOrder {
        slide_ids: vec![SlideId::new()],
    };
    let status = refusal(&state, OrderSlides, PresentationId::new(), order).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The page knew another number of slides (#628): a conflict, so that it reads
/// the song again (#652).
#[tokio::test]
async fn reorder_with_fewer_slide_ids_than_exist_is_a_409() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [first, _]) = seed(&state).await;
    let order = SlideOrder {
        slide_ids: vec![first],
    };
    let status = refusal(&state, OrderSlides, song, order).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

/// As many as there are, so that the slides are looked up one by one.
#[tokio::test]
async fn reorder_naming_an_unknown_slide_in_the_body_is_a_422() {
    let state = AppState::in_memory().await.unwrap();
    let (song, [first, _]) = seed(&state).await;
    let order = SlideOrder {
        slide_ids: vec![first, SlideId::new()],
    };
    let status = refusal(&state, OrderSlides, song, order).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn insert_on_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let first = Position { position: Some(0) };
    let status = refusal(&state, AddSlide, PresentationId::new(), first).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// What a paste refuses in a song that is there: `slides_paste_tests.rs`.
#[tokio::test]
async fn paste_on_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let paste = Paste {
        slide_ids: vec![SlideId::new()],
        anchor_slide_id: None,
    };
    let status = refusal(&state, PasteSlides, PresentationId::new(), paste).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
