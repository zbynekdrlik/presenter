//! The songs: libraries, the songs in them with their slides, and playlists.

use serde_json::json;

use super::*;

const NOBODY: &str = "00000000-0000-4000-8000-000000000000";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn libraries() {
    let mut on = Answers::start("libraries").await;
    let (all, nobody) = ("/libraries", format!("/libraries/{NOBODY}"));
    let hymns = format!("{all}/{}", on.church.hymns);
    for path in [
        "/libraries/summary",
        "/libraries/summary?q=joy",
        "/libraries/summary?q=nothing",
        "/libraries/favorites",
        "/libraries/trash",
        "/libraries",
        "/group-colors",
        "/search?q=night",
        "/search?query=grace&limit=1",
        "/search?q=%20",
        "/search",
        "/search?q=night&limit=wrong",
    ] {
        on.get(path).await;
    }
    let made = on.post(all, json!({ "name": " Youth " })).await;
    let youth = format!("{all}/{}", made["id"].as_str().unwrap());
    on.post(all, json!({ "name": " " })).await;
    on.post(all, json!({ "name": "Youth" })).await;
    on.post(all, json!({})).await;
    on.patch(&youth, json!({ "name": "Teens" })).await;
    on.patch(&youth, json!({ "name": "" })).await;
    on.patch(&nobody, json!({ "name": "Nobody" })).await;
    for favorite in [true, false, true] {
        let path = format!("{youth}/favorite");
        on.post(&path, json!({ "favorite": favorite })).await;
    }
    on.post(&format!("{nobody}/favorite"), json!({ "favorite": true }))
        .await;
    on.get("/libraries/favorites").await;
    on.delete(&youth).await;
    on.delete(&nobody).await;
    on.delete("/libraries/wrong").await;
    on.get("/libraries/trash").await;
    // A song of a library in the trash comes back only after it.
    on.delete(&hymns).await;
    let grace = format!("/presentations/{}/restore", on.church.grace.id);
    on.post(&grace, Value::Null).await;
    on.post(&format!("{hymns}/restore"), Value::Null).await;
    on.post(&format!("{youth}/restore"), Value::Null).await;
    on.post(&format!("{nobody}/restore"), Value::Null).await;
    on.get("/libraries/summary").await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn songs() {
    let mut on = Answers::start("songs").await;
    let (hymns, grace) = (on.church.hymns.clone(), on.church.grace.clone());
    let new_song = format!("/libraries/{hymns}/presentations");
    let song = json!({ "name": " 003 New Song ", "slides": [
        { "main": "One\nline", "translation": "Jeden", "stage": "one", "group": "Verse 1" },
        { "main": "Two", "group": "" },
    ] });
    let made = on.post(&new_song, song).await;
    on.post(&new_song, json!({ "name": "004 Empty" })).await;
    on.post(&new_song, json!({ "name": " " })).await;
    on.post(&new_song, json!({ "slides": [] })).await;
    let nowhere = format!("/libraries/{NOBODY}/presentations");
    on.post(&nowhere, json!({ "name": "Nowhere" })).await;
    let file = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fixtures/test-import.pro"
    ));
    let import = format!("{new_song}/import");
    on.upload(&import, "file", file).await;
    on.upload(&import, "file", b"not a song").await;
    on.upload(&import, "other", file).await;

    let song = format!(
        "/presentations/{}",
        made["presentation"]["id"].as_str().unwrap()
    );
    let nobody = format!("/presentations/{NOBODY}");
    for path in [song.as_str(), &nobody, "/presentations/wrong"] {
        on.get(path).await;
        on.patch(path, json!({ "name": "003 Renamed" })).await;
    }
    on.patch(&song, json!({ "name": " " })).await;
    let copy = format!("{song}/copy");
    let choir = on.get("/libraries/summary?q=joy").await[0]["id"].clone();
    for target in [choir, json!(hymns), json!(NOBODY), json!("wrong")] {
        on.post(&copy, json!({ "targetLibraryId": target })).await;
    }

    slides(&mut on, &grace.id, &grace.slides).await;

    on.delete(&song).await;
    on.delete(&nobody).await;
    on.delete("/presentations/wrong").await;
    on.get("/presentations/trash").await;
    on.post(&format!("{song}/restore"), Value::Null).await;
    on.post(&format!("{nobody}/restore"), Value::Null).await;
    on.post("/presentations/wrong/restore", Value::Null).await;
    on.finish();
}

