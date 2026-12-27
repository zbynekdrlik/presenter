//! #1089: the place stories over HTTP — a fake AI backend (wiremock, the DB
//! `ai-settings` row points at it) that also answers YouTube oEmbed and
//! Wikidata, and a fake sync peer. Never OpenRouter, YouTube or the other site.

use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use presenter_core::bible::place_story::{StoryKey, PROMPT_VERSION};
use serde_json::{json, Value};
use tower::ServiceExt;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::numbering_tests::{kjv, seb, seed};
use crate::ai::{AiSettings, AI_SETTINGS_KEY};
use crate::place_story::{PlaceStories, PlaceStoryConfig, CUT_OFF};
use crate::router::build_router;
use crate::state::startup_mode::StartupMode;
use crate::state::AppState;

pub(super) const CAPERNAUM: &str = "af2161c";
pub(super) const TYRE: &str = "a160272";

fn article_answer() -> Value {
    let content = json!({
        "sections": [
            { "heading": "O mieste", "text": "Rybárske mestečko pri Galilejskom mori." },
            { "heading": "V Biblii", "text": "Ježiš sem prišiel z Nazareta (Mt 4:13)." }
        ],
        "news": [{ "date": "2025", "text": "Odhalili prístav.", "sourceUrl": "https://news.example/port" }],
        "videoUrls": ["https://www.youtube.com/watch?v=yURJfvnInAU"]
    });
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": content.to_string(),
                "annotations": [
                    { "type": "url_citation", "url_citation": { "url": "https://news.example/port", "title": "Prístav" } }
                ]
            },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30, "cost": 0.03 }
    })
}

fn scene_answer() -> Value {
    let content = json!({
        "era": { "title": "Ježišova služba v Galilei", "years": "okolo 28 po Kr.", "summary": "Mapa." },
        "areas": [{ "name": "GALILEA", "kind": "region", "ruler": "Herodes Antipas", "colour": "teal",
                    "ring": [[35.1, 32.6], [35.6, 32.6], [35.6, 33.1], [35.1, 33.1]] }],
        "routes": [],
        "points": [],
        "focus": []
    });
    json!({
        "choices": [{ "message": { "role": "assistant", "content": content.to_string() }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30 }
    })
}

fn question_answer() -> Value {
    let content = json!({ "heading": "Stotník v Kafarnaume", "text": "Bol to veliteľ (Mt 8:5)." });
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": content.to_string(),
                "annotations": [
                    { "type": "url_citation", "url_citation": { "url": "https://news.example/centurion", "title": "Stotník" } }
                ]
            },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30, "cost": 0.02 }
    })
}

/// A fake AI (and oEmbed / Wikidata) answering after `delay`.
pub(in crate::router) async fn fake_ai(delay: Duration) -> MockServer {
    let ai = MockServer::start().await;
    mount_answers(&ai, delay).await;
    ai
}

async fn mount_answers(ai: &MockServer, delay: Duration) {
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_era_scene"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(scene_answer())
                .set_delay(delay),
        )
        .mount(ai)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("openrouter:web_search"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(article_answer())
                .set_delay(delay),
        )
        .mount(ai)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_place_answer"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(question_answer())
                .set_delay(delay),
        )
        // The article's mock matches the web search tool, which both use.
        .with_priority(1)
        .mount(ai)
        .await;
    Mock::given(method("GET"))
        .and(path("/oembed"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "title": "Capernaum - The town of Jesus", "author_name": "Israel", "thumbnail_url": "https://i.ytimg.com/x.jpg"
        })))
        .mount(ai)
        .await;
    Mock::given(method("GET"))
        .and(path("/wikidata"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "entities": {} })))
        .mount(ai)
        .await;
}

/// Calls the fake AI received for one kind (`scene` / `article`).
async fn ai_calls(ai: &MockServer, kind: &str) -> usize {
    let marker = if kind == "scene" {
        "bible_era_scene"
    } else {
        "openrouter:web_search"
    };
    ai.received_requests()
        .await
        .expect("requests")
        .iter()
        .filter(|req| req.url.path() == "/v1/chat/completions")
        .filter(|req| String::from_utf8_lossy(&req.body).contains(marker))
        .count()
}

