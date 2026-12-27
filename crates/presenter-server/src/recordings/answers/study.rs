//! The study pages: a chapter, what opens from a word in it, and what the
//! reader keeps.

use serde_json::json;

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn study_reading() {
    let mut on = Answers::start("study_reading").await;
    for path in [
        "/bible/translations",
        "/bible/books?translation=eng-kjv",
        "/bible/study/chapter?translation=eng-kjv&book_code=1KI&chapter=7",
        "/bible/study/chapter?translation=slk-seb&book_code=1KI&chapter=7",
        "/bible/study/chapter?translation=nobody&book_code=1KI&chapter=7",
        "/bible/study/chapter?translation=eng-kjv&book_code=1KI",
        "/bible/study/lexicon/H2438",
        "/bible/study/lexicon/H9999",
        "/bible/study/lexicon/wrong",
        "/bible/study/strongs/H2438",
        "/bible/study/strongs/H2438?scope=nt&offset=1&limit=1",
        "/bible/study/strongs/H2438?scope=wrong",
        "/bible/study/crossrefs?translation=eng-kjv&book_code=1KI&chapter=7&verse=13",
        "/bible/study/crossrefs?translation=slk-seb&book_code=1KI&chapter=7&verse=13&limit=1",
        "/bible/study/plans/evanjelia-chronologicky",
        "/bible/study/plans/nothing",
        "/bible/study/audio",
        "/bible/study/audio/timing/unknown",
        "/study/talk-summaries",
        "/study/talk-summaries/1",
        "/study/talk-summaries/99",
    ] {
        on.get(path).await;
    }
    let chapter = json!({ "translation": "slk-seb", "bookCode": "1KI", "chapter": 7 });
    on.post("/bible/study/audio/chapter", chapter).await;
    let talk = json!({ "url": "https://www.youtube.com/watch?v=abcdefghijk" });
    on.post("/study/talk-summaries", talk).await;
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn study_words() {
    let mut on = Answers::start("study_words").await;
    let (place, person) = ("places/a160272", "people/hiram-1ki-7-13");
    for path in [
        &format!("{place}?translation=slk-seb"),
        "places/nowhere",
        &format!("{place}/article?translation=slk-seb"),
        &format!("{place}/captions"),
        "places/a0a52ec/article",
        &format!("{place}/scene?book=1KI&chapter=7&translation=slk-seb"),
        &format!("{place}/questions?translation=slk-seb"),
        &format!("{person}?translation=slk-seb"),
        "people/david-rut-4-17",
        "people/nobody",
        &format!("{person}/story?translation=slk-seb"),
        "things/cedar?translation=slk-seb",
        "things/nothing",
        "things/cedar/article",
        "things/cedar/captions",
    ] {
        on.get(&format!("/bible/study/{path}")).await;
    }
    // Nobody may be asked here: the stored text comes, or why there is none.
    let again = json!({ "update": true });
    let next = json!({ "book": "1KI", "chapter": 8 });
    for (of, part, ask) in [
        (place, "article", &again),
        ("places/a0a52ec", "article", &json!({})),
        (place, "scene", &next),
        (place, "captions", &Value::Null),
        (person, "story", &again),
        ("things/cedar", "article", &again),
        ("things/cedar", "captions", &Value::Null),
    ] {
        let path = format!("/bible/study/{of}/{part}");
        on.post(&path, ask.clone()).await;
    }
    let questions = format!("/bible/study/{place}/questions");
    for question in ["Čo sa tam dnes nachádza?", "?"] {
        let asked = json!({ "question": question });
        on.post(&questions, asked).await;
    }
    let first = format!("{questions}/1");
    on.ask(Method::PUT, &first, json!({ "kept": true })).await;
    on.ask(
        Method::PUT,
        &format!("{questions}/9"),
        json!({ "kept": true }),
    )
    .await;
    for one in [1, 2] {
        let question = format!("{questions}/{one}");
        on.ask(Method::DELETE, &question, Value::Null).await;
    }
    on.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn study_bookmarks() {
    let mut on = Answers::start("study_bookmarks").await;
    let (marks, folders) = ("/bible/study/bookmarks", "/bible/study/bookmark-folders");
    on.get("/bible/study/identity").await;
    on.post(folders, json!({ "name": "Múdrosť" })).await;
    on.post(folders, json!({ "name": "Múdrosť" })).await;
    on.post(folders, json!({ "name": "" })).await;
    on.post(folders, json!({ "name": "Chrám" })).await;
    let place = |verse: u16, folder: Value| {
        json!({ "name": format!("verse {verse}"), "translation": "slk-seb", "bookCode": "1KI",
            "chapter": 7, "verse": verse, "folder": folder })
    };
    on.post(marks, place(13, Value::Null)).await;
    on.post(marks, place(13, json!(1))).await;
    on.post(marks, place(99, json!(1))).await;
    on.post(marks, json!({ "name": "no place" })).await;
    on.get(marks).await;
    on.get(&format!("{marks}?folder=1")).await;
    on.get(&format!("{marks}?folder=9")).await;
    let text = format!("{marks}/text");
    for (id, text_of_it) in [(2, "Poslal po #Chírama#."), (9, "nobody's")] {
        let edited = json!({ "id": id, "folder": 1, "text": text_of_it });
        on.ask(Method::PUT, &text, edited).await;
    }
    for (side, folder) in [("after", 1), ("before", 1), ("before", 2)] {
        let one_more = json!({ "id": 2, "side": side, "folder": folder });
        on.post(&format!("{marks}/extend"), one_more).await;
    }
    let bible_again = json!({ "id": 2, "folder": 1, "text": null });
    on.ask(Method::PUT, &text, bible_again).await;
    for ids in [json!([2, 9]), json!([2])] {
        let gone = json!({ "ids": ids, "folder": 1 });
        on.post(&format!("{marks}/delete"), gone).await;
    }
    on.get(folders).await;
    let renamed = json!({ "name": "Remeslo" });
    on.ask(Method::PUT, &format!("{folders}/1"), renamed).await;
    let order = json!({ "ids": [2, 1] });
    on.ask(Method::PUT, &format!("{folders}/order"), order)
        .await;
    on.post(&format!("{folders}/delete"), json!({ "id": 1 }))
        .await;
    on.get(folders).await;
    on.finish();
}