async fn slides(on: &mut Answers, song: &str, slides: &[String]) {
    let all = format!("/presentations/{song}/slides");
    let texts =
        json!({ "main": "Amazing", "translation": "Úžasná", "stage": "", "group": "Verse 1" });
    for slide in [slides[0].as_str(), NOBODY, "wrong"] {
        on.patch(&format!("{all}/{slide}"), texts.clone()).await;
    }
    let first = format!("{all}/{}", slides[0]);
    let no_group = json!({ "main": "Amazing", "translation": "", "stage": "loud" });
    on.patch(&first, no_group).await;
    on.patch(&first, json!({ "main": "Only this" })).await;

    let layout = |slide: &str| format!("{all}/{slide}/stage-layout");
    for code in [json!("fulltext"), json!("no-such-layout"), Value::Null] {
        on.put(&layout(&slides[1]), json!({ "layoutCode": code }))
            .await;
    }
    on.put(&layout(&slides[2]), json!({ "layoutCode": "timer" }))
        .await;
    on.put(&layout(NOBODY), json!({ "layoutCode": "timer" }))
        .await;
    for song in [song, NOBODY, "wrong"] {
        on.get(&format!("/presentations/{song}/slide-stage-layouts"))
            .await;
    }

    on.post(&all, json!({ "position": 1 })).await;
    on.post(&all, json!({})).await;
    on.post(&format!("{first}/duplicate"), json!({})).await;
    on.post(&format!("{all}/{NOBODY}/duplicate"), json!({}))
        .await;
    for (copied, before) in [
        (slides[2].as_str(), json!(slides[0])),
        (slides[2].as_str(), Value::Null),
        (NOBODY, Value::Null),
        (slides[2].as_str(), json!(NOBODY)),
    ] {
        let paste = json!({ "slideIds": [copied], "anchorSlideId": before });
        on.post(&format!("{all}/paste"), paste).await;
    }
    // The form of a page from before #558: refused, not put at the end.
    let old = json!({ "slideIds": [slides[0]], "position": 1 });
    on.post(&format!("{all}/paste"), old).await;
    let now = on.delete(&first).await;
    on.delete(&first).await;
    let mut order: Vec<Value> = now
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["id"].clone())
        .collect();
    order.reverse();
    on.post(&format!("{all}/reorder"), json!({ "slideIds": order }))
        .await;
    on.post(
        &format!("{all}/reorder"),
        json!({ "slideIds": [slides[1]] }),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn playlists() {
    let mut on = Answers::start("playlists").await;
    let all = "/playlists";
    let sunday = format!("{all}/{}", on.church.sunday);
    let nobody = format!("{all}/{NOBODY}");
    for path in [all, &sunday, &nobody, "/playlists/wrong"] {
        on.get(path).await;
    }
    let made = on
        .post(all, json!({ "name": " Vigil ", "showInDashboard": true }))
        .await;
    on.post(all, json!({ "name": "Vigil" })).await;
    on.post(all, json!({ "name": " " })).await;
    let vigil = format!("{all}/{}", made["id"].as_str().unwrap());
    for change in [
        json!({ "showInDashboard": false }),
        json!({ "name": "Night" }),
        json!({ "name": "Sunday", "showInDashboard": true }),
        json!({ "name": " " }),
        json!({}),
    ] {
        on.patch(&vigil, change).await;
    }
    on.patch(&nobody, json!({ "name": "Nobody" })).await;

    let entries = format!("{vigil}/entries");
    let (grace, night) = (on.church.grace.id.clone(), on.church.night.id.clone());
    let filled = json!([
        { "type": "separator", "name": " Praise " },
        { "type": "presentation", "presentationId": grace, "midiNote": 12 },
        { "type": "presentation", "presentationId": night },
    ]);
    let filled = on.put(&entries, json!({ "entries": filled })).await;
    let kept = json!([
        { "type": "presentation", "presentationId": night, "entryId": filled["entries"][2]["id"] },
        { "type": "separator", "name": "Praise", "entryId": filled["entries"][0]["id"] },
    ]);
    on.put(&entries, json!({ "entries": kept })).await;
    let twice = kept[1].clone();
    for wrong in [
        json!([{ "type": "separator", "name": " " }]),
        json!([{ "type": "presentation", "presentationId": NOBODY }]),
        json!([{ "type": "presentation", "presentationId": grace, "midiNote": 200 }]),
        json!([{ "type": "presentation" }]),
        json!([{ "type": "nothing" }]),
        json!([twice, twice]),
    ] {
        on.put(&entries, json!({ "entries": wrong })).await;
    }
    on.put(&format!("{nobody}/entries"), json!({ "entries": [] }))
        .await;
    on.get(all).await;
    on.delete(&vigil).await;
    on.delete(&nobody).await;
    on.finish();
}