pub(in crate::router) struct Setup {
    pub(in crate::router) enabled: bool,
    pub(in crate::router) daily_max: u32,
    pub(in crate::router) peer: Option<String>,
    pub(in crate::router) peer_timeout: Duration,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            enabled: true,
            daily_max: 40,
            peer: None,
            peer_timeout: Duration::from_secs(2),
        }
    }
}

pub(in crate::router) async fn state(ai: &MockServer, setup: Setup) -> AppState {
    let mut state = AppState::in_memory().await.expect("state");
    let settings = AiSettings {
        api_url: format!("{}/v1", ai.uri()),
        api_key: Some("test-key-not-real".into()),
        model: "test/model".into(),
        system_prompt_extra: None,
        spend: None,
    };
    state
        .repository()
        .set_app_setting(
            AI_SETTINGS_KEY,
            &serde_json::to_string(&settings).expect("json"),
        )
        .await
        .expect("ai settings");
    let mut config = PlaceStoryConfig::from_lookup(|_| None);
    config.enabled = setup.enabled;
    config.daily_max = setup.daily_max;
    config.model_timeout = Duration::from_secs(10);
    config.oembed_url = format!("{}/oembed", ai.uri());
    config.wikidata_url = format!("{}/wikidata", ai.uri());
    config.commons_url = format!("{}/commons", ai.uri());
    config.peer_url = setup.peer;
    config.peer_timeout = setup.peer_timeout;
    state.set_test_place_stories(PlaceStories::new(config));
    state
}

/// A request that asks for nothing special: the writing ones carry an empty ask.
pub(in crate::router) async fn call(app: &Router, method: &str, uri: &str) -> (StatusCode, Value) {
    send(app, method, uri, json!({})).await
}

