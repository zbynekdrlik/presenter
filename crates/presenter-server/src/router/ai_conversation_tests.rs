//! #1076: the AI chat keeps ONE conversation per browser. Two people preparing
//! Bible presentations at the same time shared one global history on SNV
//! (13.12.2026) and the model updated the other person's presentation. These
//! drive the real `/ai/chat`, `/ai/conversation` and `/ai/clear` handlers
//! through the full router against a mock AI backend.

use crate::ai::{AiSettings, AI_SETTINGS_KEY};
use crate::router::asked::raw;
use crate::state::AppState;
use axum::http::{Method, StatusCode};
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CHAT: &str = "/ai/chat";
const CLEAR: &str = "/ai/clear";
const ID_A: &str = "browser-a-0001";
const ID_B: &str = "browser-b-0002";

/// An `AppState` whose AI backend answers every completion with `reply`
/// after `delay`. The mock server is returned so it lives as long as the test.
async fn state_with_backend(reply: &str, delay: Duration) -> (AppState, MockServer) {
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({
                    "choices": [{
                        "message": {"role": "assistant", "content": reply, "tool_calls": null},
                        "finish_reason": "stop"
                    }]
                }))
                .set_delay(delay),
        )
        .mount(&mock_server)
        .await;
    let state = AppState::in_memory().await.unwrap();
    let settings = AiSettings {
        api_url: mock_server.uri(),
        api_key: None,
        model: "test-model".to_string(),
        system_prompt_extra: None,
        spend: None,
    };
    state
        .repository()
        .set_app_setting(AI_SETTINGS_KEY, &serde_json::to_string(&settings).unwrap())
        .await
        .unwrap();
    (state, mock_server)
}

/// GET `/ai/conversation` for `query` (e.g. `?conversationId=x`): the status
/// and the user messages' texts.
async fn user_messages(state: &AppState, query: &str) -> (StatusCode, Vec<String>) {
    let uri = format!("/ai/conversation{query}");
    let (status, conversation) = raw(state, Method::GET, &uri, None).await;
    let texts = conversation
        .get("messages")
        .cloned()
        .and_then(|m| m.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str().map(str::to_string))
        .collect();
    (status, texts)
}

#[tokio::test]
async fn two_conversation_ids_never_see_each_others_turns() {
    let (state, _mock) = state_with_backend("hotovo", Duration::ZERO).await;

    let a = serde_json::json!({"message": "sermon verses", "conversationId": ID_A});
    let (a, _) = raw(&state, Method::POST, CHAT, Some(a)).await;
    let b = serde_json::json!({"message": "offering verses", "conversationId": ID_B});
    let (b, _) = raw(&state, Method::POST, CHAT, Some(b)).await;
    assert_eq!((a, b), (StatusCode::OK, StatusCode::OK));

    let (status_a, seen_a) = user_messages(&state, &format!("?conversationId={ID_A}")).await;
    let (status_b, seen_b) = user_messages(&state, &format!("?conversationId={ID_B}")).await;
    assert_eq!((status_a, status_b), (StatusCode::OK, StatusCode::OK));
    assert_eq!(seen_a, vec!["sermon verses".to_string()]);
    assert_eq!(seen_b, vec!["offering verses".to_string()]);
}

#[tokio::test]
async fn clearing_one_conversation_keeps_the_other() {
    let (state, _mock) = state_with_backend("hotovo", Duration::ZERO).await;
    let one = serde_json::json!({"message": "one", "conversationId": ID_A});
    raw(&state, Method::POST, CHAT, Some(one)).await;
    let two = serde_json::json!({"message": "two", "conversationId": ID_B});
    raw(&state, Method::POST, CHAT, Some(two)).await;

    let cleared = serde_json::json!({"conversationId": ID_A});
    let (status, _) = raw(&state, Method::POST, CLEAR, Some(cleared)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, seen_a) = user_messages(&state, &format!("?conversationId={ID_A}")).await;
    let (_, seen_b) = user_messages(&state, &format!("?conversationId={ID_B}")).await;
    assert!(
        seen_a.is_empty(),
        "the cleared conversation is empty: {seen_a:?}"
    );
    assert_eq!(seen_b, vec!["two".to_string()]);
}

/// Two turns of ONE conversation at the same time: the second waits for the
/// first, so neither turn is lost (the old code ran both on a snapshot and the
/// last write-back won).
#[tokio::test]
async fn concurrent_turns_of_one_conversation_both_keep_their_messages() {
    let (state, _mock) = state_with_backend("hotovo", Duration::from_millis(300)).await;
    let first = serde_json::json!({"message": "first", "conversationId": ID_A});
    let first = raw(&state, Method::POST, CHAT, Some(first));
    let second = serde_json::json!({"message": "second", "conversationId": ID_A});
    let second = raw(&state, Method::POST, CHAT, Some(second));
    let ((s1, _), (s2, _)) = tokio::join!(first, second);
    assert_eq!((s1, s2), (StatusCode::OK, StatusCode::OK));

    let (_, mut seen) = user_messages(&state, &format!("?conversationId={ID_A}")).await;
    seen.sort();
    assert_eq!(seen, vec!["first".to_string(), "second".to_string()]);
}

#[tokio::test]
async fn a_request_without_a_valid_conversation_id_is_refused() {
    let (state, mock) = state_with_backend("hotovo", Duration::ZERO).await;

    for wrong in [
        serde_json::json!({"message": "no id"}),
        serde_json::json!({"message": "bad id", "conversationId": "x"}),
        serde_json::json!({"message": "bad id", "conversationId": "has space 123"}),
    ] {
        let (status, _) = raw(&state, Method::POST, CHAT, Some(wrong.clone())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }
    assert_eq!(user_messages(&state, "").await.0, StatusCode::BAD_REQUEST);
    let nothing = serde_json::json!({});
    let (status, _) = raw(&state, Method::POST, CLEAR, Some(nothing)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        mock.received_requests().await.unwrap().is_empty(),
        "a refused chat never reaches the AI backend"
    );
}

#[tokio::test]
async fn an_unknown_conversation_reads_as_empty() {
    let (state, _mock) = state_with_backend("hotovo", Duration::ZERO).await;
    let (status, seen) = user_messages(&state, "?conversationId=never-used-123").await;
    assert_eq!(status, StatusCode::OK);
    assert!(seen.is_empty());
}

/// Clear while a turn is still running: the turn's messages never come back
/// (they used to be written back over the cleared conversation).
#[tokio::test]
async fn a_clear_during_a_running_turn_stays_cleared() {
    let (state, mock) = state_with_backend("hotovo", Duration::from_millis(500)).await;
    let chat = tokio::spawn({
        let state = state.clone();
        async move {
            let slow = serde_json::json!({"message": "slow one", "conversationId": ID_A});
            raw(&state, Method::POST, CHAT, Some(slow)).await.0
        }
    });
    // The turn is running once its call reached the backend.
    while mock.received_requests().await.unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let cleared = serde_json::json!({"conversationId": ID_A});
    let (status, _) = raw(&state, Method::POST, CLEAR, Some(cleared)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(chat.await.unwrap(), StatusCode::OK);

    let (_, seen) = user_messages(&state, &format!("?conversationId={ID_A}")).await;
    assert!(
        seen.is_empty(),
        "the cleared conversation stays empty: {seen:?}"
    );
}

/// `/ai/clear` with no body or content type is the same 422 as `{}`.
#[tokio::test]
async fn a_clear_without_a_body_is_422() {
    let (state, _mock) = state_with_backend("hotovo", Duration::ZERO).await;
    let (status, _) = raw(&state, Method::POST, CLEAR, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
