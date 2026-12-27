//! A prepared Bible presentation that is not there any more.

use axum::http::StatusCode;
use presenter_api::bible::prepared::{
    AppendSlides, DeleteSlide, Name, NewSlide, NewSlides, OrderSlides, RenamePrepared, SlideOrder,
    SlideText,
};
use presenter_core::{BiblePresentationId, BibleSlideId};

use crate::router::asked::asked;
use crate::state::AppState;

/// Every one of them was a 500 (#586, #587).
#[tokio::test]
async fn a_change_of_a_vanished_presentation_is_a_404() {
    let state = AppState::in_memory().await.unwrap();
    let gone = BiblePresentationId::new();
    let name = Name {
        name: "Vigil".to_string(),
    };
    let slide = NewSlide {
        text: SlideText {
            bible_main: "Test main".to_string(),
            bible_translation: "Test translation".to_string(),
            ..SlideText::default()
        },
        metadata: None,
    };
    let slides = NewSlides {
        after: None,
        slides: vec![slide],
    };
    let order = SlideOrder { slide_ids: vec![] };
    let slide = (gone, BibleSlideId::new());

    let renamed = asked(&state, RenamePrepared, gone, name).await;
    assert_eq!(renamed.unwrap_err().0, StatusCode::NOT_FOUND);
    let appended = asked(&state, AppendSlides, gone, slides).await;
    assert_eq!(appended.unwrap_err().0, StatusCode::NOT_FOUND);
    let shorter = asked(&state, DeleteSlide, slide, ()).await;
    assert_eq!(shorter.unwrap_err().0, StatusCode::NOT_FOUND);
    let ordered = asked(&state, OrderSlides, gone, order).await;
    assert_eq!(ordered.unwrap_err().0, StatusCode::NOT_FOUND);
}
