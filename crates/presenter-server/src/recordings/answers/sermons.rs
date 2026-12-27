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

    let items = format!("{sermon}/items");
    let verses = |revision: i64, from: u16, to: u16| {
        json!({ "expectedRevision": revision, "translation": "slk-seb", "bookCode": "1KI",
            "chapter": 7, "verseStart": from, "verseEnd": to })
    };
    on.post(&items, verses(revision(&made), 13, 13)).await;
    // Written on a page that has not seen the first item yet.
    on.post(&items, verses(revision(&made), 14, 14)).await;
    let now = on.get(&sermon).await;
    let mut own = verses(revision(&now), 14, 14);
    own["text"] = json!("Robil s #bronzom#.");
    own["position"] = json!(0);
    let now = on.post(&items, own).await;
    on.post(&items, verses(revision(&now), 99, 99)).await;

    let item = |index: usize| {
        let id = now["items"][index]["id"].as_str().unwrap();
        format!("{items}/{id}")
    };
    let (brass, hiram) = (item(0), item(1));
    let order = json!([now["items"][1]["id"], now["items"][0]["id"]]);
    let order = json!({ "expectedRevision": revision(&now), "itemIds": order });
    let now = on.post(&format!("{items}/reorder"), order).await;
    let text = json!({ "expectedRevision": revision(&now), "text": "Poslal po #Chírama#." });
    let now = on.put(&format!("{hiram}/text"), text).await;
    let bible_again = json!({ "expectedRevision": revision(&now), "text": null });
    let now = on.put(&format!("{hiram}/text"), bible_again).await;
    let more = json!({ "expectedRevision": revision(&now), "side": "before" });
    let now = on.post(&format!("{hiram}/extend"), more).await;
    let more = json!({ "expectedRevision": revision(&now), "side": "after" });
    on.post(&format!("{brass}/extend"), more).await;
    let english = json!({ "expectedRevision": revision(&now), "translation": "eng-kjv" });
    let now = on.patch(&brass, english).await;
    let fresh = json!({ "expectedRevision": revision(&now), "refreshSource": true });
    let now = on.patch(&hiram, fresh).await;
    on.patch(&hiram, json!({ "expectedRevision": revision(&now) }))
        .await;

    let two = json!({ "expectedRevision": revision(&now), "title": "O múdrosti",
        "secondaryTranslation": "eng-kjv" });
    let now = on.patch(&sermon, two).await;
    let one = json!({ "expectedRevision": revision(&now), "secondaryTranslation": null });
    let now = on.patch(&sermon, one).await;
    let again = json!({ "expectedRevision": revision(&now) });
    let now = on.post(&format!("{sermon}/regenerate"), again).await;
    let last = format!("{brass}?expectedRevision={}", revision(&now));
    on.delete(&last).await;
    on.delete(&last).await;
    on.get(all).await;
    on.delete(&sermon).await;
    on.delete(&nobody).await;
    on.finish();
}

fn revision(sermon: &Value) -> i64 {
    sermon["revision"].as_i64().unwrap()
}
