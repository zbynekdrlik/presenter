//! Where the ACME challenge record is written (#1011): the [`Dns01`] provider,
//! and Cloudflare as the one we have. Another DNS provider is another
//! implementation of the trait; the ACME code does not change.
//!
//! The provider always gets the FINAL record name (after the CNAMEs, see
//! `doh`), so a direct and a delegated challenge name are the same to it.

use std::fmt;

use async_trait::async_trait;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::config::Secret;
use super::doh::http_error;

/// Writes and removes the challenge record. No error names a secret.
// `#[async_trait]` marks the methods `#[must_use]` (clippy::double_must_use).
#[allow(clippy::double_must_use)]
#[async_trait]
pub(super) trait Dns01: Send + Sync {
    /// Find the zone that holds `record` (`None` = the token sees none);
    /// nothing is changed.
    async fn find_zone(&self, record: &str) -> Result<Option<Zone>, String>;

    /// Add the TXT record `record` = `value`.
    async fn publish(&self, zone: &Zone, record: &str, value: &str) -> Result<(), String>;

    /// Remove every challenge record this server made at `record`, and only
    /// those.
    async fn remove_own(&self, zone: &Zone, record: &str) -> Result<(), String>;
}

/// A zone the provider can edit.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub(super) struct Zone {
    /// The provider's own id. Never in an error or a log.
    id: String,
    pub(super) name: String,
    #[serde(default)]
    status: String,
}

impl fmt::Debug for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Zone")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

const API: &str = "https://api.cloudflare.com/client/v4";
/// Cloudflare's minimum (seconds).
const TTL: u32 = 60;
/// Cloudflare's answer for one name is far below this; a longer list is cut.
const PER_PAGE: &str = "100";

pub(super) struct Cloudflare {
    http: reqwest::Client,
    base: String,
    token: Secret,
    /// The comment on our records. It tells the sites apart: two may share a
    /// challenge zone, and neither may remove the other's record.
    comment: String,
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    errors: Vec<ApiError>,
    #[serde(default)]
    result: serde_json::Value,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    code: i64,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct TxtRecord {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    name: String,
    comment: Option<String>,
}

impl Cloudflare {
    /// For the site whose certificate name is `site`.
    pub(super) fn new(http: reqwest::Client, token: Secret, site: &str) -> Self {
        Self::at(http, API, token, site)
    }

    /// Another API address (tests).
    pub(super) fn at(http: reqwest::Client, base: &str, token: Secret, site: &str) -> Self {
        Self {
            http,
            base: base.to_string(),
            token,
            comment: comment(site),
        }
    }

    #[cfg(test)]
    pub(super) fn marker(&self) -> &str {
        &self.comment
    }

    /// One call; `what` names it in an error (the path holds ids).
    async fn call<T: DeserializeOwned>(
        &self,
        what: &str,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&(impl Serialize + Sync)>,
    ) -> Result<T, String> {
        let failed = |reason: String| format!("Cloudflare, {what}: {reason}");
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(self.token.expose())
            .query(query);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|err| failed(http_error(err)))?;
        let status = response.status();
        let Ok(reply) = response.json::<Reply>().await else {
            return Err(failed(format!("HTTP {} without JSON", status.as_u16())));
        };
        if !(status.is_success() && reply.success) {
            let why = reply.errors.first().map_or_else(
                || "no reason given".to_string(),
                |error| format!("{} (code {})", error.message, error.code),
            );
            return Err(failed(format!("HTTP {}: {why}", status.as_u16())));
        }
        serde_json::from_value(reply.result)
            .map_err(|_| failed("an answer of an unknown shape".to_string()))
    }
}

/// Who a record belongs to: the certificate's name on this host. Two hosts
/// that were given the same name never remove each other's records.
pub(super) fn site_id(name: &str, host: &str) -> String {
    format!("{name} on {host}")
}

/// Our records' comment for `site`. Cloudflare Free takes 100 characters and a
/// name may have 253, so the site is a hash (128 bits: 65 characters in all).
fn comment(site: &str) -> String {
    let hash = Sha256::digest(site.to_ascii_lowercase());
    let hash: String = hash.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("presenter ACME DNS-01, site hash {hash}")
}

/// The zones `name` may belong to, the longest first, down to two labels. A
/// label with an underscore (`_acme-challenge`) is never part of a zone name.
fn zone_candidates(name: &str) -> Vec<&str> {
    let mut candidates = Vec::new();
    let mut rest = name;
    while rest.contains('.') {
        if !rest.contains('_') {
            candidates.push(rest);
        }
        rest = rest.split_once('.').map_or("", |(_, parent)| parent);
    }
    candidates
}

