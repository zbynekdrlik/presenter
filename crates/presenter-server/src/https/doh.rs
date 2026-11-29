//! Public DNS for the ACME challenge (#1011), asked over HTTPS (the JSON form
//! of DNS-over-HTTPS): where `_acme-challenge.<name>` points, and whether the
//! challenge record can be seen.
//!
//! Never the machine's own resolver: the church router answers the public name
//! locally, and a router can redirect port 53. The CA follows the PUBLIC CNAME,
//! so this does too; a setting could disagree with it.
//!
//! Two resolvers on purpose. Looking for a CNAME at the still empty target can
//! make a resolver remember "no such name" for a while, which would hide the
//! TXT record written a moment later. So [`Doh::follow`] asks one resolver and
//! [`Doh::sees_txt`] the other, which is asked only once the record is written.

use std::time::Duration;

use serde::Deserialize;

use super::acme::redact;

/// Follows the CNAMEs.
const FOLLOW_URL: &str = "https://cloudflare-dns.com/dns-query";
/// Looks for the challenge record.
const CHECK_URL: &str = "https://dns.google/resolve";
/// The CNAMEs followed before giving up (a public resolver gives up at about
/// the same number).
const MAX_HOPS: usize = 8;

const TYPE_CNAME: u16 = 5;
const TYPE_TXT: u16 = 16;
const NOERROR: u32 = 0;
const NXDOMAIN: u32 = 3;

#[derive(Clone)]
pub(super) struct Doh {
    http: reqwest::Client,
    follow_url: String,
    check_url: String,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "Status")]
    status: u32,
    #[serde(rename = "Answer", default)]
    records: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    name: String,
    #[serde(rename = "type")]
    kind: u16,
    data: String,
}

impl Doh {
    pub(super) fn new(http: reqwest::Client) -> Self {
        Self::at(http, FOLLOW_URL, CHECK_URL)
    }

    /// Other resolvers (tests).
    pub(super) fn at(http: reqwest::Client, follow_url: &str, check_url: &str) -> Self {
        Self {
            http,
            follow_url: follow_url.to_string(),
            check_url: check_url.to_string(),
        }
    }

    /// The name the TXT record of `name` has to be written at: `name` itself
    /// (no CNAME there) or the end of its CNAMEs. A failed lookup is an error,
    /// never "no CNAME". The end needs no record yet: the challenge creates it.
    pub(super) async fn follow(&self, name: &str) -> Result<String, String> {
        let mut path = vec![normal(name)];
        loop {
            let last = path[path.len() - 1].clone();
            let records = self.ask(&self.follow_url, &last, TYPE_CNAME).await?;
            // A resolver may answer with the whole chain: one hop at a time.
            let Some(record) = records
                .iter()
                .find(|record| record.kind == TYPE_CNAME && normal(&record.name) == last)
            else {
                return Ok(last);
            };
            let target = normal(&record.data);
            if !is_dns_name(&target) {
                return Err(format!("the CNAME at {last} has no usable target"));
            }
            let seen = path.contains(&target);
            path.push(target);
            if seen {
                return Err(format!("the CNAMEs form a loop: {}", path.join(" -> ")));
            }
            if path.len() > MAX_HOPS + 1 {
                return Err(format!(
                    "more than {MAX_HOPS} CNAMEs in a row: {}",
                    path.join(" -> ")
                ));
            }
        }
    }

    /// Whether public DNS shows a TXT record `value` at `name`.
    pub(super) async fn sees_txt(&self, name: &str, value: &str) -> Result<bool, String> {
        let records = self.ask(&self.check_url, name, TYPE_TXT).await?;
        Ok(records
            .iter()
            .any(|record| record.kind == TYPE_TXT && txt_text(&record.data) == value))
    }

