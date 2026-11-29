//! #1009: the newest tap wins, driven through the real router. Requests are
//! sent in the order they ARRIVE at the server, which is not the order they
//! were tapped in.

use super::*;
use crate::router::build_router;
use crate::tracing_capture::{quoted, Capture};
use axum::body::{to_bytes, Body};
use axum::http::{Method, Request, StatusCode};
use presenter_core::bible::wall_tap::{TapSource, WallState, TAP_LIFETIME_MS};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::broadcast::{error::TryRecvError, Receiver};
use tower::ServiceExt;

const PAGE: &str = "page-a1b2c3d4";

async fn call(
    state: &AppState,
    method: Method,
    uri: &str,
    body: Option<String>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let request = builder
        .body(body.map_or_else(Body::empty, Body::from))
        .unwrap();
    let response = build_router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// What a page knows: this start of the server and a time on its clock.
#[derive(Debug, Clone, Copy)]
struct Seen {
    server: uuid::Uuid,
    now: i64,
}

/// A server with one prepared presentation of the slides A, B and C.
struct Wall {
    state: AppState,
    presentation: String,
    slides: Vec<String>,
}

impl Wall {
    async fn new() -> Self {
        let state = AppState::in_memory().await.unwrap();
        let name = Some(json!({ "name": "Kázeň" }).to_string());
        let (_, created) = call(&state, Method::POST, "/bible/presentations", name).await;
        let presentation = created["id"].as_str().unwrap().to_string();
        let slides: Vec<Value> = ["A", "B", "C"]
            .iter()
            .map(|text| json!({ "bibleMain": text, "bibleTranslation": "" }))
            .collect();
        let append = format!("/bible/presentations/{presentation}/append");
        let body = Some(json!({ "slides": slides }).to_string());
        let (status, _) = call(&state, Method::POST, &append, body).await;
        assert!(status.is_success());
        let detail = format!("/bible/presentations/{presentation}");
        let (_, detail) = call(&state, Method::GET, &detail, None).await;
        let slides = detail["slides"]
            .as_array()
            .unwrap()
            .iter()
            .map(|slide| slide["id"].as_str().unwrap().to_string())
            .collect();
        Self {
            state,
            presentation,
            slides,
        }
    }

    fn trigger_uri(&self, slide: usize) -> String {
        format!(
            "/bible/presentations/{}/slides/{}/trigger",
            self.presentation, self.slides[slide]
        )
    }

    async fn post(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        call(&self.state, Method::POST, uri, Some(body.to_string())).await
    }

    async fn tap(&self, slide: usize, page: &str, seq: u64, seen: Seen) -> Value {
        let (status, answer) = self
            .post(&self.trigger_uri(slide), tap_body(page, seq, seen))
            .await;
        assert_eq!(status, StatusCode::OK);
        answer
    }

    async fn tap_clear(&self, page: &str, seq: u64, seen: Seen) -> (StatusCode, Value) {
        self.post("/bible/clear", tap_body(page, seq, seen)).await
    }

    /// The operator, Companion, an older cached page: no tap fields.
    async fn plain_show(&self, slide: usize) -> Value {
        let (status, answer) = self.post(&self.trigger_uri(slide), json!({})).await;
        assert_eq!(status, StatusCode::OK);
        answer
    }

    async fn plain_clear(&self) {
        let (status, _) = call(&self.state, Method::POST, "/bible/clear", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    async fn state_now(&self) -> Value {
        call(&self.state, Method::GET, "/bible/wall", None).await.1
    }

    /// What a page learns when it loads or reconnects. A tap with it was
    /// made after everything so far and before everything from now on.
    async fn seen(&self) -> Seen {
        let wall = self.state_now().await;
        let server = wall["serverId"].as_str().and_then(|id| id.parse().ok());
        Seen {
            server: server.expect("a server id"),
            now: wall["now"].as_i64().expect("the server's time"),
        }
    }

    async fn text(&self) -> Option<String> {
        let output = self.state.active_bible_slide_output().await;
        output.map(|output| output.main_text)
    }
}

fn tap_body(page: &str, seq: u64, seen: Seen) -> Value {
    json!({ "tap": {
        "pageId": page, "seq": seq,
        "serverId": seen.server, "tappedAfter": seen.now,
    } })
}

fn events(rx: &mut Receiver<LiveEvent>) -> Vec<LiveEvent> {
    let mut events = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(event) => events.push(event),
            Err(TryRecvError::Empty) => return events,
            Err(err) => panic!("live hub: {err:?}"),
        }
    }
}

fn shows(events: &[LiveEvent]) -> usize {
    let is_show = |event: &&LiveEvent| matches!(event, LiveEvent::BibleSlide { .. });
    events.iter().filter(is_show).count()
}

#[tokio::test]
async fn an_older_tap_arriving_late_never_replaces_a_newer_one() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let newest = wall.tap(1, PAGE, 2, seen).await;
    let mut rx = wall.state.live_hub().subscribe();

    let late = wall.tap(0, PAGE, 1, seen).await;

    assert_eq!(wall.text().await.as_deref(), Some("B"));
    // The hub also carries heartbeats.
    let published = events(&mut rx);
    let changes = published
        .iter()
        .filter(|event| !matches!(event, LiveEvent::Heartbeat { .. }));
    assert_eq!(changes.count(), 0, "a refused tap publishes nothing");
    assert_eq!(newest["applied"], true);
    assert_eq!(late["applied"], false);
    assert_eq!(late["refusal"], "superseded");
    assert_eq!(late["changedAt"], newest["changedAt"]);
}