const NO_BODY: Option<&()> = None;

#[async_trait]
impl Dns01 for Cloudflare {
    async fn find_zone(&self, record: &str) -> Result<Option<Zone>, String> {
        for candidate in zone_candidates(record) {
            let what = format!("looking for the zone {candidate}");
            let query = [("name", candidate)];
            let zones: Vec<Zone> = self
                .call(&what, Method::GET, "/zones", &query, NO_BODY)
                .await?;
            let Some(zone) = zones.into_iter().find(|zone| zone.name == candidate) else {
                continue;
            };
            if zone.status != "active" {
                return Err(format!("the Cloudflare zone {candidate} is not active"));
            }
            return Ok(Some(zone));
        }
        Ok(None)
    }

    async fn publish(&self, zone: &Zone, record: &str, value: &str) -> Result<(), String> {
        let body = json!({
            "type": "TXT",
            "name": record,
            // The API wants TXT content in quotes (RFC 1035 strings).
            "content": format!("\"{value}\""),
            "ttl": TTL,
            "comment": self.comment,
        });
        let path = format!("/zones/{}/dns_records", zone.id);
        let what = format!("adding the TXT record {record}");
        self.call::<serde_json::Value>(&what, Method::POST, &path, &[], Some(&body))
            .await
            .map(|_| ())
    }

