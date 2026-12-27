//! #1043: the AI-tips endpoints through the real router — the row, the
//! audit, the 422s, the startup read — and the interpreter-screen guard a
//! `/listen/ws` reader holds (the socket wiring itself is pinned by
//! `listen-transcript.spec.ts`).

use super::*;
use crate::router::asked::{request, sent};
use axum::http::{HeaderValue, Method, StatusCode};
use serde_json::{json, Value};

const URI: &str = "/bible/suggestions/tips";

async fn send(state: &AppState, method: Method, body: Value) -> (StatusCode, Value) {
    let mut request = request(method, URI, Some(body.to_string()));
    let sender = HeaderValue::from_static("203.0.113.9");
    request.headers_mut().insert("x-forwarded-for", sender);
    sent(state, request).await
}

#[tokio::test]
async fn a_switch_is_stored_for_today_audited_and_a_bad_id_refused() {
    let state = AppState::in_memory().await.unwrap();
    let (status, body) = send(
        &state,
        Method::PUT,
        json!({"operatorId": "bad id", "enabled": true}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.to_string().contains("operátora"), "{body}");
    assert_eq!(
        state.repository.get_app_setting(AI_TIPS_KEY).await.unwrap(),
        None
    );

    let (status, _) = send(
        &state,
        Method::PUT,
        json!({"operatorId": "operator-a1", "enabled": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let stored: AiTipsRow = serde_json::from_str(
        &state
            .repository
            .get_app_setting(AI_TIPS_KEY)
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(stored.day, state.listen.today());
    assert_eq!(stored.operators, ["operator-a1".to_string()].into());
    assert_eq!(
        state.listen.transcription().rows().ai_tips,
        Some(stored),
        "applied to the supervisor's rows"
    );
    let audit = state
        .repository()
        .list_settings_audit(Some("app_settings"), Some(AI_TIPS_KEY), None, 10)
        .await
        .unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].actor, "203.0.113.9");

    let (status, _) = send(
        &state,
        Method::PUT,
        json!({"operatorId": "operator-a1", "enabled": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rows = state.listen.transcription().rows().ai_tips.unwrap();
    assert!(rows.operators.is_empty());
    let (status, body) = send(&state, Method::GET, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.get("tipsOperators").is_some(), "{body}");
}

#[tokio::test]
async fn the_33rd_operator_is_refused_and_stores_nothing() {
    let state = AppState::in_memory().await.unwrap();
    for n in 0..presenter_core::listen::ai_tips::MAX_TIPS_OPERATORS {
        let (status, _) = send(
            &state,
            Method::PUT,
            json!({"operatorId": format!("operator-{n:03}"), "enabled": true}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "operator {n}");
    }
    let (status, body) = send(
        &state,
        Method::PUT,
        json!({"operatorId": "operator-one-more", "enabled": true}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.to_string().contains("priveľa operátorov"), "{body}");
    let rows = state.listen.transcription().rows().ai_tips.unwrap();
    assert_eq!(rows.operators.len(), 32);
    assert!(!rows.operators.contains("operator-one-more"));
}

#[tokio::test]
async fn the_stored_switches_are_read_at_startup() {
    let state = AppState::in_memory().await.unwrap();
    let row = AiTipsRow {
        day: state.listen.today(),
        operators: ["operator-b2".to_string()].into(),
    };
    state
        .repository
        .set_app_setting(AI_TIPS_KEY, &serde_json::to_string(&row).unwrap())
        .await
        .unwrap();
    state.load_transcription_rows().await;
    assert_eq!(state.listen.transcription().rows().ai_tips, Some(row));
}

#[tokio::test]
async fn an_interpreter_screen_counts_while_its_guard_lives() {
    let state = AppState::in_memory().await.unwrap();
    let screens = || state.listen.transcription().screens();
    let first = state.open_interpreter_screen();
    let second = state.open_interpreter_screen();
    assert_eq!(screens().open, 2);
    drop(first);
    assert_eq!(screens().open, 1);
    assert_eq!(screens().closed_at, None);
    drop(second);
    assert_eq!(screens().open, 0);
    assert!(screens().closed_at.is_some(), "the linger starts");
}
