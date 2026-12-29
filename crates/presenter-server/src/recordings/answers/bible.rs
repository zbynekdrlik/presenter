//! The Bible console, the wall of verses and the prepared presentations.

use serde_json::json;

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bible_console() {
    let mut on = Answers::start("bible_console").await;
    for path in [
        "/bible/translations",
        "/bible/preferences",
        "/bible/console-start",
        "/bible/console-start?translation=slk-seb",
        "/bible/console-start?translation=nobody",
        "/bible/books?translation=slk-seb",
        "/bible/books?translation=nobody",
        "/bible/books",
        "/bible/search?translation=eng-kjv&query=Hiram",
        "/bible/search?translation=slk-seb&query=lak%C5%A5ov&scope=1KI&order=bible&limit=1",
        "/bible/search?query=cedar",
        "/bible/search?translation=eng-kjv&query=a",
        "/bible/search?translation=eng-kjv&query=Hiram&scope=wrong",
        "/bible/search?translation=eng-kjv&query=Hiram&order=wrong",
    ] {
        on.get(path).await;
    }
    let chosen = json!({ "mainTranslation": "slk-seb", "secondaryTranslation": "eng-kjv",
        "characterLimit": 120, "preferredMain": ["slk-seb"] });
    on.put("/bible/preferences", chosen).await;
    on.put("/bible/preferences", json!({ "characterLimit": 1 }))
        .await;
    on.get("/bible/console-start").await;
    let passage = json!({ "mainTranslation": "slk-seb", "secondaryTranslation": "eng-kjv",
        "book": "1. Kráľov", "bookCode": "1KI", "chapter": 7, "verseStart": 13, "verseEnd": 14,
        "characterLimit": 200, "query": "1kr 7 13-14", "device": "touch" });
    on.post("/bible/resolve", passage).await;
    let chapter = json!({ "mainTranslation": "eng-kjv", "book": "1 Kings", "chapter": 7,
        "verseStart": 12 });
    on.post("/bible/resolve", chapter).await;
    let verse_by_verse = json!({ "mainTranslation": "eng-kjv", "book": "1 Kings", "chapter": 7,
        "verseStart": 12, "verseByVerse": true });
    on.post("/bible/resolve", verse_by_verse).await;
    for (translation, book, verse) in [
        ("nobody", "1 Kings", 13),
        ("eng-kjv", "No Book", 13),
        ("eng-kjv", "1 Kings", 99),
        (" ", "1 Kings", 13),
    ] {
        let wrong = json!({ "mainTranslation": translation, "book": book, "chapter": 7,
            "verseStart": verse });
        on.post("/bible/resolve", wrong).await;
    }
    on.post("/bible/resolve", json!({ "book": "1 Kings" }))
        .await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bible_wall() {
    let mut on = Answers::start("bible_wall").await;
    let shown = [
        "/bible/active",
        "/bible/active-slide",
        "/bible/wall",
        "/bible/shown-today",
    ];
    for path in shown {
        on.get(path).await;
    }
    let verse = json!({ "translation": "eng-kjv", "book": "1 Kings", "bookCode": "1KI",
        "bookNumber": 11, "chapter": 7, "verseStart": 13 });
    on.post("/bible/trigger", verse).await;
    let nowhere = json!({ "translation": "eng-kjv", "book": "1 Kings", "chapter": 7,
        "verseStart": 99 });
    on.post("/bible/trigger", nowhere).await;
    let slide = json!({
        "mainText": "Šalamún poslal po Chírama.", "mainReference": "1. Kráľov 7:13 (SEB)",
        "secondaryText": "Solomon fetched Hiram.", "secondaryReference": "1 Kings 7:13 (KJV)",
        "translationCode": "slk-seb", "book": "1. Kráľov", "bookCode": "1KI", "bookNumber": 11,
        "chapter": 7, "verseStart": 13, "verseEnd": 13, "source": "console", "device": "touch",
    });
    on.post("/bible/trigger-slide", slide).await;
    on.post("/bible/trigger-slide", json!({ "mainText": "no place" }))
        .await;
    for path in shown {
        on.get(path).await;
    }

    let sermon = on.church.sermon.clone();
    let slides = format!("/bible/presentations/{}/slides", sermon.id);
    let prepared = format!("{slides}/{}/trigger", sermon.slides[0]);
    on.post(&prepared, Value::Null).await;
    on.post(&format!("{slides}/wrong/trigger"), Value::Null)
        .await;
    // The tablet's taps (#1009): the newest wins, one that no page can send is refused.
    let wall = on.get("/bible/wall").await;
    let server = wall["serverId"].as_str().unwrap().to_string();
    let tap = |seq: u64, after: u64| {
        json!({ "tap": { "pageId": "page-of-the-test", "seq": seq, "serverId": server,
            "tappedAfter": after } })
    };
    let now = wall["now"].as_u64().unwrap();
    on.post(&prepared, tap(2, now)).await;
    on.post("/bible/clear", tap(1, now)).await;
    on.post(
        "/bible/clear",
        json!({ "tap": { "pageId": "x", "seq": 0 } }),
    )
    .await;
    on.post("/bible/clear", tap(3, now)).await;
    on.post("/bible/clear", Value::Null).await;
    on.get("/bible/active-slide").await;

    on.get("/bible/suggestions").await;
    on.get("/bible/suggestions/tips").await;
    let tips = "/bible/suggestions/tips";
    for operator in ["operator-of-the-test", ""] {
        let switch = json!({ "operatorId": operator, "enabled": true });
        on.put(tips, switch).await;
    }
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bible_presentations() {
    let mut on = Answers::start("bible_presentations").await;
    let all = "/bible/presentations";
    let (sermon, nobody) = (
        format!("{all}/{}", on.church.sermon.id),
        format!("{all}/00000000-0000-4000-8000-000000000000"),
    );
    on.get(all).await;
    on.get(&sermon).await;
    on.get(&nobody).await;
    on.get(&format!("{all}/wrong")).await;
    let made = on.post(all, json!({ "name": " Vigil " })).await;
    let vigil = format!("{all}/{}", made["id"].as_str().unwrap());
    on.post(all, json!({ "name": " " })).await;
    let slide = |verse: u16, text: &str| {
        json!({ "bibleMain": text, "bibleTranslation": "", "bibleMainReference":
            format!("1. Kráľov 7:{verse}"), "bibleTranslationReference": "",
            "metadata": { "bible": { "translationCode": "slk-seb", "book": "1. Kráľov",
                "bookCode": "1KI", "bookNumber": 11, "chapter": 7,
                "verses": [{ "start": verse, "end": verse }] } } })
    };
    let slides = json!({ "slides": [slide(13, "Šalamún poslal po Chírama do Týru."),
        slide(14, "Robil s bronzom a s cédrom, sto lakťov.")] });
    let filled = on.post(&format!("{vigil}/append"), slides).await;
    on.post(&format!("{vigil}/append"), json!({ "slides": [] }))
        .await;
    let slide_id = |index: usize| filled["slides"][index]["id"].as_str().unwrap().to_string();
    let (first, second) = (slide_id(0), slide_id(1));
    let order = json!({ "slideIds": [second, first] });
    on.post(&format!("{vigil}/slides/reorder"), order).await;
    let text = json!({ "bibleMain": "Poslal po Chírama.", "bibleTranslation": "",
        "bibleMainReference": "1. Kráľov 7:13", "bibleTranslationReference": "" });
    for slide in [
        first.as_str(),
        "wrong",
        "00000000-0000-4000-8000-000000000000",
    ] {
        on.patch(&format!("{vigil}/slides/{slide}"), text.clone())
            .await;
    }
    for limit in [320, 1] {
        on.post(&format!("{all}/repack"), json!({ "characterLimit": limit }))
            .await;
    }
    let packed = on.get(&vigil).await;
    let last = packed["slides"][0]["id"].as_str().unwrap().to_string();
    on.delete(&format!("{vigil}/slides/{last}")).await;
    on.patch(&vigil, json!({ "name": "Vigil at night" })).await;
    on.patch(&vigil, json!({ "name": "" })).await;
    let ids = json!([made["id"], on.church.sermon.id]);
    on.put(&format!("{all}/order"), json!({ "ids": ids })).await;
    on.put(&format!("{all}/order"), json!({ "ids": [] })).await;
    on.get(all).await;
    on.post(&format!("{vigil}/archive"), Value::Null).await;
    on.get(&format!("{all}?archived=true")).await;
    on.post(&format!("{vigil}/restore"), Value::Null).await;
    on.delete(&vigil).await;
    on.delete(&nobody).await;
    on.finish();
}
