//! Companion: every command its module can send, except the timers.

use serde_json::{json, Value};

use super::recorder::Recorder;
use super::songs::slide_of;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn buttons() {
    let mut on = Recorder::start("buttons").await;
    let church = on.church.clone();
    on.press("a slide", "stage.set", slide_of(&church.grace, 0))
        .await;
    on.press("a layout", "stage.layout", json!({ "code": "timer" }))
        .await;
    on.press(
        "the broadcast on",
        "broadcast.set_live",
        json!({ "enabled": true }),
    )
    .await;
    on.press(
        "the broadcast off",
        "broadcast.set_live",
        json!({ "enabled": false }),
    )
    .await;
    on.press(
        "a verse",
        "bible.trigger",
        json!({ "translation": "eng-kjv", "book": "Nehemiah", "chapter": 4, "verseStart": 1 }),
    )
    .await;
    on.press("no verse", "bible.clear", Value::Null).await;

    on.post(
        "the page makes a preset",
        "/stream/api/presets",
        json!({ "name": "Christmas" }),
    )
    .await;
    for (title, command, payload) in [
        ("a scene", "stream_scene_set", json!({ "scene": "Lyrics" })),
        (
            "an overlay",
            "stream_overlay_on",
            json!({ "scene": "Verse" }),
        ),
        (
            "the overlay the other way",
            "stream_overlay_toggle",
            json!({ "scene": "verse" }),
        ),
        (
            "the overlay on again",
            "stream_overlay_toggle",
            json!({ "scene": "Verse" }),
        ),
        (
            "the overlay off",
            "stream_overlay_off",
            json!({ "scene": "Verse" }),
        ),
        ("no scene", "stream_scene_clear", json!({})),
        (
            "a scene nobody knows",
            "stream_scene_set",
            json!({ "scene": "Nothing" }),
        ),
        (
            "the name of the guest",
            "stream_nameplate_show",
            json!({ "name": "Ján Hosť" }),
        ),
        ("the name of the song", "stream_nameplate_song", json!({})),
        ("no name", "stream_nameplate_hide", json!({})),
        (
            "the first name of the list",
            "stream_nameplate_slot",
            json!({ "slot": 1 }),
        ),
        (
            "the first name once more",
            "stream_nameplate_slot",
            json!({ "slot": 1 }),
        ),
        (
            "a name the other way",
            "stream_nameplate_toggle",
            json!({ "id": church.guest_plate }),
        ),
        ("all graphics off", "stream_clear", json!({})),
        (
            "a preset",
            "stream_preset_switch",
            json!({ "preset": "Christmas" }),
        ),
        (
            "a preset nobody knows",
            "stream_preset_switch",
            json!({ "preset": "Nothing" }),
        ),
        ("a command nobody knows", "explode", Value::Null),
    ] {
        on.press(title, command, payload).await;
    }
    on.finish();
}
