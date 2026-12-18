//! #1089: the place stories' settings, media checks and the peer read —
//! against wiremock fakes, never YouTube, Wikimedia or the other site.

use std::time::{Duration, Instant};

use presenter_core::bible::place_story::PROMPT_VERSION;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::article::{cited_sources, references};
use super::media::{check_videos, commons_photo, commons_photos, open_licence, plain_text};
use super::peer::fetch_ready;
use super::{PlaceStoryConfig, DEFAULT_DAILY_MAX};
use crate::ai::client::ChatCompletionResponse;
use crate::state::study_places;

fn config(pairs: &[(&str, &str)]) -> PlaceStoryConfig {
    let pairs: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    PlaceStoryConfig::from_lookup(|name| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    })
}

#[test]
fn only_on_turns_it_on_and_the_cap_defaults_to_forty() {
    assert!(config(&[("PRESENTER_STUDY_PLACES_AI", " on ")]).enabled);
    for value in ["", "off", "1", "ON!"] {
        assert!(
            !config(&[("PRESENTER_STUDY_PLACES_AI", value)]).enabled,
            "{value:?}"
        );
    }
    assert_eq!(config(&[]).daily_max, DEFAULT_DAILY_MAX);
    assert_eq!(DEFAULT_DAILY_MAX, 40);
    assert_eq!(
        config(&[("PRESENTER_STUDY_PLACES_DAILY_MAX", " 3 ")]).daily_max,
        3
    );
    assert_eq!(
        config(&[("PRESENTER_STUDY_PLACES_DAILY_MAX", "x")]).daily_max,
        40
    );
    let peer = config(&[("PRESENTER_SYNC_PEER_URL", " http://pp:80/ ")]);
    assert_eq!(peer.peer_url.as_deref(), Some("http://pp:80"));
    assert_eq!(config(&[("PRESENTER_SYNC_PEER_URL", "  ")]).peer_url, None);
    assert_eq!(config(&[]).oembed_url, "https://www.youtube.com/oembed");
}

/// An update starting while the previous job's guard still lives: the old
/// guard going must not take the new job's mark with it.
#[test]
fn a_story_stays_live_while_any_job_holds_it() {
    let stories = super::PlaceStories::new(config(&[]));
    let ending = stories.hold("article:af2161c");
    let update = stories.hold("article:af2161c");

    drop(ending);
    let still = stories.is_live("article:af2161c");
    drop(update);

    assert!(still, "the update still holds it");
    assert!(!stories.is_live("article:af2161c"));
    assert!(!stories.is_live("article:a160272"));
}

#[test]
fn open_licences_only() {
    for open in [
        "CC BY-SA 4.0",
        "CC BY 2.0",
        "CC0",
        "Public domain",
        "PD-old",
        "CC-BY-SA-3.0",
    ] {
        assert!(open_licence(open), "{open}");
    }
    for closed in [
        "",
        "GFDL",
        "CC BY-NC 4.0",
        "CC-BY-ND-2.0",
        "All rights reserved",
        "Fair use",
    ] {
        assert!(!open_licence(closed), "{closed}");
    }
}

#[test]
fn commons_html_becomes_plain_text() {
    assert_eq!(
        plain_text(r#"<a href="//x">Ori&amp;co</a>  <span>  photo</span>"#),
        "Ori&co photo"
    );
    assert_eq!(
        plain_text("&quot;Tell&quot; &#39;Hum&#39;&nbsp;"),
        "\"Tell\" 'Hum'"
    );
}

fn commons_page(mime: &str, licence: &str, width: u64) -> serde_json::Value {
    json!({
        "title": "File:A.jpg",
        "imageinfo": [{
            "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/A.jpg/500px-A.jpg",
            "url": "https://upload.wikimedia.org/wikipedia/commons/a/ab/A.jpg",
            "descriptionurl": "https://commons.wikimedia.org/wiki/File:A.jpg",
            "width": width,
            "mime": mime,
            "extmetadata": {
                "LicenseShortName": { "value": licence },
                "Artist": { "value": "<a href=\"//commons\">Bukvoed</a>" },
                "ImageDescription": { "value": "<p>Ruins at Tell Hum</p>" }
            }
        }]
    })
}

#[test]
fn a_commons_file_becomes_a_photo_with_its_author_and_licence() {
    let photo = commons_photo(&commons_page("image/jpeg", "CC BY-SA 4.0", 4000)).expect("photo");

    assert_eq!(photo.credit, "Bukvoed");
    assert_eq!(photo.licence, "CC BY-SA 4.0");
    assert_eq!(photo.caption, "Ruins at Tell Hum");
    assert!(photo.thumb.ends_with("/500px-A.jpg"));
    assert!(photo.full.ends_with("/1280px-A.jpg"));
    assert_eq!(photo.page, "https://commons.wikimedia.org/wiki/File:A.jpg");

    let small = commons_photo(&commons_page("image/jpeg", "CC0", 900)).expect("photo");
    assert_eq!(
        small.full,
        "https://upload.wikimedia.org/wikipedia/commons/a/ab/A.jpg"
    );
    assert!(commons_photo(&commons_page("image/svg+xml", "CC0", 900)).is_none());
    assert!(commons_photo(&commons_page("image/jpeg", "GFDL", 900)).is_none());
}

fn oembed_answer(title: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "title": title,
        "author_name": "Kanál",
        "thumbnail_url": "https://i.ytimg.com/vi/x/hqdefault.jpg"
    }))
}

