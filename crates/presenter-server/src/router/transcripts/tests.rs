//! Who reads a day's transcript, and what it says (#1163).

use axum::http::{header, Method, StatusCode};
use chrono::{TimeZone, Utc};
use presenter_core::listen::transcript::{HeardWord, KeptSentence};
use presenter_core::listen::ws::TranscriptSentence;
use presenter_kit::Env;
use presenter_listen::TranscriptRows;
use serde_json::{json, Value};

use crate::access::ProgramKeys;
use crate::router::asked::{request, respond, sent, with};
use crate::state::AppState;

const ADDRESS: &str = "/listen/transcripts/2026-12-31";
/// `printf %s one | sha256sum`
const READERS: &str = "clips:7692c3ad3540bb803c020b3aee66cd8887123234ea0c6e7143c0add73ff431ed";

async fn read_by(readers: &str) -> AppState {
    let mut state = AppState::in_memory().await.unwrap();
    let env = Env::of(&[("PRESENTER_TRANSCRIPT_READERS", readers)]);
    state.set_transcript_readers(ProgramKeys::read(&env));
    state
}

async fn get(state: &AppState, address: &str, key: Option<&str>) -> (StatusCode, Value) {
    let request = request(Method::GET, address, None);
    match key {
        Some(key) => sent(state, with(request, &[("authorization", key)])).await,
        None => sent(state, request).await,
    }
}

fn kept(id: u64, text: &str) -> KeptSentence {
    KeptSentence {
        sentence: TranscriptSentence {
            id,
            mic_id: "dante-mic-1".into(),
            text: text.into(),
            start_ms: 100,
            end_ms: 900,
            closed_at: Utc.with_ymd_and_hms(2026, 12, 31, 16, 5, 2).unwrap(),
            language: Some("sk".into()),
            translation: None,
        },
        words: vec![HeardWord {
            text: text.into(),
            start_ms: 1_798_733_101_250,
            end_ms: 1_798_733_101_700,
        }],
    }
}

#[tokio::test]
async fn a_reader_with_a_key_gets_the_day_with_the_time_of_every_word() {
    let state = read_by(READERS).await;
    let day = |text: &str| text.parse().unwrap();
    let new_year = [kept(1, "Pokoj."), kept(2, "Amen.")];
    state.insert(day("2026-12-31"), &new_year).await.unwrap();
    state
        .insert(day("2027-01-01"), &[kept(3, "Iný deň.")])
        .await
        .unwrap();

    let (status, answer) = get(&state, ADDRESS, Some("Bearer one")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["date"], "2026-12-31");
    let sentences = answer["sentences"].as_array().unwrap();
    assert_eq!(sentences.len(), 2);
    assert_eq!(
        sentences[0],
        json!({
            "id": 1,
            "micId": "dante-mic-1",
            "language": "sk",
            "text": "Pokoj.",
            "translation": null,
            "closedAt": "2026-12-31T16:05:02Z",
            "words": [{"text": "Pokoj.", "startMs": 1_798_733_101_250_i64, "endMs": 1_798_733_101_700_i64}],
        })
    );
    let (status, empty) = get(&state, "/listen/transcripts/2026-12-30", Some("Bearer one")).await;
    assert_eq!((status, &empty["sentences"]), (StatusCode::OK, &json!([])));
}

#[tokio::test]
async fn without_the_key_nobody_reads_what_was_said() {
    let state = read_by(READERS).await;
    let day = "2026-12-31".parse().unwrap();
    state.insert(day, &[kept(1, "Pokoj.")]).await.unwrap();
    for key in [None, Some("Bearer two"), Some("Basic one")] {
        let (status, answer) = get(&state, ADDRESS, key).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{key:?}");
        assert!(!answer.to_string().contains("Pokoj"));
    }
    let refused = respond(&state, request(Method::GET, ADDRESS, None)).await;
    assert_eq!(refused.headers()[header::WWW_AUTHENTICATE], "Bearer");
}

/// Who has no key learns nothing, also not that the date was wrong.
#[tokio::test]
async fn a_wrong_date_is_told_only_to_a_reader() {
    let state = read_by(READERS).await;
    let wrong = "/listen/transcripts/31.12.2026";
    let (status, answer) = get(&state, wrong, Some("Bearer one")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer["message"].as_str().unwrap().contains("2026-12-31"));
    let (status, _) = get(&state, wrong, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn where_no_reader_is_set_there_is_nothing_to_read() {
    let state = read_by("").await;
    for address in [ADDRESS, "/listen/transcripts/31.12.2026"] {
        let (status, _) = get(&state, address, Some("Bearer one")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{address}");
    }
}
