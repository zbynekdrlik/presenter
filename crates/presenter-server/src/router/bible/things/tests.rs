//! #1129: a thing's sheet over HTTP, with a fake AI, oEmbed and Commons.

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use serde_json::{json, Value};
use wiremock::matchers::{body_string_contains, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::places::numbering_tests::{kjv, seb, seed};
use super::super::places::story_tests::{fake_ai, state, Setup};
use crate::ai::test_support::MODEL;
use crate::router::asked::raw;
use crate::state::AppState;

const CEDAR: &str = "/bible/study/things/cedar";

/// A Commons file; its preview is served by the fake AI server.
fn file(ai: &MockServer, index: u32, name: &str, licence: &str) -> Value {
    let thumb = format!("{}/thumb/500px-{name}.jpg", ai.uri());
    json!({
        "index": index,
        "imageinfo": [{
            "mime": "image/jpeg", "width": 800,
            "url": format!("https://c/{name}.jpg"), "thumburl": thumb,
            "descriptionurl": format!("https://c/File:{name}"),
            "extmetadata": {
                "LicenseShortName": { "value": licence }, "ImageDescription": { "value": name }
            }
        }]
    })
}

async fn mount_search(ai: &MockServer, words: &str, pages: Value) {
    Mock::given(method("GET"))
        .and(path("/commons"))
        .and(query_param("gsrsearch", format!("{words} filetype:bitmap")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "query": { "pages": pages } })),
        )
        .mount(ai)
        .await;
}

async fn answer_photos(ai: &MockServer, priority: u8, answer: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_thing_photos"))
        .respond_with(answer)
        .with_priority(priority)
        .mount(ai)
        .await;
}

fn chosen(photos: &[u32]) -> ResponseTemplate {
    let content = json!({ "photos": photos }).to_string();
    ResponseTemplate::new(200).set_body_json(json!({
        "choices": [{ "message": { "role": "assistant", "content": content }, "finish_reason": "stop" }]
    }))
}

fn captions(view: &Value) -> Vec<&str> {
    (view["body"]["photos"].as_array().expect("photos").iter())
        .filter_map(|photo| photo["caption"].as_str())
        .collect()
}

/// The AI's article of the cedar, and Commons refusing the first search once.
async fn cedar_ai() -> MockServer {
    let ai = fake_ai(Duration::ZERO).await;
    let content = json!({
        "sections": [{ "heading": "Čo je to za rastlinu", "text": "Strom z Libanonu (1Kr 7:2)." }],
        "videoUrls": ["https://www.youtube.com/watch?v=yURJfvnInAU"],
        "photoSearches": ["Cedrus libani", "cedar coffin"]
    });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_thing_article"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": content.to_string() }, "finish_reason": "stop" }]
        })))
        .with_priority(1)
        .mount(&ai)
        .await;
    Mock::given(method("GET"))
        .and(path("/commons"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&ai)
        .await;
    let trees = json!([
        file(&ai, 3, "third", "CC0"),
        file(&ai, 1, "first", "CC BY 4.0"),
        file(&ai, 2, "closed", "CC BY-NC 4.0"),
        file(&ai, 4, "fourth", "CC BY-SA 3.0"),
        file(&ai, 5, "fifth", "CC0"),
    ]);
    mount_search(&ai, "Cedrus libani", trees).await;
    let coffins = json!([
        file(&ai, 1, "first", "CC BY 4.0"),
        file(&ai, 2, "coffin", "CC0")
    ]);
    mount_search(&ai, "cedar coffin", coffins).await;
    Mock::given(method("GET"))
        .and(path_regex("^/thumb/250px-"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"jpeg".to_vec(), "image/jpeg"))
        .mount(&ai)
        .await;
    // All but the fourth of its candidates, in their order.
    answer_photos(&ai, 3, chosen(&[1, 2, 3, 5])).await;
    ai
}