pub(in crate::router) async fn send(
    app: &Router,
    method: &str,
    uri: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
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

/// Read `uri` until no job runs on it (10 s at most).
async fn settled(app: &Router, uri: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (status, view) = call(app, "GET", uri).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        if view["state"] != "running" && view["updating"] != true {
            return view;
        }
        assert!(Instant::now() < deadline, "still running: {view}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn article_uri(id: &str) -> String {
    format!("/bible/study/places/{id}/article")
}

#[tokio::test]
async fn the_first_get_is_missing_and_a_post_starts_one_job() {
    let ai = fake_ai(Duration::ZERO).await;
    let app = build_router(state(&ai, Setup::default()).await);

    let (_, before) = call(&app, "GET", &article_uri(CAPERNAUM)).await;
    let (status, started) = call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let ready = settled(&app, &article_uri(CAPERNAUM)).await;

    assert_eq!(before["state"], "missing");
    assert_eq!(status, StatusCode::OK);
    assert!(started["state"] == "running" || started["state"] == "ready");
    assert_eq!(ready["state"], "ready");
    assert_eq!(ready["model"], "test/model");
    assert_eq!(ready["promptVersion"], PROMPT_VERSION);
    assert!(ready["readyAt"].is_string());
    let body = &ready["body"];
    assert_eq!(body["sections"][0]["heading"], "O mieste");
    assert_eq!(
        body["news"][0]["source"], 1,
        "cited by the search's own URL"
    );
    assert_eq!(body["sources"][0]["site"], "news.example");
    assert_eq!(body["videos"][0]["id"], "yURJfvnInAU");
    assert!(
        body["photos"]
            .as_array()
            .is_some_and(|photos| !photos.is_empty()),
        "the place table's own photos"
    );
}

#[tokio::test]
async fn a_second_post_while_running_joins_it_and_pays_once() {
    let ai = fake_ai(Duration::from_millis(600)).await;
    let state = state(&ai, Setup::default()).await;
    let app = build_router(state.clone());

    let (_, first) = call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let (_, second) = call(&app, "POST", &article_uri(CAPERNAUM)).await;
    settled(&app, &article_uri(CAPERNAUM)).await;

    assert_eq!(first["state"], "running");
    assert_eq!(second["state"], "running", "the second tap joins the job");
    assert_eq!(ai_calls(&ai, "article").await, 1);
    let since = (chrono::Utc::now() - chrono::Duration::minutes(1)).fixed_offset();
    let counted = state
        .repository()
        .count_place_ai_calls_since(since)
        .await
        .expect("count");
    assert_eq!(counted, 1);
}

#[tokio::test]
async fn update_keeps_the_stored_body_visible_until_ready() {
    let ai = fake_ai(Duration::from_millis(600)).await;
    let app = build_router(state(&ai, Setup::default()).await);
    call(&app, "POST", &article_uri(CAPERNAUM)).await;
    settled(&app, &article_uri(CAPERNAUM)).await;

    let (_, stored_again) = call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let again = json!({ "update": true });
    let (_, updating) = send(&app, "POST", &article_uri(CAPERNAUM), again).await;
    let (_, meanwhile) = call(&app, "GET", &article_uri(CAPERNAUM)).await;
    let done = settled(&app, &article_uri(CAPERNAUM)).await;

    assert_eq!(
        stored_again["state"], "ready",
        "a plain POST hands the stored one back"
    );
    assert_eq!(updating["updating"], true);
    assert_eq!(meanwhile["state"], "ready");
    assert_eq!(meanwhile["updating"], true);
    assert_eq!(meanwhile["body"]["sections"][0]["heading"], "O mieste");
    assert_eq!(done["updating"], false);
    assert_eq!(ai_calls(&ai, "article").await, 2);
}

#[tokio::test]
async fn a_failed_update_keeps_the_body_and_says_so() {
    let ai = fake_ai(Duration::ZERO).await;
    let app = build_router(state(&ai, Setup::default()).await);
    call(&app, "POST", &article_uri(CAPERNAUM)).await;
    settled(&app, &article_uri(CAPERNAUM)).await;
    ai.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&ai)
        .await;

    let again = json!({ "update": true });
    send(&app, "POST", &article_uri(CAPERNAUM), again).await;
    let after = settled(&app, &article_uri(CAPERNAUM)).await;

    assert_eq!(after["state"], "ready");
    assert_eq!(after["body"]["sections"][0]["heading"], "O mieste");
    assert!(
        after["error"]
            .as_str()
            .is_some_and(|e| e.contains("zlyhal")),
        "{after}"
    );
}

/// What OpenRouter answers when the account has no credit (SNV, 26.12.2026).
const NO_CREDIT_402: &str = r#"{"error":{"message":"This request requires more credits, or fewer max_tokens.","code":402}}"#;

// #1133: "skús znova" cannot help when the account is empty.
#[tokio::test]
async fn an_empty_ai_account_is_named_on_the_sheet_and_in_the_ai_status() {
    let ai = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": "test/model" }] })),
        )
        .mount(&ai)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(402).set_body_string(NO_CREDIT_402))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&ai)
        .await;
    mount_answers(&ai, Duration::ZERO).await;
    let app = build_router(state(&ai, Setup::default()).await);

    call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let failed = settled(&app, &article_uri(CAPERNAUM)).await;
    assert_eq!(failed["state"], "failed");
    let said = failed["error"].as_str().unwrap_or_default();
    assert!(said.contains("došiel kredit"), "{said}");
    assert!(!said.contains("skús znova"), "{said}");

    let questions = format!("/bible/study/places/{CAPERNAUM}/questions");
    send(
        &app,
        "POST",
        &questions,
        json!({ "question": "Kto bol stotník?" }),
    )
    .await;
    let asked = answered(&app, &questions).await;
    let said = asked["questions"][0]["error"].as_str().unwrap_or_default();
    assert!(said.contains("došiel kredit"), "{asked}");

    let (_, status) = call(&app, "GET", "/ai/status").await;
    assert_eq!(status["connected"], false, "{status}");

    // The account was topped up: the next article clears the alarm.
    call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let made = settled(&app, &article_uri(CAPERNAUM)).await;
    assert_eq!(made["state"], "ready", "{made}");
    let (_, status) = call(&app, "GET", "/ai/status").await;
    assert_eq!(status["connected"], true, "{status}");
}

