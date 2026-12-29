//! What Soniox charged. Its answers name no price: the price of a finished
//! request stands in its usage log, under the name the request carried
//! ([`Account::call_name`]). <https://docs.soniox.com/api-reference/other/get_usage_logs>

use std::time::Duration;

use anyhow::Context;
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use presenter_kit::Account;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;

/// Soniox refuses a longer time in one question.
const LONGEST: TimeDelta = TimeDelta::days(31);
/// The most requests that one answer holds.
const PAGE: &str = "1000";
const NOT_THE_SAME: &str = "Soniox's usage log is not what it was";
/// A full page takes up to five seconds.
const ANSWER: Duration = Duration::from_secs(30);

/// A finished request that was ours.
#[derive(Debug, Clone, PartialEq)]
pub struct Charged {
    /// Soniox's own name of the request; it stands in the log once.
    pub id: String,
    /// What followed the holder in the request's name.
    pub purpose: String,
    pub model: String,
    pub ended: DateTime<Utc>,
    pub cost_usd: Option<f64>,
}

pub struct SonioxLog {
    http: Client,
    account: Account,
    url: String,
}

/// The entries as they came: others write into the same log.
#[derive(Deserialize)]
struct Page {
    usage_logs: Vec<Value>,
    #[serde(default)]
    next_page_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    uuid: String,
    model: String,
    end_time: DateTime<Utc>,
    cost_usd: String,
}

impl SonioxLog {
    /// `address` is Soniox's own: `https://api.soniox.com`.
    pub fn at(address: &str, account: Account) -> anyhow::Result<Self> {
        let http = Client::builder().timeout(ANSWER).build()?;
        let url = format!("{}/v1/usage-logs", address.trim_end_matches('/'));
        Ok(Self { http, account, url })
    }