#[tokio::test]
async fn quick_taps_of_one_page_all_apply_with_what_it_knew_before_them() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    for (seq, text) in [(1, "A"), (2, "B"), (3, "C")] {
        let answer = wall.tap(seq as usize - 1, PAGE, seq, seen).await;
        assert_eq!(wall.text().await.as_deref(), Some(text));
        assert_eq!(answer["applied"], true, "tap {seq}");
    }
}

#[tokio::test]
async fn a_retry_of_the_newest_tap_is_confirmed_but_shown_once() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let mut rx = wall.state.live_hub().subscribe();

    let first = wall.tap(0, PAGE, 1, seen).await;
    let retry = wall.tap(0, PAGE, 1, seen).await;

    assert_eq!(shows(&events(&mut rx)), 1);
    assert_eq!(first["applied"], true);
    assert_eq!(retry["applied"], true);
    assert_eq!(retry["changedAt"], first["changedAt"]);
}

#[tokio::test]
async fn a_retry_never_brings_back_what_another_device_changed() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    wall.tap(0, PAGE, 1, seen).await;
    wall.plain_clear().await;

    // The answer was lost and the page knows the newest change by now.
    for seen in [seen, wall.seen().await] {
        let retry = wall.tap(0, PAGE, 1, seen).await;
        assert_eq!(wall.text().await, None);
        assert_eq!(retry["applied"], false, "it is not on the wall any more");
        assert_eq!(retry["refusal"], "superseded");
    }
}

#[tokio::test]
async fn a_tap_before_the_pages_own_clear_never_brings_the_verse_back() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    wall.tap(0, PAGE, 1, seen).await;

    let (status, cleared) = wall.tap_clear(PAGE, 3, seen).await;
    let late = wall.tap(1, PAGE, 2, seen).await;

    assert_eq!(wall.text().await, None);
    assert_eq!(
        (status, &cleared["applied"]),
        (StatusCode::OK, &json!(true))
    );
    assert_eq!(late["refusal"], "superseded");
}

#[tokio::test]
async fn a_late_clear_never_wipes_a_newer_verse() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    wall.tap(0, PAGE, 2, seen).await;

    let (status, late) = wall.tap_clear(PAGE, 1, seen).await;
    assert_eq!(wall.text().await.as_deref(), Some("A"));
    assert_eq!((status, &late["applied"]), (StatusCode::OK, &json!(false)));

    // Nor one another device showed after this Clear was tapped.
    wall.plain_show(2).await;
    let (_, late) = wall.tap_clear(PAGE, 3, seen).await;
    assert_eq!(wall.text().await.as_deref(), Some("C"));
    assert_eq!(late["refusal"], "notNewest");
}

#[tokio::test]
async fn another_devices_clear_beats_a_tap_made_before_it() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    wall.tap(0, PAGE, 1, seen).await;
    wall.plain_clear().await;

    let late = wall.tap(1, PAGE, 2, seen).await;

    assert_eq!(wall.text().await, None, "the late tap brought a verse back");
    assert_eq!(late["refusal"], "notNewest");
    assert_eq!(late["otherChangedAt"], wall.state_now().await["changedAt"]);
    assert!(late["otherChangedAt"].as_i64() > Some(seen.now));
}

#[tokio::test]
async fn another_devices_show_beats_a_tap_made_before_it() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    wall.plain_show(2).await;
    let late = wall.tap(0, PAGE, 1, seen).await;
    assert_eq!(wall.text().await.as_deref(), Some("C"));
    assert_eq!(late["refusal"], "notNewest");

    // A second tablet is another device too.
    let seen = wall.seen().await;
    let other = wall.tap(1, "page-other-tablet", 1, seen).await;
    assert_eq!(other["applied"], true);
    let late = wall.tap(0, PAGE, 2, seen).await;
    assert_eq!(wall.text().await.as_deref(), Some("B"));
    assert_eq!(late["refusal"], "notNewest");

    // Proven newer than the change the refusal named, the tap applies.
    let now = late["otherChangedAt"].as_i64().unwrap();
    let seen = Seen { now, ..seen };
    let again = wall.tap(0, PAGE, 2, seen).await;
    assert_eq!(again["applied"], true);
    assert_eq!(wall.text().await.as_deref(), Some("A"));
}

