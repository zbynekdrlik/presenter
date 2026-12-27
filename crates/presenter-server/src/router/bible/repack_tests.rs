//! #1039: `POST /bible/presentations/repack` through the real router —
//! the active plain presentation is re-packed, an archived one and a sermon
//! are left alone.

use axum::http::{Method, StatusCode};
use presenter_core::{BiblePresentationId, BiblePresentationSlide, BibleSlideId, SlideText};
use presenter_kit::local_today;
use presenter_persistence::NewSermon;
use presenter_sermons::Writer;
use serde_json::json;

use crate::router::asked::raw;
use crate::state::AppState;

const REF: &str = "Ján 3:1-3 (SEB)";

fn verse_slides() -> Vec<BiblePresentationSlide> {
    ["1. Prvý verš.", "2. Druhý verš.", "3. Tretí verš."]
        .iter()
        .enumerate()
        .map(|(order, main)| BiblePresentationSlide {
            id: BibleSlideId::new(),
            order: order as u32,
            main: SlideText::new(*main).unwrap(),
            main_reference: REF.to_string(),
            secondary: SlideText::new("").unwrap(),
            secondary_reference: String::new(),
            metadata: None,
        })
        .collect()
}

async fn seeded(state: &AppState, id: BiblePresentationId) {
    state
        .repository()
        .replace_bible_presentation_slides(id, &verse_slides())
        .await
        .unwrap();
}

async fn mains(state: &AppState, id: BiblePresentationId) -> Vec<String> {
    let presentation = state
        .repository()
        .fetch_bible_presentation(id)
        .await
        .unwrap()
        .unwrap();
    presentation
        .slides
        .iter()
        .map(|s| s.main.value().to_string())
        .collect()
}

#[tokio::test]
async fn repack_changes_active_plain_presentations_only() {
    let state = AppState::in_memory().await.unwrap();
    let plain = state
        .preparation()
        .presentations
        .add("Plain", Vec::new(), &Writer::server())
        .await
        .unwrap()
        .id;
    let archived = state
        .preparation()
        .presentations
        .add("Archived", Vec::new(), &Writer::server())
        .await
        .unwrap()
        .id;
    let sermon = state
        .repository()
        .create_sermon(&NewSermon {
            title: "Kázeň".to_string(),
            service_date: local_today(),
            default_translation_code: "slk-seb".to_string(),
            secondary_translation_code: None,
            author_email: None,
        })
        .await
        .unwrap()
        .id;
    for id in [plain, archived, sermon] {
        seeded(&state, id).await;
    }
    state
        .preparation()
        .presentations
        .archive(archived, &Writer::server())
        .await
        .unwrap();

    let (status, body) = raw(
        &state,
        Method::POST,
        "/bible/presentations/repack",
        Some(json!({ "characterLimit": 200 })),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["characterLimit"], 200);
    let reported = body["presentations"].as_array().unwrap();
    assert_eq!(reported.len(), 1, "only the active plain one: {body}");
    assert_eq!(reported[0]["id"], plain.to_string());
    assert_eq!(reported[0]["slidesBefore"], 3);
    assert_eq!(reported[0]["slidesAfter"], 1);
    assert_eq!(reported[0]["changed"], true);
    assert_eq!(
        mains(&state, plain).await,
        ["1. Prvý verš. 2. Druhý verš. 3. Tretí verš."]
    );
    let untouched = ["1. Prvý verš.", "2. Druhý verš.", "3. Tretí verš."];
    assert_eq!(mains(&state, archived).await, untouched);
    assert_eq!(mains(&state, sermon).await, untouched);

    // A second run finds nothing to change.
    let (status, again) = raw(&state, Method::POST, "/bible/presentations/repack", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["presentations"][0]["changed"], false, "{again}");
}

#[tokio::test]
async fn repack_without_a_body_uses_the_saved_limit_and_refuses_a_bad_one() {
    let state = AppState::in_memory().await.unwrap();
    let plain = state
        .preparation()
        .presentations
        .add("Plain", Vec::new(), &Writer::server())
        .await
        .unwrap()
        .id;
    seeded(&state, plain).await;
    let saved = state
        .scripture()
        .preferences()
        .await
        .unwrap()
        .character_limit;

    let (status, body) = raw(&state, Method::POST, "/bible/presentations/repack", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["characterLimit"], saved);

    let (status, _) = raw(
        &state,
        Method::POST,
        "/bible/presentations/repack",
        Some(json!({ "characterLimit": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
