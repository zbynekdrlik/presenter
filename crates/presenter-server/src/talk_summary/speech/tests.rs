//! #1080: the Soniox async client against a wiremock Soniox — never the real
//! API, never a real key.

use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

const KEY: &str = "fake-soniox";

fn config(server: &MockServer) -> SpeechConfig {
    let mut config = SpeechConfig::from_lookup(|name| match name {
        "PRESENTER_LISTEN_SONIOX_API_KEY" => Some(format!(" {KEY} ")),
        "PRESENTER_TALK_STT_URL" => Some(format!("{}/", server.uri())),
        _ => None,
    });
    config.poll = Duration::from_millis(20);
    config.max_wait = Duration::from_secs(5);
    config.request_timeout = Duration::from_secs(5);
    config
}

fn audio() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("VIDEOID0001.webm");
    std::fs::write(&file, b"FAKE-AUDIO").unwrap();
    (dir, file)
}

async fn files_and_deletes(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/v1/files"))
        .and(header("authorization", format!("Bearer {KEY}").as_str()))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "file-1" })))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/v1/files/file-1"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(server)
        .await;
}

#[test]
fn the_settings_default_to_the_newest_async_model_and_need_a_key() {
    let none = SpeechConfig::from_lookup(|_| None);
    assert_eq!(none.key, None);
    assert_eq!(none.model, "stt-async-v6");
    assert_eq!(none.api_url, "https://api.soniox.com");
    let blank = SpeechConfig::from_lookup(|name| {
        (name == "PRESENTER_LISTEN_SONIOX_API_KEY").then(|| "  ".to_string())
    });
    assert_eq!(blank.key, None, "a blank key is no key");
    let set = SpeechConfig::from_lookup(|name| {
        (name == "PRESENTER_TALK_STT_MODEL").then(|| "stt-async-v7".to_string())
    });
    assert_eq!(set.model, "stt-async-v7");
    let keyed = SpeechConfig::from_lookup(|name| {
        (name == "PRESENTER_LISTEN_SONIOX_API_KEY").then(|| "secret-x".to_string())
    });
    assert!(keyed.key.is_some());
    assert!(
        !format!("{keyed:?}").contains("secret-x"),
        "the key never shows in a log line"
    );
}

#[tokio::test]
async fn an_audio_file_is_uploaded_transcribed_read_and_deleted() {
    let server = MockServer::start().await;
    files_and_deletes(&server).await;
    Mock::given(method("POST"))
        .and(path("/v1/transcriptions"))
        .and(body_partial_json(json!({
            "model": "stt-async-v6",
            "file_id": "file-1",
            "language_hints": ["en"]
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "tr-1" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "processing" })))
        .up_to_n_times(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "completed" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-1/transcript"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "tr-1",
            "tokens": [{ "text": "Where", "start_ms": 1000 }, { "text": " there", "start_ms": 1400 }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/v1/transcriptions/tr-1"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let (_dir, file) = audio();
    let transcript = transcribe(&config(&server), &file).await.unwrap();
    let words: String = transcript.tokens.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(words, "Where there");
    let uploads: Vec<_> = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.url.path() == "/v1/files")
        .collect();
    let body = String::from_utf8_lossy(&uploads[0].body).to_string();
    assert!(
        body.contains("name=\"file\"; filename=\"VIDEOID0001.webm\""),
        "{body}"
    );
    assert!(body.contains("FAKE-AUDIO"), "the file's bytes are the part");
}

#[tokio::test]
async fn a_failed_transcription_names_soniox_reason_and_still_deletes() {
    let server = MockServer::start().await;
    files_and_deletes(&server).await;
    Mock::given(method("POST"))
        .and(path("/v1/transcriptions"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "tr-2" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "error", "error_message": "Audio decoding failed."
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/v1/transcriptions/tr-2"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let (_dir, file) = audio();
    let err = transcribe(&config(&server), &file).await.unwrap_err();
    assert_eq!(err, SpeechFailure::Failed("Audio decoding failed.".into()));
    assert_eq!(
        err.to_string(),
        "Prepis zvuku zlyhal: Audio decoding failed."
    );
}

#[tokio::test]
async fn a_refused_key_is_the_status_and_soniox_sentence() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/files"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error_type": "unauthenticated", "error_message": "Invalid API key."
        })))
        .mount(&server)
        .await;
    let (_dir, file) = audio();
    let err = transcribe(&config(&server), &file).await.unwrap_err();
    assert_eq!(
        err,
        SpeechFailure::Status {
            status: 401,
            message: "Invalid API key.".into()
        }
    );
}

#[tokio::test]
async fn a_transcription_that_never_ends_times_out_and_is_deleted() {
    let server = MockServer::start().await;
    files_and_deletes(&server).await;
    Mock::given(method("POST"))
        .and(path("/v1/transcriptions"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "tr-3" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "status": "queued" })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/v1/transcriptions/tr-3"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let mut config = config(&server);
    config.max_wait = Duration::from_millis(100);
    let (_dir, file) = audio();
    assert_eq!(
        transcribe(&config, &file).await.unwrap_err(),
        SpeechFailure::Timeout
    );
}

#[tokio::test]
async fn a_passing_status_error_is_read_again_and_a_lasting_one_ends_the_wait() {
    for (failures, ends_ok) in [(2_u64, true), (3_u64, false)] {
        let server = MockServer::start().await;
        files_and_deletes(&server).await;
        Mock::given(method("POST"))
            .and(path("/v1/transcriptions"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "tr-4" })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/transcriptions/tr-4"))
            .respond_with(ResponseTemplate::new(502).set_body_string("bad gateway"))
            .up_to_n_times(failures)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/transcriptions/tr-4"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "status": "completed" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/transcriptions/tr-4/transcript"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "tokens": [] })))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/v1/transcriptions/tr-4"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let (_dir, file) = audio();
        let outcome = transcribe(&config(&server), &file).await;
        if ends_ok {
            assert!(
                outcome.is_ok(),
                "{failures} blips in a row are ridden out: {outcome:?}"
            );
        } else {
            assert_eq!(
                outcome.unwrap_err(),
                SpeechFailure::Status {
                    status: 502,
                    message: "bad gateway".into()
                },
                "the third in a row ends it"
            );
        }
    }
}

#[tokio::test]
async fn a_refused_status_read_ends_the_wait_at_once() {
    let server = MockServer::start().await;
    files_and_deletes(&server).await;
    Mock::given(method("POST"))
        .and(path("/v1/transcriptions"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "tr-5" })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/transcriptions/tr-5"))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json!({ "error_message": "Not found." })),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/v1/transcriptions/tr-5"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let (_dir, file) = audio();
    assert_eq!(
        transcribe(&config(&server), &file).await.unwrap_err(),
        SpeechFailure::Status {
            status: 404,
            message: "Not found.".into()
        }
    );
}
