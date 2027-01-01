//! #1051: the read-aloud API over HTTP — the whole way from a stored chapter
//! to a ranged MP3, against a fake Soniox (wiremock).

use std::collections::BTreeMap;

use axum::http::{header, HeaderMap, Method, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::{json, Value};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request as MockRequest, ResponseTemplate};

use crate::config::ServerConfig;
use crate::router::asked::{bytes_of, raw, request, respond, with};
use crate::router::build_router;
use crate::state::AppState;
use presenter_kit::{Account, ApiKey, Peer};
use presenter_study::testing::{audio_frames, silent_frames};

fn answer(request: &MockRequest) -> ResponseTemplate {
    let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let text = body["text"].as_str().unwrap_or_default();
    ResponseTemplate::new(200).set_body_bytes(silent_frames(text.len()))
}

/// How long an ask waits for a synthesis, and for a place (#1171), and who reads;
/// `None` = as in service.
#[derive(Default)]
struct Changed {
    answer: Option<std::time::Duration>,
    place: Option<std::time::Duration>,
    voice: Option<&'static str>,
}

/// KJV Matthew 1:1-2; the read-aloud on (a fake Soniox) or off.
async fn site(soniox: Option<&MockServer>, dir: &std::path::Path, cap: u64) -> AppState {
    site_with(soniox, dir, cap, Changed::default(), None).await
}

/// `site`, whose chapter asks wait only `within` for a synthesis (#1067).
async fn site_answering_within(
    soniox: Option<&MockServer>,
    dir: &std::path::Path,
    cap: u64,
    within: std::time::Duration,
) -> AppState {
    let changed = Changed {
        answer: Some(within),
        ..Changed::default()
    };
    site_with(soniox, dir, cap, changed, None).await
}

async fn site_with(
    soniox: Option<&MockServer>,
    dir: &std::path::Path,
    cap: u64,
    changed: Changed,
    peer: Option<Peer>,
) -> AppState {
    let mut state = AppState::in_memory().await.expect("state");
    let translation = BibleTranslation::new("eng-kjv", "KJV", "en");
    let verse = |verse: u16, text: &str| {
        let reference = BibleReference::new_with_code("Matthew", "MAT", 40, 1, verse, verse)
            .expect("reference");
        BiblePassage::new(reference, translation.clone(), text.to_string())
    };
    let batch = BibleIngestionBatch::new(
        translation.clone(),
        vec![verse(1, "abcd"), verse(2, "efghijkl")],
    )
    .expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
    let mut study = ServerConfig::for_tests("").study;
    study.aloud.account = soniox.map(|_| Account {
        key: ApiKey("test-key-not-real".to_string()),
        holder: "presenter snv".to_string(),
    });
    let voice = changed.voice.unwrap_or("Adrian").to_string();
    study.aloud.voices = BTreeMap::from([("en".to_string(), vec![voice])]);
    study.aloud.monthly_chars = cap;
    study.aloud.dir = dir.to_path_buf();
    study.aloud.api_url = soniox.map_or_else(|| "http://127.0.0.1:9".to_string(), |g| g.uri());
    study.aloud.peer = peer;
    if let Some(within) = changed.answer {
        study.aloud.answer_within = within;
    }
    if let Some(within) = changed.place {
        study.aloud.place_within = within;
    }
    state.set_test_study(study);
    state
}

const CHAPTER: &str = "/bible/study/audio/chapter";

fn matthew_1() -> Value {
    json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1})
}

/// A recording, or with `range` a part of it.
async fn file(
    state: &AppState,
    url: &str,
    range: Option<&str>,
) -> (StatusCode, Vec<u8>, HeaderMap) {
    let range: Vec<_> = range.map(|range| ("range", range)).into_iter().collect();
    let request = with(request(Method::GET, url, None), &range);
    let response = respond(state, request).await;
    let (status, headers) = (response.status(), response.headers().clone());
    (status, bytes_of(response).await, headers)
}

