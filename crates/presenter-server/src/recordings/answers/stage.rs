//! What is on the stage, how its displays show it, and the timers.

use serde_json::json;

use super::*;

const NOBODY: &str = "00000000-0000-4000-8000-000000000000";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stage() {
    let mut on = Answers::start("stage").await;
    let (grace, sunday) = (on.church.grace.clone(), on.church.sunday.clone());
    let [first, second, third] = [0, 1, 2].map(|slide| grace.slides[slide].clone());
    for path in [
        "/stage-displays",
        "/stage/layout",
        "/stage/connections",
        "/stage/snapshot",
        "/stage/broadcast-live",
        "/stage/text-mode",
    ] {
        on.get(path).await;
    }

    let slide = |current: &str| json!({ "presentationId": grace.id, "currentSlideId": current });
    let with = |field: &str, value: Value| {
        let mut asked = slide(&first);
        asked[field] = value;
        asked
    };
    for asked in [
        slide(&first),
        with("nextSlideId", json!(third)),
        with("nextSlideId", json!(NOBODY)),
        with("nextSlideId", json!("wrong")),
        with("nextSlideId", Value::Null),
        with("playlistId", json!(NOBODY)),
        with("playlistId", json!("wrong")),
        with("entryIndex", json!(-1)),
        slide(NOBODY),
        slide("wrong"),
        json!({ "presentationId": NOBODY, "currentSlideId": first }),
        json!({ "presentationId": grace.id }),
        json!({ "presentationId": grace.id, "currentSlideId": second, "playlistId": sunday,
            "entryIndex": 0 }),
    ] {
        on.post("/stage/state", asked).await;
    }
    on.get("/stage/snapshot").await;
    for layout in ["camera-crew", "worship-pp", "api", "nothing", ""] {
        on.get(&format!("/stage/snapshot?layout={layout}")).await;
    }

    for code in ["timer", " preach ", "nothing", " ", "api-ambient"] {
        on.post("/stage/layout", json!({ "code": code })).await;
    }
    on.post("/stage/layout", json!({})).await;
    on.get("/stage/layout").await;
    let texts = json!({ "currentText": "Hallelujah", "currentTranslation": "Haleluja",
        "nextText": "Amen", "currentGroup": "Verse 1", "currentSong": "Song of another program" });
    for texts in [texts, json!({}), json!({ "currentText": 7 })] {
        on.put("/api/stage", texts).await;
        on.get("/stage/snapshot").await;
    }
    for mode in ["translation", "wrong", "both"] {
        on.put("/stage/text-mode", json!({ "mode": mode })).await;
    }
    on.get("/stage/text-mode").await;
    for live in [json!(true), json!("wrong"), json!(false)] {
        on.patch("/stage/broadcast-live", json!({ "enabled": live }))
            .await;
        on.get("/stage/broadcast-live").await;
    }
    on.post("/stage/layout", json!({ "code": "worship-snv" }))
        .await;
    on.post("/stage/clear", json!({})).await;
    on.post("/stage/clear", Value::Null).await;
    on.get("/stage/snapshot").await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timers() {
    let mut on = Answers::start("timers").await;
    on.get("/timers/overview").await;
    let target = "2099-12-27T09:00:00Z";
    for command in [
        json!({ "command": "set_countdown_target", "target": target }),
        json!({ "command": "adjust_countdown_target", "offset_minutes": -5 }),
        json!({ "command": "pause_countdown" }),
        json!({ "command": "start_countdown" }),
        json!({ "command": "reset_countdown" }),
        json!({ "command": "set_countdown_target_local", "hours": 9, "minutes": 30 }),
        json!({ "command": "set_countdown_target_local", "hours": 25, "minutes": 0 }),
        json!({ "command": "set_countdown_target", "target": "2020-01-01T09:00:00Z" }),
        json!({ "command": "set_preach_limit", "seconds": 1800 }),
        json!({ "command": "start_preach" }),
        json!({ "command": "pause_preach" }),
        json!({ "command": "reset_preach" }),
        json!({ "command": "clear_preach_limit" }),
        json!({ "command": "set_preach_limit" }),
        json!({ "command": "wrong" }),
        json!({}),
        Value::Null,
    ] {
        on.post("/timers/command", command).await;
    }
    on.get("/timers/overview").await;
    on.finish();
}
