//! What a button box sees on a real connection when buttons are pressed.

use super::catalog_tests::{next_frame, with_companion};
use super::*;
use crate::live::LiveEvent;
use futures_util::SinkExt;
use presenter_core::{ActiveNameplate, NameplateSource};
use presenter_graphics::COMPANIONS_OUTPUT;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message as WsMessage;

/// The timers go on while buttons are pressed, and a session that is slower
/// than the presses skips some values. It never goes back to an older one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn presses_in_quick_succession_never_bring_an_old_value_back() {
    let state = with_companion(true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = build_router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let ticks = tokio::spawn(async move {
        loop {
            state.program().tick();
            tokio::task::yield_now().await;
        }
    });
    let url = format!("ws://{address}/companion/ws");
    let mut buttons = tokio_tungstenite::connect_async(url).await.unwrap().0;

    let mut messages = vec![json!({ "type": "hello", "client": "session-test" })];
    for minute in 1..=30 {
        let payload = json!({ "seconds": minute * 60 });
        messages.push(
            json!({ "type": "command", "command": "timer.set_preach_limit",
            "payload": payload }),
        );
    }
    for message in messages {
        let message = WsMessage::Text(message.to_string().into());
        buttons.feed(message).await.unwrap();
    }
    buttons.flush().await.unwrap();

    let mut shown: Vec<u32> = Vec::new();
    while shown.last() != Some(&1800) {
        let frame = next_frame(&mut buttons).await;
        let limit = value_in(&frame, "timer_preach_limit_seconds");
        shown.extend(limit.and_then(|limit| limit.parse::<u32>().ok()));
    }
    ticks.abort();
    assert!(shown.is_sorted(), "{shown:?}");
}

/// A session that fell too far behind reads everything again. What it was told
/// before that is older than what it read, so it is not shown any more.
#[tokio::test]
async fn a_session_that_fell_behind_never_goes_back_to_what_it_missed() {
    let state = with_companion(true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = build_router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("ws://{address}/companion/ws");
    let mut buttons = tokio_tungstenite::connect_async(url).await.unwrap().0;
    let hello = json!({ "type": "hello", "client": "session-test" }).to_string();
    buttons.send(WsMessage::Text(hello.into())).await.unwrap();
    // The catalog is the last message of a full reading.
    while next_frame(&mut buttons).await["type"] != "catalog" {}

    // Without a pause, so the session cannot read any of it: far more than it
    // can fall behind. Nothing is on air, so all of it is old.
    for seq in 1..=1000 {
        state.live_hub().publish(LiveEvent::StreamNameplate {
            output: COMPANIONS_OUTPUT.to_string(),
            active: Some(ActiveNameplate {
                source: NameplateSource::Person,
                nameplate_id: Some(1),
                primary: "Long gone".to_string(),
                secondary: String::new(),
                seq,
            }),
        });
    }
    while next_frame(&mut buttons).await["type"] != "catalog" {}
    state.program().set_live(true);

    let mut on_air = Vec::new();
    loop {
        let frame = next_frame(&mut buttons).await;
        on_air.extend(value_in(&frame, "nameplate_active_name"));
        if value_in(&frame, "broadcast_live").as_deref() == Some("true") {
            break;
        }
    }
    assert_eq!(on_air, [""], "only the change after the reading is told");
}

fn value_in(frame: &Value, name: &str) -> Option<String> {
    let mut values = frame["values"].as_array()?.iter();
    let named = values.find(|value| value["name"] == name)?;
    Some(named["value"].as_str()?.to_string())
}