/// The answer proves which server runs now, so it must never be an old copy.
#[tokio::test]
async fn the_wall_is_never_read_from_a_cache() {
    let state = AppState::in_memory().await.unwrap();
    let request = Request::get("/bible/wall").body(Body::empty()).unwrap();
    let response = build_router(state).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
}

#[tokio::test]
async fn a_tap_for_no_server_or_another_start_of_it_is_refused() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let other = uuid::Uuid::new_v4().to_string();
    for server in ["", other.as_str()] {
        let mut body = tap_body(PAGE, 1, seen);
        body["tap"]["serverId"] = json!(server);
        let (status, answer) = wall.post(&wall.trigger_uri(0), body).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(wall.text().await, None);
        assert_eq!(answer["refusal"], "otherServer");
        // Everything the page needs to send it again.
        assert_eq!(answer["serverId"], json!(seen.server));
        assert!(answer["now"].as_i64() >= Some(seen.now));
        assert_eq!(answer["otherChangedAt"], 0);
    }
    // Each start has its own id.
    assert_ne!(Wall::new().await.seen().await.server, seen.server);
}

#[tokio::test]
async fn a_request_that_was_on_its_way_for_too_long_is_refused() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let sent = Seen {
        now: seen.now - TAP_LIFETIME_MS - 1,
        ..seen
    };
    let answer = wall.tap(0, PAGE, 1, sent).await;
    assert_eq!(wall.text().await, None);
    assert_eq!(answer["refusal"], "expired");
    let (_, answer) = wall.tap_clear(PAGE, 2, sent).await;
    assert_eq!(answer["refusal"], "expired");

    // Young enough, with the same numbers otherwise.
    let sent = Seen {
        now: seen.now - 10,
        ..seen
    };
    assert_eq!(wall.tap(0, PAGE, 3, sent).await["applied"], true);
    assert_eq!(wall.text().await.as_deref(), Some("A"));
}

