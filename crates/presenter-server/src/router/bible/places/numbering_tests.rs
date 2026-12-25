//! #1052: a place's verses come in the numbering of the translation being read.
//! The dataset numbers like the KJV; the SEB numbers like the Hebrew (a psalm's
//! title is verse 1, KJV Joel 3 is SEB Joel 4). Only the chapters' verse counts
//! matter, so every verse here holds a placeholder, never a translation's text.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::Value;
use tower::ServiceExt;

use crate::router::build_router;
use crate::state::study_places::Numbering;
use crate::state::AppState;

/// (book, code, number, verses per chapter).
pub(in super::super) type Book = (&'static str, &'static str, u16, Vec<u16>);

/// Psalms 1-60: only Psalm 60 differs (its title is two SEB verses).
fn psalms(sixty: u16) -> Book {
    let mut chapters = vec![5; 59];
    chapters.push(sixty);
    ("Psalms", "PSA", 19, chapters)
}

pub(in super::super) fn kjv() -> Vec<Book> {
    vec![("Joel", "JOL", 29, vec![20, 32, 21]), psalms(12)]
}

/// The SEB's counts of the same chapters.
pub(in super::super) fn seb() -> Vec<Book> {
    vec![("Joel", "JOL", 29, vec![20, 27, 5, 21]), psalms(14)]
}

pub(in super::super) async fn seed(state: &AppState, code: &str, language: &str, books: Vec<Book>) {
    let translation = BibleTranslation::new(code, code, language);
    let mut passages = Vec::new();
    for (book, book_code, number, chapters) in books {
        for (at, count) in chapters.into_iter().enumerate() {
            let chapter = u16::try_from(at + 1).expect("chapter");
            for verse in 1..=count {
                let reference =
                    BibleReference::new_with_code(book, book_code, number, chapter, verse, verse)
                        .expect("reference");
                // A made-up line naming Moab at SEB Ps 60:10 (KJV 60:8).
                let text = if book_code == "PSA" && chapter == 60 && verse == count - 4 {
                    "Moáb je tu."
                } else if book_code == "PSA" && chapter == 60 && verse == 1 {
                    "David."
                } else if book_code == "JOL" && chapter == 1 && verse == 1 {
                    "Zlato je tu."
                } else {
                    "x"
                };
                passages.push(BiblePassage::new(
                    reference,
                    translation.clone(),
                    text.into(),
                ));
            }
        }
    }
    let batch = BibleIngestionBatch::new(translation, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
}

async fn app() -> Router {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    build_router(state)
}

async fn verses(app: &Router, uri: &str) -> Vec<Value> {
    let request = Request::get(uri).body(Body::empty()).expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK, "{uri}");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let json: Value = serde_json::from_slice(&bytes).expect("json");
    json["verses"].as_array().cloned().unwrap_or_default()
}

fn place(verse: &Value) -> (String, u64, u64, Option<u64>) {
    (
        verse["bookCode"].as_str().unwrap_or_default().to_string(),
        verse["chapter"].as_u64().unwrap_or_default(),
        verse["verse"].as_u64().unwrap_or_default(),
        verse["verseEnd"].as_u64(),
    )
}

#[tokio::test]
async fn a_joel_verse_opens_where_the_seb_numbers_it() {
    let app = app().await;
    // Šeby: its last verse is KJV Joel 3:8 = SEB Joel 4:8.
    let found = verses(&app, "/bible/study/places/a81ab85?translation=slk-seb").await;
    assert_eq!(
        found.last().map(place),
        Some(("JOL".to_string(), 4, 8, None))
    );
}

#[tokio::test]
async fn a_psalm_title_place_opens_the_seb_title_and_first_verse() {
    let app = app().await;
    // Aram-naharaim: only Ps 60:1 (the title) = SEB 60:1-3 (two title verses).
    let found = verses(&app, "/bible/study/places/a3c7b44?translation=slk-seb").await;
    assert_eq!(
        found.iter().map(place).collect::<Vec<_>>(),
        vec![("PSA".to_string(), 60, 1, Some(3))]
    );
}

#[tokio::test]
async fn a_psalm_verse_after_the_title_shifts_by_the_title() {
    let app = app().await;
    // Moab, KJV Ps 60:8 = SEB 60:10.
    let found = verses(&app, "/bible/study/places/aa0b1d6?translation=slk-seb").await;
    let psalm_60: Vec<_> = found
        .iter()
        .map(place)
        .filter(|(book, chapter, _, _)| book == "PSA" && *chapter == 60)
        .collect();
    assert_eq!(psalm_60, vec![("PSA".to_string(), 60, 10, None)]);
}

/// The chapter read still marks a titled psalm's place (the place index is
/// asked with the KJV number; which number is pinned by the next tests).
#[tokio::test]
async fn a_titled_psalm_verse_still_marks_its_place() {
    let app = app().await;
    let uri = "/bible/study/chapter?translation=slk-seb&book_code=PSA&chapter=60";
    let verses = verses(&app, uri).await;
    let marked: Vec<_> = verses
        .iter()
        .filter(|verse| verse.get("places").is_some())
        .map(|verse| (verse["verse"].as_u64(), verse["places"][0]["id"].clone()))
        .collect();
    assert_eq!(marked, vec![(Some(10), Value::from("aa0b1d6"))]);
}

#[tokio::test]
async fn the_seb_numbering_maps_both_ways_and_is_kept_until_a_reimport() {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    let repository = state.repository();
    repository
        .set_bible_source_digest("slk-seb", "one")
        .await
        .expect("digest");
    let numbering = Numbering::load(&state, "slk-seb")
        .await
        .expect("load")
        .expect("the SEB numbers differently");
    // The chapter read asks the place index with these KJV numbers.
    assert_eq!(numbering.kjv_place("JOL", (4, 8)), (3, 8));
    assert_eq!(numbering.kjv_place("JOL", (3, 1)), (2, 28));
    assert_eq!(numbering.kjv_place("PSA", (60, 2)), (60, 1));
    assert_eq!(numbering.kjv_place("PSA", (60, 10)), (60, 8));
    assert_eq!(numbering.kjv_place("GEN", (1, 1)), (1, 1), "no such book");

    // The same import keeps the map; a new one (other counts) rebuilds it.
    seed(&state, "slk-seb", "sk", kjv()).await;
    let kept = Numbering::load(&state, "slk-seb").await.expect("load");
    assert_eq!(kept.map(|n| n.kjv_place("JOL", (4, 8))), Some((3, 8)));
    repository
        .set_bible_source_digest("slk-seb", "two")
        .await
        .expect("digest");
    let rebuilt = Numbering::load(&state, "slk-seb").await.expect("load");
    assert_eq!(rebuilt.map(|n| n.kjv_place("JOL", (2, 28))), Some((2, 28)));

    for none in ["eng-kjv", "eng-nlt", "", " "] {
        let loaded = Numbering::load(&state, none).await.expect("load");
        assert!(loaded.is_none(), "{none:?}");
    }
}

#[tokio::test]
async fn the_kjv_and_no_translation_keep_the_dataset_numbers() {
    let app = app().await;
    for uri in [
        "/bible/study/places/a81ab85?translation=eng-kjv",
        "/bible/study/places/a81ab85",
    ] {
        let found = verses(&app, uri).await;
        assert_eq!(
            found.last().map(place),
            Some(("JOL".to_string(), 3, 8, None)),
            "{uri}"
        );
    }
}
