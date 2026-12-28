//! What the TVs show: their layout, the switch of the broadcast and the texts
//! other programs send.

use serde_json::{json, Value};

use super::recorder::Recorder;
use super::songs::{slide_of, slide_path};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stage() {
    let mut on = Recorder::start("stage").await;
    let church = on.church.clone();
    on.post("a slide is on", "/stage/state", slide_of(&church.night, 1))
        .await;
    for code in [
        "worship-pp",
        "fulltext",
        "timer",
        "preach",
        "bible",
        "api",
        "ndi-fullscreen",
        "worship-snv",
    ] {
        on.post(
            &format!("the layout {code}"),
            "/stage/layout",
            json!({ "code": code }),
        )
        .await;
    }
    on.post(
        "a layout nobody knows",
        "/stage/layout",
        json!({ "code": "nonsense" }),
    )
    .await;

    on.patch(
        "the broadcast is switched on",
        "/stage/broadcast-live",
        json!({ "enabled": true }),
    )
    .await;
    on.post(
        "a slide during the broadcast",
        "/stage/state",
        slide_of(&church.night, 0),
    )
    .await;
    on.patch(
        "the broadcast is switched off",
        "/stage/broadcast-live",
        json!({ "enabled": false }),
    )
    .await;
    on.post(
        "a slide without the broadcast",
        "/stage/state",
        slide_of(&church.night, 1),
    )
    .await;

    let text = json!({
        "currentText": "A line from outside", "nextText": "The next line",
        "currentTranslation": "Riadok zvonka", "nextTranslation": "Ďalší riadok",
        "currentGroup": "Verse 1", "nextGroup": "Chorus",
        "currentSong": "Their song", "nextSong": "Another song",
    });
    on.put(
        "another program sends a text, the TVs show ours",
        "/api/stage",
        text.clone(),
    )
    .await;
    on.post(
        "the layout for other programs",
        "/stage/layout",
        json!({ "code": "api" }),
    )
    .await;
    on.put(
        "another program sends a text",
        "/api/stage",
        json!({ "currentText": "Second", "currentSong": "Their song" }),
    )
    .await;
    on.post(
        "our slide while their text is on",
        "/stage/state",
        slide_of(&church.grace, 0),
    )
    .await;
    on.put("another program clears its text", "/api/stage", json!({}))
        .await;
    on.put(
        "only the translation of their text",
        "/stage/text-mode",
        json!({ "mode": "translation" }),
    )
    .await;
    on.put("a text in that mode", "/api/stage", text).await;
    on.put(
        "both languages again",
        "/stage/text-mode",
        json!({ "mode": "both" }),
    )
    .await;
    on.post("the screens are cleared", "/stage/clear", Value::Null)
        .await;
    on.finish();
}

/// What is still on when the server starts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart() {
    let mut on = Recorder::start("restart").await;
    let church = on.church.clone();
    on.post(
        "a slide is on",
        "/stage/state",
        json!({ "presentationId": church.grace.id, "currentSlideId": church.grace.slides[1] }),
    )
    .await;
    let slide = json!({ "mainText": "One language", "mainReference": "Neh 4:2" });
    on.post("a verse is on", "/bible/trigger-slide", slide)
        .await;
    on.post(
        "a layout is chosen",
        "/stage/layout",
        json!({ "code": "fulltext" }),
    )
    .await;
    on.put(
        "a scene is on",
        "/stream/api/outputs/stream/active-scene",
        json!({ "sceneId": church.lyrics_scene }),
    )
    .await;
    on.post(
        "the sermon timer runs",
        "/timers/command",
        json!({ "command": "start_preach" }),
    )
    .await;
    on.restart().await;
    on.patch(
        "the text of the slide is corrected after the restart",
        &slide_path(&church.grace, 1),
        json!({ "main": "How sweet\nthe sound!", "translation": "Aký sladký zvuk", "stage": "",
            "group": "Verse 1" }),
    )
    .await;
    on.post(
        "the next slide after the restart",
        "/stage/state",
        slide_of(&church.grace, 2),
    )
    .await;
    on.post(
        "the verse is cleared after the restart",
        "/bible/clear",
        Value::Null,
    )
    .await;
    on.finish();
}
