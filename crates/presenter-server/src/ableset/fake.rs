//! An AbleSet the tests control: it answers `GET /api/setlist` over real HTTP.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{extract::State, routing::get, Router};
use presenter_core::AbleSetSettingsDraft;
use tokio::net::TcpListener;

/// How AbleSet sends the body of a full answer (#1095). Its headers always
/// come at once (after `latency`).
#[derive(Clone, Copy)]
pub(crate) enum BodyPace {
    AtOnce,
    /// In [`BODY_PARTS`] parts with this pause before each: a lossy network.
    Slowly(Duration),
    /// The first part, then nothing more.
    Stops,
}

pub(crate) const BODY_PARTS: u32 = 6;

pub(crate) struct FakeAbleSet {
    /// `(id, name)` of every song the setlist lists.
    pub(crate) songs: Vec<(String, String)>,
    pub(crate) active: Option<String>,
    /// How long an answer takes. It describes the moment the request ARRIVED,
    /// so a slow answer is as stale as it can be.
    pub(crate) latency: Duration,
    pub(crate) body: BodyPace,
    /// The connection is closed without an answer: AbleSet is down.
    pub(crate) failing: bool,
    /// The same for that many requests from now on.
    pub(crate) fail_next: u32,
    /// Answers carry an `ETag`, and a request with the current one gets a 304,
    /// as AbleSet does it. Off = a server that knows no `ETag`.
    pub(crate) etag: bool,
    pub(crate) requests: u32,
    /// Answers sent: a request the tracker dropped is not one.
    pub(crate) answers: u32,
    /// Of these, the ones with the whole setlist …
    pub(crate) full_answers: u32,
    /// … and the ones without a body (304).
    pub(crate) not_modified: u32,
    /// The active song of the next answers, one each; then `active` again.
    pub(crate) script: VecDeque<&'static str>,
}

/// Ableton is on and nobody answers at AbleSet's address.
pub(crate) fn silent(library_name: &str) -> AbleSetSettingsDraft {
    AbleSetSettingsDraft {
        enabled: true,
        host: "ableset.invalid".to_string(),
        osc_port: crate::ports::free(),
        library_name: library_name.to_string(),
        ..AbleSetSettingsDraft::default()
    }
}

#[derive(Clone)]
pub(crate) struct AbleSetHandle(Arc<Mutex<FakeAbleSet>>);

impl AbleSetHandle {
    /// An AbleSet with these songs in its setlist, the first one active.
    pub(crate) async fn start(names: &[&str]) -> (Self, SocketAddr) {
        let songs = names
            .iter()
            .map(|name| ((*name).to_string(), (*name).to_string()))
            .collect();
        let handle = Self(Arc::new(Mutex::new(FakeAbleSet {
            songs,
            active: names.first().map(ToString::to_string),
            latency: Duration::ZERO,
            body: BodyPace::AtOnce,
            failing: false,
            fail_next: 0,
            etag: true,
            requests: 0,
            answers: 0,
            full_answers: 0,
            not_modified: 0,
            script: VecDeque::new(),
        })));
        let app = Router::new()
            .route("/api/setlist", get(serve_setlist))
            .with_state(handle.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (handle, addr)
    }

    pub(crate) fn with<T>(&self, f: impl FnOnce(&mut FakeAbleSet) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }

    pub(crate) fn set_active(&self, id: &str) {
        self.with(|fake| fake.active = Some(id.to_string()));
    }

    /// AbleSet reports `id` only `delay` after now.
    pub(crate) fn set_active_after(&self, id: &'static str, delay: Duration) {
        let handle = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            handle.set_active(id);
        });
    }

    pub(crate) fn set_failing(&self, failing: bool) {
        self.with(|fake| fake.failing = failing);
    }

    pub(crate) fn requests(&self) -> u32 {
        self.with(|fake| fake.requests)
    }

    pub(crate) fn answers(&self) -> u32 {
        self.with(|fake| fake.answers)
    }

    /// The next answers name these songs, one each, then the active one again.
    pub(crate) fn script(&self, ids: &[&'static str]) {
        self.with(|fake| fake.script = ids.iter().copied().collect());
    }

    /// Wait until the script is used up and one more answer was sent.
    pub(crate) async fn script_done(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.with(|fake| fake.script.is_empty()) {
            assert!(Instant::now() < deadline, "the script was never served");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let served = self.answers();
        while self.answers() < served + 2 {
            assert!(Instant::now() < deadline, "no answer after the script");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

async fn serve_setlist(State(handle): State<AbleSetHandle>, request: HeaderMap) -> Response {
    let (failing, latency, etag, pace, body) = handle.with(|fake| {
        fake.requests += 1;
        let songs: Vec<_> = fake
            .songs
            .iter()
            .map(|(id, name)| serde_json::json!({ "id": id, "meta": { "name": name } }))
            .collect();
        let active = match fake.script.pop_front() {
            Some(id) => Some(id.to_string()),
            None => fake.active.clone(),
        };
        // The active song comes after the songs, as in AbleSet's own answer.
        let (songs, active) = (serde_json::json!(songs), serde_json::json!(active));
        let body = format!("{{\"songs\":{songs},\"activeSongId\":{active}}}");
        let failing = fake.failing || fake.fail_next > 0;
        fake.fail_next = fake.fail_next.saturating_sub(1);
        (failing, fake.latency, fake.etag, fake.body, body)
    });
    tokio::time::sleep(latency).await;
    if failing {
        // Ends the task of this connection, which closes it; without the panic
        // hook, so nothing is printed.
        std::panic::resume_unwind(Box::new("AbleSet is down"));
    }
    let tag = etag.then(|| etag_of(&body));
    let known = request.get(header::IF_NONE_MATCH);
    if let Some(tag) = tag.clone().filter(|tag| known == Some(tag)) {
        handle.with(|fake| {
            fake.answers += 1;
            fake.not_modified += 1;
        });
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response();
    }
    let mut response = send_body(handle, body, pace).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
    if let Some(tag) = tag {
        headers.insert(header::ETAG, tag);
    }
    response
}

/// A weak one made of the content, like Express's.
fn etag_of(body: &str) -> HeaderValue {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    HeaderValue::from_str(&format!("W/\"{:x}\"", hasher.finish())).unwrap()
}

/// The body of a full answer, counted once all of it was sent.
fn send_body(handle: AbleSetHandle, body: String, pace: BodyPace) -> Body {
    let sent = move || {
        handle.with(|fake| {
            fake.answers += 1;
            fake.full_answers += 1;
        });
    };
    if matches!(pace, BodyPace::AtOnce) {
        sent();
        return Body::from(body);
    }
    let part = body.len().div_ceil(BODY_PARTS as usize);
    let parts: Vec<Bytes> = body
        .as_bytes()
        .chunks(part)
        .map(Bytes::copy_from_slice)
        .collect();
    Body::from_stream(async_stream::stream! {
        for part in parts {
            if let BodyPace::Slowly(pause) = pace {
                tokio::time::sleep(pause).await;
            }
            yield Ok::<_, std::convert::Infallible>(part);
            if matches!(pace, BodyPace::Stops) {
                std::future::pending::<()>().await;
            }
        }
        sent();
    })
}
