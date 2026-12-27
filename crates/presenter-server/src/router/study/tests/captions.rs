//! #1117: a place's captions and video titles in Slovak over HTTP, with the
//! fake AI and the fake peer of `story_tests`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use presenter_core::bible::place_story::{translatable, StoryKey};
use serde_json::{json, Value};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::stories::{fake_ai, state, Setup, CAPERNAUM};
use crate::router::asked::raw;
use crate::state::AppState;

const HEBREW: &str = "שמורת טבע";

/// Answers every text with "SK " + its number, but never the Hebrew one when
/// `skip` is set.
struct Translator {
    skip: bool,
    delay: Duration,
}

/// The numbered texts a call asked about.
fn asked(body: &[u8]) -> Vec<Value> {
    let body: Value = serde_json::from_slice(body).expect("a JSON call");
    let user = body["messages"][1]["content"].as_str().expect("user");
    serde_json::from_str(user).expect("numbered texts")
}

impl Respond for Translator {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let texts: Vec<Value> = asked(&request.body)
            .into_iter()
            .filter(|item| !(self.skip && item["text"] == HEBREW))
            .map(|item| json!({ "n": item["n"], "slovak": format!("Po slovensky {}", item["n"]) }))
            .collect();
        ResponseTemplate::new(200)
            .set_delay(self.delay)
            .set_body_json(json!({
                "choices": [{
                    "message": { "role": "assistant", "content": json!({ "texts": texts }).to_string() },
                    "finish_reason": "stop"
                }]
            }))
    }
}

async fn translating_ai(skip: bool, delay: Duration) -> MockServer {
    let ai = fake_ai(Duration::ZERO).await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_place_captions"))
        .respond_with(Translator { skip, delay })
        .with_priority(1)
        .mount(&ai)
        .await;
    ai
}

/// The texts of every captions call the AI got.
async fn paid(ai: &MockServer) -> Vec<Vec<Value>> {
    ai.received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|req| String::from_utf8_lossy(&req.body).contains("bible_place_captions"))
        .map(|req| asked(&req.body))
        .collect()
}

fn uri() -> String {
    format!("/bible/study/places/{CAPERNAUM}/captions")
}

async fn settled(state: &AppState) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (status, view) = raw(state, Method::GET, &uri(), None).await;
        assert_eq!(status, StatusCode::OK);
        if view["running"] == false {
            return view;
        }
        assert!(Instant::now() < deadline, "still running: {view}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The place's table captions worth translating, each once.
async fn table_texts() -> Vec<String> {
    let state = AppState::in_memory().await.expect("state");
    let place = state.study().reader.place(CAPERNAUM, None).await;
    let mut texts: Vec<String> = Vec::new();
    for photo in place.expect("place").photos {
        if let Some(text) = translatable(&photo.caption) {
            if !texts.iter().any(|known| known == text) {
                texts.push(text.to_string());
            }
        }
    }
    texts
}

/// Store an article with a Hebrew caption, a file name and a video.
async fn store_article(state: &AppState) {
    let photo = |caption: &str| json!({ "thumb": "t", "full": "f", "page": caption, "credit": "", "licence": "", "caption": caption });
    let body = json!({
        "sections": [{ "heading": "O mieste", "text": "x" }], "news": [], "sources": [],
        "videos": [{ "id": "yURJfvnInAU", "title": "Capernaum - The town of Jesus", "channel": "", "thumbnail": "" }],
        "photos": [photo(HEBREW), photo("IMG_5895.JPG"), photo("Identifier : fromdan")]
    });
    let key = StoryKey::Article {
        place_id: CAPERNAUM.to_string(),
    };
    let repo = state.repository();
    repo.begin_place_story(&key).await.expect("begin");
    repo.finish_place_story(&key, &body.to_string(), "m", 1)
        .await
        .expect("finish");
}

#[tokio::test]
async fn one_call_translates_every_text_of_the_place_and_is_paid_once() {
    let ai = translating_ai(false, Duration::from_millis(1500)).await;
    let state = state(&ai, Setup::default()).await;
    store_article(&state).await;

    let (_, before) = raw(&state, Method::GET, &uri(), None).await;
    let (_, started) = raw(&state, Method::POST, &uri(), None).await;
    // A second tap while the job runs pays nothing.
    let (_, again) = raw(&state, Method::POST, &uri(), None).await;
    let ready = settled(&state).await;
    let (_, later) = raw(&state, Method::POST, &uri(), None).await;

    assert_eq!(before["missing"], true);
    assert_eq!(started["running"], true);
    assert_eq!(again["running"], true);
    assert_eq!(ready["missing"], false);
    let calls = paid(&ai).await;
    assert_eq!(calls.len(), 1, "one call for all of them");
    let sent: Vec<&str> = calls[0].iter().filter_map(|t| t["text"].as_str()).collect();
    let mut wanted = table_texts().await;
    wanted.extend([HEBREW, "Capernaum - The town of Jesus"].map(str::to_string));
    assert_eq!(sent, wanted, "never a file name or a catalogue line");
    let last = format!("Po slovensky {}", wanted.len());
    assert_eq!(ready["texts"]["Capernaum - The town of Jesus"], last);
    assert_eq!(later["texts"], ready["texts"]);
}

#[tokio::test]
async fn a_place_without_an_article_gets_its_table_captions() {
    let ai = translating_ai(false, Duration::ZERO).await;
    let state = state(&ai, Setup::default()).await;
    raw(&state, Method::POST, &uri(), None).await;
    let ready = settled(&state).await;
    let texts = ready["texts"].as_object().expect("texts");
    assert_eq!(texts.len(), table_texts().await.len());
    assert!(!texts.is_empty(), "the table has captions for Capernaum");
}

#[tokio::test]
async fn an_unanswered_text_is_not_paid_for_again_at_the_next_opening() {
    let ai = translating_ai(true, Duration::ZERO).await;
    let state = state(&ai, Setup::default()).await;
    store_article(&state).await;
    raw(&state, Method::POST, &uri(), None).await;
    let ready = settled(&state).await;
    let (_, again) = raw(&state, Method::POST, &uri(), None).await;

    assert_eq!(ready["texts"].get(HEBREW), None);
    assert_eq!(ready["missing"], false);
    assert_eq!(again["running"], false);
    assert_eq!(paid(&ai).await.len(), 1);
}

#[tokio::test]
async fn a_failed_call_changes_nothing_and_is_no_error() {
    let ai = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&ai)
        .await;
    let state = state(&ai, Setup::default()).await;
    let (status, _) = raw(&state, Method::POST, &uri(), None).await;
    let after = settled(&state).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        after,
        json!({ "running": false, "missing": false, "texts": {} })
    );
}

