//! Router-level tests for `/ai/chat` and `/ai/settings`: the audit of the
//! settings (#661) without the key (#675), a stored address no save rewrites,
//! the idle clear (#665) and what the operator reads when a turn fails.

use crate::ai::test_support::use_ai_at;
use crate::ai::{told_to_operator, OUT_OF_CREDIT};
use crate::router::ai::should_idle_clear;
use crate::router::asked::{bytes_of, raw, request, respond, sent, with};
use axum::http::{Method, StatusCode};
use presenter_ai::{AiError, Provider};
use std::time::{Duration, SystemTime};

// #661 item 3: `PUT /ai/settings` used to write through the bare
// raw upsert with zero audit hook — the ONE settings family
// that could never produce a `settings_audit` row, which is why the
// undiagnosed 2026-08-02 prod model-id edit left no forensic trail. Drives
// the REAL HTTP handler through the full router (not just a pure
// function), matching the `post_ai_chat_...` tests' own style below.

#[tokio::test]
async fn put_ai_settings_records_a_settings_audit_row_with_the_actor() {
    use crate::state::AppState;
    use presenter_persistence::SettingsAuditSource;

    let state = AppState::in_memory().await.unwrap();
    let model = r#"{"model":"claude-sonnet-4-6"}"#.to_string();
    let save = request(Method::PUT, "/ai/settings", Some(model));
    let save = with(save, &[("x-forwarded-for", "10.1.2.3, 10.0.0.1")]);
    assert_eq!(sent(&state, save).await.0, StatusCode::NO_CONTENT);

    let rows = state
        .repository()
        .list_settings_audit(
            Some("app_settings"),
            Some(crate::ai::AI_SETTINGS.key()),
            None,
            10,
        )
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "PUT /ai/settings must record exactly one audit row: {rows:?}"
    );
    assert_eq!(
        rows[0].actor, "10.1.2.3",
        "actor must be extracted from the FIRST X-Forwarded-For hop"
    );
    assert_eq!(rows[0].source, SettingsAuditSource::HttpSetter);
    assert_eq!(
        rows[0].after_json.get("model").and_then(|v| v.as_str()),
        Some("claude-sonnet-4-6"),
        "the audit row must carry the NEW model value: {:?}",
        rows[0].after_json
    );
}

#[tokio::test]
async fn put_ai_settings_falls_back_to_anonymous_actor_with_no_forwarding_headers() {
    use crate::state::AppState;

    let state = AppState::in_memory().await.unwrap();
    let change = serde_json::json!({"model": "claude-sonnet-4-6"});
    let (status, _) = raw(&state, Method::PUT, "/ai/settings", Some(change)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let rows = state
        .repository()
        .list_settings_audit(
            Some("app_settings"),
            Some(crate::ai::AI_SETTINGS.key()),
            None,
            10,
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].actor, "anonymous");
}

// #679 review finding 1: an ORDINARY `PUT /ai/settings` that omits `apiUrl`
// entirely (exactly the payload the two tests above already send) used to
// re-persist whatever the stored settings had read as — which, before
// this fix, could already be the SUBSTITUTED live-proxy URL. Drives the
// REAL `PUT` then `GET` handlers through the full router (not just the
// pure read of the stored settings) to prove the round-trip
// itself preserves the literal default `apiUrl`.

