//! What the paid AI jobs leave in the database, written by hand: the test
//! server may not ask anybody.

use std::collections::BTreeMap;

use presenter_core::bible::place_story::StoryKey;
use presenter_core::talk_summary::SummaryBody;
use presenter_persistence::Repository;
use serde_json::{json, Value};

pub(super) async fn store(repository: &Repository) {
    let article = json!({
        "sections": [{ "heading": "V Biblii", "text": "Odtiaľ bol Chíram (1 Kr 7:13–14)." }],
        "news": [{ "date": "2026-05-01", "text": "Nový výskum prístavu.", "source": 1 }],
        "sources": [{ "title": "A study", "url": "https://example.org/a", "site": "example.org" }],
        "videos": [{ "id": "abc", "title": "The harbour", "channel": "A channel",
            "thumbnail": "https://example.org/v.jpg" }],
        "photos": [{ "thumb": "https://example.org/p-500.jpg",
            "full": "https://example.org/p.jpg", "page": "https://example.org/p",
            "credit": "A. Author", "licence": "CC0", "caption": "The old harbour" }],
    });
    let scene = json!({
        "era": { "title": "Šalamún stavia", "years": "okolo 950 pred Kr.", "summary": "Mier." },
        "areas": [{ "name": "Izrael", "kind": "kingdom", "ruler": "Šalamún",
            "ring": [[34.5, 31.0], [35.5, 31.0], [35.5, 33.0]], "colour": "teal",
            "label": [35.2, 31.7] }],
        "routes": [{ "name": "Cesta majstra", "who": "Chíram", "stops": [
            { "placeId": "a160272", "name": "Týre", "lonlat": [35.196, 33.271] },
            { "placeId": null, "name": "Jeruzalem", "lonlat": [35.234, 31.777] } ] }],
        "points": [{ "name": "Dielňa", "lonlat": [35.6, 32.2], "note": "pri Jordáne" }],
        "focus": [34.0, 31.0, 36.0, 34.0],
    });
    let story = json!({ "text": "Majster z Týru (1 Kr 7:14)." });
    let place_id = "a160272".to_string();
    let person_id = "hiram-1ki-7-13".to_string();
    let thing_id = "cedar".to_string();
    let (book, chapter) = ("1KI".to_string(), 7);
    for (key, body) in [
        (StoryKey::Article { place_id }, &article),
        (StoryKey::Person { person_id }, &story),
        (StoryKey::Thing { thing_id }, &article),
        (StoryKey::Scene { book, chapter }, &scene),
    ] {
        repository.begin_place_story(&key).await.unwrap();
        let body = body.to_string();
        let ready = repository.finish_place_story(&key, &body, "test/model", 1);
        ready.await.unwrap();
    }
    store_questions(repository).await;
    store_captions(repository).await;
    store_talk(repository).await;
}

async fn store_questions(repository: &Repository) {
    let answer = json!({ "heading": "Purpur", "text": "Farbivo z ulít (Ez 27:16).",
        "sources": [{ "title": "Purple", "url": "https://example.org/b", "site": "example.org" }] });
    let answer = answer.to_string();
    for (question, outcome) in [
        ("Čím bolo mesto známe?", Ok(answer.as_str())),
        ("Kto tam žije dnes?", Err("Odpoveď sa nenašla")),
    ] {
        let asked = repository.begin_place_question("a160272", question, None);
        let id = asked.await.unwrap().id;
        let ended = repository.end_place_question(id, outcome, "test/model");
        ended.await.unwrap();
    }
}

async fn store_captions(repository: &Repository) {
    let caption = |english: &str, slovak: &str| (english.to_string(), slovak.to_string());
    let known = BTreeMap::from([
        caption("ruins at Tyre", "zrúcaniny Týru"),
        caption("The old harbour", "Starý prístav"),
    ]);
    let stored = repository.store_text_translations(&known, Some("test/model"));
    stored.await.unwrap();
}

async fn store_talk(repository: &Repository) {
    let video = "https://www.youtube.com/watch?v=abcdefghijk";
    let talk = repository.create_talk_summary(video, "abcdefghijk", None);
    let id = talk.await.unwrap().id;
    let named = repository.set_talk_summary_video(id, "A talk", Some(1800));
    named.await.unwrap();
    let body: Value = json!({ "meaningSk": "O múdrosti.", "source": "captions", "points": [{
        "title": "Remeselník", "keySentence": "He was filled with wisdom.",
        "summarySk": "Múdrosť je dar.", "startS": 65, "verses": [] }] });
    let body: SummaryBody = serde_json::from_value(body).unwrap();
    repository.finish_talk_summary(id, &body).await.unwrap();
}