    /// The account's own requests that ended from `from` on, and up to when it
    /// asked: `to`, or as far as one question reaches. The log holds everybody's
    /// who has the same project, and reaches 91 days back.
    pub async fn charged(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> anyhow::Result<(Vec<Charged>, DateTime<Utc>)> {
        let end = to.min(from + LONGEST);
        let mut found = Vec::new();
        let mut cursor = None;
        loop {
            let page = self.page(from, end, cursor.as_deref()).await?;
            for entry in page.usage_logs {
                found.extend(self.own(entry)?);
            }
            let next = page.next_page_cursor.filter(|next| !next.is_empty());
            if next.is_none() || next == cursor {
                break;
            }
            cursor = next;
        }
        Ok((found, end))
    }

    async fn page(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        cursor: Option<&str>,
    ) -> anyhow::Result<Page> {
        let time = |at: DateTime<Utc>| at.to_rfc3339_opts(SecondsFormat::Millis, true);
        let asked = [("start_time", time(from)), ("end_time", time(to))];
        let mut request = self.http.get(&self.url).bearer_auth(&self.account.key.0);
        request = request.query(&asked).query(&[("limit", PAGE)]);
        if let Some(cursor) = cursor {
            request = request.query(&[("cursor", cursor)]);
        }
        let response = request.send().await.map_err(reqwest::Error::without_url)?;
        let status = response.status();
        let body = response.text().await.map_err(reqwest::Error::without_url)?;
        if !status.is_success() {
            let told: String = body.chars().take(200).collect();
            anyhow::bail!("Soniox answered {status}: {told}");
        }
        serde_json::from_str(&body).context(NOT_THE_SAME)
    }

    /// `None` for somebody else's. One of ours that is not understood is an
    /// error, or its price would be missing and nobody would know.
    fn own(&self, entry: Value) -> anyhow::Result<Option<Charged>> {
        let name = entry["client_reference_id"].as_str().unwrap_or_default();
        let after_holder = name.strip_prefix(&self.account.holder);
        let Some(purpose) = after_holder.and_then(|rest| rest.strip_prefix(' ')) else {
            return Ok(None);
        };
        let purpose = purpose.to_string();
        let entry: Entry = serde_json::from_value(entry).context(NOT_THE_SAME)?;
        Ok(Some(Charged {
            purpose,
            id: entry.uuid,
            model: entry.model,
            ended: entry.end_time,
            cost_usd: entry.cost_usd.parse().ok(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_kit::ApiKey;
    use serde_json::{json, Value};
    use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn log(server: &MockServer) -> SonioxLog {
        let account = Account {
            key: ApiKey("test-key-not-real".into()),
            holder: "presenter snv".into(),
        };
        SonioxLog::at(&format!("{}/", server.uri()), account).unwrap()
    }

    fn day(text: &str) -> DateTime<Utc> {
        format!("{text}T00:00:00Z").parse().unwrap()
    }

    fn entry(id: &str, name: &str, cost: &str) -> Value {
        json!({
            "uuid": id, "request_scope": "api", "client_reference_id": name,
            "model": "stt-rt-v6", "start_time": "2026-12-20T10:00:00Z",
            "end_time": "2026-12-20T11:00:00.039Z", "input_audio_tokens": 7,
            "cost_usd": cost
        })
    }

    fn page(entries: &[Value], next: Option<&str>) -> ResponseTemplate {
        let body = json!({ "usage_logs": entries, "next_page_cursor": next });
        ResponseTemplate::new(200).set_body_json(body)
    }

    #[tokio::test]
    async fn only_this_holders_requests_are_taken_from_every_page() {
        let server = MockServer::start().await;
        let first = [
            entry("a", "presenter snv listening", "0.1200000000"),
            entry("b", "presenter pp listening", "9"),
            entry("c", "", "9"),
            entry("d", "presenter snvx talk", "9"),
        ];
        Mock::given(method("GET"))
            .and(path("/v1/usage-logs"))
            .and(header("authorization", "Bearer test-key-not-real"))
            .and(query_param("start_time", "2026-12-20T00:00:00.000Z"))
            .and(query_param("end_time", "2026-12-21T00:00:00.000Z"))
            .and(query_param("limit", "1000"))
            .and(query_param_is_missing("cursor"))
            .respond_with(page(&first, Some("more")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(query_param("cursor", "more"))
            .respond_with(page(&[entry("e", "presenter snv talk", "?")], None))
            .expect(1)
            .mount(&server)
            .await;
        let log = log(&server);
        let charged = log.charged(day("2026-12-20"), day("2026-12-21")).await;
        let (charged, read_to) = charged.unwrap();
        assert_eq!(read_to, day("2026-12-21"));
        let told: Vec<_> = (charged.iter())
            .map(|of| (of.id.as_str(), of.purpose.as_str(), of.cost_usd))
            .collect();
        assert_eq!(told, [("a", "listening", Some(0.12)), ("e", "talk", None)]);
        assert_eq!(
            charged[0].ended.to_rfc3339(),
            "2026-12-20T11:00:00.039+00:00"
        );
    }

    /// The log is shared: what others write into it is not ours to understand.
    #[tokio::test]
    async fn an_odd_row_of_somebody_else_hides_nothing_of_ours() {
        let server = MockServer::start().await;
        let odd = [
            json!({ "uuid": "x", "client_reference_id": null, "cost_usd": null }),
            json!({ "client_reference_id": "camera 7", "end_time": "?" }),
            json!("not even a row"),
            entry("a", "presenter snv listening", "0.12"),
        ];
        Mock::given(method("GET"))
            .respond_with(page(&odd, None))
            .mount(&server)
            .await;
        let log = log(&server);
        let charged = log.charged(day("2026-12-20"), day("2026-12-21")).await;
        assert_eq!(charged.unwrap().0.len(), 1);

        // Ours has to be understood, or its price would be missing silently.
        let ours = json!({ "uuid": "y", "client_reference_id": "presenter snv talk" });
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(page(&[ours], None))
            .mount(&server)
            .await;
        let log = self::log(&server);
        let charged = log.charged(day("2026-12-20"), day("2026-12-21")).await;
        assert!(charged.is_err());
    }

    #[tokio::test]
    async fn one_question_reaches_31_days() {
        let server = MockServer::start().await;
        Mock::given(query_param("start_time", "2026-10-01T00:00:00.000Z"))
            .and(query_param("end_time", "2026-11-01T00:00:00.000Z"))
            .respond_with(page(&[entry("a", "presenter snv talk", "1")], None))
            .expect(1)
            .mount(&server)
            .await;
        let log = log(&server);
        let charged = log.charged(day("2026-10-01"), day("2026-12-20")).await;
        let (charged, read_to) = charged.unwrap();
        assert_eq!((charged.len(), read_to), (1, day("2026-11-01")));
    }

    #[tokio::test]
    async fn a_refusal_says_why_and_never_the_key() {
        let server = MockServer::start().await;
        let refused = json!({ "error_type": "limit_exceeded", "message": "Too many requests" });
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429).set_body_json(refused))
            .mount(&server)
            .await;
        let log = log(&server);
        let charged = log.charged(day("2026-12-20"), day("2026-12-21")).await;
        let told = format!("{:?}", charged.unwrap_err());
        assert!(
            told.contains("429") && told.contains("limit_exceeded"),
            "{told}"
        );
        assert!(!told.contains("test-key-not-real"), "{told}");
    }
}