    async fn remove_own(&self, zone: &Zone, record: &str) -> Result<(), String> {
        let path = format!("/zones/{}/dns_records", zone.id);
        let query = [
            ("type", "TXT"),
            ("name.exact", record),
            ("per_page", PER_PAGE),
        ];
        let what = format!("listing the TXT records of {record}");
        let records: Vec<TxtRecord> = self
            .call(&what, Method::GET, &path, &query, NO_BODY)
            .await?;
        // Checked here too, whatever the filters did: never another record.
        let own = records.into_iter().filter(|found| {
            found.kind == "TXT"
                && found.name.eq_ignore_ascii_case(record)
                && found.comment.as_deref() == Some(self.comment.as_str())
        });
        let what = format!("removing our TXT record at {record}");
        for found in own {
            let path = format!("{path}/{}", found.id);
            self.call::<serde_json::Value>(&what, Method::DELETE, &path, &[], NO_BODY)
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::fake_cloudflare::{FakeCloudflare, TOKEN};
    use super::super::test_support::fake_dns::FakeDns;
    use super::*;

    const RECORD: &str = "_acme-challenge.app.example.org";
    const SITE: &str = "app.example.org";

    fn client(base: &str, token: &str, site: &str) -> Cloudflare {
        Cloudflare::at(reqwest::Client::new(), base, Secret::new(token), site)
    }

    async fn fake(zones: &[&str]) -> (FakeCloudflare, String, FakeDns) {
        let dns = FakeDns::default();
        let api = FakeCloudflare::new(&dns, zones);
        let base = api.start().await;
        (api, base, dns)
    }

    #[test]
    fn a_name_may_belong_to_any_parent_of_two_labels() {
        assert_eq!(zone_candidates(RECORD), ["app.example.org", "example.org"]);
        assert_eq!(zone_candidates("x._acme.example.org"), ["example.org"]);
        assert_eq!(zone_candidates("example.org"), ["example.org"]);
        assert!(zone_candidates("org").is_empty());
        assert!(zone_candidates("").is_empty());
    }

    #[tokio::test]
    async fn the_longest_zone_the_token_sees_is_used() {
        let (api, base, _) = fake(&["example.org", "app.example.org"]).await;
        let zone = client(&base, TOKEN, SITE).find_zone(RECORD).await;
        assert_eq!(zone.expect("ok").expect("zone").name, "app.example.org");
        let calls = api.calls();
        assert_eq!(calls, ["GET /zones?name=app.example.org"]);
    }

    #[tokio::test]
    async fn a_zone_out_of_sight_or_inactive_is_a_clear_error() {
        let (api, base, _) = fake(&["example.org"]).await;
        let cloudflare = client(&base, TOKEN, SITE);
        assert_eq!(cloudflare.find_zone("x.example.net").await, Ok(None));
        api.set_zone_status("pending");
        assert_eq!(
            cloudflare.find_zone(RECORD).await.expect_err("pending"),
            "the Cloudflare zone example.org is not active"
        );
    }

    #[tokio::test]
    async fn only_this_sites_records_at_this_name_are_removed() {
        let (api, base, dns) = fake(&["example.org"]).await;
        let ours = client(&base, TOKEN, SITE);
        let other_site = client(&base, TOKEN, "other.example.org");
        let zone = ours.find_zone(RECORD).await.expect("ok").expect("zone");
        ours.publish(&zone, RECORD, "ours-1").await.expect("add");
        ours.publish(&zone, RECORD, "ours-2").await.expect("add");
        other_site
            .publish(&zone, RECORD, "theirs")
            .await
            .expect("add");
        ours.publish(&zone, "_acme-challenge.x.example.org", "elsewhere")
            .await
            .expect("add");
        api.add_foreign(RECORD, "certbot", None);
        assert_eq!(dns.txt_at(RECORD).len(), 4);
        // Even when the API ignores the filters and lists the whole zone.
        api.ignore_filters();
        ours.remove_own(&zone, RECORD).await.expect("remove");
        assert_eq!(dns.txt_at(RECORD), ["theirs", "certbot"]);
        assert_eq!(dns.txt_at("_acme-challenge.x.example.org"), ["elsewhere"]);
        ours.remove_own(&zone, RECORD).await.expect("nothing left");
    }

    #[tokio::test]
    async fn an_error_names_the_call_and_the_reason_never_the_token_or_an_id() {
        let (api, base, _) = fake(&["example.org"]).await;
        let wrong = "w".repeat(24);
        let error = client(&base, &wrong, SITE)
            .find_zone(RECORD)
            .await
            .expect_err("token");
        assert_eq!(
            error,
            format!("Cloudflare, looking for the zone {SITE}: HTTP 403: Invalid access token (code 9109)")
        );
        let cloudflare = client(&base, TOKEN, SITE);
        let zone = cloudflare
            .find_zone(RECORD)
            .await
            .expect("ok")
            .expect("zone");
        api.fail("POST", 500, "Internal error");
        assert_eq!(
            cloudflare
                .publish(&zone, RECORD, "v")
                .await
                .expect_err("500"),
            format!(
                "Cloudflare, adding the TXT record {RECORD}: HTTP 500: Internal error (code 1000)"
            )
        );
        let gone = client("http://127.0.0.1:9/client", TOKEN, SITE);
        let error = gone.remove_own(&zone, RECORD).await.expect_err("down");
        assert!(error.starts_with("Cloudflare, listing the TXT"), "{error}");
        assert!(!error.contains(&zone.id), "{error}");
        assert!(!error.contains(TOKEN), "{error}");
        assert!(!format!("{zone:?}").contains(&zone.id));
    }

    #[tokio::test]
    async fn an_answer_that_is_not_cloudflares_is_an_error() {
        let app = axum::Router::new()
            .route("/zones", axum::routing::get(|| async { "<html>" }))
            .route(
                "/odd/zones",
                axum::routing::get(|| async {
                    axum::Json(json!({ "success": true, "result": 7 }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        let html = client(&base, TOKEN, SITE).find_zone("example.org").await;
        assert!(html.expect_err("html").ends_with("HTTP 200 without JSON"));
        let odd = client(&format!("{base}/odd"), TOKEN, SITE);
        let odd = odd.find_zone("example.org").await.expect_err("odd");
        assert!(odd.ends_with("an answer of an unknown shape"), "{odd}");
    }

    #[tokio::test]
    async fn the_longest_names_fit_cloudflares_comment_and_stay_apart() {
        let (_api, base, dns) = fake(&["example.org"]).await;
        let long = |first: char| {
            let label = first.to_string().repeat(60);
            format!("{label}.{label}.{label}.{label}.example.org")
        };
        let ours = client(&base, TOKEN, &long('a'));
        let theirs = client(&base, TOKEN, &long('b'));
        let zone = ours.find_zone(RECORD).await.expect("ok").expect("zone");
        ours.publish(&zone, RECORD, "ours").await.expect("ours");
        theirs
            .publish(&zone, RECORD, "theirs")
            .await
            .expect("theirs");
        ours.remove_own(&zone, RECORD).await.expect("remove");
        assert_eq!(dns.txt_at(RECORD), ["theirs"]);
    }

    #[tokio::test]
    async fn two_hosts_with_one_name_never_remove_each_others_records() {
        let (_api, base, dns) = fake(&["example.org"]).await;
        let snv = client(&base, TOKEN, &site_id(SITE, "presenter-snv"));
        let pp = client(&base, TOKEN, &site_id(SITE, "presenter-pp"));
        let zone = snv.find_zone(RECORD).await.expect("ok").expect("zone");
        snv.publish(&zone, RECORD, "snv").await.expect("snv");
        pp.publish(&zone, RECORD, "pp").await.expect("pp");
        snv.remove_own(&zone, RECORD).await.expect("remove");
        assert_eq!(dns.txt_at(RECORD), ["pp"]);
        assert_eq!(site_id(SITE, "a"), site_id(SITE, "a"), "stable");
    }
}
