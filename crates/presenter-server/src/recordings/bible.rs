//! Verses: from the console, from a sermon, corrected, cleared.

use serde_json::{json, Value};

use super::recorder::Recorder;
use super::songs::slide_of;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bible() {
    let mut on = Recorder::start("bible").await;
    let church = on.church.clone();
    let verse = |number: u16| {
        json!({ "translation": "eng-kjv", "book": "Nehemiah", "bookCode": "NEH", "bookNumber": 16,
                "chapter": 4, "verseStart": number })
    };
    on.put(
        "the two translations are chosen",
        "/bible/preferences",
        json!({ "mainTranslation": "eng-kjv", "secondaryTranslation": "slk-seb" }),
    )
    .await;
    on.post("a verse", "/bible/trigger", verse(1)).await;
    on.post("the next verse", "/bible/trigger", verse(2)).await;
    on.post("the same verse again", "/bible/trigger", verse(2))
        .await;
    let mut more = verse(2);
    more["verseEnd"] = json!(3);
    on.post("two verses", "/bible/trigger", more).await;
    let mut own = verse(4);
    own["mainText"] = json!("A shorter text");
    on.post("a verse with its text changed", "/bible/trigger", own)
        .await;
    on.post("a verse that does not exist", "/bible/trigger", verse(99))
        .await;

    let slide = json!({
        "mainText": "The first line\nthe second line", "mainReference": "Neh 4:1 KJV",
        "secondaryText": "Prvý riadok", "secondaryReference": "Neh 4:1 SEB",
        "translationCode": "eng-kjv", "book": "Nehemiah", "bookCode": "NEH", "bookNumber": 16,
        "chapter": 4, "verseStart": 1, "verseEnd": 1,
    });
    on.post(
        "a slide from the composer",
        "/bible/trigger-slide",
        slide.clone(),
    )
    .await;
    on.post(
        "a slide with one translation",
        "/bible/trigger-slide",
        json!({ "mainText": "One language", "mainReference": "Neh 4:2" }),
    )
    .await;

    let sermon = format!("/bible/presentations/{}", church.sermon.id);
    let slide_path = |index: usize| format!("{sermon}/slides/{}", church.sermon.slides[index]);
    on.post(
        "a slide of the sermon",
        &format!("{}/trigger", slide_path(0)),
        Value::Null,
    )
    .await;
    on.patch(
        "the text of the sermon slide that is on",
        &slide_path(0),
        json!({ "bibleMain": "Point 1, corrected", "bibleTranslation": "Bod 1",
                "bibleMainReference": "Neh 4:1", "bibleTranslationReference": "Neh 4:1 SEB" }),
    )
    .await;
    on.delete("the sermon slide that is on is deleted", &slide_path(0))
        .await;

    // The pause between two topics.
    let empty = on
        .post(
            "an empty slide is added after the last one",
            &format!("{sermon}/append"),
            json!({ "after": church.sermon.slides[1],
                    "slides": [{ "bibleMain": "", "bibleTranslation": "" }] }),
        )
        .await;
    on.post(
        "the slide before the empty one",
        &format!("{}/trigger", slide_path(1)),
        Value::Null,
    )
    .await;
    let empty = empty["slides"][1]["id"].as_str().unwrap().to_string();
    on.post(
        "the empty slide",
        &format!("{sermon}/slides/{empty}/trigger"),
        Value::Null,
    )
    .await;
    on.post("the verse is cleared", "/bible/clear", Value::Null)
        .await;
    on.post(
        "nothing is on and it is cleared",
        "/bible/clear",
        Value::Null,
    )
    .await;

    // A verse and a song at the same time.
    on.post("a verse again", "/bible/trigger", verse(1)).await;
    on.post(
        "a song while the verse is on",
        "/stage/state",
        slide_of(&church.grace, 0),
    )
    .await;
    on.post(
        "a verse while the song is on",
        "/bible/trigger-slide",
        slide,
    )
    .await;
    on.post("the song is cleared", "/stage/clear", Value::Null)
        .await;
    on.post("the verse is cleared, too", "/bible/clear", Value::Null)
        .await;
    on.finish();
}
