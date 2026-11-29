//! The Cloudflare DNS API: zones by name and TXT records, with the token
//! checked and every call kept. The records show up in the [`FakeDns`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::fake_dns::FakeDns;

/// No real token looks like this.
pub(in crate::https) const TOKEN: &str = "tttttttttttttttttttttttt";

#[derive(Clone)]
pub(in crate::https) struct FakeCloudflare(Arc<Mutex<Api>>);

struct Api {
    dns: FakeDns,
    /// The names of the zones the token sees.
    zones: Vec<String>,
    zone_status: String,
    records: BTreeMap<String, Value>,
    calls: Vec<String>,
    /// Every request's method and path, also of one no route takes.
    requests: Vec<(Method, String)>,
    ignore_filters: bool,
    /// Method → the answer of every call with it.
    failing: BTreeMap<String, (u16, String)>,
    /// Record the POSTed record, but answer 500 (a reply that got lost).
    lose_post_replies: bool,
    next_id: usize,
}

type Answer = (StatusCode, Json<Value>);

fn refused(status: u16, code: u32, message: &str) -> Answer {
    let errors = json!([{ "code": code, "message": message }]);
    (
        StatusCode::from_u16(status).expect("status"),
        Json(json!({ "success": false, "errors": errors, "result": null })),
    )
}

fn success(result: Value) -> Answer {
    let body = json!({ "success": true, "errors": [], "result": result });
    (StatusCode::OK, Json(body))
}

impl FakeCloudflare {
    pub(in crate::https) fn new(dns: &FakeDns, zones: &[&str]) -> Self {
        Self(Arc::new(Mutex::new(Api {
            dns: dns.clone(),
            zones: zones.iter().map(ToString::to_string).collect(),
            zone_status: "active".into(),
            records: BTreeMap::new(),
            calls: Vec::new(),
            requests: Vec::new(),
            ignore_filters: false,
            failing: BTreeMap::new(),
            lose_post_replies: false,
            next_id: 0,
        })))
    }

    fn with<T>(&self, change: impl FnOnce(&mut Api) -> T) -> T {
        change(&mut self.0.lock().expect("api"))
    }

    pub(in crate::https) fn calls(&self) -> Vec<String> {
        self.with(|api| api.calls.clone())
    }

    pub(in crate::https) fn requests(&self) -> Vec<(Method, String)> {
        self.with(|api| api.requests.clone())
    }

    /// All records of the zone, as they are.
    pub(in crate::https) fn records(&self) -> Vec<Value> {
        self.with(|api| api.records.values().cloned().collect())
    }

    /// Any record: its id.
    pub(in crate::https) fn add_record(&self, record: Value) -> String {
        self.with(|api| {
            api.next_id += 1;
            let id = format!("record-id-{}", api.next_id);
            let mut record = record;
            record["id"] = json!(id);
            api.records.insert(id.clone(), record);
            id
        })
    }

    pub(in crate::https) fn set_zone_status(&self, status: &str) {
        self.with(|api| api.zone_status = status.into());
    }

    pub(in crate::https) fn ignore_filters(&self) {
        self.with(|api| api.ignore_filters = true);
    }

    pub(in crate::https) fn fail(&self, method: &str, status: u16, message: &str) {
        self.with(|api| api.failing.insert(method.into(), (status, message.into())));
    }

    pub(in crate::https) fn heal(&self) {
        self.with(|api| api.failing.clear());
    }

    pub(in crate::https) fn lose_post_replies(&self) {
        self.with(|api| api.lose_post_replies = true);
    }

    /// A record another client made.
    pub(in crate::https) fn add_foreign(&self, name: &str, value: &str, comment: Option<&str>) {
        self.with(|api| api.add(name, value, json!(comment)));
    }

    /// Start it: its base URL.
    pub(in crate::https) async fn start(&self) -> String {
        let app = Router::new()
            .route("/zones", get(zones))
            .route("/zones/{zone}/dns_records", get(list).post(add))
            .route("/zones/{zone}/dns_records/{id}", delete(remove))
            .with_state(self.clone())
            .layer(middleware::from_fn_with_state(self.clone(), note_request));
        format!("http://{}", super::serve(app).await)
    }

