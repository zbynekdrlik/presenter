//! The sermons a preacher prepares on the study page.

use serde_json::json;

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sermons() {
    let mut on = Answers::start("sermons").await;
    let all = "/bible/sermons";
    let nobody = format!("{all}/00000000-0000-4000-8000-000000000000");
    on.get(all).await;
    on.get(&format!("{all}/today")).await;
    on.get(&nobody).await;
    let wisdom = json!({ "title": "Múdrosť", "serviceDate": "2099-01-04",
        "defaultTranslation": "slk-seb" });
    let made = on.post(all, wisdom).await;
    let sermon = format!("{all}/{}", made["id"].as_str().unwrap());
    let wrong = json!({ "title": "Wrong", "defaultTranslation": "nobody" });
    on.post(all, wrong).await;

    let passages = format!("{sermon}/passages");
    let verses = |revision: i64, from: u16, to: u16| {
        json!({ "expectedRevision": revision, "translation": "slk-seb", "bookCode": "1KI",
            "chapter": 7, "verseStart": from, "verseEnd": to })
    };
    on.post(&passages, verses(revision(&made), 13, 13)).await;
    // Written on a page that has not seen the first place yet.
    on.post(&passages, verses(revision(&made), 14, 14)).await;
    let now = on.get(&sermon).await;
    let mut own = verses(revision(&now), 14, 14);
    own["text"] = json!("Robil s #bronzom#.");
    let now = on.post(&passages, own).await;
    on.post(&passages, verses(revision(&now), 99, 99)).await;

    // One text: the topic, an empty slide, the two places the other way round.
    let written = now["text"].as_str().unwrap();
    let (hiram, bronze) = written.split_once("\n\n").unwrap();
    let text = format!("Majster z Týru\n\n\n{bronze}\n\n{hiram}");
    let page = format!("{sermon}/text");
    let whole = json!({ "expectedRevision": revision(&now), "text": text });
    let now = on.put(&page, whole).await;
    let change =
        |now: &Value, change: Value| json!({ "expectedRevision": revision(now), "change": change });
    let place = |index: usize| format!("{sermon}/places/{index}");
    let before = change(&now, json!({ "oneMoreVerse": "before" }));
    let now = on.post(&place(1), before).await;
    let after = change(&now, json!({ "oneMoreVerse": "after" }));
    on.post(&place(0), after).await;
    let english = json!({ "bibleText": { "translation": "eng-kjv" } });
    let now = on.post(&place(0), change(&now, english)).await;
    let bible_again = json!({ "bibleText": { "translation": null } });
    let now = on.post(&place(1), change(&now, bible_again.clone())).await;
    on.post(&place(9), change(&now, bible_again)).await;

    let two = json!({ "expectedRevision": revision(&now), "title": "O múdrosti",
        "secondaryTranslation": "eng-kjv" });
    let now = on.patch(&sermon, two).await;
    let one = json!({ "expectedRevision": revision(&now), "secondaryTranslation": null });
    let now = on.patch(&sermon, one).await;
    let again = json!({ "expectedRevision": revision(&now) });
    let now = on.post(&format!("{sermon}/regenerate"), again).await;

    // The same slides in Presenter's slide editor.
    let prepared = sermon.replace("sermons", "presentations");
    let slide = |index: usize| now["slides"][index]["id"].as_str().unwrap().to_string();
    let shorter = json!({ "bibleMain": "Majster", "bibleTranslation": "",
        "bibleMainReference": "", "bibleTranslationReference": "" });
    let first = format!("{prepared}/slides/{}", slide(0));
    on.patch(&first, shorter).await;
    let gap = json!({ "after": slide(2), "slides": [
        { "bibleMain": "", "bibleTranslation": "" }] });
    on.post(&format!("{prepared}/append"), gap).await;
    on.delete(&first).await;
    on.delete(&first).await;
    on.get(&sermon).await;
    on.get(all).await;
    on.delete(&sermon).await;
    on.delete(&nobody).await;
    on.finish();
}

fn revision(sermon: &Value) -> i64 {
    sermon["revision"].as_i64().unwrap()
}
