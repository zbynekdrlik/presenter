//! What the settings page reads and writes: the walls, the televisions, the
//! notes, AbleSet, the cameras, the buttons, the AI and the other site.

use serde_json::json;

use super::*;

const NOBODY: &str = "00000000-0000-4000-8000-000000000000";

/// Read, add, change and remove a device; the ones added here are switched off.
async fn devices(on: &mut Answers, path: &str, device: Value, wrong: &[Value]) {
    let this = added(on, path, &device, wrong).await;
    let nobody = format!("{path}/{NOBODY}");
    on.put(&this, device.clone()).await;
    on.put(&this, json!({})).await;
    on.put(&nobody, device.clone()).await;
    on.put(&format!("{path}/wrong"), device).await;
    removed(on, path, &this).await;
}

/// The address of the one that was added.
async fn added(on: &mut Answers, path: &str, device: &Value, wrong: &[Value]) -> String {
    on.get(path).await;
    let made = on.post(path, device.clone()).await;
    for wrong in wrong {
        on.post(path, wrong.clone()).await;
    }
    format!("{path}/{}", made["id"].as_str().unwrap())
}

async fn removed(on: &mut Answers, path: &str, this: &str) {
    on.get(path).await;
    on.delete(this).await;
    on.delete(this).await;
    on.get(path).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn devices_in_the_settings() {
    let mut on = Answers::start("settings_devices").await;
    let off = |host: &str| json!({ "label": "Side", "host": host, "isEnabled": false });
    let mut nameless = off("side.example");
    nameless["label"] = json!(" ");
    let mut portless = off("side.example");
    portless["port"] = json!(0);
    let wrong = [off(" "), nameless, portless, json!({ "label": "Side" })];
    let walls = "/integrations/resolume/hosts";
    devices(&mut on, walls, off("side.example"), &wrong).await;
    let made = on.post(walls, off("127.0.0.1")).await;
    let wall = format!("{walls}/{}", made["id"].as_str().unwrap());
    on.get("/integrations/resolume/status").await;
    for asked in ["test", "refresh-mapping"] {
        on.post(&format!("{walls}/{NOBODY}/{asked}"), Value::Null)
            .await;
    }
    on.post(&format!("{wall}/refresh-mapping"), Value::Null)
        .await;

    let screens = "/integrations/android-stage/displays";
    devices(&mut on, screens, off("tv.example"), &wrong).await;
    on.post(&format!("{screens}/{NOBODY}/launch-now"), Value::Null)
        .await;

    let cameras = "/integrations/video-sources";
    let wrong = [json!({ "ndiName": " " }), json!({})];
    let first = json!({ "ndiName": "HALL (Camera 1)" });
    let this = added(&mut on, cameras, &first, &wrong).await;
    removed(&mut on, cameras, &this).await;
    on.post(&format!("{cameras}/{NOBODY}/activate"), Value::Null)
        .await;
    on.post(&format!("{cameras}/deactivate"), Value::Null).await;
    on.post(cameras, json!({ "ndiName": "HALL (Camera 2)" }))
        .await;
    on.get(&format!("{cameras}/status")).await;

    // The reports of a television; no camera plays here.
    on.get("/ndi/time").await;
    let picture = json!({ "sourceId": NOBODY, "fps": 50, "clockRttMs": null });
    for report in [picture, json!({})] {
        on.post("/ndi/client-stats", report).await;
    }
    let connection = json!({ "presentedFps": 50, "maxPresentGapMs": 21, "framesDecoded": 250,
        "framesLive": true });
    for report in [connection, json!({})] {
        on.post(&format!("/ndi/sessions/{NOBODY}/client-stats"), report)
            .await;
    }
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn values_in_the_settings() {
    let mut on = Answers::start("settings_values").await;
    on.get("/integrations/osc/settings").await;
    let notes = json!({ "enabled": false, "listenPort": 39_052, "addressPattern": "/note",
        "velocityMode": "one_based" });
    let with = |settings: &Value, field: &str, value: Value| {
        let mut settings = settings.clone();
        settings[field] = value;
        settings
    };
    for settings in [
        notes.clone(),
        with(&notes, "listenPort", json!(0)),
        with(&notes, "addressPattern", json!(" ")),
        with(&notes, "velocityMode", json!("wrong")),
        json!({}),
    ] {
        on.put("/integrations/osc/settings", settings).await;
    }
    on.get("/integrations/osc/status").await;

    on.get("/integrations/ableset/settings").await;
    let ableset = json!({ "enabled": false, "host": "127.0.0.1", "oscPort": 39_051,
        "httpPort": 39_053, "libraryName": "Hymns", "songPrefixLength": 3 });
    for settings in [
        ableset.clone(),
        with(&ableset, "host", json!(" ")),
        with(&ableset, "httpPort", json!(0)),
        with(&ableset, "libraryName", json!("Nothing")),
        json!({}),
    ] {
        on.put("/integrations/ableset/settings", settings).await;
    }
    on.get("/integrations/ableset/status").await;
    for follow in [json!(false), json!(true), json!("wrong")] {
        on.post("/integrations/ableset/follow", json!({ "enabled": follow }))
            .await;
    }

    // The port of the buttons is the test's own until it is set here.
    for buttons in [
        json!({ "companionEnabled": false, "companionPort": 39_054 }),
        json!({ "companionEnabled": false, "companionPort": 0 }),
        json!({ "companionEnabled": false }),
        json!({}),
    ] {
        on.post("/settings/features", buttons).await;
    }
    on.get("/settings/features").await;
    on.get("/api/network-mode").await;
    on.get("/healthz").await;

    let row = |page: &str, count: i64| json!({ "page": page, "shell": "phone", "role": "clear-slide", "count": count });
    for rows in [
        json!([
            row("/ui/operator", 3),
            row("a page?", 1),
            row("/ui/operator", 0)
        ]),
        json!([{ "page": "/ui/operator" }]),
        json!({}),
    ] {
        on.post("/ui/usage", rows).await;
    }
    for days in ["", "?days=1", "?days=-5", "?days=wrong"] {
        on.get(&format!("/ui/usage{days}")).await;
    }
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai() {
    let mut on = Answers::start("ai").await;
    on.get("/ai/settings").await;
    let nobody_there = json!({ "apiUrl": "http://127.0.0.1:9/v1", "apiKey": "a key",
        "model": "a model", "systemPromptExtra": "Be brief." });
    on.put("/ai/settings", nobody_there).await;
    on.get("/ai/settings").await;
    on.put("/ai/settings", json!({ "apiKey": "" })).await;
    on.put("/ai/settings", json!({ "model": 7 })).await;
    on.get("/ai/settings").await;
    on.get("/ai/status").await;
    on.get("/ai/conversation?conversationId=a-conversation")
        .await;
    on.get("/ai/conversation?conversationId=x").await;
    on.get("/ai/conversation").await;
    on.post("/ai/clear", json!({ "conversationId": "a-conversation" }))
        .await;
    on.post("/ai/clear", json!({})).await;
    on.post("/ai/clear", Value::Null).await;
    for said in [" ", "Hello"] {
        let said = json!({ "message": said, "conversationId": "a-conversation" });
        on.post("/ai/chat", said).await;
    }
    on.post("/ai/chat", json!({ "message": "Hello" })).await;
    on.post("/ai/chat", json!({})).await;
    on.get("/ai/spend").await;
    on.get("/ai/spend?own=1").await;
    on.finish();
}

/// What the other site reads to have the same songs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync() {
    let mut on = Answers::start("sync").await;
    let grace = on.church.grace.id.clone();
    on.delete(&format!("/presentations/{grace}")).await;
    on.get("/sync/libraries/manifest").await;
    let songs = on.get("/sync/manifest").await;
    for song in songs.as_array().unwrap() {
        let id = song["syncId"]
            .as_str()
            .or(song["sync_id"].as_str())
            .unwrap();
        on.get(&format!("/sync/presentations/{id}")).await;
    }
    on.get(&format!("/sync/presentations/{NOBODY}")).await;
    on.get("/integrations/sync/status").await;
    on.finish();
}