    /// The answer records; none when the name or the type does not exist.
    async fn ask(&self, url: &str, name: &str, kind: u16) -> Result<Vec<Record>, String> {
        let failed = |reason: String| {
            format!("the public DNS lookup of {name} (type {kind}) failed: {reason}")
        };
        let response = self
            .http
            .get(url)
            .query(&[("name", name), ("type", &kind.to_string())])
            .header("accept", "application/dns-json")
            .send()
            .await
            .map_err(|err| failed(http_error(err)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(failed(format!("HTTP {}", status.as_u16())));
        }
        let answer: Answer = response
            .json()
            .await
            .map_err(|err| failed(http_error(err)))?;
        match answer.status {
            NOERROR | NXDOMAIN => Ok(answer.records),
            code => Err(failed(format!("DNS error code {code}"))),
        }
    }
}

/// An HTTP error without its URL, with the causes reqwest keeps apart.
pub(super) fn http_error(err: reqwest::Error) -> String {
    let err = err.without_url();
    let mut text = err.to_string();
    let mut source = std::error::Error::source(&err);
    while let Some(cause) = source {
        text = format!("{text}: {cause}");
        source = cause.source();
    }
    text
}

/// Lower case, without the final dot.
fn normal(name: &str) -> String {
    name.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// A name of two or more labels (underscores are fine in a record's name).
fn is_dns_name(name: &str) -> bool {
    name.len() <= 253
        && name.contains('.')
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        })
}

/// The text of a TXT answer: its quoted parts joined, or the bare value (the
/// JSON form has no standard for it).
fn txt_text(data: &str) -> String {
    if data.contains('"') {
        data.split('"').skip(1).step_by(2).collect()
    } else {
        data.to_string()
    }
}

/// How the challenge record is waited for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Propagation {
    /// Before the first look (an earlier one could be remembered as "none").
    pub(super) first: Duration,
    pub(super) every: Duration,
    pub(super) looks: u32,
}

impl Default for Propagation {
    fn default() -> Self {
        Self {
            first: Duration::from_secs(30),
            every: Duration::from_secs(10),
            looks: 15,
        }
    }
}

