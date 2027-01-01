//! The AI's state over HTTP, through the real chat: how the parts of the
//! verdict add up is tested in `presenter-ai`.

use axum::http::{Method, StatusCode};
use presenter_ai::Provider;
use presenter_kit::Env;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::ai::config::AiConfig;
use crate::ai::test_support::{use_ai_at, MODEL};
use crate::ai::AiSettings;
use crate::config::Shared;
use crate::router::asked::raw;
use crate::state::AppState;

/// Ends when the whole answer was streamed, so the end of the call is known
/// before the status is read.
async fn chat(state: &AppState) {
    let ask = json!({ "message": "Odpovedz iba: OK", "conversationId": "status-test-1" });
    raw(state, Method::POST, "/ai/chat", Some(ask)).await;
}

async fn read(state: &AppState, at: &str) -> Value {
    raw(state, Method::GET, at, None).await.1
}

// #764: with a used-up budget OpenRouter still lists its models.
#[tokio::test]
async fn a_chat_refused_for_money_is_in_the_status_until_one_is_answered() {
    let provider = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": MODEL }] })),
        )
        .mount(&provider)
        .await;
    let refusal = "Workspace daily budget of $1.00 exceeded.";
    let answers = [
        ResponseTemplate::new(403).set_body_string(refusal),
        ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "content": "OK" }, "finish_reason": "stop" }]
        })),
    ];
    for answer in answers {
        Mock::given(method("POST"))
            .respond_with(answer)
            .up_to_n_times(1)
            .mount(&provider)
            .await;
    }
    let state = AppState::in_memory().await.unwrap();
    use_ai_at(&state, provider.uri()).await;

    chat(&state).await;
    let error =
        format!("posledné AI volanie zlyhalo: AI odpovedala chybou 403 Forbidden: {refusal}");
    assert_eq!(
        read(&state, "/ai/status").await,
        json!({ "connected": false, "error": error, "lastCallFailed": true, "modelValid": true })
    );
    assert_eq!(
        read(&state, "/healthz").await["ai"],
        json!({ "connected": false, "error": error, "model": MODEL })
    );
    chat(&state).await;
    assert_eq!(
        read(&state, "/ai/status").await,
        json!({ "connected": true, "error": null, "lastCallFailed": false, "modelValid": true })
    );
}

// #1213: what the deploys ask, a few tokens instead of a whole chat.
#[tokio::test]
async fn the_check_finds_an_empty_account_and_is_no_conversation() {
    let provider = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "data": [{ "id": MODEL }] })),
        )
        .mount(&provider)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(402).set_body_string("Insufficient credits"))
        .mount(&provider)
        .await;
    let state = AppState::in_memory().await.unwrap();
    use_ai_at(&state, provider.uri()).await;

    let (status, checked) = raw(&state, Method::POST, "/ai/check", None).await;
    assert_eq!(status, StatusCode::OK);
    let error = "posledné AI volanie zlyhalo: AI odpovedala chybou 402 Payment Required: \
                 Insufficient credits";
    let empty =
        json!({ "connected": false, "error": error, "lastCallFailed": true, "modelValid": true });
    assert_eq!(checked, empty);
    assert_eq!(read(&state, "/ai/status").await, empty);
    let asked = provider.received_requests().await.unwrap();
    let asked = asked.iter().find(|one| one.method.as_str() == "POST");
    let asked: Value = serde_json::from_slice(&asked.unwrap().body).unwrap();
    assert_eq!(asked["messages"].as_array().unwrap().len(), 1, "no prompt");
    assert_eq!(asked.get("tools"), None);
}

// #679: a save on the settings page must not write the environment down.
#[tokio::test]
async fn the_environment_wins_only_for_the_calls() {
    let mut state = AppState::in_memory().await.unwrap();
    let env = Env::of(&[
        ("PRESENTER_AI_API_KEY", "key-of-the-environment"),
        ("PRESENTER_AI_MODEL", "env/model"),
    ]);
    state.set_test_ai_config(AiConfig::read(&env, &Shared::read(&env)));

    let default = AiSettings::from(Provider::default());
    for stored in [default.model.as_str(), MODEL] {
        assert_eq!(state.ai().await.unwrap().model(), "env/model");
        let shown = read(&state, "/ai/settings").await;
        assert_eq!(shown["model"], stored);
        use_ai_at(&state, "http://stored/v1".to_string()).await;
    }
    let mut state = AppState::in_memory().await.unwrap();
    state.set_test_ai_config(AiConfig::read(&env, &Shared::read(&env)));
    let ask = json!({ "apiUrl": "http://stored/v1" });
    raw(&state, Method::PUT, "/ai/settings", Some(ask)).await;
    let written = state.ai_service().stored().await.unwrap();
    assert_eq!((written.api_key, written.model), (None, default.model));
}
