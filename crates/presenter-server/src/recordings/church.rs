//! The small church every recording starts from: two libraries, a set for
//! Sunday, a sermon, two Bibles and one stream output.

use std::path::Path;

use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_persistence::{DatabaseSettings, Repository};
use reqwest::Method;
use serde_json::{json, Value};

use super::ableset::AbleSet;
use super::render::Names;
use super::service::url_of;

#[derive(Clone)]
pub(super) struct Song {
    pub(super) id: String,
    pub(super) slides: Vec<String>,
}

#[derive(Clone)]
pub(super) struct Church {
    pub(super) hymns: String,
    /// Three slides with a translation, in groups.
    pub(super) grace: Song,
    /// Two slides; the second has a text of its own for the stage.
    pub(super) night: Song,
    /// One slide, in the other library.
    pub(super) joy: Song,
    pub(super) sunday: String,
    pub(super) sermon: Song,
    /// Scenes of the stream output "stream".
    pub(super) lyrics_scene: i64,
    pub(super) welcome_scene: i64,
    pub(super) verse_overlay: i64,
    pub(super) guest_plate: i64,
}

/// What the importer leaves in the database before the first start.
pub(super) async fn import_bibles(database: &Path) {
    let settings = DatabaseSettings::new(url_of(database));
    let repository = Repository::connect(&settings).await.unwrap();
    let (book, text) = ("Nehemiah", "The people had a mind to work");
    import_bible(&repository, "eng-kjv", book, text).await;
    import_bible(&repository, "slk-seb", "Nehemiáš", "Skúšobný text").await;
}

/// Bibles come from files, never over HTTP. No licensed text here.
async fn import_bible(repository: &Repository, code: &str, book: &str, text: &str) {
    let translation = BibleTranslation::new(code, code.to_uppercase(), "test");
    let passages = (1..=4)
        .map(|verse| {
            let reference = BibleReference::new_with_code(book, "NEH", 16, 4, verse, verse);
            let text = format!("{text} {verse}.");
            BiblePassage::new(reference.unwrap(), translation.clone(), text)
        })
        .collect();
    let batch = BibleIngestionBatch::new(translation, passages).unwrap();
    repository
        .replace_bible_translation_passages(&batch)
        .await
        .unwrap();
}

/// Sends the commands of the pages that build the church.
struct Page<'a> {
    http: &'a reqwest::Client,
    base: &'a str,
}

impl Page<'_> {
    async fn send(&self, method: Method, path: &str, body: Value) -> Value {
        let request = self.http.request(method, format!("{}{path}", self.base));
        let response = request.json(&body).send().await.unwrap();
        let status = response.status();
        let answer = response.text().await.unwrap();
        assert!(status.is_success(), "{path}: {status} {answer}");
        serde_json::from_str(&answer).unwrap_or(Value::Null)
    }

    async fn post(&self, path: &str, body: Value) -> Value {
        self.send(Method::POST, path, body).await
    }

    async fn library(&self, name: &str, names: &mut Names) -> String {
        let library = self.post("/libraries", json!({ "name": name })).await;
        let id = library["id"].as_str().unwrap().to_string();
        names.add(&id, format!("library {name}"));
        id
    }

    async fn song(&self, library: &str, name: &str, slides: Value, names: &mut Names) -> Song {
        let path = format!("/libraries/{library}/presentations");
        let body = json!({ "name": name, "slides": slides });
        let created = self.post(&path, body).await;
        named_song(&created["presentation"], name, names)
    }
}