impl Propagation {
    /// Wait until the record can be seen. When no look got an answer at all the
    /// CA is asked anyway: its own check decides, and a resolver that is down
    /// must not stop a renewal.
    pub(super) async fn wait(&self, doh: &Doh, name: &str, value: &str) -> Result<(), String> {
        tokio::time::sleep(self.first).await;
        let mut answered = false;
        let mut last_error = None;
        for look in 0..self.looks {
            if look > 0 {
                tokio::time::sleep(self.every).await;
            }
            match doh.sees_txt(name, value).await {
                Ok(true) => return Ok(()),
                Ok(false) => answered = true,
                Err(err) => last_error = Some(err),
            }
        }
        if answered {
            return Err(format!("public DNS does not show the TXT record at {name}"));
        }
        // A resolver's answer may be quoted in it, whatever its length.
        let error = redact(last_error.as_deref().unwrap_or("-"), &[]);
        tracing::warn!(
            target: super::LOG_TARGET,
            %error,
            "the challenge record could not be looked up: asking the CA anyway"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::fake_dns::FakeDns;
    use super::*;

    const FROM: &str = "_acme-challenge.app.example.org";

    async fn doh(dns: &FakeDns) -> Doh {
        let (follow, check) = dns.start().await;
        Doh::at(reqwest::Client::new(), &follow, &check)
    }

    #[tokio::test]
    async fn without_a_cname_the_record_goes_at_the_name_itself() {
        let dns = FakeDns::default();
        let target = doh(&dns).await.follow(FROM).await;
        assert_eq!(target.as_deref(), Ok(FROM));
    }

    #[tokio::test]
    async fn one_cname_or_a_chain_is_followed_to_a_name_without_any_record() {
        let dns = FakeDns::default();
        let doh = doh(&dns).await;
        dns.cname(FROM, "App.ACME.example.net.");
        assert_eq!(
            doh.follow(FROM).await.as_deref(),
            Ok("app.acme.example.net")
        );
        dns.cname("app.acme.example.net", "x._acme.example.com");
        let end = doh.follow("_ACME-challenge.app.example.org.").await;
        assert_eq!(end.as_deref(), Ok("x._acme.example.com"));
        assert_eq!(dns.asked_check(), 0, "the other resolver is never asked");
    }

    #[tokio::test]
    async fn the_longest_chain_works_and_one_more_is_an_error() {
        let dns = FakeDns::default();
        let doh = doh(&dns).await;
        dns.cname(FROM, "n1.example.net");
        for hop in 1..MAX_HOPS {
            dns.cname(
                &format!("n{hop}.example.net"),
                &format!("n{}.example.net", hop + 1),
            );
        }
        assert_eq!(doh.follow(FROM).await.as_deref(), Ok("n8.example.net"));
        dns.cname("n8.example.net", "n9.example.net");
        let error = doh.follow(FROM).await.expect_err("too long");
        assert!(
            error.starts_with("more than 8 CNAMEs in a row: _acme-challenge.app"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_loop_and_a_missing_target_are_errors_that_name_the_place() {
        let dns = FakeDns::default();
        let doh = doh(&dns).await;
        dns.cname(FROM, "a.example.net");
        dns.cname("a.example.net", FROM);
        assert_eq!(
            doh.follow(FROM).await.expect_err("loop"),
            format!("the CNAMEs form a loop: {FROM} -> a.example.net -> {FROM}")
        );
        dns.cname(FROM, FROM);
        assert!(doh.follow(FROM).await.expect_err("self").contains("loop"));
        for target in [".", "", "nodots", "a b.example.net", "a..example.net"] {
            dns.cname(FROM, target);
            assert_eq!(
                doh.follow(FROM).await.expect_err(target),
                format!("the CNAME at {FROM} has no usable target")
            );
        }
    }

    #[tokio::test]
    async fn a_failed_lookup_is_never_taken_for_no_cname() {
        let dns = FakeDns::default();
        let doh = doh(&dns).await;
        dns.fail_with(Some(2));
        let error = doh.follow(FROM).await.expect_err("SERVFAIL");
        assert!(error.ends_with("failed: DNS error code 2"), "{error}");
        dns.fail_with(None);
        dns.down(true);
        let error = doh.follow(FROM).await.expect_err("HTTP 503");
        assert!(error.ends_with("failed: HTTP 503"), "{error}");
        let gone = Doh::at(
            reqwest::Client::new(),
            "http://127.0.0.1:9/dns?secret=1",
            "http://127.0.0.1:9/",
        );
        let error = gone.follow(FROM).await.expect_err("nothing there");
        assert!(error.contains("failed: error sending request"), "{error}");
        assert!(!error.contains("secret"), "no URL: {error}");
    }

    #[tokio::test]
    async fn a_txt_record_is_seen_quoted_split_or_bare() {
        assert_eq!(txt_text(r#""abc""#), "abc");
        assert_eq!(txt_text(r#""ab" "c""#), "abc");
        assert_eq!(txt_text("abc"), "abc");
        let dns = FakeDns::default();
        let doh = doh(&dns).await;
        assert_eq!(doh.sees_txt(FROM, "v1").await, Ok(false));
        dns.set_txt("1", FROM, "v0");
        assert_eq!(doh.sees_txt(FROM, "v1").await, Ok(false));
        dns.set_txt("2", FROM, "v1");
        assert_eq!(doh.sees_txt(FROM, "v1").await, Ok(true));
        assert_eq!(dns.asked_follow(), 0);
    }

    #[tokio::test]
    async fn the_wait_ends_when_the_record_shows_and_fails_when_it_never_does() {
        let dns = FakeDns::default();
        let doh = doh(&dns).await;
        let wait = Propagation {
            first: Duration::ZERO,
            every: Duration::from_millis(10),
            looks: 3,
        };
        assert_eq!(
            wait.wait(&doh, FROM, "v1").await.expect_err("never shown"),
            format!("public DNS does not show the TXT record at {FROM}")
        );
        assert_eq!(dns.asked_check(), 3);
        dns.down(true);
        assert_eq!(
            wait.wait(&doh, FROM, "v1").await,
            Ok(()),
            "no answer at all"
        );
        dns.down(false);
        dns.set_txt("1", FROM, "v1");
        assert_eq!(wait.wait(&doh, FROM, "v1").await, Ok(()));
        assert_eq!(dns.asked_check(), 7, "one look is enough");
    }

    #[tokio::test]
    async fn what_a_resolver_answers_is_bounded_in_the_log() {
        let body = format!(r#"{{"Status":"{}"}}"#, "x".repeat(5000));
        let app = axum::Router::new().route("/", axum::routing::get(move || async move { body }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await;
        let listener = listener.expect("bind");
        let url = format!("http://{}/", listener.local_addr().expect("addr"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        let capture = crate::tracing_capture::Capture::install();
        let wait = Propagation {
            first: Duration::ZERO,
            every: Duration::ZERO,
            looks: 1,
        };
        let doh = Doh::at(reqwest::Client::new(), &url, &url);
        assert_eq!(wait.wait(&doh, FROM, "v1").await, Ok(()));
        let events = capture.events_with_message("could not be looked up");
        let error = events.first().and_then(|event| event.field("error"));
        let error = error.expect("logged");
        assert!(error.contains("failed"), "{error}");
        assert!(error.len() <= 500, "{} bytes", error.len());
    }
}
