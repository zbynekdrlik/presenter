//! #1080: the talk summaries over HTTP — a fake yt-dlp (shell script) and a
//! fake AI backend (wiremock, the DB `ai-settings` row points at it). Never
//! YouTube, never OpenRouter.

use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::{json, Value};
use tower::ServiceExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::ai::{AiSettings, AI_SETTINGS_KEY};
use crate::router::build_router;
use crate::state::AppState;
use crate::talk_summary::speech::SpeechConfig;
use crate::talk_summary::test_support::{fake_ytdlp_lasting, AUDIO};
use crate::talk_summary::{TalkConfig, TalkSummaries};

const VIDEO: &str = "5Ct8xlTMhiY";

fn model_answer() -> Value {
    let content = json!({
        "meaningSk": "Vízia je od Boha.",
        "points": [{
            "title": "Zákon 1: Bez vízie ľud hynie",
            "verses": ["Proverbs 29:18", "Hezekiah 1:1"],
            "keySentence": "Where there is no vision",
            "summarySk": "Bez vízie ľudia blúdia.",
            "startS": 61
        }]
    });
    json!({
        "choices": [{
            "message": { "role": "assistant", "content": content.to_string() },
            "finish_reason": "stop"
        }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30 }
    })
}

/// An app whose summaries run (`enabled`) with the fake yt-dlp writing
/// `files`, the AI at `ai` and the KJV's Proverbs 29:18 stored.
async fn app(
    enabled: bool,
    files: &[&str],
    ai: Option<&MockServer>,
    bin: &std::path::Path,
) -> Router {
    build_router(app_state(enabled, files, ai, bin, Fake::default()).await)
}

/// How the fake yt-dlp answers and how many runs a day the app allows.
#[derive(Clone)]
struct Fake {
    sleep_s: u32,
    daily_max: u32,
    /// A fake Soniox's base URL: the site has a speech-to-text key.
    stt_url: Option<String>,
    /// The video's length the fake yt-dlp reports, seconds.
    duration_s: f64,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            sleep_s: 0,
            daily_max: crate::talk_summary::DEFAULT_DAILY_MAX,
            stt_url: None,
            duration_s: 8258.4,
        }
    }
}

async fn app_state(
    enabled: bool,
    files: &[&str],
    ai: Option<&MockServer>,
    bin: &std::path::Path,
    fake: Fake,
) -> AppState {
    let mut state = AppState::in_memory().await.expect("state");
    let translation = BibleTranslation::new("eng-kjv", "KJV", "en");
    let reference =
        BibleReference::new_with_code("Proverbs", "PRO", 20, 29, 18, 18).expect("reference");
    let batch = BibleIngestionBatch::new(
        translation.clone(),
        vec![BiblePassage::new(
            reference,
            translation,
            "Where there is no vision".into(),
        )],
    )
    .expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
    if let Some(ai) = ai {
        let settings = AiSettings {
            api_url: format!("{}/v1", ai.uri()),
            api_key: Some("test-key-not-real".into()),
            model: "test/model".into(),
            system_prompt_extra: None,
            spend: None,
        };
        state
            .repository()
            .set_app_setting(AI_SETTINGS_KEY, &serde_json::to_string(&settings).unwrap())
            .await
            .expect("ai settings");
    }
    let ytdlp = fake_ytdlp_lasting(bin, files, 0, "", fake.sleep_s, fake.duration_s);
    let mut config = TalkConfig::from_values(enabled.then_some("on"), ytdlp.to_str());
    config.fetch_timeout = Duration::from_secs(10);
    config.model_timeout = Duration::from_secs(10);
    config.daily_max = fake.daily_max;
    if let Some(url) = fake.stt_url {
        let mut speech = SpeechConfig::from_lookup(|name| match name {
            "PRESENTER_LISTEN_SONIOX_API_KEY" => Some("fake-soniox".into()),
            "PRESENTER_TALK_STT_URL" => Some(url.clone()),
            _ => None,
        });
        speech.poll = Duration::from_millis(20);
        speech.max_wait = Duration::from_secs(5);
        config.speech = speech;
    }
    state.set_test_talk_summaries(TalkSummaries::new(config));
    state
}

