//! #1051: the read-aloud API over HTTP — the whole way from a stored chapter
//! to a ranged MP3, against a fake Soniox (wiremock).

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::{json, Value};
use tower::ServiceExt;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request as MockRequest, ResponseTemplate};

use crate::router::build_router;
use crate::state::AppState;
use crate::study_audio::config::{ApiKey, StudyAudioConfig};
use crate::study_audio::mp3::silent_frames;
use crate::study_audio::StudyAudio;

fn answer(request: &MockRequest) -> ResponseTemplate {
    let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
    let text = body["text"].as_str().unwrap_or_default();
    ResponseTemplate::new(200).set_body_bytes(silent_frames(text.len()))
}

/// KJV Matthew 1:1-2; the read-aloud on (a fake Soniox) or off.
async fn app(soniox: Option<&MockServer>, dir: &std::path::Path, cap: u64) -> Router {
    app_with(soniox, dir, cap, None).await
}

/// `app`, whose chapter asks wait only `within` for a synthesis (#1067).
async fn app_answering_within(
    soniox: Option<&MockServer>,
    dir: &std::path::Path,
    cap: u64,
    within: std::time::Duration,
) -> Router {
    app_with(soniox, dir, cap, Some(within)).await
}

async fn app_with(
    soniox: Option<&MockServer>,
    dir: &std::path::Path,
    cap: u64,
    within: Option<std::time::Duration>,
) -> Router {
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
    let mut voices = BTreeMap::new();
    voices.insert("en".to_string(), vec!["Adrian".to_string()]);
    let key = soniox.map(|_| ApiKey("test-key-not-real".to_string()));
    let audio = StudyAudio::new(StudyAudioConfig {
        key,
        model: "tts-rt-v2".to_string(),
        voices,
        monthly_chars: cap,
        cache_bytes: 1 << 30,
        dir: dir.to_path_buf(),
        api_url: soniox.map_or_else(|| "http://127.0.0.1:9".to_string(), |g| g.uri()),
        peer_url: None,
    });
    let audio = match within {
        Some(within) => audio.with_answer_within(within),
        None => audio,
    };
    state.set_test_study_audio(audio);
    build_router(state)
}

async fn call(
    app: &Router,
    request: Request<Body>,
) -> (StatusCode, Vec<u8>, axum::http::HeaderMap) {
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body")
        .to_vec();
    (status, bytes, headers)
}