#[tokio::test]
async fn the_daily_cap_counts_every_call_and_refuses_with_429() {
    let ai = fake_ai(Duration::ZERO).await;
    let setup = Setup {
        daily_max: 2,
        ..Setup::default()
    };
    let app = build_router(state(&ai, setup).await);

    let (first, _) = call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let scene = format!("/bible/study/places/{CAPERNAUM}/scene");
    let matthew = json!({ "book": "MAT", "chapter": 4 });
    let (second, _) = send(&app, "POST", &scene, matthew).await;
    let (third, refused) = call(&app, "POST", &article_uri(TYRE)).await;

    assert_eq!((first, second), (StatusCode::OK, StatusCode::OK));
    assert_eq!(third, StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.to_string().contains("denný limit"), "{refused}");
}

#[tokio::test]
async fn off_refuses_409_and_reaches_nothing() {
    let ai = fake_ai(Duration::ZERO).await;
    let setup = Setup {
        enabled: false,
        ..Setup::default()
    };
    let app = build_router(state(&ai, setup).await);

    let (_, view) = call(&app, "GET", &article_uri(CAPERNAUM)).await;
    let (status, refused) = call(&app, "POST", &article_uri(CAPERNAUM)).await;

    assert_eq!(view["state"], "off");
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        refused.to_string().contains("AI tu nie je zapnutá"),
        "{refused}"
    );
    assert!(ai.received_requests().await.expect("requests").is_empty());
}

#[tokio::test]
async fn a_restart_turns_running_into_failed_with_the_body_kept() {
    let ai = fake_ai(Duration::ZERO).await;
    let state = state(&ai, Setup::default()).await;
    let app = build_router(state.clone());
    let fresh = StoryKey::Article {
        place_id: TYRE.to_string(),
    };
    let stored = StoryKey::Article {
        place_id: CAPERNAUM.to_string(),
    };
    let repo = state.repository();
    repo.begin_place_story(&fresh).await.expect("begin");
    repo.begin_place_story(&stored).await.expect("begin");
    let written = r#"{"sections":[],"news":[],"sources":[],"videos":[],"photos":[]}"#;
    repo.finish_place_story(&stored, written, "m", 1)
        .await
        .expect("finish");
    repo.begin_place_story(&stored).await.expect("update");

    state.close_cut_off_place_stories(StartupMode::Normal).await;
    let (_, cut) = call(&app, "GET", &article_uri(TYRE)).await;
    let (_, kept) = call(&app, "GET", &article_uri(CAPERNAUM)).await;

    assert_eq!(cut["state"], "failed");
    assert_eq!(cut["error"], CUT_OFF);
    assert_eq!(kept["state"], "ready");
    assert_eq!(kept["error"], CUT_OFF);
    assert!(kept["body"].is_object());
}

#[tokio::test]
async fn the_seb_joel_4_scene_is_the_kjv_joel_3_scene() {
    let ai = fake_ai(Duration::ZERO).await;
    let state = state(&ai, Setup::default()).await;
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    let app = build_router(state);
    let seb_uri =
        format!("/bible/study/places/{TYRE}/scene?book=JOL&chapter=4&translation=slk-seb");
    let kjv_uri = format!("/bible/study/places/{TYRE}/scene?book=JOL&chapter=3");

    let start = format!("/bible/study/places/{TYRE}/scene");
    let joel = json!({ "book": "JOL", "chapter": 4, "translation": "slk-seb" });
    let (status, _) = send(&app, "POST", &start, joel).await;
    let from_seb = settled(&app, &seb_uri).await;
    let (_, from_kjv) = call(&app, "GET", &kjv_uri).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(from_seb["state"], "ready");
    assert_eq!(from_kjv["state"], "ready");
    assert_eq!(from_kjv["body"], from_seb["body"]);
    assert_eq!(
        from_kjv["body"]["era"]["title"],
        "Ježišova služba v Galilei"
    );
    assert_eq!(from_kjv["body"]["areas"][0]["colour"], "teal");
    let prompt = ai.received_requests().await.expect("requests");
    let asked = String::from_utf8_lossy(&prompt[0].body).to_string();
    assert!(asked.contains("JOL.3"), "the prompt names the KJV chapter");
    assert!(asked.contains(TYRE), "the chapter's places with their ids");
}