/// Give a song and its slides the names a recording uses.
fn named_song(presentation: &Value, name: &str, names: &mut Names) -> Song {
    let id = presentation["id"].as_str().unwrap().to_string();
    names.add(&id, name);
    let slides: Vec<String> = presentation["slides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|slide| slide["id"].as_str().unwrap().to_string())
        .collect();
    for (index, slide) in slides.iter().enumerate() {
        names.add(slide, format!("{name}, slide {}", index + 1));
    }
    Song { id, slides }
}

pub(super) async fn seed(http: &reqwest::Client, base: &str, names: &mut Names) -> Church {
    let page = Page { http, base };
    let hymns = page.library("Hymns", names).await;
    let grace = json!([
        { "main": "Amazing grace", "translation": "Úžasná milosť", "group": "Verse 1" },
        { "main": "How sweet\nthe sound", "translation": "Aký sladký zvuk", "group": "Verse 1" },
        { "main": "I once was lost", "translation": "Bol som stratený", "group": "Verse 2" },
    ]);
    let grace = page.song(&hymns, "001 Amazing Grace", grace, names).await;
    let night = json!([
        { "main": "Silent night", "group": "Verse" },
        { "main": "Holy night", "stage": "Holy night (twice)", "group": "Chorus" },
    ]);
    let night = page.song(&hymns, "002 Silent Night", night, names).await;
    let choir = page.library("Choir", names).await;
    let joy = json!([{ "main": "Joy to the world" }]);
    let joy = page.song(&choir, "Joy", joy, names).await;

    let (sunday, sermon) = (
        seed_sunday(&page, [&grace, &night], names).await,
        seed_sermon(&page, names).await,
    );
    let [lyrics_scene, welcome_scene, verse_overlay, guest_plate] = seed_stream(&page).await;
    Church {
        hymns,
        grace,
        night,
        joy,
        sunday,
        sermon,
        lyrics_scene,
        welcome_scene,
        verse_overlay,
        guest_plate,
    }
}

/// A library "Hymns" with these songs. The words of a slide are the song's title
/// without its number, and the slide's.
pub(super) async fn hymns(
    http: &reqwest::Client,
    base: &str,
    songs: &[&str],
    slides: usize,
) -> Vec<Song> {
    let page = Page { http, base };
    let names = &mut Names::default();
    let hymns = page.library("Hymns", names).await;
    let mut seeded = Vec::new();
    for name in songs {
        let title = &name[4..];
        let slides: Vec<Value> = (1..=slides)
            .map(|slide| json!({ "main": format!("{title} {slide}") }))
            .collect();
        seeded.push(page.song(&hymns, name, json!(slides), names).await);
    }
    seeded
}

async fn seed_sunday(page: &Page<'_>, songs: [&Song; 2], names: &mut Names) -> String {
    let playlist = page.post("/playlists", json!({ "name": "Sunday" })).await;
    let id = playlist["id"].as_str().unwrap().to_string();
    names.add(&id, "playlist Sunday");
    let entries: Vec<Value> = songs
        .iter()
        .map(|song| json!({ "type": "presentation", "presentationId": song.id }))
        .collect();
    let path = format!("/playlists/{id}/entries");
    page.send(Method::PUT, &path, json!({ "entries": entries }))
        .await;
    id
}

async fn seed_sermon(page: &Page<'_>, names: &mut Names) -> Song {
    let sermon = page
        .post("/bible/presentations", json!({ "name": "Sermon" }))
        .await;
    let path = format!("/bible/presentations/{}", sermon["id"].as_str().unwrap());
    let slides: Vec<Value> = (1..=2)
        .map(|verse| {
            json!({
                "bibleMain": format!("Point {verse} of the sermon"),
                "bibleTranslation": format!("Bod {verse}"),
                "bibleMainReference": format!("Neh 4:{verse}"),
                "bibleTranslationReference": format!("Neh 4:{verse} SEB"),
            })
        })
        .collect();
    page.post(&format!("{path}/append"), json!({ "slides": slides }))
        .await;
    let loaded = page.http.get(format!("{}{path}", page.base)).send().await;
    let loaded: Value = loaded.unwrap().json().await.unwrap();
    named_song(&loaded, "Sermon", names)
}

async fn seed_stream(page: &Page<'_>) -> [i64; 4] {
    let outputs = page.http.get(format!("{}/stream/api/outputs", page.base));
    let outputs: Value = outputs.send().await.unwrap().json().await.unwrap();
    let exists = |slug: &str| {
        let outputs = outputs.as_array().unwrap();
        outputs.iter().any(|output| output["slug"] == slug)
    };
    if !exists("stream") {
        page.post(
            "/stream/api/outputs",
            json!({ "slug": "stream", "name": "Stream" }),
        )
        .await;
    }
    let mut ids = Vec::new();
    for (name, kind) in [
        ("Lyrics", "base"),
        ("Welcome", "base"),
        ("Verse", "overlay"),
    ] {
        let body = json!({ "name": name, "kind": kind });
        let scene = page.post("/stream/api/outputs/stream/scenes", body).await;
        ids.push(scene["id"].as_i64().unwrap());
    }
    let plate = json!({ "primaryText": "Ján Hosť", "secondaryText": "guest" });
    let plate = page
        .post("/stream/api/outputs/stream/nameplates", plate)
        .await;
    ids.push(plate["id"].as_i64().unwrap());
    ids.try_into().unwrap()
}

pub(super) async fn add_wall(http: &reqwest::Client, base: &str, port: u16) {
    let page = Page { http, base };
    let host = json!({ "label": "Wall", "host": "127.0.0.1", "port": port });
    page.post("/integrations/resolume/hosts", host).await;
}

pub(super) async fn follow_ableset(http: &reqwest::Client, base: &str, ableset: &AbleSet) {
    let page = Page { http, base };
    let notes = json!({ "enabled": true, "listenPort": ableset.notes_port,
        "addressPattern": "/note", "velocityMode": "one_based" });
    page.send(Method::PUT, "/integrations/osc/settings", notes)
        .await;
    let setlist = json!({ "enabled": true, "host": "127.0.0.1", "oscPort": 39051,
        "httpPort": ableset.setlist_port, "libraryName": "Hymns", "songPrefixLength": 3 });
    page.send(Method::PUT, "/integrations/ableset/settings", setlist)
        .await;
}