    /// What every call passes first.
    fn gate(&self, method: &Method, uri: &Uri, headers: &HeaderMap) -> Result<(), Answer> {
        self.with(|api| {
            api.calls.push(format!("{method} {uri}"));
            let bearer = headers.get("authorization").and_then(|v| v.to_str().ok());
            if bearer != Some(&format!("Bearer {TOKEN}")) {
                return Err(refused(403, 9109, "Invalid access token"));
            }
            match api.failing.get(method.as_str()) {
                Some((status, message)) => Err(refused(*status, 1000, message)),
                None => Ok(()),
            }
        })
    }
}

impl Api {
    fn add(&mut self, name: &str, value: &str, comment: Value) -> String {
        self.next_id += 1;
        let id = format!("record-id-{}", self.next_id);
        let record = json!({
            "id": id, "type": "TXT", "name": name,
            "content": format!("\"{value}\""), "comment": comment,
        });
        self.records.insert(id.clone(), record);
        self.dns.set_txt(&id, name, value);
        id
    }
}

async fn note_request(State(api): State<FakeCloudflare>, request: Request, next: Next) -> Response {
    let seen = (request.method().clone(), request.uri().path().to_string());
    api.with(|api| api.requests.push(seen));
    next.run(request).await
}

type Asked = Query<BTreeMap<String, String>>;

async fn zones(
    State(api): State<FakeCloudflare>,
    uri: Uri,
    headers: HeaderMap,
    Query(q): Asked,
) -> Answer {
    if let Err(answer) = api.gate(&Method::GET, &uri, &headers) {
        return answer;
    }
    let name = q["name"].clone();
    api.with(|api| {
        let found: Vec<_> = api
            .zones
            .iter()
            .filter(|zone| **zone == name)
            .map(|zone| json!({ "id": format!("zone-id-of-{zone}"), "name": zone, "status": api.zone_status }))
            .collect();
        success(json!(found))
    })
}

async fn list(
    State(api): State<FakeCloudflare>,
    uri: Uri,
    headers: HeaderMap,
    Query(q): Asked,
) -> Answer {
    if let Err(answer) = api.gate(&Method::GET, &uri, &headers) {
        return answer;
    }
    api.with(|api| {
        let found: Vec<_> = api
            .records
            .values()
            .filter(|record| api.ignore_filters || record["name"] == q["name.exact"].as_str())
            .cloned()
            .collect();
        success(json!(found))
    })
}

async fn add(
    State(api): State<FakeCloudflare>,
    Path(zone): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Answer {
    if let Err(answer) = api.gate(&Method::POST, &uri, &headers) {
        return answer;
    }
    assert_eq!((&body["type"], &body["ttl"]), (&json!("TXT"), &json!(60)));
    // Cloudflare's limit for a record's comment on the Free plan.
    if body["comment"].as_str().unwrap_or("").len() > 100 {
        return refused(400, 1004, "DNS Validation Error: comment too long");
    }
    let name = body["name"].as_str().expect("name");
    let zone = zone.strip_prefix("zone-id-of-").expect("a zone id");
    assert!(
        name.ends_with(&format!(".{zone}")),
        "{name} is not in {zone}"
    );
    let value = body["content"]
        .as_str()
        .and_then(|content| content.strip_prefix('"')?.strip_suffix('"'))
        .expect("the content is in quotes");
    api.with(|api| {
        let id = api.add(name, value, body["comment"].clone());
        if api.lose_post_replies {
            return refused(500, 1001, "the reply got lost");
        }
        success(json!({ "id": id }))
    })
}

async fn remove(
    State(api): State<FakeCloudflare>,
    Path((_, id)): Path<(String, String)>,
    uri: Uri,
    headers: HeaderMap,
) -> Answer {
    if let Err(answer) = api.gate(&Method::DELETE, &uri, &headers) {
        return answer;
    }
    api.with(|api| {
        api.dns.remove_txt(&id);
        match api.records.remove(&id) {
            Some(_) => success(json!({ "id": id })),
            None => refused(404, 81044, "Record does not exist."),
        }
    })
}