#[tokio::test]
async fn a_ready_peer_story_is_copied_with_its_model_and_date() {
    let ai = fake_ai(Duration::ZERO).await;
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/bible/study/places/{CAPERNAUM}/article")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "ready", "updating": false,
            "body": { "sections": [{ "heading": "Z druhej stránky", "text": "x" }],
                      "news": [], "sources": [], "videos": [], "photos": [] },
            "model": "google/gemini-3.8-flash", "promptVersion": PROMPT_VERSION,
            "readyAt": "2026-12-17T09:30:00+00:00"
        })))
        .mount(&peer)
        .await;
    let setup = Setup {
        peer: Some(peer.uri()),
        ..Setup::default()
    };
    let app = build_router(state(&ai, setup).await);

    let (status, view) = call(&app, "POST", &article_uri(CAPERNAUM)).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["state"], "ready");
    assert_eq!(view["model"], "google/gemini-3.8-flash");
    assert_eq!(view["readyAt"], "2026-12-17T09:30:00+00:00");
    assert_eq!(view["body"]["sections"][0]["heading"], "Z druhej stránky");
    assert_eq!(ai_calls(&ai, "article").await, 0, "no paid call");
}

/// The halls run different releases: what one paid for, the other shows.
#[tokio::test]
async fn a_readable_peer_story_of_another_prompt_version_is_copied() {
    for version in [PROMPT_VERSION - 1, PROMPT_VERSION + 1] {
        let ai = fake_ai(Duration::ZERO).await;
        let peer = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/bible/study/places/{CAPERNAUM}/article")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "state": "ready", "updating": false,
                "body": { "sections": [{ "heading": "Z druhej strany", "text": "x" }],
                          "news": [], "sources": [], "videos": [], "photos": [] },
                "model": "google/gemini-3.8-flash", "promptVersion": version,
                "readyAt": "2026-12-17T09:30:00+00:00"
            })))
            .mount(&peer)
            .await;
        let setup = Setup {
            peer: Some(peer.uri()),
            ..Setup::default()
        };
        let app = build_router(state(&ai, setup).await);

        let (_, view) = call(&app, "POST", &article_uri(CAPERNAUM)).await;

        assert_eq!(view["state"], "ready", "version {version}");
        assert_eq!(view["promptVersion"], version);
        assert_eq!(ai_calls(&ai, "article").await, 0, "no paid call");
    }
}

#[tokio::test]
async fn a_peer_story_of_an_unreadable_shape_is_made_here() {
    let ai = fake_ai(Duration::ZERO).await;
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/bible/study/places/{CAPERNAUM}/article")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "ready", "updating": false,
            "body": { "paragraphs": ["an older shape"] },
            "model": "old/model", "promptVersion": 0,
            "readyAt": "2026-12-01T09:30:00+00:00"
        })))
        .mount(&peer)
        .await;
    let setup = Setup {
        peer: Some(peer.uri()),
        ..Setup::default()
    };
    let app = build_router(state(&ai, setup).await);

    call(&app, "POST", &article_uri(CAPERNAUM)).await;
    let ready = settled(&app, &article_uri(CAPERNAUM)).await;

    assert_eq!(ready["model"], "test/model", "made here, not copied");
    assert_eq!(ai_calls(&ai, "article").await, 1);
}

#[tokio::test]
async fn a_down_peer_never_delays_the_local_start_past_its_timeout() {
    let ai = fake_ai(Duration::ZERO).await;
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(10)))
        .mount(&peer)
        .await;
    let setup = Setup {
        peer: Some(peer.uri()),
        peer_timeout: Duration::from_millis(300),
        ..Setup::default()
    };
    let app = build_router(state(&ai, setup).await);
    let started = Instant::now();

    let (status, view) = call(&app, "POST", &article_uri(CAPERNAUM)).await;

    assert_eq!(status, StatusCode::OK);
    assert!(view["state"] == "running" || view["state"] == "ready");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn an_unknown_place_or_book_is_404() {
    let ai = fake_ai(Duration::ZERO).await;
    let app = build_router(state(&ai, Setup::default()).await);

    let (place, _) = call(&app, "GET", &article_uri("a000000")).await;
    let (book, _) = call(
        &app,
        "GET",
        &format!("/bible/study/places/{CAPERNAUM}/scene?book=XYZ&chapter=1"),
    )
    .await;

    assert_eq!(place, StatusCode::NOT_FOUND);
    assert_eq!(book, StatusCode::NOT_FOUND);
}