#[tokio::test]
async fn requests_without_tap_fields_behave_as_before() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    wall.tap(0, PAGE, 9, seen).await;

    let shown = wall.plain_show(1).await;
    assert_eq!(wall.text().await.as_deref(), Some("B"));
    assert_eq!(shown["success"], true);
    assert_eq!(shown["output"]["mainText"], "B");

    // Whatever else an old client sends (or nothing at all) is still ignored.
    for body in [
        None,
        Some(""),
        Some("not json"),
        Some("[]"),
        Some(r#"{"tap":null}"#),
    ] {
        let uri = wall.trigger_uri(2);
        let body = body.map(str::to_string);
        let (status, shown) = call(&wall.state, Method::POST, &uri, body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(shown["success"], true, "{body:?}");
        let (status, _) = call(&wall.state, Method::POST, "/bible/clear", body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    assert_eq!(wall.text().await, None);
}

#[tokio::test]
async fn malformed_tap_fields_are_refused_and_change_nothing() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    for tap in [
        json!({ "seq": 1, "serverId": seen.server, "tappedAfter": seen.now }),
        json!({ "pageId": PAGE, "serverId": seen.server, "tappedAfter": seen.now }),
        json!({ "pageId": "x", "seq": 1, "serverId": seen.server }),
        json!({ "pageId": PAGE, "seq": 0, "serverId": seen.server }),
        json!({ "pageId": PAGE, "seq": -1, "serverId": seen.server }),
        json!({ "pageId": PAGE, "seq": 1, "serverId": "x\" y=\"1" }),
        json!({ "pageId": PAGE, "seq": 1, "serverId": seen.server, "tappedAfter": "now" }),
        json!({ "pageId": PAGE, "seq": 1, "tappedAfter": i64::MIN }),
        json!("tap"),
    ] {
        let body = json!({ "tap": tap });
        for uri in [wall.trigger_uri(0), "/bible/clear".to_string()] {
            let (status, _) = wall.post(&uri, body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} {body}");
        }
    }
    assert_eq!(wall.text().await, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_taps_end_with_the_newest_one_on_the_wall_and_in_the_events() {
    // One database, a new page (its taps start again) per round.
    let wall = Wall::new().await;
    for round in 0..20 {
        let page = format!("page-round-{round}");
        let seen = wall.seen().await;
        let mut rx = wall.state.live_hub().subscribe();
        let taps = [(0, 1), (1, 2), (0, 3), (1, 4), (0, 5), (2, 6)];
        let sent = taps.iter().rev().map(|(slide, seq)| {
            let (state, uri) = (wall.state.clone(), wall.trigger_uri(*slide));
            let body = tap_body(&page, *seq, seen).to_string();
            tokio::spawn(async move { call(&state, Method::POST, &uri, Some(body)).await })
        });
        for answer in futures_util::future::join_all(sent).await {
            assert_eq!(answer.unwrap().0, StatusCode::OK);
        }

        assert_eq!(wall.text().await.as_deref(), Some("C"));
        let events = events(&mut rx);
        let last_show = events.iter().rev().find_map(|event| match event {
            LiveEvent::BibleSlide { output } => Some(output.main_text.as_str()),
            _ => None,
        });
        assert_eq!(last_show, Some("C"), "the stage shows what the server says");
    }
}

#[tokio::test]
async fn a_request_the_tablet_aborted_is_never_half_applied() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let mut rx = wall.state.live_hub().subscribe();

    // Hold the wall in the middle of the show; the time limit drops the
    // handler there, as hyper does when the tablet aborts.
    let held = wall.state.bible.broadcast.clone().write_owned().await;
    let aborted = tokio::time::timeout(Duration::from_millis(200), wall.tap(0, PAGE, 1, seen));
    assert!(aborted.await.is_err(), "the show must be waiting");
    drop(held);

    let complete = async {
        while wall.state.active_bible_broadcast().await.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), complete)
        .await
        .expect("the aborted show was left half applied");
    let retry = wall.tap(0, PAGE, 1, seen).await;
    assert_eq!(retry["applied"], true);
    assert_eq!(wall.text().await.as_deref(), Some("A"));
    assert_eq!(shows(&events(&mut rx)), 1);
}

#[tokio::test]
async fn every_wall_change_publishes_its_time_and_its_tap() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let mut rx = wall.state.live_hub().subscribe();
    wall.tap(0, PAGE, 1, seen).await;
    wall.plain_show(1).await;
    wall.tap_clear(PAGE, 2, wall.seen().await).await;

    let source = |seq| {
        Some(TapSource {
            page_id: PAGE.to_string(),
            seq,
        })
    };
    let walls: Vec<WallState> = events(&mut rx)
        .into_iter()
        .filter_map(|event| match event {
            LiveEvent::BibleWall { wall } => Some(wall),
            _ => None,
        })
        .collect();
    let sources: Vec<_> = walls.iter().map(|wall| wall.source.clone()).collect();
    assert_eq!(sources, [source(1), None, source(2)]);
    assert!(walls.windows(2).all(|w| w[0].changed_at < w[1].changed_at));
    assert!(walls.iter().all(|wall| wall.now >= wall.changed_at));
    let mut newest = wall.state_now().await;
    assert!(newest["now"].as_u64() >= Some(walls[2].now));
    newest["now"] = json!(walls[2].now);
    assert_eq!(newest, serde_json::to_value(&walls[2]).unwrap());
}

#[tokio::test]
async fn an_applied_tap_logs_the_previous_taps_measurement_once() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let capture = Capture::install();
    let mut body = tap_body(PAGE, 5, seen);
    body["previousTap"] =
        json!({ "seq": 4, "roundTripMs": 2140, "attempts": 2, "outcome": "confirmed" });
    for _ in 0..2 {
        wall.post(&wall.trigger_uri(0), body.clone()).await;
    }

    let lines = capture.events("presenter::bible::tap");
    assert_eq!(lines.len(), 1, "a retry must not log it again: {lines:?}");
    let line = &lines[0];
    assert_eq!(line.level, tracing::Level::INFO);
    assert_eq!(line.field("page_id"), Some(quoted(PAGE).as_str()));
    assert_eq!(line.field("previous_seq"), Some("4"));
    assert_eq!(line.field("round_trip_ms"), Some("2140"));
    assert_eq!(line.field("attempts"), Some("2"));
    assert_eq!(line.field("outcome"), Some(quoted("confirmed").as_str()));
}

#[tokio::test]
async fn an_impossible_measurement_is_dropped_and_the_verse_is_shown() {
    let wall = Wall::new().await;
    let seen = wall.seen().await;
    let capture = Capture::install();
    let good = json!({ "seq": 1, "roundTripMs": 10, "attempts": 1, "outcome": "failed" });
    let bad = [
        ("seq", json!(99)),
        ("roundTripMs", json!(600_001)),
        ("roundTripMs", json!(-5)),
        ("attempts", json!(0)),
        ("attempts", json!(21)),
        ("outcome", json!("x\" injected=\"1")),
    ];
    for (index, (field, value)) in bad.into_iter().enumerate() {
        let mut body = tap_body(PAGE, index as u64 + 2, seen);
        body["previousTap"] = good.clone();
        body["previousTap"][field] = value;
        let (status, answer) = wall.post(&wall.trigger_uri(0), body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(answer["applied"], true, "{body}");
    }
    let lines = capture.events("presenter::bible::tap");
    assert!(lines.is_empty(), "{lines:?}");
}