#[tokio::test]
async fn put_ai_settings_with_no_api_url_never_mutates_the_stored_default() {
    use crate::state::AppState;

    let state = AppState::in_memory().await.unwrap();
    let change = serde_json::json!({"model": "claude-sonnet-4-6"});
    let (status, _) = raw(&state, Method::PUT, "/ai/settings", Some(change)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = raw(&state, Method::GET, "/ai/settings", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.get("apiUrl").and_then(|v| v.as_str()),
        Some(Provider::DEFAULT_ADDRESS),
        "a PUT that never mentioned apiUrl must leave the stored value at \
         the literal default, not a substituted live-proxy URL: {body:?}"
    );
}

// An ordinary PUT /ai/settings save that never mentions `apiUrl` must leave a
// stored custom endpoint exactly as the operator configured it (#762 removed
// the bundled-proxy self-heal, so nothing ever rewrites a stored `apiUrl` on a
// no-apiUrl save — this pins that persist-path invariant directly).
#[tokio::test]
async fn put_ai_settings_never_touches_a_stored_custom_api_url() {
    use crate::ai::AI_SETTINGS;
    use crate::state::AppState;

    const FOREIGN_URL: &str = "http://192.168.1.50:11434/v1";

    let state = AppState::in_memory().await.unwrap();
    let non_bundled = crate::ai::AiSettings {
        api_url: FOREIGN_URL.to_string(),
        api_key: None,
        model: "llama3".to_string(),
        system_prompt_extra: None,
    };
    state
        .repository()
        .store_setting(&AI_SETTINGS, &non_bundled)
        .await
        .unwrap();

    let change = serde_json::json!({"model": "llama3.1"});
    let (status, _) = raw(&state, Method::PUT, "/ai/settings", Some(change)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, body) = raw(&state, Method::GET, "/ai/settings", None).await;
    assert_eq!(
        body.get("apiUrl").and_then(|v| v.as_str()),
        Some(FOREIGN_URL),
        "a stored custom apiUrl must never be rewritten by an ordinary \
         no-apiUrl settings save: {body:?}"
    );
}

// #675 review finding 3: `cd7c0f56` replaced `serde_json::to_value(&settings)`
// with `redact_settings_for_audit()` to stop the raw `api_key` from being
// persisted into `settings_audit` (`AiSettings` derives `Serialize`, so the
// naive snapshot would have written the literal key into the DB). But BOTH
// existing PUT-handler tests above leave `api_key: None` the whole time, so
// they pass identically with the fix reverted — this test actually sets a
// real key and asserts the audit row never carries it.
#[tokio::test]
async fn put_ai_settings_with_a_real_api_key_never_writes_it_into_the_audit_row() {
    use crate::state::AppState;

    const SECRET_KEY: &str = "sk-ant-super-secret-do-not-leak-4f8e2b91";

    let state = AppState::in_memory().await.unwrap();
    let change = serde_json::json!({"apiKey": SECRET_KEY});
    let (status, _) = raw(&state, Method::PUT, "/ai/settings", Some(change)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let rows = state
        .repository()
        .list_settings_audit(
            Some("app_settings"),
            Some(crate::ai::AI_SETTINGS.key()),
            None,
            10,
        )
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        1,
        "PUT /ai/settings must record exactly one audit row: {rows:?}"
    );

    // The redacted-away signal: `apiKeySet` must be true (a key WAS set),
    // and it must be the ONLY thing the audit row says about the key.
    assert_eq!(
        rows[0]
            .after_json
            .get("apiKeySet")
            .and_then(|v| v.as_bool()),
        Some(true),
        "after_json must record that a key IS set: {:?}",
        rows[0].after_json
    );

    // The regression: neither snapshot may contain the raw secret anywhere,
    // and neither may carry a raw `apiKey` field at all — only the boolean
    // `apiKeySet`. Stringifying the whole JSON value (rather than checking
    // one named field) is deliberate: it also catches the raw key leaking
    // in via any OTHER field name a future edit might introduce.
    let before_str = rows[0]
        .before_json
        .as_ref()
        .map(serde_json::Value::to_string)
        .unwrap_or_default();
    let after_str = rows[0].after_json.to_string();
    assert!(
        !before_str.contains(SECRET_KEY) && !after_str.contains(SECRET_KEY),
        "the raw API key must never be persisted into the settings_audit row: \
         before={before_str} after={after_str}"
    );
    assert!(
        !after_str.contains("\"apiKey\""),
        "the audit snapshot must never carry a raw `apiKey` field, only the \
         redacted `apiKeySet` boolean: {after_str}"
    );
}

// #665: the shared AI conversation is auto-cleared on the next `chat()` call
// once it has sat idle past the configured window — `should_idle_clear` is
// the pure decision function so this is testable without a real clock or a
// live handler.

#[test]
fn idle_clear_is_false_for_a_fresh_conversation_never_touched() {
    assert!(
        !should_idle_clear(None, SystemTime::now(), Duration::from_secs(1800)),
        "a conversation that has never been touched has nothing to clear"
    );
}

#[test]
fn idle_clear_is_false_while_still_within_the_idle_window() {
    let now = SystemTime::now();
    let last_activity = now - Duration::from_secs(300); // 5 minutes ago
    assert!(
        !should_idle_clear(Some(last_activity), now, Duration::from_secs(1800)),
        "5 minutes of idle must not clear a 30-minute window"
    );
}

#[test]
fn idle_clear_is_true_once_the_idle_window_has_elapsed() {
    let now = SystemTime::now();
    let last_activity = now - Duration::from_secs(1801); // just over 30 minutes ago
    assert!(
        should_idle_clear(Some(last_activity), now, Duration::from_secs(1800)),
        "a conversation idle longer than the window must be cleared"
    );
}

#[test]
fn idle_clear_is_false_exactly_at_the_boundary() {
    // The comparison is a strict `>`, not `>=` — exactly at the boundary
    // must NOT clear. Kills the off-by-one mutant that would flip this to
    // `>=` and clear one tick too early.
    let now = SystemTime::now();
    let last_activity = now - Duration::from_secs(1800);
    assert!(
        !should_idle_clear(Some(last_activity), now, Duration::from_secs(1800)),
        "exactly at the idle window boundary must not yet clear"
    );
}

// #665, #1133: what the operator reads never is the provider's own text for a
// too long conversation or an empty account, also under an added context.
#[test]
fn the_operator_is_told_what_can_be_done() {
    let told = |err: AiError| told_to_operator(&anyhow::Error::from(err).context("while asking"));
    assert!(told(AiError::TooLong).contains("Click \"Clear\""));
    let empty = AiError::OutOfCredit {
        status: reqwest::StatusCode::PAYMENT_REQUIRED,
        body: "This request requires more credits".to_string(),
    };
    assert_eq!(told(empty), OUT_OF_CREDIT);
    let refused = anyhow::anyhow!("connection refused");
    assert_eq!(told_to_operator(&refused), "connection refused");
}

// #665 AC5: `POST /ai/chat` must return the friendly operator-facing error —
// never the provider's raw "prompt is too long" text — when the budget
// cannot be met. Drives the REAL HTTP endpoint through the full router
// (not just the pure `told_to_operator` above).

#[tokio::test]
async fn post_ai_chat_never_leaks_prompt_is_too_long_when_the_budget_is_exceeded() {
    use crate::state::AppState;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    // A mock that WOULD return a raw provider "prompt is too long" rejection
    // if it were ever called — the point of this test is that it must NOT
    // be, because the oversized turn is refused before any provider call.
    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "error": {"message": "prompt is too long: 512000 tokens > 200000 maximum"}
        })))
        .mount(&mock_server)
        .await;

    let state = AppState::in_memory().await.unwrap();
    use_ai_at(&state, mock_server.uri()).await;

    let huge_message = "Z".repeat(400_000);
    let chat = serde_json::json!({"message": huge_message, "conversationId": "budget-test-1"});
    let chat = request(Method::POST, "/ai/chat", Some(chat.to_string()));
    let bytes = bytes_of(respond(&state, chat).await).await;
    let body_text = String::from_utf8_lossy(&bytes);

    assert!(
        !body_text.contains("prompt is too long"),
        "the raw provider rejection text must never reach the SSE stream, got: {body_text}"
    );
    assert!(
        body_text.contains("conversation grew too large"),
        "the friendly Click-Clear message must be shown instead, got: {body_text}"
    );

    let requests = mock_server.received_requests().await.unwrap();
    assert!(
        requests.is_empty(),
        "the provider must never be called once the turn's own content exceeds the budget"
    );
}