async fn answering_ai() -> MockServer {
    let ai = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(model_answer()))
        .mount(&ai)
        .await;
    ai
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn post(body: Value) -> Request<Body> {
    Request::post("/study/talk-summaries")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("request")
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).expect("request")
}

/// Read the summary until it leaves `running` (≤ 10 s).
async fn settled(app: &Router, id: i64) -> Value {
    for _ in 0..200 {
        let (status, body) = send(app, get(&format!("/study/talk-summaries/{id}"))).await;
        assert_eq!(status, StatusCode::OK);
        if body["status"] != "running" {
            return body;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("summary {id} still running");
}

#[tokio::test]
async fn off_at_this_site_says_so_and_starts_nothing() {
    let bin = tempfile::tempdir().unwrap();
    let app = app(false, &["en.json3"], None, bin.path()).await;
    let (status, list) = send(&app, get("/study/talk-summaries")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["enabled"], false);
    let (status, body) = send(&app, post(json!({"url": VIDEO}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(body.to_string().contains("nie je zapnuté"), "{body}");
    let (_, list) = send(&app, get("/study/talk-summaries")).await;
    assert_eq!(list["summaries"], json!([]));
}

#[tokio::test]
async fn a_link_that_is_not_youtube_is_refused() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    let app = app(true, &["en.json3"], Some(&ai), bin.path()).await;
    let (status, body) = send(&app, post(json!({"url": "https://vimeo.com/1234"}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.to_string().contains("YouTube"), "{body}");
    assert!(ai.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_summary_runs_to_points_with_bound_verses_and_time_links() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(model_answer()))
        .mount(&ai)
        .await;
    let app = app(true, &["en.json3"], Some(&ai), bin.path()).await;
    let url = format!("https://www.youtube.com/watch?v={VIDEO}");
    let (status, started) = send(&app, post(json!({"url": url}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["status"], "running");
    assert_eq!(started["videoId"], VIDEO);
    let id = started["id"].as_i64().unwrap();

    let done = settled(&app, id).await;
    assert_eq!(done["status"], "ready", "{done}");
    assert_eq!(done["title"], "A talk");
    assert_eq!(done["durationS"], 8258);
    let point = &done["body"]["points"][0];
    assert_eq!(point["title"], "Zákon 1: Bez vízie ľud hynie");
    assert_eq!(point["startS"], 61);
    assert_eq!(point["verses"][0]["translation"], "eng-kjv");
    assert_eq!(point["verses"][0]["bookCode"], "PRO");
    assert_eq!(
        point["verses"][1]["translation"],
        Value::Null,
        "an unknown book stays text"
    );
    assert_eq!(done["body"]["meaningSk"], "Vízia je od Boha.");

    let asked = ai.received_requests().await.unwrap();
    assert_eq!(asked.len(), 1, "ONE model call");
    let request: Value = serde_json::from_slice(&asked[0].body).unwrap();
    assert_eq!(request["model"], "test/model");
    assert_eq!(
        request["response_format"]["json_schema"]["name"],
        "talk_summary"
    );
    assert_eq!(request["max_tokens"], 32_000);
    let user = request["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("[0:01] hello"), "{user}");
    assert!(user.contains("[1:01] Proverbs 29:18"), "{user}");

    let (_, list) = send(&app, get("/study/talk-summaries")).await;
    assert_eq!(list["enabled"], true);
    assert_eq!(list["summaries"][0]["id"], id);
    assert_eq!(
        list["summaries"][0]["body"],
        Value::Null,
        "the list has no bodies"
    );
}

#[tokio::test]
async fn the_same_video_is_handed_back_unless_again() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(model_answer()))
        .mount(&ai)
        .await;
    let app = app(true, &["en.json3"], Some(&ai), bin.path()).await;
    let (_, first) = send(&app, post(json!({"url": VIDEO}))).await;
    let id = first["id"].as_i64().unwrap();
    settled(&app, id).await;
    let (_, same) = send(
        &app,
        post(json!({"url": format!("https://youtu.be/{VIDEO}")})),
    )
    .await;
    assert_eq!(same["id"], id, "stored one, nothing asked");
    assert_eq!(ai.received_requests().await.unwrap().len(), 1);
    let (_, again) = send(&app, post(json!({"url": VIDEO, "again": true}))).await;
    let again_id = again["id"].as_i64().unwrap();
    assert_ne!(again_id, id);
    assert_eq!(settled(&app, again_id).await["status"], "ready");
    assert_eq!(ai.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_video_without_captions_fails_with_its_reason_and_no_model_call() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    let app = app(true, &[], Some(&ai), bin.path()).await;
    let (_, started) = send(&app, post(json!({"url": VIDEO}))).await;
    let done = settled(&app, started["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "failed");
    assert_eq!(
        done["error"], "Video nemá anglické titulky a prepis zvuku tu nie je nastavený.",
        "no Soniox key at this site: the refusal says so"
    );
    assert!(ai.received_requests().await.unwrap().is_empty());
    let (_, retry) = send(&app, post(json!({"url": VIDEO}))).await;
    assert_ne!(
        retry["id"], started["id"],
        "a failed one is never handed back"
    );
}

#[tokio::test]
async fn a_model_error_fails_the_summary() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": "not json" } }]
        })))
        .mount(&ai)
        .await;
    let app = app(true, &["en.json3"], Some(&ai), bin.path()).await;
    let (_, started) = send(&app, post(json!({"url": VIDEO}))).await;
    let done = settled(&app, started["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "failed");
    assert_eq!(
        done["error"],
        "AI nevrátila použiteľné zhrnutie — skús znova."
    );
}

// #1133: an empty AI account is named, not "skús znova".
#[tokio::test]
async fn an_empty_ai_account_is_named_on_the_summary() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(402).set_body_string("more credits needed"))
        .mount(&ai)
        .await;
    let app = app(true, &["en.json3"], Some(&ai), bin.path()).await;
    let (_, started) = send(&app, post(json!({"url": VIDEO}))).await;
    let done = settled(&app, started["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "failed");
    let said = done["error"].as_str().unwrap_or_default();
    assert!(said.contains("došiel kredit"), "{said}");
}

#[tokio::test]
async fn an_unknown_id_is_404() {
    let bin = tempfile::tempdir().unwrap();
    let app = app(true, &[], None, bin.path()).await;
    let (status, _) = send(&app, get("/study/talk-summaries/999")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_restart_fails_the_running_ones() {
    let state = AppState::in_memory().await.expect("state");
    let made = state
        .repository()
        .create_talk_summary("u", VIDEO, None)
        .await
        .unwrap();
    state.fail_cut_off_talk_summaries().await.unwrap();
    let read = state.talk_summary(made.id).await.unwrap().unwrap();
    assert_eq!(
        read.status,
        presenter_core::talk_summary::SummaryStatus::Failed
    );
    assert_eq!(read.error.as_deref(), Some(crate::talk_summary::CUT_OFF));
}

#[tokio::test]
async fn a_second_ask_while_a_video_runs_gets_that_run_even_with_again() {
    let bin = tempfile::tempdir().unwrap();
    let ai = answering_ai().await;
    let fake = Fake {
        sleep_s: 1,
        ..Fake::default()
    };
    let app = build_router(app_state(true, &["en.json3"], Some(&ai), bin.path(), fake).await);
    let (_, first) = send(&app, post(json!({"url": VIDEO}))).await;
    let (_, second) = send(&app, post(json!({"url": VIDEO, "again": true}))).await;
    assert_eq!(
        second["id"], first["id"],
        "one paid run per video at a time"
    );
    assert_eq!(second["status"], "running");
    assert_eq!(
        settled(&app, first["id"].as_i64().unwrap()).await["status"],
        "ready"
    );
    assert_eq!(ai.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_days_cap_refuses_one_more_paid_run() {
    let bin = tempfile::tempdir().unwrap();
    let ai = answering_ai().await;
    let fake = Fake {
        daily_max: 1,
        ..Fake::default()
    };
    let app = build_router(app_state(true, &["en.json3"], Some(&ai), bin.path(), fake).await);
    let (status, first) = send(&app, post(json!({"url": VIDEO}))).await;
    assert_eq!(status, StatusCode::OK);
    settled(&app, first["id"].as_i64().unwrap()).await;
    // The stored one is still handed back past the cap: it costs nothing.
    let (status, same) = send(&app, post(json!({"url": VIDEO}))).await;
    assert_eq!(
        (status, same["id"].clone()),
        (StatusCode::OK, first["id"].clone())
    );
    let (status, body) = send(&app, post(json!({"url": "dQw4w9WgXcQ"}))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body.to_string().contains("denný limit"), "{body}");
    assert_eq!(ai.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_running_row_no_job_holds_reads_as_failed_and_can_be_made_again() {
    let bin = tempfile::tempdir().unwrap();
    let ai = answering_ai().await;
    let state = app_state(true, &["en.json3"], Some(&ai), bin.path(), Fake::default()).await;
    // A row left `running` (its end could not be stored): no job holds it.
    let orphan = state
        .repository()
        .create_talk_summary("u", VIDEO, None)
        .await
        .unwrap();
    let app = build_router(state);
    let (_, read) = send(&app, get(&format!("/study/talk-summaries/{}", orphan.id))).await;
    assert_eq!(read["status"], "failed");
    assert_eq!(read["error"], crate::talk_summary::ORPHANED);
    let (_, list) = send(&app, get("/study/talk-summaries")).await;
    assert_eq!(list["summaries"][0]["status"], "failed");
    let (_, made) = send(&app, post(json!({"url": VIDEO}))).await;
    assert_ne!(made["id"], orphan.id, "a new run, not the orphan");
    assert_eq!(
        settled(&app, made["id"].as_i64().unwrap()).await["status"],
        "ready"
    );
}

/// A fake Soniox that transcribes any upload to two timed words.
async fn transcribing_soniox(status: &str) -> MockServer {
    let soniox = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/files"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "file-9" })))
        .mount(&soniox)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/transcriptions"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "tr-9" })))
        .mount(&soniox)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-9"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({ "status": status, "error_message": "Audio decoding failed." }),
            ),
        )
        .mount(&soniox)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-9/transcript"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "tokens": [
                { "text": "Where", "start_ms": 2000 },
                { "text": " there is no vision", "start_ms": 2500 },
                { "text": " Proverbs 29:18", "start_ms": 65000 }
            ]
        })))
        .mount(&soniox)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&soniox)
        .await;
    soniox
}

#[tokio::test]
async fn a_video_without_captions_is_summarised_from_its_audio() {
    let bin = tempfile::tempdir().unwrap();
    let ai = answering_ai().await;
    let soniox = transcribing_soniox("completed").await;
    let fake = Fake {
        stt_url: Some(soniox.uri()),
        ..Fake::default()
    };
    let app = build_router(app_state(true, &[], Some(&ai), bin.path(), fake).await);
    let (_, started) = send(&app, post(json!({"url": VIDEO}))).await;
    let done = settled(&app, started["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "ready", "{done}");
    assert_eq!(done["body"]["source"], "audio");
    assert_eq!(done["title"], "A talk");
    assert_eq!(done["body"]["points"][0]["verses"][0]["bookCode"], "PRO");

    let sent = soniox.received_requests().await.unwrap();
    let upload = sent.iter().find(|r| r.url.path() == "/v1/files").unwrap();
    assert!(
        String::from_utf8_lossy(&upload.body).contains(AUDIO),
        "the audio yt-dlp downloaded is what Soniox gets"
    );
    assert!(sent
        .iter()
        .any(|r| r.method.as_str() == "DELETE" && r.url.path() == "/v1/files/file-9"));
    let asked = ai.received_requests().await.unwrap();
    assert_eq!(asked.len(), 1, "ONE model call");
    let request: Value = serde_json::from_slice(&asked[0].body).unwrap();
    let user = request["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("[0:02] Where there is no vision"), "{user}");
    assert!(user.contains("[1:05] Proverbs 29:18"), "{user}");
    assert_eq!(
        std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("talk-audio-{VIDEO}")))
            .count(),
        0,
        "the audio folder is removed"
    );
}

#[tokio::test]
async fn a_failed_transcription_fails_the_summary_with_its_reason_and_no_model_call() {
    let bin = tempfile::tempdir().unwrap();
    let ai = MockServer::start().await;
    let soniox = transcribing_soniox("error").await;
    let fake = Fake {
        stt_url: Some(soniox.uri()),
        ..Fake::default()
    };
    let app = build_router(app_state(true, &[], Some(&ai), bin.path(), fake).await);
    let (_, started) = send(&app, post(json!({"url": "dQw4w9WgXcQ"}))).await;
    let done = settled(&app, started["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "failed");
    assert_eq!(done["error"], "Prepis zvuku zlyhal: Audio decoding failed.");
    assert!(ai.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_video_with_captions_never_reaches_soniox() {
    let bin = tempfile::tempdir().unwrap();
    let ai = answering_ai().await;
    let soniox = transcribing_soniox("completed").await;
    let fake = Fake {
        stt_url: Some(soniox.uri()),
        ..Fake::default()
    };
    let app = build_router(app_state(true, &["en.json3"], Some(&ai), bin.path(), fake).await);
    let (_, started) = send(&app, post(json!({"url": VIDEO}))).await;
    let done = settled(&app, started["id"].as_i64().unwrap()).await;
    assert_eq!(done["status"], "ready");
    assert_eq!(done["body"]["source"], "captions");
    assert!(soniox.received_requests().await.unwrap().is_empty());
}

/// Soniox's file limit is 300 min: a longer caption-less talk is refused
/// before anything is downloaded or paid; exactly 300 min still goes.
#[tokio::test]
async fn a_caption_less_talk_over_300_minutes_is_refused_before_any_download() {
    for (duration_s, video, refused) in [
        (18_060.0, "LongTalk001", true),
        (18_000.0, "LongTalk002", false),
    ] {
        let bin = tempfile::tempdir().unwrap();
        let ai = answering_ai().await;
        let soniox = transcribing_soniox("completed").await;
        let fake = Fake {
            stt_url: Some(soniox.uri()),
            duration_s,
            ..Fake::default()
        };
        let app = build_router(app_state(true, &[], Some(&ai), bin.path(), fake).await);
        let (_, started) = send(&app, post(json!({"url": video}))).await;
        let done = settled(&app, started["id"].as_i64().unwrap()).await;
        let soniox_calls = soniox.received_requests().await.unwrap().len();
        let ai_calls = ai.received_requests().await.unwrap().len();
        if refused {
            assert_eq!(done["status"], "failed", "{done}");
            assert_eq!(
                done["error"],
                "Video nemá anglické titulky a na prepis zvuku je pridlhé (301 min, najviac 300 min)."
            );
            assert_eq!(soniox_calls, 0, "nothing reaches Soniox");
            assert_eq!(ai_calls, 0, "nothing reaches the AI");
        } else {
            assert_eq!(done["status"], "ready", "{done}");
            assert!(soniox_calls > 0, "300 min exactly is transcribed");
        }
    }
}
