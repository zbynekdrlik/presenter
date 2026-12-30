//! #1089: the place stories' settings, media checks and the peer read —
//! against wiremock fakes, never YouTube, Wikimedia or the other site.

use std::sync::Arc;
use std::time::Duration;

use presenter_ai::Cited;
use presenter_core::bible::place_story::PROMPT_VERSION;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::article::{cited_sources, references};
use super::media::{check_videos, commons_photo, commons_photos, open_licence, plain_text};
use super::written::ready_there;
use super::{Stories, StoriesConfig, CUT_OFF, DEFAULT_DAILY_MAX};
use crate::fixture::{refusal, Site};
use crate::{tables, Given};
use presenter_ai::{Ai, AiInUse};
use presenter_api::study::stories::Question;
use presenter_kit::{Env, Peer, Why};

fn config(pairs: &[(&str, &str)]) -> StoriesConfig {
    StoriesConfig::read(&Env::of(pairs), &Given::default())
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
    assert_eq!(config(&[]).oembed_url, "https://www.youtube.com/oembed");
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
    // The author's own sign stays, a dash is a dash.
    assert_eq!(
        plain_text("&amp;lt;1900 &#8217; 1967&ndash;70"),
        "&lt;1900 ’ 1967–70"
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
    let there = Peer::at(&peer.uri()).expect("an address");
    let story = async |id: &str| {
        let path = format!("/bible/study/places/{id}/article");
        ready_there(&there, &path, Duration::from_secs(2)).await
    };

    let ready = story("af2161c").await.expect("a ready story");
    let missing = story("a160272").await;
    let unknown = story("zzz").await;

    assert_eq!(ready.model.as_deref(), Some("google/gemini-3.8-flash"));
    assert_eq!(ready.prompt_version, Some(PROMPT_VERSION));
    assert_eq!(ready.ready_at.as_deref(), Some("2026-12-17T09:30:00+00:00"));
    assert_eq!(missing, None);
    assert_eq!(unknown, None);
}

/// The halls run different releases (#1115): what is copied is the body, its
/// model and its dates, whatever else a newer release answers.
#[tokio::test]
async fn a_story_of_a_newer_release_is_taken_over_not_paid_for_again() {
    let peer = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "checked", "updating": { "since": "2027-02-01" },
            "body": { "sections": [] }, "links": ["another shape"],
            "model": "a/model", "readyAt": "2027-02-01T09:30:00+00:00"
        })))
        .mount(&peer)
        .await;
    let there = Peer::at(&peer.uri()).expect("an address");

    let story = ready_there(&there, "/story", Duration::from_secs(2)).await;

    let story = story.expect("a story that is ready there");
    assert_eq!(story.body, Some(json!({ "sections": [] })));
    assert_eq!(story.model.as_deref(), Some("a/model"));
}

struct NeverAsked;

#[async_trait::async_trait]
impl AiInUse for NeverAsked {
    async fn now(&self) -> anyhow::Result<Ai> {
        anyhow::bail!("the AI is off here")
    }
}

/// Another request may wait 5 s for the other hall meanwhile.
#[tokio::test]
async fn a_question_where_the_ai_is_off_is_refused_without_waiting() {
    let site = Site::empty().await;
    let (off, ai) = (config(&[]), Arc::new(NeverAsked));
    let stories = Stories::new(off, site.repository, site.scripture, ai);
    let stories = Arc::new(stories);
    let _another = stories.jobs.decide().await;
    let question = Question {
        question: "Kto tu býval?".to_string(),
        replaces: None,
        translation: None,
    };

    let asked = stories.ask("af2161c", &question);
    let asked = tokio::time::timeout(Duration::from_secs(2), asked).await;

    let refused = asked.expect("an answer at once").expect_err("refused");
    assert_eq!(refusal(&refused).why, Why::Off);
}

#[test]
fn the_searchs_citations_become_the_sources() {
    let cited = |url: &str, title: &str| Cited {
        title: title.to_string(),
        url: url.to_string(),
    };
    let sources = cited_sources(vec![
        cited("https://cmc-terrasanta.org/n/1", "Port"),
        cited("https://www.youtube.com/watch?v=qnBWjCej87o", "Video"),
    ]);
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].title, "Port");
    assert_eq!(sources[0].site, "cmc-terrasanta.org");
}

#[test]
fn references_name_the_books_in_english() {
    let capernaum = tables::place("af2161c").expect("Capernaum");

    let refs = references(capernaum);

    assert_eq!(refs[0], "Matthew 4:13");
    assert!(refs.iter().any(|r| r.starts_with("John ")));
}

/// Now and then a job ends between the read of its row and the look whether it
/// still runs. Its ready answer was shown as cut off by a restart, and the page
/// asked no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_stored_during_a_read_is_not_a_cut_off_one() {
    let site = Site::empty().await;
    let store = site.repository.clone();
    let stories = Stories::new(
        config(&[]),
        site.repository,
        site.scripture,
        Arc::new(NeverAsked),
    );
    let place = "a0a52ec";
    for round in 0..20 {
        let question = format!("Otázka {round}?");
        let key = super::questions::live_key(place, &question);
        let job = stories.jobs.decide().await.hold(key);
        let asked = store.begin_place_question(place, &question, None).await;
        let id = asked.unwrap().id;
        let store = store.clone();
        let ends = store.clone();
        let end = job.run(async move { ends.end_place_question(id, Err("nevie"), "m").await });
        let list = stories.questions(place, Some("slk-roh")).await;
        let list = list.unwrap();
        end.await.unwrap().unwrap();
        let shown = list.questions.iter().find(|one| one.id == id).unwrap();
        assert_ne!(shown.error.as_deref(), Some(CUT_OFF), "round {round}");
        assert!(store.drop_place_question(place, id).await.unwrap());
    }
}