#[tokio::test]
async fn videos_that_oembed_refuses_are_left_out() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/oembed"))
        .and(query_param(
            "url",
            "https://www.youtube.com/watch?v=yURJfvnInAU",
        ))
        .respond_with(oembed_answer("Capernaum - The town of Jesus"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/oembed"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let urls = vec![
        "https://www.youtube.com/watch?v=yURJfvnInAU".to_string(),
        "https://youtu.be/yURJfvnInAU".to_string(),
        "https://www.youtube.com/watch?v=deleted0000".to_string(),
        "not a video".to_string(),
    ];

    let videos = check_videos(
        &reqwest::Client::new(),
        &format!("{}/oembed", server.uri()),
        &urls,
    )
    .await;

    assert_eq!(videos.len(), 1);
    assert_eq!(videos[0].id, "yURJfvnInAU");
    assert_eq!(videos[0].title, "Capernaum - The town of Jesus");
    assert_eq!(videos[0].channel, "Kanál");
    let asked = server.received_requests().await.expect("requests").len();
    assert_eq!(
        asked, 2,
        "each distinct id is asked once, a non-video never"
    );
}

#[tokio::test]
async fn commons_photos_follow_the_wikidata_category() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/wikidata"))
        .and(query_param("ids", "Q59174"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "entities": { "Q59174": { "claims": { "P373": [
                { "mainsnak": { "datavalue": { "value": "Capernaum" } } }
            ] } } }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/commons"))
        .and(query_param("gcmtitle", "Category:Capernaum"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "query": { "pages": [
                commons_page("image/jpeg", "CC BY-SA 4.0", 4000),
                commons_page("image/jpeg", "GFDL", 4000)
            ] }
        })))
        .mount(&server)
        .await;

    let photos = commons_photos(
        &reqwest::Client::new(),
        &format!("{}/wikidata", server.uri()),
        &format!("{}/commons", server.uri()),
        "Q59174",
    )
    .await;

    assert_eq!(photos.len(), 1, "the GFDL file is left out");
    assert_eq!(photos[0].licence, "CC BY-SA 4.0");
    let none = commons_photos(
        &reqwest::Client::new(),
        &format!("{}/wikidata", server.uri()),
        &format!("{}/commons", server.uri()),
        "Q1",
    )
    .await;
    assert!(none.is_empty(), "an item without a category gives none");
}

#[tokio::test]
async fn a_ready_peer_story_is_fetched_and_a_missing_one_is_none() {
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/bible/study/places/af2161c/article"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "ready", "updating": false,
            "body": { "sections": [] },
            "model": "google/gemini-3.8-flash", "promptVersion": PROMPT_VERSION,
            "readyAt": "2026-12-17T09:30:00+00:00"
        })))
        .mount(&peer)
        .await;
    Mock::given(method("GET"))
        .and(path("/bible/study/places/a160272/article"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "missing", "updating": false
        })))
        .mount(&peer)
        .await;
    let http = reqwest::Client::new();
    let timeout = Duration::from_secs(2);

    let ready = fetch_ready(
        &http,
        &peer.uri(),
        "/bible/study/places/af2161c/article",
        timeout,
    )
    .await
    .expect("a ready story");
    let missing = fetch_ready(
        &http,
        &peer.uri(),
        "/bible/study/places/a160272/article",
        timeout,
    )
    .await;
    let unknown = fetch_ready(
        &http,
        &peer.uri(),
        "/bible/study/places/zzz/article",
        timeout,
    )
    .await;

    assert_eq!(ready.model.as_deref(), Some("google/gemini-3.8-flash"));
    assert_eq!(ready.prompt_version, Some(PROMPT_VERSION));
    assert_eq!(ready.ready_at.as_deref(), Some("2026-12-17T09:30:00+00:00"));
    assert_eq!(missing, None);
    assert_eq!(unknown, None);
}

#[tokio::test]
async fn an_unreachable_peer_answers_none_within_its_timeout() {
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(10)))
        .mount(&peer)
        .await;
    let started = Instant::now();

    let answer = fetch_ready(
        &reqwest::Client::new(),
        &peer.uri(),
        "/bible/study/places/af2161c/article",
        Duration::from_millis(300),
    )
    .await;

    assert_eq!(answer, None);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn the_searchs_citations_become_the_sources() {
    let response: ChatCompletionResponse = serde_json::from_value(json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "{}",
                "annotations": [
                    { "type": "url_citation", "url_citation": { "url": "https://cmc-terrasanta.org/n/1", "title": "Port" } },
                    { "type": "url_citation", "url_citation": { "url": "https://www.youtube.com/watch?v=qnBWjCej87o", "title": "Video" } },
                    { "type": "file", "file": {} }
                ]
            },
            "finish_reason": "stop"
        }]
    }))
    .expect("response");

    let sources = cited_sources(&response);

    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].title, "Port");
    assert_eq!(sources[0].site, "cmc-terrasanta.org");
}

/// `annotations` is on every AI reply's message: `null` must read as none,
/// never fail the reply (the chat and the talk summaries share the type).
#[test]
fn a_null_annotations_field_is_no_citation() {
    let response: ChatCompletionResponse = serde_json::from_value(json!({
        "choices": [{ "message": { "role": "assistant", "content": "{}", "annotations": null }, "finish_reason": "stop" }]
    }))
    .expect("a null annotations field parses");

    assert!(cited_sources(&response).is_empty());
}

#[test]
fn references_name_the_books_in_english() {
    let capernaum = study_places::place("af2161c").expect("Capernaum");

    let refs = references(capernaum);

    assert_eq!(refs[0], "Matthew 4:13");
    assert!(refs.iter().any(|r| r.starts_with("John ")));
}