// #1100: the stored articles name verses in the KJV's numbers; the reader opens
// them in the numbers of the translation being read.
#[tokio::test]
async fn an_article_links_its_references_in_the_readers_numbering() {
    let ai = fake_ai(Duration::ZERO).await;
    let state = state(&ai, Setup::default()).await;
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    let key = StoryKey::Article {
        place_id: TYRE.into(),
    };
    let text = "Prorok (Joel 3:4, 8) a pieseň (Ž 60:1), Joel 2:27–29.";
    let body = json!({
        "sections": [{ "heading": "V Biblii", "text": text }],
        "news": [{ "date": "2025", "text": "Nález k Joel 1:2." }],
        "sources": [], "videos": [], "photos": []
    });
    let repository = state.repository();
    repository.begin_place_story(&key).await.expect("begin");
    repository
        .finish_place_story(&key, &body.to_string(), "m", PROMPT_VERSION)
        .await
        .expect("finish");
    let app = build_router(state);

    let (_, plain) = call(&app, "GET", &article_uri(TYRE)).await;
    let uri = format!("{}?translation=slk-seb", article_uri(TYRE));
    let (_, seb) = call(&app, "GET", &uri).await;

    let links = |view: &Value| -> Vec<(String, Value, Value, Value)> {
        view["links"]["sections"][0]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|link| {
                let at = |field: &str| {
                    usize::try_from(link[field].as_u64().expect("offset")).expect("usize")
                };
                (
                    text[at("start")..at("end")].to_string(),
                    link["label"].clone(),
                    json!([link["bookCode"], link["chapter"], link["verse"]]),
                    link["verseEnd"].clone(),
                )
            })
            .collect()
    };
    let none = Value::Null;
    assert_eq!(
        links(&plain),
        [
            (
                "Joel 3:4".into(),
                none.clone(),
                json!(["JOL", 3, 4]),
                none.clone()
            ),
            ("8".into(), none.clone(), json!(["JOL", 3, 8]), none.clone()),
            (
                "Ž 60:1".into(),
                none.clone(),
                json!(["PSA", 60, 1]),
                none.clone()
            ),
            (
                "Joel 2:27–29".into(),
                none.clone(),
                json!(["JOL", 2, 27]),
                json!(29)
            ),
        ]
    );
    assert_eq!(
        links(&seb),
        [
            (
                "Joel 3:4".into(),
                json!("Joel 4:4"),
                json!(["JOL", 4, 4]),
                none.clone()
            ),
            ("8".into(), json!("4:8"), json!(["JOL", 4, 8]), none.clone()),
            (
                "Ž 60:1".into(),
                json!("Ž 60:1–3"),
                json!(["PSA", 60, 1]),
                json!(3)
            ),
            (
                "Joel 2:27–29".into(),
                json!("Joel 2:27–3:2"),
                json!(["JOL", 2, 27]),
                none.clone()
            ),
        ]
    );
    assert_eq!(seb["links"]["news"][0][0]["bookCode"], "JOL");
    assert_eq!(
        seb["body"]["sections"][0]["text"], text,
        "the text is untouched"
    );
}

#[tokio::test]
async fn the_map_prompt_says_when_the_chapter_happens() {
    let ai = fake_ai(Duration::ZERO).await;
    let app = build_router(state(&ai, Setup::default()).await);
    let uri = format!("/bible/study/places/{CAPERNAUM}/scene");
    let joshua = json!({ "book": "JOS", "chapter": 9 });
    send(&app, "POST", &uri, joshua).await;
    settled(&app, &format!("{uri}?book=JOS&chapter=9")).await;

    let asked = ai.received_requests().await.expect("requests");
    let told = asked
        .iter()
        .any(|req| String::from_utf8_lossy(&req.body).contains("okolo 1406 – 1400 pred Kr."));
    assert!(told, "the map is drawn for the year the sheet shows");
}