#[tokio::test]
async fn the_daily_cap_counts_the_call_and_stops_it_without_an_error() {
    let ai = translating_ai(false, Duration::ZERO).await;
    let none = Setup {
        daily_max: 0,
        ..Setup::default()
    };
    let none = state(&ai, none).await;
    let (status, view) = raw(&none, Method::POST, &uri(), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["running"], false);
    assert_eq!(view["missing"], false, "the sheet has nothing to wait for");
    assert!(paid(&ai).await.is_empty());

    let one = Setup {
        daily_max: 1,
        ..Setup::default()
    };
    let one = state(&ai, one).await;
    raw(&one, Method::POST, &uri(), None).await;
    settled(&one).await;
    let article = format!("/bible/study/places/{CAPERNAUM}/article");
    let (status, _) = raw(&one, Method::POST, &article, None).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn off_shows_what_is_stored_and_reaches_nothing() {
    let ai = translating_ai(false, Duration::ZERO).await;
    let off = Setup {
        enabled: false,
        ..Setup::default()
    };
    let state = state(&ai, off).await;
    let known = table_texts().await[0].clone();
    state
        .repository()
        .store_text_translations(&BTreeMap::from([(known.clone(), "Známe".into())]), None)
        .await
        .expect("store");
    let (_, read) = raw(&state, Method::GET, &uri(), None).await;
    let (status, started) = raw(&state, Method::POST, &uri(), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["missing"], false);
    assert_eq!(started["texts"][&known], "Známe");
    assert!(ai.received_requests().await.expect("requests").is_empty());
}

#[tokio::test]
async fn the_other_halls_translations_are_copied_and_only_the_rest_is_paid() {
    let ai = translating_ai(false, Duration::ZERO).await;
    let peer = MockServer::start().await;
    let theirs = &table_texts().await[0];
    Mock::given(method("GET"))
        .and(path(uri()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "running": false, "missing": true,
            "texts": { theirs: "Z druhej haly", "never asked": "Cudzie", HEBREW: " " }
        })))
        .mount(&peer)
        .await;
    let setup = Setup {
        peer: Some(peer.uri()),
        ..Setup::default()
    };
    let state = state(&ai, setup).await;
    store_article(&state).await;
    raw(&state, Method::POST, &uri(), None).await;
    let ready = settled(&state).await;

    assert_eq!(ready["texts"][theirs], "Z druhej haly");
    assert_eq!(ready["texts"].get("never asked"), None);
    let calls = paid(&ai).await;
    assert_eq!(calls.len(), 1);
    assert!(calls[0].iter().all(|item| item["text"] != *theirs));
    assert!(calls[0].iter().any(|item| item["text"] == HEBREW));
}

#[tokio::test]
async fn an_unknown_place_is_404() {
    let ai = fake_ai(Duration::ZERO).await;
    let state = state(&ai, Setup::default()).await;
    let (status, _) = raw(
        &state,
        Method::GET,
        "/bible/study/places/a000000/captions",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
