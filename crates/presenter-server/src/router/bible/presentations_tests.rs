//! The changes of a prepared Bible presentation's slides.

use axum::http::StatusCode;
use presenter_api::bible::prepared::{
    AppendSlides, DeleteSlide, EditSlide, Name, NewSlide, NewSlides, OrderSlides, ReadPrepared,
    RenamePrepared, SlideOrder, SlideText,
};
use presenter_core::{BiblePresentationId, BibleSlideId};
use presenter_sermons::Writer;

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

fn text(main: &str) -> SlideText {
    SlideText {
        bible_main: main.to_string(),
        ..SlideText::default()
    }
}

/// #1150: a text is stored as its card is left, and the tap that leaves it is
/// often the next change ("+ Prázdna", ✕): neither may undo the other.
#[tokio::test]
async fn changes_made_at_once_are_all_kept() {
    let state = AppState::in_memory().await.unwrap();
    let id = state
        .preparation()
        .presentations
        .add("Kázeň", Vec::new(), &Writer::server())
        .await
        .unwrap()
        .id;
    let slides = ["prvá", "druhá", "tretia"]
        .map(|main| NewSlide {
            text: text(main),
            metadata: None,
        })
        .to_vec();
    let new = |after, slides| NewSlides { slides, after };
    let made = asked(&state, AppendSlides, id, new(None, slides)).await;
    let at: Vec<BibleSlideId> = made.unwrap().slides.iter().map(|slide| slide.id).collect();
    let empty = NewSlide {
        text: SlideText::default(),
        metadata: None,
    };

    let (first, second, gap, gone) = tokio::join!(
        asked(&state, EditSlide, (id, at[0]), text("prvá znova")),
        asked(&state, EditSlide, (id, at[1]), text("druhá znova")),
        asked(&state, AppendSlides, id, new(Some(at[0]), vec![empty])),
        asked(&state, DeleteSlide, (id, at[2]), ()),
    );

    first.unwrap();
    second.unwrap();
    gap.unwrap();
    gone.unwrap();
    let held = asked(&state, ReadPrepared, id, ()).await.unwrap();
    let mains: Vec<&str> = held
        .slides
        .iter()
        .map(|slide| slide.bible_main.as_str())
        .collect();
    assert_eq!(mains, ["prvá znova", "", "druhá znova"]);
}