// #665 review finding: `should_idle_clear` is well covered as a pure
// function, but nothing drove `chat()`'s ACTUAL idle-clear branch —
// deleting the clear-on-idle call, deleting the activity re-stamp (which
// would disable idle-clear forever), or inverting the condition would all
// silently pass the rest of the suite. These drive the REAL handler
// through the full router.

fn text_response_body(text: &str) -> serde_json::Value {
    serde_json::json!({
        "choices": [{
            "message": {"role": "assistant", "content": text, "tool_calls": null},
            "finish_reason": "stop"
        }]
    })
}

/// The conversation the idle-clear scenarios use (#1076: per browser).
const IDLE_TEST_CONVERSATION: &str = "idle-test-0001";

/// Make a site whose `/ai/chat` provider always replies with `reply`,
/// seed conversation [`IDLE_TEST_CONVERSATION`] with one message carrying
/// `stale_content` and its last activity `age_ago` in the past, then POST a
/// fresh message to it and drain the SSE response fully (so the spawned
/// turn has genuinely finished) before returning that conversation's
/// messages for inspection.
async fn drive_idle_clear_scenario(
    stale_content: &str,
    age_ago: std::time::Duration,
    reply: &str,
) -> Vec<crate::ai::ChatMessage> {
    use crate::ai::ChatMessage;
    use crate::state::AppState;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let mock_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(text_response_body(reply)))
        .mount(&mock_server)
        .await;

    let state = AppState::in_memory().await.unwrap();
    use_ai_at(&state, mock_server.uri()).await;

    let id = presenter_api::assistant::ConversationId::parse(IDLE_TEST_CONVERSATION).unwrap();
    let conversation = state.ai_conversations().get_or_create(&id).await;
    let stale = ChatMessage {
        role: "user".to_string(),
        content: Some(stale_content.to_string()),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        preview: None,
    };
    conversation
        .seed(vec![stale], SystemTime::now() - age_ago)
        .await;

    let chat = serde_json::json!({
        "message": "new question",
        "conversationId": IDLE_TEST_CONVERSATION,
    });
    raw(&state, Method::POST, "/ai/chat", Some(chat)).await;

    conversation.messages().await
}

