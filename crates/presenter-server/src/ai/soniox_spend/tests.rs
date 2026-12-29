use super::*;
use presenter_kit::{Account, ApiKey};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::config::ServerConfig;

/// The log of a project that SNV and the development share.
pub(crate) async fn fake_log() -> MockServer {
    let server = MockServer::start().await;
    let now = Utc::now();
    let entry = |id: &str, name: &str, ended: DateTime<Utc>, cost: &str| {
        json!({
            "uuid": id, "client_reference_id": name, "model": "stt-rt-v6",
            "end_time": ended.to_rfc3339(), "cost_usd": cost
        })
    };
    let logged = json!({
        "usage_logs": [
            entry("one", "presenter snv listening", now, "0.25"),
            entry("two", "presenter dev talk", now, "0.5"),
            entry("three", "", now, "8"),
        ],
        "next_page_cursor": null
    });
    Mock::given(method("GET"))
        .and(path("/v1/usage-logs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(logged))
        .mount(&server)
        .await;
    server
}

pub(crate) fn spend_of(
    server: &MockServer,
    site: &str,
    repository: Repository,
) -> Option<Arc<SonioxSpend>> {
    let mut speech = ServerConfig::for_tests("").study.talks.speech;
    speech.api_url = server.uri();
    speech.account = Some(Account {
        key: ApiKey("test-key-not-real".into()),
        holder: format!("presenter {site}"),
    });
    SonioxSpend::new(&speech, repository, site == "dev").unwrap()
}

/// From when each question asked.
async fn asked_from(server: &MockServer) -> Vec<DateTime<Utc>> {
    let asked = server.received_requests().await.unwrap();
    let from = |request: &wiremock::Request| {
        let mut query = request.url.query_pairs();
        let (_, from) = query.find(|(name, _)| name == "start_time").unwrap();
        from.parse().unwrap()
    };
    asked.iter().map(from).collect()
}

#[tokio::test]
async fn a_hall_writes_each_of_its_requests_once() {
    let server = fake_log().await;
    let repository = Repository::connect_in_memory().await.unwrap();
    let spend = spend_of(&server, "snv", repository.clone()).unwrap();
    assert!(spend.is_behind(), "nothing was read yet");
    spend.look().await;
    assert!(!spend.is_behind());
    let now = Utc::now();
    assert!(!spend.is_older_than(EVERY, now), "not again at once");
    assert!(spend.is_older_than(EVERY, now + EVERY));
    let first = asked_from(&server).await;
    assert!(first.len() > 1, "all that the log holds, in parts");
    assert!(Utc::now() - first[0] > TimeDelta::days(89));

    spend.look().await;
    let again = asked_from(&server).await;
    assert_eq!(again.len(), first.len() + 1, "only what is new");
    assert!(Utc::now() - again[first.len()] < AGAIN + TimeDelta::minutes(5));

    // After a restart it goes on from the newest one it has.
    let restarted = spend_of(&server, "snv", repository.clone()).unwrap();
    restarted.look().await;
    assert_eq!(asked_from(&server).await.len(), again.len() + 1);

    let rows = repository.ai_spend("2026-01").await.unwrap();
    let told: Vec<_> = (rows.iter())
        .map(|row| (row.purpose.as_str(), row.calls, row.usd))
        .collect();
    assert_eq!(told, [("listening", 1, 0.25)]);
    assert_eq!(spend.month_usd(), None);
}

/// The first look goes 90 days back in parts; what was read before a refusal
/// stays, and the next look goes on from there.
#[tokio::test]
async fn a_refusal_in_the_middle_loses_nothing_that_was_read() {
    let server = MockServer::start().await;
    let ended = Utc::now() - TimeDelta::days(80);
    let first = json!({ "usage_logs": [{
        "uuid": "old", "client_reference_id": "presenter snv talk", "model": "stt-async-v5",
        "end_time": ended.to_rfc3339(), "cost_usd": "0.5"
    }] });
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(first))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let repository = Repository::connect_in_memory().await.unwrap();
    let spend = spend_of(&server, "snv", repository.clone()).unwrap();
    spend.look().await;
    let oldest = ended.with_timezone(&Local).format("%Y-%m").to_string();
    let rows = repository.ai_spend(&oldest).await.unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");

    spend.look().await;
    let asked = asked_from(&server).await;
    assert_eq!(asked.len(), 3);
    let again = Utc::now() - asked[2];
    assert!(
        again < TimeDelta::days(60),
        "not from the beginning: {again}"
    );
}

#[tokio::test]
async fn the_development_adds_up_its_month_and_writes_nothing() {
    let server = fake_log().await;
    let repository = Repository::connect_in_memory().await.unwrap();
    let spend = spend_of(&server, "dev", repository.clone()).unwrap();
    assert_eq!(spend.month_usd(), None, "not read yet");
    spend.look().await;
    assert_eq!(spend.month_usd(), Some(0.5));
    let next_month = Utc::now() + TimeDelta::days(32);
    assert_eq!(spend.month_usd_at(next_month), None, "of another month");
    assert_eq!(repository.ai_spend("2026-01").await.unwrap(), []);
}

#[tokio::test]
async fn a_log_that_does_not_answer_changes_nothing() {
    let server = MockServer::start().await;
    let repository = Repository::connect_in_memory().await.unwrap();
    let spend = spend_of(&server, "snv", repository.clone()).unwrap();
    spend.look().await;
    assert_eq!(repository.ai_spend("2026-01").await.unwrap(), []);
    assert!(spend.is_behind());
    let mut speech = ServerConfig::for_tests("").study.talks.speech;
    speech.account = None;
    let none = SonioxSpend::new(&speech, repository, false).unwrap();
    assert!(none.is_none(), "nothing to read without a key");
}

#[test]
fn a_month_begins_at_midnight_here() {
    let now = Local::now().to_utc();
    let start = month_start(now).with_timezone(&Local);
    assert!(start.to_utc() <= now);
    assert_eq!(start.format("%d %H:%M:%S").to_string(), "01 00:00:00");
    assert_eq!(start.month(), now.with_timezone(&Local).month());
}