#[tokio::test]
async fn a_chapter_answers_its_verse_starts_and_a_ranged_file() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(2)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let state = site(Some(&soniox), dir.path(), 1_000).await;

    let (status, config) = raw(&state, Method::GET, "/bible/study/audio", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(config["enabled"], true);
    assert_eq!(config["voices"]["en"][0]["label"], "Adrian");

    let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK, "{audio}");
    assert_eq!(audio["voice"], "Adrian");
    assert_eq!(audio["verses"][0], json!({"verse": 1, "start": 0.0}));
    assert_eq!(audio["verses"][1]["verse"], 2);
    let start = audio["verses"][1]["start"].as_f64().unwrap();
    assert!((start - 4.0 * 0.024).abs() < 1e-9);
    let url = audio["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("/bible/study/audio/file/") && url.ends_with(".mp3"));

    let (status, bytes, headers) = file(&state, &url, Some("bytes=0-95")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes.len(), 96);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(
        headers[header::CONTENT_RANGE],
        format!("bytes 0-95/{}", 144 + 12 * 96)
    );
    let (status, bytes, _) = file(&state, &url, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(audio_frames(&bytes).unwrap().bytes, silent_frames(12));
    let (status, ..) = file(&state, &url, Some("bytes=99999-")).await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
}

#[tokio::test]
async fn refusals_carry_the_pages_sentence() {
    let dir = tempfile::tempdir().unwrap();
    let off = site(None, dir.path(), 1_000).await;
    let (status, refusal) = raw(&off, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(refusal["message"], "Čítanie nahlas nie je nastavené");
    let (_, config) = raw(&off, Method::GET, "/bible/study/audio", None).await;
    assert_eq!(config["enabled"], false);
    assert_eq!(config["reason"], "Čítanie nahlas nie je nastavené");

    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(0)
        .mount(&soniox)
        .await;
    let capped = site(Some(&soniox), dir.path(), 5).await;
    let (status, refusal) = raw(&capped, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let message = refusal["message"].as_str().unwrap();
    assert!(message.starts_with("Mesačný limit čítania nahlas je vyčerpaný (0 z 5 znakov)"));

    let nlt = json!({"translation": "eng-nlt", "bookCode": "MAT", "chapter": 1});
    let (status, refusal) = raw(&capped, Method::POST, CHAPTER, Some(nlt)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(refusal["message"].as_str().unwrap().contains("NLT"));
    let wrong = json!({"translation": "eng-xyz", "bookCode": "MAT", "chapter": 1});
    let (status, _) = raw(&capped, Method::POST, CHAPTER, Some(wrong)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let wrong = json!({"translation": "eng-kjv", "bookCode": "XXX", "chapter": 1});
    let (status, _) = raw(&capped, Method::POST, CHAPTER, Some(wrong)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let wrong = json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1, "voice": "Puck"});
    let (status, _) = raw(&capped, Method::POST, CHAPTER, Some(wrong)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for bad in [
        "/bible/study/audio/file/..%2Fusage.json",
        "/bible/study/audio/file/abc.mp3",
        "/bible/study/audio/file/usage",
    ] {
        let (status, ..) = file(&capped, bad, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
    }
}

/// The real peer contract: this site's own router serves as the other site, and
/// what it has in a voice unknown here is copied too (#1213).
#[tokio::test]
async fn the_other_site_copies_a_chapter_from_this_router_for_nothing() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let there_dir = tempfile::tempdir().unwrap();
    let there = site(Some(&soniox), there_dir.path(), 1_000).await;
    let (status, _) = raw(&there, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK);
    let paid_there = soniox.received_requests().await.unwrap().len();
    assert_eq!(paid_there, 2);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, build_router(there)).await;
    });

    let here_dir = tempfile::tempdir().unwrap();
    let peer = Peer::at(&peer_url);
    let changed = Changed {
        voice: Some("Iris"),
        ..Changed::default()
    };
    let state = site_with(Some(&soniox), here_dir.path(), 1_000, changed, peer).await;
    let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK, "{audio}");
    assert_eq!(
        soniox.received_requests().await.unwrap().len(),
        paid_there,
        "the copy cost nothing"
    );
    assert_eq!(audio["verses"][1]["verse"], 2);
}

/// #1067: a plan range is its own small file — exactly the frames from its
/// first verse's start to the next verse's start (the file's end for the last
/// verse), so the page plays it from 0 with no seek and no end detection.
#[tokio::test]
async fn a_verse_range_is_served_as_its_own_file_of_exactly_its_frames() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(2)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let state = site(Some(&soniox), dir.path(), 1_000).await;
    let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK);
    let url = audio["url"].as_str().unwrap().to_string();

    // Verse 1 = 4 frames ("abcd"), verse 2 = 8 frames ("efghijkl").
    let (status, first, headers) = file(&state, &format!("{url}?from=1&to=1"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    let read = audio_frames(&first).unwrap();
    assert_eq!(read.bytes, silent_frames(4));
    assert_eq!(read.samples, 4 * 576);

    // The chapter's last verse runs to the file's end.
    let (status, last, _) = file(&state, &format!("{url}?from=2&to=2"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(audio_frames(&last).unwrap().bytes, silent_frames(8));

    // Range-aware like the whole file (Safari asks in ranges).
    let (status, part, headers) =
        file(&state, &format!("{url}?from=2&to=2"), Some("bytes=0-9")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part, last[..10].to_vec());
    assert_eq!(
        headers[header::CONTENT_RANGE],
        format!("bytes 0-9/{}", last.len())
    );

    // A verse the recording does not hold, or a reversed range: no audio.
    for query in ["from=3&to=3", "from=2&to=1", "from=x&to=1"] {
        let (status, ..) = file(&state, &format!("{url}?{query}"), None).await;
        assert!(status.is_client_error(), "{query}: {status}");
    }
    // Half a range; a recording that is not there is told first.
    let (status, ..) = file(&state, &format!("{url}?from=1"), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = format!("/bible/study/audio/file/{}.mp3?from=1", "0".repeat(64));
    let (status, ..) = file(&state, &unknown, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

fn matthew_1_saying(verses: Value) -> Value {
    let mut ask = matthew_1();
    ask["place"] = json!({"verses": verses, "goesOn": false});
    ask
}

/// #1171: the place of the verses is said in front of them, in their own file.
#[tokio::test]
async fn a_range_is_served_after_its_place() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(3)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let state = site(Some(&soniox), dir.path(), 1_000).await;
    let ask = matthew_1_saying(json!([{"from": 2, "to": 2}]));
    let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(ask.clone())).await;
    assert_eq!(status, StatusCode::OK, "{audio}");
    let asked = soniox.received_requests().await.unwrap();
    let mut texts = asked.iter().map(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        body["text"].as_str().unwrap().to_string()
    });
    let sentence = "Matthew, verse 2.";
    assert!(
        texts.any(|text| text == sentence),
        "a book of one chapter here"
    );
    // The sentence and half a second of silence, in whole frames of 24 ms.
    let frames = sentence.len() + 21;
    let seconds = audio["place"]["duration"].as_f64().unwrap();
    assert!((seconds - frames as f64 * 0.024).abs() < 1e-9, "{audio}");

    let url = audio["url"].as_str().unwrap();
    let place = audio["place"]["key"].as_str().unwrap();
    let said = format!("{url}?from=2&to=2&place={place}");
    let (status, bytes, _) = file(&state, &said, None).await;
    assert_eq!(status, StatusCode::OK);
    let read = audio_frames(&bytes).unwrap();
    assert_eq!(read.bytes, silent_frames(frames + 8));
    let (status, part, _) = file(&state, &said, Some("bytes=0-9")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part, bytes[..10].to_vec());
    for unknown in ["0".repeat(64), "usage.json".to_string()] {
        let (status, ..) = file(&state, &format!("{url}?from=2&to=2&place={unknown}"), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{unknown}");
    }

    // Asked again it is paid no more, and without a place there is none.
    let (_, again) = raw(&state, Method::POST, CHAPTER, Some(ask)).await;
    assert_eq!(again["place"], audio["place"]);
    let (_, plain) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(plain["place"], Value::Null);
    let wrong = matthew_1_saying(json!([{"from": 2, "to": 3}]));
    let (status, _) = raw(&state, Method::POST, CHAPTER, Some(wrong)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// #1213: the stored chapter goes on in the old voice, which is no longer on offer,
/// and so does the sentence in front of it.
#[tokio::test]
async fn a_place_is_said_by_who_reads_its_verses() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let before = site(Some(&soniox), dir.path(), 1_000).await;
    let (status, _) = raw(&before, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK);

    let changed = Changed {
        voice: Some("Iris"),
        ..Changed::default()
    };
    let now = site_with(Some(&soniox), dir.path(), 1_000, changed, None).await;
    let ask = matthew_1_saying(json!([{"from": 2, "to": 2}]));
    let (status, audio) = raw(&now, Method::POST, CHAPTER, Some(ask)).await;
    assert_eq!(status, StatusCode::OK, "{audio}");
    assert!(audio["place"]["key"].is_string(), "{audio}");
    let asked = soniox.received_requests().await.unwrap();
    let voices = asked.iter().map(|request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        body["voice"].as_str().unwrap().to_string()
    });
    // Two verses, then only the sentence.
    assert_eq!(voices.collect::<Vec<_>>(), ["Adrian"; 3]);
}

/// #1171: a day never stops because a place could not be recorded.
#[tokio::test]
async fn the_verses_are_read_without_a_place_that_cannot_be_recorded() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(2)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    // The chapter's 12 characters spend the month.
    let state = site(Some(&soniox), dir.path(), 12).await;
    let (status, _) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK);
    let ask = matthew_1_saying(json!([{"from": 1, "to": 2}]));
    let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(ask)).await;
    assert_eq!(status, StatusCode::OK, "{audio}");
    assert_eq!(audio["place"], Value::Null);
    assert_eq!(audio["verses"][1]["verse"], 2);
}

/// #1171: a chapter that is there is read at once, whatever its place does: the
/// place is said the next time.
#[tokio::test]
async fn a_chapter_that_is_there_does_not_wait_for_a_slow_or_failing_place() {
    let soniox = MockServer::start().await;
    let is_place = |text: &'static str| wiremock::matchers::body_string_contains(text);
    Mock::given(method("POST"))
        .and(is_place("verse 1."))
        .respond_with(|request: &MockRequest| {
            answer(request).set_delay(std::time::Duration::from_millis(1_000))
        })
        .mount(&soniox)
        .await;
    Mock::given(method("POST"))
        .and(is_place("verse 2."))
        .respond_with(ResponseTemplate::new(503))
        .mount(&soniox)
        .await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .with_priority(10)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let changed = Changed {
        place: Some(std::time::Duration::from_millis(200)),
        ..Changed::default()
    };
    let state = site_with(Some(&soniox), dir.path(), 1_000, changed, None).await;
    let (status, _) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::OK);
    for verse in [1, 2] {
        let started = std::time::Instant::now();
        let ask = matthew_1_saying(json!([{"from": verse, "to": verse}]));
        let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(ask)).await;
        assert_eq!(status, StatusCode::OK, "{audio}");
        assert_eq!(audio["place"], Value::Null, "verse {verse}");
        assert!(started.elapsed() < std::time::Duration::from_millis(900));
    }
    // The slow one went on by itself.
    let mut place = Value::Null;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let ask = matthew_1_saying(json!([{"from": 1, "to": 1}]));
        let (_, audio) = raw(&state, Method::POST, CHAPTER, Some(ask)).await;
        place = audio["place"].clone();
        if place != Value::Null {
            break;
        }
    }
    assert!(place["key"].is_string(), "{place}");
}