#[tokio::test]
async fn post_ai_chat_clears_a_conversation_that_has_gone_idle_past_the_window() {
    let conversation = drive_idle_clear_scenario(
        "STALE MESSAGE FROM AN HOUR AGO",
        Duration::from_secs(3600), // well past the 30-minute default window
        "sure, done",
    )
    .await;

    assert!(
        conversation
            .iter()
            .all(|m| m.content.as_deref() != Some("STALE MESSAGE FROM AN HOUR AGO")),
        "the stale prior message must be cleared once the conversation has gone idle: {conversation:?}"
    );
    assert!(
        conversation
            .iter()
            .any(|m| m.role == "user" && m.content.as_deref() == Some("new question")),
        "the new message must still be appended after the clear: {conversation:?}"
    );
}

#[tokio::test]
async fn post_ai_chat_does_not_clear_a_conversation_that_is_still_fresh() {
    let conversation = drive_idle_clear_scenario(
        "RECENT MESSAGE FROM JUST NOW",
        Duration::from_secs(60), // well within the 30-minute default window
        "sure, done",
    )
    .await;

    assert!(
        conversation
            .iter()
            .any(|m| m.content.as_deref() == Some("RECENT MESSAGE FROM JUST NOW")),
        "a conversation that is still within the idle window must NOT be cleared: {conversation:?}"
    );
}
