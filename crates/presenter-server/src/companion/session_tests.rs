//! What a button box sees on a real connection when buttons are pressed.

use super::catalog_tests::{isolated_state, next_frame};
use super::*;
use futures_util::SinkExt;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message as WsMessage;

/// Every press also comes back as a live message. The one of the press before
/// must not put the old value back on the buttons after the next press.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn presses_in_quick_succession_never_bring_an_old_value_back() {
    let (state, _dir) = isolated_state(true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = build_router(state);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("ws://{address}/companion/ws");
    let mut buttons = tokio_tungstenite::connect_async(url).await.unwrap().0;

    let mut messages = vec![json!({ "type": "hello", "client": "session-test" })];
    let limits: Vec<String> = (1..=30).map(|minute| (minute * 60).to_string()).collect();
    for limit in &limits {
        let payload = json!({ "seconds": limit.parse::<u32>().unwrap() });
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

    let mut shown: Vec<String> = Vec::new();
    while shown.last() != limits.last() {
        let frame = next_frame(&mut buttons).await;
        shown.extend(limit_in(&frame).filter(|limit| !limit.is_empty()));
    }
    assert_eq!(shown, limits);
}

fn limit_in(frame: &Value) -> Option<String> {
    let values = frame["values"].as_array()?.iter();
    let mut named = values.filter(|value| value["name"] == "timer_preach_limit_seconds");
    Some(named.next()?["value"].as_str()?.to_string())
}