async fn answered(app: &Router, uri: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, list) = call(app, "GET", uri).await;
        let running = list["questions"]
            .as_array()
            .is_some_and(|all| all.iter().any(|q| q["state"] == "running"));
        if !running {
            return list;
        }
        assert!(Instant::now() < deadline, "still running: {list}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// #1101, owner 22.12.2026: ask about the place, then "zapracovať do informácií".
#[tokio::test]
async fn a_question_is_answered_and_kept_through_an_update_of_the_article() {
    let ai = fake_ai(Duration::from_millis(600)).await;
    let app = build_router(state(&ai, Setup::default()).await);
    let uri = format!("/bible/study/places/{CAPERNAUM}/questions");
    let ask = json!({ "question": " Kto bol\nstotník? " });

    let (status, asked) = send(&app, "POST", &uri, ask.clone()).await;
    assert_eq!(status, StatusCode::OK, "{asked}");
    assert_eq!(asked["questions"][0]["state"], "running");
    assert_eq!(asked["questions"][0]["question"], "Kto bol stotník?");
    // A double tap asks once.
    let (_, twice) = send(&app, "POST", &uri, ask).await;
    assert_eq!(twice["questions"].as_array().map(Vec::len), Some(1));

    let ready = answered(&app, &uri).await;
    assert_eq!(ready["questions"][0]["state"], "ready");
    assert_eq!(ready["questions"][0]["kept"], false);
    assert_eq!(
        ready["questions"][0]["answer"]["heading"],
        "Stotník v Kafarnaume"
    );
    assert_eq!(
        ready["questions"][0]["answer"]["sources"][0]["site"],
        "news.example"
    );
    assert_eq!(ready["questions"][0]["links"][0]["bookCode"], "MAT");
    assert_eq!(ready["questions"][0]["links"][0]["chapter"], 8);

    let one = format!("{uri}/{}", ready["questions"][0]["id"]);
    let (_, kept) = send(&app, "PUT", &one, json!({ "kept": true })).await;
    assert_eq!(kept["questions"][0]["kept"], true);
    let (refused, _) = call(&app, "DELETE", &one).await;
    assert_eq!(refused, StatusCode::NOT_FOUND, "kept: taken out first");
    let again = json!({ "update": true });
    let (status, _) = send(&app, "POST", &article_uri(CAPERNAUM), again).await;
    assert_eq!(status, StatusCode::OK);
    let made = settled(&app, &article_uri(CAPERNAUM)).await;
    assert_eq!(made["state"], "ready");
    let (_, after) = call(&app, "GET", &uri).await;
    assert_eq!(
        after["questions"][0]["kept"], true,
        "remaking the article keeps it"
    );

    let (_, out) = send(&app, "PUT", &one, json!({ "kept": false })).await;
    assert_eq!(out["questions"][0]["kept"], false);
    let (_, dropped) = call(&app, "DELETE", &one).await;
    assert_eq!(dropped, json!({ "allowed": true, "questions": [] }));
}

#[tokio::test]
async fn a_question_is_refused_when_off_over_the_cap_or_empty() {
    let ai = fake_ai(Duration::ZERO).await;
    let uri = format!("/bible/study/places/{CAPERNAUM}/questions");
    let ask = json!({ "question": "Kto bol stotník?" });

    let off = Setup {
        enabled: false,
        ..Setup::default()
    };
    let app = build_router(state(&ai, off).await);
    let (status, _) = send(&app, "POST", &uri, ask.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, list) = call(&app, "GET", &uri).await;
    assert_eq!(list["allowed"], false, "the sheet shows no box");

    let capped = Setup {
        daily_max: 1,
        ..Setup::default()
    };
    let app = build_router(state(&ai, capped).await);
    let (status, _) = send(&app, "POST", &uri, json!({ "question": " ? " })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    call(&app, "POST", &article_uri(CAPERNAUM)).await;
    settled(&app, &article_uri(CAPERNAUM)).await;
    let (status, _) = send(&app, "POST", &uri, ask.clone()).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "one cap for both");
    let (status, _) = send(&app, "POST", "/bible/study/places/nowhere/questions", ask).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        ai_calls(&ai, "article").await,
        1,
        "only the article was paid"
    );
}
