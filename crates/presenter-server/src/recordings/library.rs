//! Libraries and playlists changed while one of their songs is on.

use serde_json::{json, Value};

use super::recorder::Recorder;
use super::songs::slide_of;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn library() {
    let mut on = Recorder::start("library").await;
    let church = on.church.clone();
    let playlist = format!("/playlists/{}", church.sunday);
    let mut slide = slide_of(&church.grace, 0);
    slide["playlistId"] = json!(church.sunday);
    slide["entryIndex"] = json!(0);
    on.post("a song of the playlist is on", "/stage/state", slide)
        .await;
    let entry = |song: &str| json!({ "type": "presentation", "presentationId": song });
    on.put(
        "the playlist gets another order",
        &format!("{playlist}/entries"),
        json!({ "entries": [entry(&church.night.id), entry(&church.grace.id)] }),
    )
    .await;
    on.put(
        "the song that is on leaves the playlist",
        &format!("{playlist}/entries"),
        json!({ "entries": [entry(&church.night.id)] }),
    )
    .await;
    on.patch(
        "the playlist gets another name",
        &playlist,
        json!({ "name": "Evening" }),
    )
    .await;
    on.delete("the playlist is deleted", &playlist).await;

    let library = format!("/libraries/{}", church.hymns);
    on.patch(
        "the library gets another name",
        &library,
        json!({ "name": "Old hymns" }),
    )
    .await;
    let copy = on
        .post(
            "the song that is on is copied",
            &format!("/presentations/{}/copy", church.grace.id),
            json!({ "targetLibraryId": church.hymns }),
        )
        .await;
    on.name(&copy["presentation"]["id"], "the copy");
    on.delete("the library of the song that is on is deleted", &library)
        .await;
    on.post(
        "a song of the deleted library",
        "/stage/state",
        slide_of(&church.night, 0),
    )
    .await;
    on.post(
        "the library is restored",
        &format!("{library}/restore"),
        Value::Null,
    )
    .await;
    on.finish();
}
