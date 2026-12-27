//! The graphics over the video: scenes, the name of a guest, presets, and
//! edits while they are on.

use serde_json::{json, Value};

use super::recorder::Recorder;
use super::songs::slide_of;

const OUTPUT: &str = "/stream/api/outputs/stream";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream() {
    let mut on = Recorder::start("stream").await;
    let church = on.church.clone();
    let scene = format!("{OUTPUT}/active-scene");
    let overlay = format!("{OUTPUT}/overlays/{}", church.verse_overlay);
    on.put(
        "the scene with the song text",
        &scene,
        json!({ "sceneId": church.lyrics_scene }),
    )
    .await;
    on.put(
        "the welcome scene",
        &scene,
        json!({ "sceneId": church.welcome_scene }),
    )
    .await;
    on.put(
        "an overlay as the scene is refused",
        &scene,
        json!({ "sceneId": church.verse_overlay }),
    )
    .await;
    on.put("the verse over it", &overlay, json!({ "active": true }))
        .await;
    on.put(
        "the verse over it once more",
        &overlay,
        json!({ "active": true }),
    )
    .await;
    on.put("no verse", &overlay, json!({ "active": false }))
        .await;
    on.put("no scene", &scene, json!({ "sceneId": null })).await;
    on.put(
        "the song text again",
        &scene,
        json!({ "sceneId": church.lyrics_scene }),
    )
    .await;
    on.put("with the verse", &overlay, json!({ "active": true }))
        .await;
    on.post("everything is off", &format!("{OUTPUT}/clear"), Value::Null)
        .await;

    on.put(
        "the song text once more",
        &scene,
        json!({ "sceneId": church.lyrics_scene }),
    )
    .await;
    on.patch(
        "the scene that is on gets another name",
        &format!("/stream/api/scenes/{}", church.lyrics_scene),
        json!({ "name": "Song text" }),
    )
    .await;
    on.post(
        "a colour is added to the scene that is on",
        &format!("/stream/api/scenes/{}/elements", church.lyrics_scene),
        json!({ "kind": "color", "color": "#102030", "opacity": 0.5,
                "frame": { "xPct": 0.0, "yPct": 80.0, "wPct": 100.0, "hPct": 20.0 } }),
    )
    .await;
    on.delete(
        "the scene that is on is deleted",
        &format!("/stream/api/scenes/{}", church.lyrics_scene),
    )
    .await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nameplates() {
    let mut on = Recorder::start("nameplates").await;
    let church = on.church.clone();
    let active = format!("{OUTPUT}/nameplates/active");
    let plate = format!("/stream/api/nameplates/{}", church.guest_plate);
    let person = json!({ "source": "person", "id": church.guest_plate });
    on.put("the name of the guest", &active, person.clone())
        .await;
    on.patch(
        "the name that is on is corrected",
        &plate,
        json!({ "primaryText": "Ján Hostiteľ", "secondaryText": "guest" }),
    )
    .await;
    on.post(
        "a slide while the name is on",
        "/stage/state",
        slide_of(&church.grace, 0),
    )
    .await;
    on.put("the name of the song", &active, json!({ "source": "song" }))
        .await;
    on.post(
        "another song while its name is on",
        "/stage/state",
        slide_of(&church.night, 0),
    )
    .await;
    on.put("no name", &active, json!({ "source": null })).await;
    on.put("the guest again", &active, person).await;
    on.delete("the name that is on is deleted", &plate).await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_presets() {
    let mut on = Recorder::start("stream_presets").await;
    let church = on.church.clone();
    let scene = format!("{OUTPUT}/active-scene");
    on.put(
        "the song text is on",
        &scene,
        json!({ "sceneId": church.lyrics_scene }),
    )
    .await;
    let preset = on
        .post(
            "a preset is made",
            "/stream/api/presets",
            json!({ "name": "Christmas" }),
        )
        .await;
    let preset = format!("/stream/api/presets/{}", preset["id"]);
    on.post(
        "the preset is switched on",
        &format!("{preset}/switch"),
        Value::Null,
    )
    .await;
    on.put(
        "a scene in the preset",
        &scene,
        json!({ "sceneId": church.welcome_scene }),
    )
    .await;
    on.patch(
        "the preset gets another name",
        &preset,
        json!({ "name": "Advent" }),
    )
    .await;
    on.delete("the preset that is on cannot be deleted", &preset)
        .await;
    on.finish();
}
