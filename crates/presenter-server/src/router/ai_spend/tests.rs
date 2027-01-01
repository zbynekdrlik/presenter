//! #1137: the spending over HTTP, with a fake AI that names its price.

use super::*;
use crate::ai::soniox_spend::tests::{fake_log, spend_of};
use crate::config::Shared;
use crate::router::asked::raw;
use crate::router::study::tests::stories::{fake_ai, state, Setup};
use axum::http::{Method, StatusCode};
use presenter_kit::Env;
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

/// Ends when the whole stream was read, so the costs are written down.
async fn chat(state: &AppState, conversation: &str) {
    let ask = json!({ "message": "OK?", "conversationId": conversation });
    let (status, _) = raw(state, Method::POST, "/ai/chat", Some(ask)).await;
    assert_eq!(status, StatusCode::OK);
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
    let state = state(&ai, Setup::default()).await;
    chat(&state, "the-operator-1").await;
    chat(&state, "the-operator-1").await;
    let (status, checked) = raw(&state, Method::POST, "/ai/check", None).await;
    assert_eq!(status, StatusCode::OK, "{checked}");
    let article = "/bible/study/things/cedar/article";
    raw(&state, Method::POST, article, Some(json!({}))).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while raw(&state, Method::GET, article, None).await.1["state"] == "running" {
        assert!(Instant::now() < deadline, "still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let (status, view) = raw(&state, Method::GET, "/ai/spend?own=1", None).await;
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
    let state = state(&ai, Setup::default()).await;
    let config = SpendConfig {
        site: Some("SNV".into()),
        other_hall: Peer::at(&format!("{}/pp", ai.uri())),
        development: Peer::at(&format!("{}/dev", ai.uri())),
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
    let (ai, log) = (priced_ai().await, fake_log().await);
    let mut state = state(&ai, Setup::default()).await;
    chat(&state, "the-operator-1").await;
    let config = SpendConfig {
        site: Some("DEV".into()),
        ..SpendConfig::default()
    };
    let spend = own_spend(&state, &config).await.expect("own");
    assert_eq!(spend.rows, []);
    assert_eq!(spend.key_month_usd, Some(1.25));

    // Soniox's part comes from its log.
    let soniox = spend_of(&log, "dev", state.repository().clone());
    state.set_test_soniox(soniox.clone());
    let told = |spend: SiteSpend| serde_json::to_value(spend).expect("JSON");
    let spend = told(own_spend(&state, &config).await.expect("own"));
    // What is known is told, and that it is not all.
    assert_eq!(spend["keyMonthUsd"], 1.25);
    assert_eq!(spend["lacksVoice"], true);
    soniox.expect("with a key").look().await;
    let spend = told(own_spend(&state, &config).await.expect("own"));
    assert_eq!(spend["keyMonthUsd"], 1.75);
    assert_eq!(spend["lacksVoice"], Value::Null, "nothing is missing");
}

/// The sums of a hall look whole, so the page has to be told when they are not.
#[tokio::test]
async fn a_hall_whose_voice_log_is_not_read_says_so() {
    let (ai, log) = (priced_ai().await, fake_log().await);
    let mut state = state(&ai, Setup::default()).await;
    let soniox = spend_of(&log, "snv", state.repository().clone());
    state.set_test_soniox(soniox.clone());
    let (_, view) = raw(&state, Method::GET, "/ai/spend?own=1", None).await;
    assert_eq!(view["lacksVoice"], true, "{view}");
    soniox.expect("with a key").look().await;
    let (_, view) = raw(&state, Method::GET, "/ai/spend?own=1", None).await;
    assert_eq!(view["lacksVoice"], Value::Null, "{view}");
}

#[tokio::test]
async fn a_hall_that_does_not_answer_is_left_out() {
    let ai = priced_ai().await;
    let state = state(&ai, Setup::default()).await;
    let config = SpendConfig {
        other_hall: Peer::at(&format!("{}/old-version", ai.uri())),
        ..SpendConfig::default()
    };
    let view = overview(&state, &config).await.expect("overview");
    assert!(view.other.is_none() && view.development.is_none());
}

#[test]
fn an_empty_setting_is_no_setting() {
    let env = Env::of(&[
        ("PRESENTER_SITE", "SNV"),
        ("PRESENTER_AI_SPEND_DEV_URL", " "),
        ("PRESENTER_SYNC_PEER_URL", "http://pp:80/"),
    ]);
    let config = SpendConfig::read(&env, &Shared::read(&env));
    assert_eq!(config.site.as_deref(), Some("SNV"));
    assert!(config.development.is_none());
    assert_eq!(config.other_hall.unwrap().base(), "http://pp:80");
}
