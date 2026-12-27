//! The countdown to the start and the timer of the sermon.

use serde_json::{json, Value};

use super::recorder::Recorder;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timers() {
    let mut on = Recorder::start("timers").await;
    let send = "/timers/command";
    for (title, command) in [
        (
            "the countdown gets its target",
            json!({ "command": "set_countdown_target", "target": "2099-12-31T10:00:00Z" }),
        ),
        (
            "the target moves by five minutes",
            json!({ "command": "adjust_countdown_target", "offset_minutes": 5 }),
        ),
        (
            "the countdown runs",
            json!({ "command": "start_countdown" }),
        ),
        (
            "the countdown stops",
            json!({ "command": "pause_countdown" }),
        ),
        (
            "the countdown is reset",
            json!({ "command": "reset_countdown" }),
        ),
        (
            "the sermon gets a limit",
            json!({ "command": "set_preach_limit", "seconds": 1800 }),
        ),
        ("the sermon starts", json!({ "command": "start_preach" })),
        ("the sermon stops", json!({ "command": "pause_preach" })),
        (
            "the sermon timer is reset",
            json!({ "command": "reset_preach" }),
        ),
        (
            "the limit is removed",
            json!({ "command": "clear_preach_limit" }),
        ),
        ("a command nobody knows", json!({ "command": "explode" })),
    ] {
        on.post(title, send, command).await;
    }
    for (title, command, payload) in [
        (
            "a button gives the countdown a target",
            "timer.set_countdown_target",
            json!({ "target": "2099-12-30T10:00:00Z" }),
        ),
        (
            "a button starts the countdown",
            "timer.start_countdown",
            Value::Null,
        ),
        (
            "a button stops the countdown",
            "timer.pause_countdown",
            Value::Null,
        ),
        (
            "a button resets the countdown",
            "timer.reset_countdown",
            Value::Null,
        ),
        (
            "a button starts the sermon",
            "timer.start_preach",
            Value::Null,
        ),
        (
            "a button gives the sermon a limit",
            "timer.set_preach_limit",
            json!({ "seconds": 600 }),
        ),
        (
            "a button removes the limit",
            "timer.clear_preach_limit",
            Value::Null,
        ),
        (
            "a button stops the sermon",
            "timer.pause_preach",
            Value::Null,
        ),
        (
            "a button resets the sermon",
            "timer.reset_preach",
            Value::Null,
        ),
    ] {
        on.press(title, command, payload).await;
    }
    on.finish();
}