fn ask(body: Value) -> Request<Body> {
    Request::post("/bible/study/audio/chapter")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

fn message(bytes: &[u8]) -> String {
    serde_json::from_slice::<Value>(bytes).expect("json")["message"]
        .as_str()
        .unwrap_or_default()
        .to_string()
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
    let app = app(Some(&soniox), dir.path(), 1_000).await;

    let (status, bytes, _) = call(
        &app,
        Request::get("/bible/study/audio")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let config: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(config["enabled"], true);
    assert_eq!(config["voices"]["en"][0]["label"], "Adrian");
    assert_eq!(config["monthlyCharacters"], 1_000);

    let (status, bytes, _) = call(
        &app,
        ask(json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let audio: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(audio["voice"], "Adrian");
    assert_eq!(audio["verses"][0], json!({"verse": 1, "start": 0.0}));
    assert_eq!(audio["verses"][1]["verse"], 2);
    let start = audio["verses"][1]["start"].as_f64().unwrap();
    assert!((start - 4.0 * 0.024).abs() < 1e-9);
    let url = audio["url"].as_str().unwrap().to_string();
    assert!(url.starts_with("/bible/study/audio/file/") && url.ends_with(".mp3"));

    let (status, bytes, headers) = call(
        &app,
        Request::get(&url)
            .header(header::RANGE, "bytes=0-95")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes.len(), 96);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(
        headers[header::CONTENT_RANGE],
        format!("bytes 0-95/{}", 144 + 12 * 96)
    );
    let (status, bytes, _) = call(&app, Request::get(&url).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        crate::study_audio::mp3::audio_frames(&bytes).unwrap().bytes,
        silent_frames(12)
    );
    let (status, ..) = call(
        &app,
        Request::get(&url)
            .header(header::RANGE, "bytes=99999-")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
}

#[tokio::test]
async fn refusals_carry_the_pages_sentence() {
    let dir = tempfile::tempdir().unwrap();
    let off = app(None, dir.path(), 1_000).await;
    let (status, bytes, _) = call(
        &off,
        ask(json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(message(&bytes), "Čítanie nahlas nie je nastavené");
    let (_, bytes, _) = call(
        &off,
        Request::get("/bible/study/audio")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let config: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(config["enabled"], false);
    assert_eq!(config["reason"], "Čítanie nahlas nie je nastavené");

    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .expect(0)
        .mount(&soniox)
        .await;
    let capped = app(Some(&soniox), dir.path(), 5).await;
    let (status, bytes, _) = call(
        &capped,
        ask(json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(message(&bytes).starts_with("Mesačný limit čítania nahlas je vyčerpaný (0 z 5 znakov)"));

    let (status, bytes, _) = call(
        &capped,
        ask(json!({"translation": "eng-nlt", "bookCode": "MAT", "chapter": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(message(&bytes).contains("NLT"));
    let (status, ..) = call(
        &capped,
        ask(json!({"translation": "eng-xyz", "bookCode": "MAT", "chapter": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, ..) = call(
        &capped,
        ask(json!({"translation": "eng-kjv", "bookCode": "XXX", "chapter": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, ..) = call(
        &capped,
        ask(json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1, "voice": "Puck"})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for bad in [
        "/bible/study/audio/file/..%2Fusage.json",
        "/bible/study/audio/file/abc.mp3",
        "/bible/study/audio/file/usage",
    ] {
        let (status, ..) = call(&capped, Request::get(bad).body(Body::empty()).unwrap()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
    }
}

/// The real peer contract: this site's own router serves as the other site.
#[tokio::test]
async fn the_other_site_copies_a_chapter_from_this_router_for_nothing() {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(answer)
        .mount(&soniox)
        .await;
    let there_dir = tempfile::tempdir().unwrap();
    let there = app(Some(&soniox), there_dir.path(), 1_000).await;
    let ask_body = json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1});
    let (status, ..) = call(&there, ask(ask_body.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let paid_there = soniox.received_requests().await.unwrap().len();
    assert_eq!(paid_there, 2);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, there).await;
    });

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
    let mut voices = BTreeMap::new();
    voices.insert("en".to_string(), vec!["Adrian".to_string()]);
    let here_dir = tempfile::tempdir().unwrap();
    state.set_test_study_audio(StudyAudio::new(StudyAudioConfig {
        key: Some(ApiKey("test-key-not-real".to_string())),
        model: "tts-rt-v2".to_string(),
        voices,
        monthly_chars: 1_000,
        cache_bytes: 0,
        dir: here_dir.path().to_path_buf(),
        api_url: soniox.uri(),
        peer_url: Some(peer_url),
    }));
    let here = build_router(state);
    let (status, bytes, _) = call(&here, ask(ask_body)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(
        soniox.received_requests().await.unwrap().len(),
        paid_there,
        "the copy cost nothing"
    );
    let audio: Value = serde_json::from_slice(&bytes).unwrap();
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
    let app = app(Some(&soniox), dir.path(), 1_000).await;
    let (status, bytes, _) = call(
        &app,
        ask(json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let audio: Value = serde_json::from_slice(&bytes).unwrap();
    let url = audio["url"].as_str().unwrap().to_string();

    // Verse 1 = 4 frames ("abcd"), verse 2 = 8 frames ("efghijkl").
    let (status, first, headers) = call(
        &app,
        Request::get(format!("{url}?from=1&to=1"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    let read = crate::study_audio::mp3::audio_frames(&first).unwrap();
    assert_eq!(read.bytes, silent_frames(4));
    assert_eq!(read.samples, 4 * 576);

    // The chapter's last verse runs to the file's end.
    let (status, last, _) = call(
        &app,
        Request::get(format!("{url}?from=2&to=2"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        crate::study_audio::mp3::audio_frames(&last).unwrap().bytes,
        silent_frames(8)
    );

    // Range-aware like the whole file (Safari asks in ranges).
    let (status, part, headers) = call(
        &app,
        Request::get(format!("{url}?from=2&to=2"))
            .header(header::RANGE, "bytes=0-9")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part, last[..10].to_vec());
    assert_eq!(
        headers[header::CONTENT_RANGE],
        format!("bytes 0-9/{}", last.len())
    );

    // A verse the recording does not hold, or a reversed range: no audio.
    for query in ["from=3&to=3", "from=2&to=1", "from=x&to=1"] {
        let (status, ..) = call(
            &app,
            Request::get(format!("{url}?{query}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert!(status.is_client_error(), "{query}: {status}");
    }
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
    let app = app_answering_within(
        Some(&soniox),
        dir.path(),
        1_000,
        std::time::Duration::from_millis(50),
    )
    .await;
    let body = json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1});

    let (status, bytes, _) = call(&app, ask(body.clone())).await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let preparing: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(preparing["preparing"], true);
    assert_eq!(preparing["message"], "Pripravujem čítanie…");
    // Asked again while it runs: still preparing, nothing paid twice.
    let (status, ..) = call(&app, ask(body.clone())).await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let mut ready = None;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let (status, bytes, _) = call(&app, ask(body.clone())).await;
        if status == StatusCode::OK {
            ready = Some(bytes);
            break;
        }
        assert_eq!(status, StatusCode::ACCEPTED);
    }
    let audio: Value = serde_json::from_slice(&ready.expect("the recording came")).unwrap();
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
    let app = app_answering_within(
        Some(&soniox),
        dir.path(),
        1_000,
        std::time::Duration::from_millis(20),
    )
    .await;
    let body = json!({"translation": "eng-kjv", "bookCode": "MAT", "chapter": 1});
    let (status, ..) = call(&app, ask(body.clone())).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let mut told = None;
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let (status, bytes, _) = call(&app, ask(body.clone())).await;
        if status != StatusCode::ACCEPTED {
            told = Some((status, bytes));
            break;
        }
    }
    let (status, bytes) = told.expect("the failure came");
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(message(&bytes).starts_with("Nahrávku sa nepodarilo pripraviť"));
}
