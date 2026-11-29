//! Public DNS as two JSON resolvers: one the CNAMEs are followed with, one the
//! TXT record is looked up with. The fake Cloudflare API writes its TXT records
//! here, and the fake CA checks them here.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;

#[derive(Clone, Default)]
pub(in crate::https) struct FakeDns(Arc<Mutex<Zones>>);

#[derive(Default)]
struct Zones {
    cnames: BTreeMap<String, String>,
    /// (record id, name, value)
    txt: Vec<(String, String, String)>,
    /// Answer every lookup with this DNS error code.
    fail: Option<u32>,
    /// Answer every lookup with HTTP 503.
    down: bool,
    /// The checking resolver shows no TXT record.
    txt_hidden: bool,
    asked_follow: usize,
    asked_check: usize,
}

impl FakeDns {
    fn with<T>(&self, change: impl FnOnce(&mut Zones) -> T) -> T {
        change(&mut self.0.lock().expect("dns"))
    }

    pub(in crate::https) fn cname(&self, from: &str, to: &str) {
        self.with(|dns| dns.cnames.insert(from.into(), to.into()));
    }

    pub(in crate::https) fn set_txt(&self, id: &str, name: &str, value: &str) {
        self.with(|dns| dns.txt.push((id.into(), name.into(), value.into())));
    }

    pub(in crate::https) fn remove_txt(&self, id: &str) {
        self.with(|dns| dns.txt.retain(|(found, _, _)| found != id));
    }

    pub(in crate::https) fn txt_at(&self, name: &str) -> Vec<String> {
        self.with(|dns| {
            dns.txt
                .iter()
                .filter(|(_, found, _)| found == name)
                .map(|(_, _, value)| value.clone())
                .collect()
        })
    }

    /// What a CA's resolver sees at `name`, the CNAMEs followed.
    pub(in crate::https) fn resolve_txt(&self, name: &str) -> Vec<String> {
        let chain = self.with(|dns| dns.chain(name));
        let end = chain.last().map_or(name, |(_, to)| to.as_str());
        self.txt_at(end)
    }

    pub(in crate::https) fn fail_with(&self, code: Option<u32>) {
        self.with(|dns| dns.fail = code);
    }

    pub(in crate::https) fn down(&self, down: bool) {
        self.with(|dns| dns.down = down);
    }

    pub(in crate::https) fn hide_txt(&self, hidden: bool) {
        self.with(|dns| dns.txt_hidden = hidden);
    }

    pub(in crate::https) fn asked_follow(&self) -> usize {
        self.with(|dns| dns.asked_follow)
    }

    pub(in crate::https) fn asked_check(&self) -> usize {
        self.with(|dns| dns.asked_check)
    }

    /// Start it: the URLs of the following and of the checking resolver.
    pub(in crate::https) async fn start(&self) -> (String, String) {
        let app = Router::new()
            .route("/follow", get(follow))
            .route("/check", get(check))
            .with_state(self.clone());
        let addr = super::serve(app).await;
        (
            format!("http://{addr}/follow"),
            format!("http://{addr}/check"),
        )
    }

    fn answer(&self, headers: &HeaderMap, records: Vec<serde_json::Value>) -> Response {
        assert_eq!(
            headers.get("accept").and_then(|v| v.to_str().ok()),
            Some("application/dns-json"),
            "Cloudflare's JSON form needs this header"
        );
        let (down, fail) = self.with(|dns| (dns.down, dns.fail));
        if down {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        match fail {
            Some(code) => Json(json!({ "Status": code })).into_response(),
            // A name that does not exist has no `Answer` at all.
            None if records.is_empty() => Json(json!({ "Status": 3 })).into_response(),
            None => Json(json!({ "Status": 0, "Answer": records })).into_response(),
        }
    }
}

impl Zones {
    /// The (name, target) pairs from `name` on (a loop is cut).
    fn chain(&self, name: &str) -> Vec<(String, String)> {
        let mut chain: Vec<(String, String)> = Vec::new();
        let mut at = name.to_string();
        while let Some(target) = self.cnames.get(&at) {
            if chain.len() > 20 {
                break;
            }
            chain.push((at, target.clone()));
            at = target.trim_end_matches('.').to_ascii_lowercase();
        }
        chain
    }
}

type Asked = Query<BTreeMap<String, String>>;

async fn follow(State(dns): State<FakeDns>, headers: HeaderMap, Query(q): Asked) -> Response {
    assert_eq!(q["type"], "5", "only CNAMEs are asked for here");
    // Like a real resolver, the whole chain at once, with the final dots.
    let chain = dns.with(|zones| {
        zones.asked_follow += 1;
        zones.chain(&q["name"])
    });
    let records = chain
        .iter()
        .map(|(from, to)| json!({ "name": format!("{from}."), "type": 5, "TTL": 60, "data": to }))
        .collect();
    dns.answer(&headers, records)
}

async fn check(State(dns): State<FakeDns>, headers: HeaderMap, Query(q): Asked) -> Response {
    assert_eq!(q["type"], "16", "only TXT records are asked for here");
    let name = &q["name"];
    let hidden = dns.with(|zones| {
        zones.asked_check += 1;
        zones.txt_hidden
    });
    let values = if hidden { Vec::new() } else { dns.txt_at(name) };
    let records = values
        .iter()
        .map(|value| json!({ "name": name, "type": 16, "TTL": 60, "data": format!("\"{value}\"") }))
        .collect();
    dns.answer(&headers, records)
}
