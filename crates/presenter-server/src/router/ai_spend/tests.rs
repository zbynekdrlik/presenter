//! #1137: the spending over HTTP, with a fake AI that names its price.

use super::*;
use crate::router::bible::places::story_tests::{call, fake_ai, state, Setup};
use crate::router::build_router;
use axum::http::StatusCode;
use axum::Router;
use serde_json::{json, Value};
use std::time::Instant;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// An AI whose every answer costs 0.02 USD and whose key cost 1.25 this month.
async fn priced_ai() -> MockServer {
    let ai = fake_ai(Duration::ZERO).await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{ "message": { "role": "assistant", "content": "OK" }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 10, "completion_tokens": 2, "cost": 0.02 }
        })))
        .with_priority(1)
        .mount(&ai)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/key"))
        .and(header("authorization", "Bearer test-key-not-real"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "data": { "usage": 9.0, "usage_monthly": 1.25 } })),
        )
        .mount(&ai)
        .await;
    ai
}

async fn chat(app: &Router, conversation: &str) {
    use tower::ServiceExt;
    let body = json!({ "message": "OK?", "conversationId": conversation }).to_string();
    let request = axum::http::Request::post("/ai/chat")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    assert_eq!(response.status(), StatusCode::OK);
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("the whole stream");
}

fn sums(site: &Value) -> Vec<(String, i64, f64)> {
    (site["rows"].as_array().expect("rows").iter())
        .map(|row| {
            (
                row["purpose"].as_str().expect("purpose").to_string(),
                row["calls"].as_i64().expect("calls"),
                row["usd"].as_f64().expect("usd"),
            )
        })
        .collect()
}

#[tokio::test]
async fn every_paid_call_is_kept_with_its_purpose_and_price() {
    let ai = priced_ai().await;
    let app = build_router(state(&ai, Setup::default()).await);
    chat(&app, "the-operator-1").await;
    chat(&app, "the-operator-1").await;
    chat(&app, "deploy-ai-check").await;
    let article = "/bible/study/things/cedar/article";
    call(&app, "POST", article).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while call(&app, "GET", article).await.1["state"] == "running" {
        assert!(Instant::now() < deadline, "still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let (status, view) = call(&app, "GET", "/ai/spend?own=1").await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let rows = sums(&view);
    assert_eq!(rows[0], ("chat".to_string(), 2, 0.04));
    // Paid also when the answer was no article.
    assert!(
        rows.contains(&("bible_thing_article".to_string(), 1, 0.02)),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("deploy_check".to_string(), 1, 0.02)),
        "{rows:?}"
    );
    assert_eq!(view["keyMonthUsd"], Value::Null);
}

#[tokio::test]
async fn the_other_hall_and_the_development_stand_beside_this_one() {
    let ai = priced_ai().await;
    let theirs = |site: &str, usd: f64| {
        json!({
            "site": site, "keyMonthUsd": usd,
            "rows": [{ "month": "2026-12", "purpose": "chat", "calls": 3, "usd": usd }]
        })
    };
    for (base, site, usd) in [("/pp", "PP", 0.5), ("/dev", "DEV", 0.75)] {
        Mock::given(method("GET"))
            .and(path(format!("{base}/ai/spend")))
            .and(query_param("own", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(theirs(site, usd)))
            .mount(&ai)
            .await;
    }
    let setup = Setup {
        peer: Some(format!("{}/pp", ai.uri())),
        ..Setup::default()
    };
    let state = state(&ai, setup).await;
    let config = SpendConfig {
        site: Some("SNV".into()),
        development_url: Some(format!("{}/dev", ai.uri())),
    };
    let view = overview(&state, &config).await.expect("overview");
    assert_eq!(view.here.site.as_deref(), Some("SNV"));
    let other = view.other.expect("the other hall");
    assert_eq!(
        (other.site.as_deref(), other.rows[0].usd),
        (Some("PP"), 0.5)
    );
    assert_eq!(view.development.expect("dev").key_month_usd, Some(0.75));
}

/// Its database is a copy of SNV's, made at every deploy.
#[tokio::test]
async fn the_development_tells_only_what_its_key_cost() {
    let ai = priced_ai().await;
    let state = state(&ai, Setup::default()).await;
    chat(&build_router(state.clone()), "the-operator-1").await;
    let config = SpendConfig {
        site: Some(DEVELOPMENT.into()),
        development_url: None,
    };
    let spend = own_spend(&state, &config).await.expect("own");
    assert_eq!(spend.rows, []);
    assert_eq!(spend.key_month_usd, Some(1.25));
}

#[tokio::test]
async fn a_hall_that_does_not_answer_is_left_out() {
    let ai = priced_ai().await;
    let setup = Setup {
        peer: Some(format!("{}/old-version", ai.uri())),
        ..Setup::default()
    };
    let view = overview(&state(&ai, setup).await, &SpendConfig::default())
        .await
        .expect("overview");
    assert!(view.other.is_none() && view.development.is_none());
}

#[test]
fn an_empty_setting_is_no_setting() {
    let config = SpendConfig::from_lookup(|name| {
        Some(if name == "PRESENTER_SITE" { "SNV" } else { " " }.to_string())
    });
    assert_eq!(config.site.as_deref(), Some("SNV"));
    assert_eq!(config.development_url, None);
}