async fn settled(state: &AppState, uri: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (status, view) = raw(state, Method::GET, uri, None).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        if view["state"] != "running" {
            return view;
        }
        assert!(Instant::now() < deadline, "still running: {view}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_thing_answers_with_its_words_and_verses() {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    let (status, bronze) = raw(&state, Method::GET, "/bible/study/things/bronze", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bronze["name"], "Bronz");
    assert_eq!(bronze["kindLabel"], "kov");
    assert_eq!(bronze["also"], json!(["meď"]));
    assert_eq!(bronze["verses"][0]["bookCode"], "GEN");
    assert!(bronze.get("sk").is_none(), "matching words stay here");
    let numbered = raw(
        &state,
        Method::GET,
        &format!("{CEDAR}?translation=slk-seb"),
        None,
    )
    .await;
    assert_eq!(numbered.1["verses"].as_array().map(Vec::len), Some(70));
    for tail in ["", "/article", "/captions"] {
        let uri = format!("/bible/study/things/wine{tail}");
        assert_eq!(
            raw(&state, Method::GET, &uri, None).await.0,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn the_article_is_made_once_with_the_photos_its_searches_found() {
    let ai = cedar_ai().await;
    let state = state(&ai, Setup::default()).await;
    let uri = format!("{CEDAR}/article");
    assert_eq!(
        raw(&state, Method::GET, &uri, None).await.1["state"],
        "missing"
    );

    assert_eq!(
        raw(&state, Method::POST, &uri, None).await.0,
        StatusCode::OK
    );
    let view = settled(&state, &uri).await;
    raw(&state, Method::POST, &uri, None).await;

    assert_eq!(view["state"], "ready", "{view}");
    let photos = captions(&view);
    // Best hit first, open licences, no photo twice; the
    // refused first search was asked again.
    assert_eq!(photos, ["first", "third", "fourth", "coffin"]);
    assert_eq!(view["body"]["videos"][0]["id"], "yURJfvnInAU");
    assert_eq!(view["links"]["sections"][0][0]["bookCode"], "1KI");
    let calls = ai.received_requests().await.expect("requests");
    let paid = |req: &&wiremock::Request| {
        String::from_utf8_lossy(&req.body).contains("bible_thing_article")
    };
    assert_eq!(calls.iter().filter(paid).count(), 1);
    let asked = calls.iter().find(paid).expect("the call");
    let body = String::from_utf8_lossy(&asked.body).to_string();
    assert!(body.contains("Slovak Bibles: Céder"), "{body}");
}

/// 26.12.2026: bronze showed an indecent statuette and a tourist at a plaque.
#[tokio::test]
async fn the_ai_looks_at_the_photos_and_chooses_them() {
    let ai = cedar_ai().await;
    answer_photos(&ai, 1, chosen(&[5, 9, 2, 5])).await;
    let state = state(&ai, Setup::default()).await;
    let uri = format!("{CEDAR}/article");
    raw(&state, Method::POST, &uri, None).await;
    let view = settled(&state, &uri).await;
    // Its order; a number it was not given or said twice is left out.
    assert_eq!(captions(&view), ["coffin", "third"]);

    let calls = ai.received_requests().await.expect("requests");
    let bodies = calls.iter().map(|req| String::from_utf8_lossy(&req.body));
    let asked: Vec<_> = bodies
        .filter(|body| body.contains("bible_thing_photos"))
        .collect();
    assert_eq!(asked.len(), 1);
    let seen = asked[0].matches("data:image/jpeg;base64,anBlZw==").count();
    assert_eq!(seen, 5, "it sees every candidate");
}

/// A photo nobody checked is never shown.
#[tokio::test]
async fn without_the_check_the_article_has_no_photos() {
    let ai = cedar_ai().await;
    answer_photos(&ai, 1, ResponseTemplate::new(500)).await;
    let state = state(&ai, Setup::default()).await;
    let uri = format!("{CEDAR}/article");
    raw(&state, Method::POST, &uri, None).await;
    let view = settled(&state, &uri).await;
    assert_eq!(view["state"], "ready", "{view}");
    assert!(captions(&view).is_empty(), "{view}");
}

#[tokio::test]
async fn an_empty_account_at_the_photos_is_in_the_ais_status() {
    let ai = cedar_ai().await;
    answer_photos(&ai, 1, ResponseTemplate::new(402)).await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": MODEL }] })),
        )
        .mount(&ai)
        .await;
    let state = state(&ai, Setup::default()).await;
    let uri = format!("{CEDAR}/article");
    raw(&state, Method::POST, &uri, None).await;
    assert_eq!(settled(&state, &uri).await["state"], "ready");
    let status = raw(&state, Method::GET, "/ai/status", None).await.1;
    let error = status["error"].as_str().unwrap_or_default();
    assert!(error.contains("402"), "{status}");
}

/// 26.12.2026: Commons' overloaded search answers 200 with an error for a
/// body. The cedar's article was stored without a single photo.
#[tokio::test]
async fn an_overloaded_photo_search_is_asked_again() {
    let ai = cedar_ai().await;
    let busy = json!({ "error": { "code": "cirrussearch-too-busy-error", "info": "Search is currently too busy." } });
    Mock::given(method("GET"))
        .and(path("/commons"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("retry-after", "0")
                .set_body_json(busy),
        )
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&ai)
        .await;
    let state = state(&ai, Setup::default()).await;
    let uri = format!("{CEDAR}/article");
    raw(&state, Method::POST, &uri, None).await;
    let view = settled(&state, &uri).await;
    let photos = view["body"]["photos"].as_array().map(Vec::len);
    assert_eq!(photos, Some(4), "{view}");
}

/// 26.12.2026: the search stayed overloaded for an hour, the categories of
/// the same names answered all the time.
#[tokio::test]
async fn photos_come_from_the_categories_while_the_search_is_down() {
    let ai = cedar_ai().await;
    Mock::given(method("GET"))
        .and(path("/commons"))
        .and(query_param("generator", "search"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("retry-after", "0")
                .set_body_json(json!({ "error": { "code": "cirrussearch-too-busy-error" } })),
        )
        .with_priority(1)
        .mount(&ai)
        .await;
    let mut map = file(&ai, 1, "range map", "CC0");
    map["imageinfo"][0]["mime"] = json!("image/png");
    for (category, pages) in [
        ("Cedrus libani", json!([map, file(&ai, 2, "tree", "CC0")])),
        ("cedar coffin", json!([file(&ai, 1, "coffin", "CC BY 4.0")])),
    ] {
        Mock::given(method("GET"))
            .and(path("/commons"))
            .and(query_param("gcmtitle", format!("Category:{category}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "query": { "pages": pages } })),
            )
            .mount(&ai)
            .await;
    }
    let state = state(&ai, Setup::default()).await;
    let uri = format!("{CEDAR}/article");
    raw(&state, Method::POST, &uri, None).await;
    let view = settled(&state, &uri).await;
    let photos = captions(&view);
    // A photograph before a drawing.
    assert_eq!(photos, ["tree", "range map", "coffin"]);
}

#[tokio::test]
async fn the_captions_of_its_photos_and_videos_are_translated() {
    let ai = cedar_ai().await;
    let answer = json!({ "texts": [
        { "n": 1, "slovak": "prvá" }, { "n": 2, "slovak": "druhá" }, { "n": 3, "slovak": "tretia" },
        { "n": 4, "slovak": "štvrtá" }, { "n": 5, "slovak": "piata" }
    ] });
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("bible_place_captions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": answer.to_string() }, "finish_reason": "stop" }]
        })))
        .with_priority(1)
        .mount(&ai)
        .await;
    let state = state(&ai, Setup::default()).await;
    raw(&state, Method::POST, &format!("{CEDAR}/article"), None).await;
    settled(&state, &format!("{CEDAR}/article")).await;

    let uri = format!("{CEDAR}/captions");
    assert_eq!(
        raw(&state, Method::POST, &uri, None).await.0,
        StatusCode::OK
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let texts = loop {
        let (_, view) = raw(&state, Method::GET, &uri, None).await;
        if view["running"] == false {
            break view["texts"].clone();
        }
        assert!(Instant::now() < deadline, "still running: {view}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(
        texts["Capernaum - The town of Jesus"].is_string(),
        "{texts}"
    );
    assert!(texts["coffin"].is_string(), "{texts}");
}

#[tokio::test]
async fn a_chapter_marks_the_things_of_a_verse() {
    let state = AppState::in_memory().await.expect("state");
    seed(&state, "eng-kjv", "en", kjv()).await;
    seed(&state, "slk-seb", "sk", seb()).await;
    let uri = "/bible/study/chapter?translation=slk-seb&book_code=JOL&chapter=1";
    let (status, chapter) = raw(&state, Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::OK, "{chapter}");
    let first = json!([{ "id": "gold", "word": "Zlato" }]);
    assert_eq!(chapter["verses"][0]["things"], first);
    assert!(chapter["verses"][1].get("things").is_none());
}
