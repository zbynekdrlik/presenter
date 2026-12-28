//! An Arena that writes down what the server does to its clips.

use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedSender;

use super::recorder::Seen;

/// One clip of every tag the driver knows, two where it alternates.
const CLIPS: [&str; 16] = [
    "#main-a",
    "#main-b",
    "#translate-a",
    "#translate-b",
    "#bible-a",
    "#bible-b",
    "#bible-reference-a",
    "#bible-reference-b",
    "#bible-translate-a",
    "#bible-translate-b",
    "#bible-translate-reference-a",
    "#bible-translate-reference-b",
    "#bible-clear",
    "#song-name",
    "#band-name",
    "#timer",
];

/// The ids of clip `n`: the clip itself, its text and its opacity.
const CLIP: usize = 100;
const TEXT: usize = 1000;
const OPACITY: usize = 2000;

#[derive(Clone)]
struct Arena {
    seen: UnboundedSender<Seen>,
    /// What the server gave each clip; it reads them back.
    opacities: Arc<Mutex<[Value; CLIPS.len()]>>,
    /// Which clips were started last, one of each lane.
    connected: Arc<Mutex<[bool; CLIPS.len()]>>,
}

pub(super) async fn start(seen: UnboundedSender<Seen>) -> u16 {
    let arena = Arena {
        seen,
        opacities: Arc::new(Mutex::new(std::array::from_fn(|_| json!(1.0)))),
        connected: Arc::default(),
    };
    let app = Router::new()
        .route("/api/v1/composition", get(composition))
        .route(
            "/api/v1/product",
            get(|| async { Json(json!({ "name": "Arena", "major": 7, "minor": 23, "micro": 0 })) }),
        )
        .route(
            "/api/v1/parameter/by-id/{id}",
            get(read_opacity).put(write_parameter),
        )
        .route(
            "/api/v1/composition/clips/by-id/{id}/connect",
            post(connect_clip),
        )
        .fallback(unknown)
        .with_state(arena);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    port
}

async fn composition(State(arena): State<Arena>) -> Json<Value> {
    let opacities = arena.opacities.lock().unwrap().clone();
    let connected = *arena.connected.lock().unwrap();
    let clips: Vec<Value> = CLIPS
        .iter()
        .enumerate()
        .map(|(n, tag)| {
            json!({
                "id": CLIP + n,
                "name": { "value": tag },
                "connected": { "value": if connected[n] { "Connected" } else { "Disconnected" } },
                "video": {
                    "opacity": { "id": OPACITY + n, "value": opacities[n] },
                    "sourceparams": { "text": { "valuetype": "ParamText", "id": TEXT + n } },
                },
            })
        })
        .collect();
    Json(json!({ "layers": [{ "clips": clips }] }))
}

/// `#main-b` → the lane "main" and "b".
fn lane_of(n: usize) -> (String, String) {
    let tag = CLIPS[n].trim_start_matches('#');
    match tag.rsplit_once('-') {
        Some((lane, side @ ("a" | "b"))) => (lane.to_string(), side.to_string()),
        _ => (tag.to_string(), "clip".to_string()),
    }
}

async fn read_opacity(State(arena): State<Arena>, Path(id): Path<usize>) -> Json<Value> {
    let value = arena.opacities.lock().unwrap()[id - OPACITY].clone();
    Json(json!({ "id": id, "valuetype": "ParamRange", "value": value }))
}

async fn write_parameter(
    State(arena): State<Arena>,
    Path(id): Path<usize>,
    Json(body): Json<Value>,
) -> StatusCode {
    let value = &body["value"];
    let (lane, what) = if id >= OPACITY {
        arena.opacities.lock().unwrap()[id - OPACITY] = value.clone();
        let (lane, side) = lane_of(id - OPACITY);
        (lane, format!("opacity of {side}: {value}"))
    } else {
        let (lane, side) = lane_of(id - TEXT);
        (lane, format!("{side} := {value}"))
    };
    let _ = arena.seen.send(Seen::Wall { lane, what });
    StatusCode::NO_CONTENT
}

async fn connect_clip(
    State(arena): State<Arena>,
    Path(id): Path<usize>,
    body: String,
) -> StatusCode {
    let (lane, side) = lane_of(id - CLIP);
    let mut connected = arena.connected.lock().unwrap();
    for (n, is) in connected.iter_mut().enumerate() {
        if lane_of(n).0 == lane {
            *is = n == id - CLIP;
        }
    }
    drop(connected);
    let body = if body.is_empty() || body == "null" {
        String::new()
    } else {
        format!(" {body}")
    };
    let what = format!("start {side}{body}");
    let _ = arena.seen.send(Seen::Wall { lane, what });
    StatusCode::NO_CONTENT
}

async fn unknown(State(arena): State<Arena>, method: Method, uri: Uri) -> Response {
    let _ = arena.seen.send(Seen::Wall {
        lane: "unknown request".to_string(),
        what: format!("{method} {uri}"),
    });
    StatusCode::NOT_FOUND.into_response()
}
