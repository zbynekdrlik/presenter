//! #1102: a person's sheet over HTTP, with a fake AI backend (wiremock).

use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::places::numbering_tests::{kjv, seb, seed};
use crate::ai::{AiSettings, AI_SETTINGS_KEY};
use crate::place_story::{PlaceStories, PlaceStoryConfig};
use crate::router::build_router;
use crate::state::AppState;

const DAVID: &str = "/bible/study/people/david-rut-4-17";

async fn call(app: &Router, method: &str, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn plain_app() -> Router {
    build_router(AppState::in_memory().await.expect("state"))
}

#[tokio::test]
async fn a_person_answers_with_the_years_the_tree_and_the_verses() {
    let (status, david) = call(&plain_app().await, "GET", DAVID).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(david["name"], "Dávid");
    assert_eq!(david["role"], "kráľ");
    assert_eq!(david["tribe"], "z kmeňa Júda");
    assert_eq!(david["years"]["kind"], "lived");
    assert_eq!(david["years"]["label"], "okolo 1040 – 970 pred Kr.");
    let family = &david["family"];
    let fathers = family["ancestors"].as_array().expect("ancestors");
    assert_eq!(fathers.first().map(|p| &p["name"]), Some(&json!("Adam")));
    assert_eq!(fathers.last().map(|p| &p["name"]), Some(&json!("Izaj")));
    assert_eq!(family["descendant"]["name"], "Ježiš Kristus");
    assert_eq!(david["verses"][0]["bookCode"], "RUT");
    assert_eq!(david["source"], "STEPBible.org (CC BY 4.0)");
    assert!(david.get("names").is_none(), "matching forms stay here");
}

#[tokio::test]
async fn an_unknown_person_is_404() {
    let app = plain_app().await;
    for uri in ["", "/story"].map(|tail| format!("/bible/study/people/nobody-gen-1-1{tail}")) {
        assert_eq!(call(&app, "GET", &uri).await.0, StatusCode::NOT_FOUND);
    }
}

/// Psalm 60's title names David: KJV verse 1 is two title verses and the first
/// one in the SEB.
#[tokio::test]
async fn the_verses_come_numbered_as_the_translation_read() {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    let app = build_router(state);
    let (_, david) = call(&app, "GET", &format!("{DAVID}?translation=slk-seb")).await;
    let psalm: Vec<&Value> = david["verses"]
        .as_array()
        .expect("verses")
        .iter()
        .filter(|v| v["bookCode"] == "PSA" && v["chapter"] == 60)
        .collect();
    assert_eq!(psalm.len(), 1);
    assert_eq!(
        (&psalm[0]["verse"], &psalm[0]["verseEnd"]),
        (&json!(1), &json!(3))
    );
}

/// A site making stories, its AI answering with one text about a person.
async fn story_app(ai: &MockServer, enabled: bool) -> Router {
    let content = json!({ "text": "Pastier, ktorého Samuel pomazal (1Sam 16:13)." });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_person"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": content.to_string() }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30 }
        })))
        .mount(ai)
        .await;
    let mut state = AppState::in_memory().await.expect("state");
    let settings = AiSettings {
        api_url: format!("{}/v1", ai.uri()),
        api_key: Some("test-key-not-real".into()),
        model: "test/model".into(),
        system_prompt_extra: None,
        spend: None,
    };
    let settings = serde_json::to_string(&settings).expect("json");
    let repository = state.repository();
    repository
        .set_app_setting(AI_SETTINGS_KEY, &settings)
        .await
        .expect("ai settings");
    let mut config = PlaceStoryConfig::from_lookup(|_| None);
    config.enabled = enabled;
    state.set_test_place_stories(PlaceStories::new(config));
    build_router(state)
}

async fn ready(app: &Router, uri: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, view) = call(app, "GET", uri).await;
        if view["state"] != "running" {
            return view;
        }
        assert!(Instant::now() < deadline, "still running: {view}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_text_is_made_once_stored_and_its_references_open() {
    let ai = MockServer::start().await;
    let app = story_app(&ai, true).await;
    let uri = format!("{DAVID}/story");
    assert_eq!(call(&app, "GET", &uri).await.1["state"], "missing");

    let (status, _) = call(&app, "POST", &uri).await;
    let view = ready(&app, &uri).await;
    call(&app, "POST", &uri).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["state"], "ready", "{view}");
    let text = view["body"]["text"].as_str().expect("text");
    assert!(text.starts_with("Pastier"));
    assert_eq!(view["links"]["sections"][0][0]["bookCode"], "1SA");
    let asked = ai.received_requests().await.expect("requests");
    assert_eq!(asked.len(), 1, "the second opening pays nothing");
    let prompt = String::from_utf8_lossy(&asked[0].body).to_string();
    assert!(prompt.contains("father: Jesse") && prompt.contains("Ruth 4:17"));
}

/// "The wife of Lot" is known by him only: no verse to write from, no paid call.
#[tokio::test]
async fn somebody_without_a_verse_has_no_text() {
    let ai = MockServer::start().await;
    let app = story_app(&ai, true).await;
    let uri = "/bible/study/people/jerusalem-wives-2sa-5-13/story";
    assert_eq!(call(&app, "POST", uri).await.0, StatusCode::NOT_FOUND);
    assert_eq!(ai.received_requests().await.map(|r| r.len()), Some(0));
}

#[tokio::test]
async fn a_site_without_ai_refuses_and_still_shows_the_tree() {
    let ai = MockServer::start().await;
    let app = story_app(&ai, false).await;
    let uri = format!("{DAVID}/story");
    assert_eq!(call(&app, "GET", &uri).await.1["state"], "off");
    assert_eq!(call(&app, "POST", &uri).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, "GET", DAVID).await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_chapter_marks_the_people_of_its_verses() {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "eng-kjv", "en", kjv()).await;
    let app = build_router(state);
    let uri = "/bible/study/chapter?translation=eng-kjv&book_code=PSA&chapter=60";
    let (status, chapter) = call(&app, "GET", uri).await;
    assert_eq!(status, StatusCode::OK);
    let verses = chapter["verses"].as_array().expect("verses");
    assert_eq!(verses[0]["people"][0]["id"], "david-rut-4-17");
    assert_eq!(verses[0]["people"][0]["word"], "David");
    // The other lines name nobody and do not carry the key.
    assert!(verses[1..]
        .iter()
        .all(|verse| verse.get("people").is_none()));
}
