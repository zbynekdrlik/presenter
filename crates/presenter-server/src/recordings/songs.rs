//! Songs: choosing a slide, moving on, and editing the song that is on now.

use serde_json::{json, Value};

use super::church::Song;
use super::recorder::Recorder;

pub(super) fn slide_of(song: &Song, index: usize) -> Value {
    json!({ "presentationId": song.id, "currentSlideId": song.slides[index] })
}

pub(super) fn slide_path(song: &Song, index: usize) -> String {
    format!("/presentations/{}/slides/{}", song.id, song.slides[index])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn songs() {
    let mut on = Recorder::start("songs").await;
    let church = on.church.clone();
    let (grace, night, joy) = (&church.grace, &church.night, &church.joy);
    let show = "/stage/state";

    on.post("the first slide of a song", show, slide_of(grace, 0))
        .await;
    on.post("the next slide", show, slide_of(grace, 1)).await;
    on.post("the same slide again", show, slide_of(grace, 1))
        .await;
    on.post("the last slide", show, slide_of(grace, 2)).await;
    on.post(
        "a slide with its own text for the stage",
        show,
        slide_of(night, 1),
    )
    .await;
    on.post("a song from the other library", show, slide_of(joy, 0))
        .await;

    let mut in_playlist = slide_of(grace, 0);
    in_playlist["playlistId"] = json!(church.sunday);
    in_playlist["entryIndex"] = json!(0);
    on.post("a song of the playlist", show, in_playlist).await;
    let mut next = slide_of(night, 0);
    next["playlistId"] = json!(church.sunday);
    next["entryIndex"] = json!(1);
    on.post("the next song of the playlist", show, next).await;

    let mut older = slide_of(grace, 0);
    older["nextSlideId"] = json!(grace.slides[2]);
    on.post("an older page names the next slide", show, older)
        .await;

    let mut wrong = slide_of(grace, 0);
    wrong["currentSlideId"] = json!(joy.slides[0]);
    on.post("a slide that is not in the song", show, wrong)
        .await;
    on.post("the screens are cleared", "/stage/clear", Value::Null)
        .await;
    on.post("a slide after the clear", show, slide_of(grace, 0))
        .await;
    on.finish();
}

/// What an edit does while the song is on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn song_edits() {
    let mut on = Recorder::start("song_edits").await;
    let church = on.church.clone();
    let (grace, night) = (&church.grace, &church.night);
    let song = format!("/presentations/{}", grace.id);
    on.post("a slide is on", "/stage/state", slide_of(grace, 0))
        .await;

    let text = |main: &str| json!({ "main": main, "translation": "Úžasná milosť", "stage": "", "group": "Verse 1" });
    on.patch(
        "the text of the slide that is on",
        &slide_path(grace, 0),
        text("Amazing grace!"),
    )
    .await;
    on.patch(
        "the text of the next slide",
        &slide_path(grace, 1),
        text("How sweet"),
    )
    .await;
    on.patch(
        "the text of a slide nobody sees",
        &slide_path(night, 0),
        text("Silent"),
    )
    .await;
    on.post(
        "the edited slide is chosen again",
        "/stage/state",
        slide_of(grace, 0),
    )
    .await;
    on.patch(
        "the song gets another name",
        &song,
        json!({ "name": "001 Grace" }),
    )
    .await;

    let slides = on
        .post(
            "a new slide after the one that is on",
            &format!("{song}/slides"),
            json!({ "position": 1 }),
        )
        .await;
    on.name(&slides[1]["id"], "the new slide");
    let slides = on
        .post(
            "the slide that is on is duplicated",
            &format!("{}/duplicate", slide_path(grace, 0)),
            Value::Null,
        )
        .await;
    on.name(&slides[1]["id"], "the duplicate");

    let backwards: Vec<&Value> = slides
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(|slide| &slide["id"])
        .collect();
    on.post(
        "the slides are turned round",
        &format!("{song}/slides/reorder"),
        json!({ "slideIds": backwards }),
    )
    .await;
    on.post(
        "a slide is pasted before the one that is on",
        &format!("{song}/slides/paste"),
        json!({ "slideIds": [grace.slides[2]], "anchorSlideId": grace.slides[0] }),
    )
    .await;
    let layout = format!("{}/stage-layout", slide_path(grace, 0));
    on.put(
        "the slide that is on gets its own layout",
        &layout,
        json!({ "layoutCode": "fulltext" }),
    )
    .await;
    on.post(
        "a slide with its own layout is chosen",
        "/stage/state",
        slide_of(grace, 0),
    )
    .await;
    on.post("the slide after it", "/stage/state", slide_of(grace, 1))
        .await;
    on.put(
        "the layout of the slide is removed",
        &layout,
        json!({ "layoutCode": null }),
    )
    .await;
    on.delete("the slide that is on is deleted", &slide_path(grace, 1))
        .await;
    on.post("another slide", "/stage/state", slide_of(grace, 2))
        .await;
    on.delete("the song that is on is deleted", &song).await;
    on.post(
        "the song is restored",
        &format!("{song}/restore"),
        Value::Null,
    )
    .await;
    on.finish();
}