/// #1067: a chapter synthesis can take 120 s and the Cloudflare tunnel cuts a
/// request at 100 s, so an ask never waits for a whole synthesis: past a
/// short wait it answers 202 "preparing", the synthesis goes on, and the page
/// asks again until the recording is there — paid once.
#[tokio::test]
async fn a_slow_synthesis_answers_preparing_and_the_next_asks_find_it() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(|request: &MockRequest| {
            answer(request).set_delay(std::time::Duration::from_millis(800))
        })
        .expect(2)
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let state = site_answering_within(
        Some(&soniox),
        dir.path(),
        1_000,
        std::time::Duration::from_millis(50),
    )
    .await;

    let (status, preparing) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{preparing}");
    assert_eq!(preparing["preparing"], true);
    assert_eq!(preparing["message"], "Pripravujem čítanie…");
    // Asked again while it runs: still preparing, nothing paid twice.
    let (status, _) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let mut ready = None;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let (status, audio) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
        if status == StatusCode::OK {
            ready = Some(audio);
            break;
        }
        assert_eq!(status, StatusCode::ACCEPTED);
    }
    let audio = ready.expect("the recording came");
    assert_eq!(audio["verses"][1]["verse"], 2);
    assert!(audio["url"].as_str().unwrap().ends_with(".mp3"));
}

/// A synthesis that fails after the ask answered "preparing" is told to the
/// next asks (for 30 s), with the page's sentence.
#[tokio::test]
async fn a_failed_background_synthesis_is_told_to_the_next_ask() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({"error_type": "bad", "error_message": "no"}))
                .set_delay(std::time::Duration::from_millis(300)),
        )
        .mount(&soniox)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let state = site_answering_within(
        Some(&soniox),
        dir.path(),
        1_000,
        std::time::Duration::from_millis(20),
    )
    .await;
    let (status, _) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let mut told = None;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let (status, refusal) = raw(&state, Method::POST, CHAPTER, Some(matthew_1())).await;
        if status != StatusCode::ACCEPTED {
            told = Some((status, refusal));
            break;
        }
    }
    let (status, refusal) = told.expect("the failure came");
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let message = refusal["message"].as_str().unwrap();
    assert!(message.starts_with("Nahrávku sa nepodarilo pripraviť"));
}
