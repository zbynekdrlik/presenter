//! The graphics over the video: outputs, scenes, elements, presets, the names of
//! guests, pictures, fonts and the films of a folder.

use serde_json::json;

use super::*;

const OUTPUT: &str = "/stream/api/outputs/stream";
const FRAME: [(&str, f64); 4] = [
    ("xPct", 0.0),
    ("yPct", 80.0),
    ("wPct", 100.0),
    ("hPct", 20.0),
];

fn colour(value: &str) -> Value {
    let frame: serde_json::Map<String, Value> = FRAME
        .map(|(side, at)| (side.to_string(), json!(at)))
        .into_iter()
        .collect();
    json!({ "kind": "color", "color": value, "opacity": 0.5, "frame": frame })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_outputs() {
    let mut on = Answers::start("stream_outputs").await;
    on.get("/stream/api/outputs").await;
    for output in [
        json!({ "slug": "hall", "name": "Hall" }),
        json!({ "slug": "hall", "name": "Hall again" }),
        json!({ "slug": "api", "name": "A kept word" }),
        json!({ "slug": "Wrong slug", "name": "Hall" }),
        json!({ "slug": "nameless", "name": " " }),
        json!({ "slug": "hall" }),
    ] {
        on.post("/stream/api/outputs", output).await;
    }
    for change in [
        json!({ "name": "The hall" }),
        json!({ "defaultTransitionMs": 300 }),
        json!({ "baseTransitionMs": 0, "overlayTransitionMs": 700 }),
        json!({ "baseTransitionMs": null }),
        json!({ "defaultTransitionMs": 99_999_999 }),
        json!({}),
    ] {
        on.patch("/stream/api/outputs/hall", change).await;
    }
    on.patch("/stream/api/outputs/nothing", json!({ "name": "x" }))
        .await;
    on.get("/stream/api/outputs/hall/def").await;
    on.get(&format!("{OUTPUT}/def")).await;
    on.get(&format!("{OUTPUT}/def?preset=99999")).await;
    on.get("/stream/api/outputs/nothing/def").await;
    on.delete("/stream/api/outputs/hall").await;
    on.delete("/stream/api/outputs/hall").await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_scenes() {
    let mut on = Answers::start("stream_scenes").await;
    let (lyrics, welcome, verse) = (
        on.church.lyrics_scene,
        on.church.welcome_scene,
        on.church.verse_overlay,
    );
    let scenes = format!("{OUTPUT}/scenes");
    let made = on
        .post(&scenes, json!({ "name": "Offering", "kind": "base" }))
        .await;
    let offering = made["id"].as_i64().unwrap();
    for wrong in [
        json!({ "name": "Offering", "kind": "wrong" }),
        json!({ "name": " ", "kind": "base" }),
        json!({ "name": "Offering", "kind": "base", "presetId": 99_999 }),
        json!({ "kind": "base" }),
    ] {
        on.post(&scenes, wrong).await;
    }
    let scene = format!("/stream/api/scenes/{offering}");
    for change in [
        json!({ "name": "The offering" }),
        json!({ "transitionMs": 250 }),
        json!({ "transitionMs": null }),
        json!({}),
    ] {
        on.patch(&scene, change).await;
    }
    on.patch("/stream/api/scenes/99999", json!({ "name": "x" }))
        .await;
    let order = format!("{scenes}/order");
    on.put(&order, json!({ "ids": [offering, lyrics, welcome] }))
        .await;
    on.put(&order, json!({ "ids": [offering] })).await;
    on.put(&order, json!({ "ids": "wrong" })).await;

    let elements = format!("{scene}/elements");
    let first = on.post(&elements, colour("#102030")).await["id"]
        .as_i64()
        .unwrap();
    let second = on.post(&elements, colour("#405060")).await["id"]
        .as_i64()
        .unwrap();
    on.post(&elements, colour("not a colour")).await;
    on.post(&elements, json!({ "kind": "wrong" })).await;
    on.post("/stream/api/scenes/99999/elements", colour("#102030"))
        .await;
    on.patch(&format!("/stream/api/elements/{first}"), colour("#ffffff"))
        .await;
    on.patch("/stream/api/elements/99999", colour("#ffffff"))
        .await;
    on.put(
        &format!("{elements}/order"),
        json!({ "ids": [second, first] }),
    )
    .await;
    on.put(&format!("{elements}/order"), json!({ "ids": [second] }))
        .await;
    on.delete(&format!("/stream/api/elements/{second}")).await;
    on.delete(&format!("/stream/api/elements/{second}")).await;

    let active = format!("{OUTPUT}/active-scene");
    for id in [json!(offering), json!(verse), json!(99_999), Value::Null] {
        on.put(&active, json!({ "sceneId": id })).await;
    }
    for (scene, shown) in [
        (verse, json!(true)),
        (lyrics, json!(true)),
        (verse, json!("wrong")),
    ] {
        on.put(
            &format!("{OUTPUT}/overlays/{scene}"),
            json!({ "active": shown }),
        )
        .await;
    }
    on.get(&format!("{OUTPUT}/def")).await;
    on.post(&format!("{OUTPUT}/clear"), Value::Null).await;
    on.post("/stream/api/outputs/nothing/clear", Value::Null)
        .await;
    on.delete(&scene).await;
    on.delete(&scene).await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_presets() {
    let mut on = Answers::start("stream_presets").await;
    let presets = "/stream/api/presets";
    let known = on.get(presets).await;
    let first = known[0]["id"].as_i64().unwrap();
    let made = on
        .post(presets, json!({ "name": "Youth", "fromPresetId": first }))
        .await;
    let youth = made["id"].as_i64().unwrap();
    for wrong in [
        json!({ "name": "Youth" }),
        json!({ "name": " " }),
        json!({ "name": "Kids", "fromPresetId": 99_999 }),
        json!({}),
    ] {
        on.post(presets, wrong).await;
    }
    let preset = format!("{presets}/{youth}");
    on.patch(&preset, json!({ "name": "Young people" })).await;
    on.patch(&format!("{presets}/99999"), json!({ "name": "x" }))
        .await;
    let scene = format!("{preset}/scenes/{}", on.church.lyrics_scene);
    let forked = on.post(&format!("{scene}/fork"), Value::Null).await;
    on.post(&format!("{scene}/fork"), Value::Null).await;
    let own = format!(
        "{preset}/scenes/{}",
        forked["id"].as_i64().unwrap_or(99_999)
    );
    on.post(&format!("{own}/reshare"), Value::Null).await;
    on.post(&format!("{own}/reshare"), Value::Null).await;
    on.delete(&scene).await;
    on.delete(&scene).await;
    on.post(&format!("{preset}/switch"), Value::Null).await;
    on.post(&format!("{presets}/99999/switch"), Value::Null)
        .await;
    on.get(&format!("{OUTPUT}/def?preset={first}")).await;
    on.delete(&preset).await;
    on.post(&format!("{presets}/{first}/switch"), Value::Null)
        .await;
    on.delete(&preset).await;
    on.delete(&preset).await;
    on.get(presets).await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_nameplates() {
    let mut on = Answers::start("stream_nameplates").await;
    let (plates, guest) = (format!("{OUTPUT}/nameplates"), on.church.guest_plate);
    let grace = &on.church.grace;
    let song = json!({ "presentationId": grace.id, "currentSlideId": grace.slides[0] });
    on.post("/stage/state", song).await;
    on.get(&plates).await;
    let made = on
        .post(&plates, json!({ "primaryText": "Anna Nová" }))
        .await;
    let anna = made["id"].as_i64().unwrap();
    on.post(&plates, json!({ "primaryText": " " })).await;
    on.post(&plates, json!({})).await;
    on.post(
        "/stream/api/outputs/nothing/nameplates",
        json!({ "primaryText": "x" }),
    )
    .await;
    let plate = format!("/stream/api/nameplates/{anna}");
    on.patch(
        &plate,
        json!({ "primaryText": "Anna", "secondaryText": "choir" }),
    )
    .await;
    on.patch(
        "/stream/api/nameplates/99999",
        json!({ "primaryText": "x" }),
    )
    .await;
    on.put(&format!("{plates}/order"), json!({ "ids": [anna, guest] }))
        .await;
    on.put(&format!("{plates}/order"), json!({ "ids": [anna] }))
        .await;
    let active = format!("{plates}/active");
    on.get(&active).await;
    on.get(&format!("{plates}/sample")).await;
    for shown in [
        json!({ "source": "person", "id": anna }),
        json!({ "source": "person" }),
        json!({ "source": "person", "id": 99_999 }),
        json!({ "source": "song" }),
        json!({ "source": "wrong" }),
        json!({ "source": null }),
        json!({}),
    ] {
        on.put(&active, shown).await;
    }
    on.get(&format!("{plates}/sample")).await;
    on.delete(&plate).await;
    on.delete(&plate).await;
    on.get(&plates).await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stream_files() {
    let mut on = Answers::start("stream_files").await;
    on.get("/stream/api/assets").await;
    on.upload("/stream/assets", "file", b"no picture").await;
    on.upload("/stream/assets", "wrong", b"no picture").await;
    on.delete("/stream/assets/99999").await;
    on.get("/stream/api/fonts").await;
    on.upload("/stream/fonts", "file", b"no font").await;
    on.upload("/stream/fonts", "wrong", b"no font").await;
    on.delete("/stream/fonts/99999").await;

    let folder = "https://drive.google.com/drive/folders/1AbCdEfGhIjKlMnOpQrStUvWx";
    on.get(&format!("/stream/api/playback?url={folder}")).await;
    on.get("/stream/api/playback?url=https://example.org/films")
        .await;
    on.get("/stream/api/playback").await;
    let refresh = "/stream/api/playback/refresh";
    on.post(refresh, json!({ "url": "https://example.org/films" }))
        .await;
    on.post(refresh, json!({ "url": "" })).await;
    on.post(refresh, Value::Null).await;
    uploads(&mut on).await;
    on.finish();
}

/// #1202: a song in two pieces, one that is none, and one that is stopped.
async fn uploads(on: &mut Answers) {
    let song = |size: usize| json!({ "name": "Pieseň.mp3", "part": "songs", "size": size });
    let mut address = |name: &str| {
        let id = uuid::Uuid::new_v4().to_string();
        on.names.add(&id, name);
        format!("/stream/api/playback/uploads/{id}")
    };
    let (one, other) = (address("an upload"), address("another upload"));
    let bytes = b"ID3\x04 a song";
    on.put(&one, song(bytes.len())).await;
    on.upload(&format!("{one}/0"), "file", &bytes[..6]).await;
    let whole = on.upload(&format!("{one}/6"), "file", &bytes[6..]).await;
    let uploaded = "/stream/api/playback/uploaded";
    let id = whole["fileId"].as_str().unwrap();
    on.get(&format!("{uploaded}?ids={id}.0123456789abcdef"))
        .await;
    on.get(uploaded).await;

    let first = format!("{other}/0");
    on.put(&other, song(0)).await;
    on.put(&other, song(bytes.len())).await;
    on.upload(&first, "file", b"no song").await;
    on.put(&other, song(bytes.len())).await;
    on.delete(&other).await;
    on.upload(&first, "file", bytes).await;
}
