//! #851 P4a–P4d: the sermon API over HTTP (spec §11, §12): status codes, the
//! JSON shape (camelCase) and the author / client-IP wiring. The write
//! semantics are pinned at the state level (`state/sermons/tests.rs`).

use crate::router::build_router;
use crate::state::sermons::local_today;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::Router;
use chrono::Utc;
use presenter_core::bible::sermon::SourceVerse;
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_persistence::{NewSermon, SermonItemRecord, SermonWrite};
use serde_json::{json, Value};
use std::net::SocketAddr;
use tower::ServiceExt;
use uuid::Uuid;

const HEB_11_1: &str = "Viera je zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,";

/// An in-memory state with SEB Heb 11:1.
async fn seeded_state() -> AppState {
    let mut state = AppState::in_memory().await.expect("state");
    state.set_access_identity(crate::access::test_support::identity());
    let seb = BibleTranslation::new("slk-seb", "Slovenský ekumenický preklad", "sk");
    let reference =
        BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, 1, 1).expect("reference");
    let passage = BiblePassage::new(reference, seb.clone(), HEB_11_1.to_string());
    let batch = BibleIngestionBatch::new(seb, vec![passage]).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
    state
}

async fn app() -> Router {
    build_router(seeded_state().await)
}

const CUT: &str = "#Viera# je zárukou toho, v čo dúfame";

/// The app with one sermon dated today holding Heb 11:1 cut to `1a` with
/// "Viera" emphasized, its slides generated; returns the sermon id.
async fn app_with_sermon() -> (Router, String) {
    let state = seeded_state().await;
    let new = NewSermon {
        title: "Kázeň".to_string(),
        service_date: local_today(),
        default_translation_code: "slk-seb".to_string(),
        secondary_translation_code: None,
        author_email: None,
    };
    let created = state
        .repository()
        .create_sermon(&new)
        .await
        .expect("create");
    let item = SermonItemRecord {
        id: Uuid::new_v4(),
        translation_code: "slk-seb".to_string(),
        book_code: "HEB".to_string(),
        book_number: 58,
        book_name: "Hebrejom".to_string(),
        chapter: 11,
        verse_start: 1,
        verse_end: 1,
        source: vec![SourceVerse {
            verse: 1,
            text: HEB_11_1.to_string(),
        }],
        edited: Some(CUT.to_string()),
        slide_count: 0,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    let write = SermonWrite {
        expected_revision: 0,
        title: "Kázeň".to_string(),
        service_date: local_today(),
        secondary_translation_code: None,
        items: vec![item],
        slides: Vec::new(),
    };
    state
        .repository()
        .save_sermon_change(created.id, &write)
        .await
        .expect("seed write");
    state.regenerate_future_sermons(local_today()).await;
    (build_router(state), created.id.to_string())
}

/// Send `method uri` (JSON `body`, extra `headers`); the status and the JSON
/// body (`Value::Null` for an empty one).
async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = match body {
        Some(json) => builder
            .header("content-type", "application/json")
            .body(Body::from(json.to_string())),
        None => builder.body(Body::empty()),
    }
    .expect("request");
    let response = app.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn the_reads_answer_camel_case_json() {
    let (app, id) = app_with_sermon().await;

    let (status, list) = call(&app, "GET", "/bible/sermons", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["today"], json!(local_today()));
    assert!(list["defaultServiceDate"].is_string());
    assert_eq!(list["sermons"][0]["id"], id.as_str());
    assert_eq!(list["sermons"][0]["itemCount"], 1);
    assert_eq!(list["sermons"][0]["slideCount"], 1);
    let (status, sermon) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sermon["revision"], 2);
    assert_eq!(sermon["defaultTranslation"], "slk-seb");
    assert_eq!(sermon["secondaryTranslation"], Value::Null);
    let item = &sermon["items"][0];
    assert_eq!(item["label"], "Hebrejom 11:1a (SEB)");
    assert_eq!(item["book"], "Hebrejom");
    assert_eq!(item["source"][0]["text"], HEB_11_1);
    assert_eq!(item["edited"], CUT);
    assert_eq!(item["verseBefore"], Value::Null);
    assert_eq!(
        item["renderedText"],
        "1. VIERA je zárukou toho, v čo dúfame"
    );
    assert_eq!(item["sourceChanged"], false);
    let slide = &sermon["slides"][0];
    assert_eq!(slide["mainText"], "1. VIERA je zárukou toho, v čo dúfame");
    assert_eq!(slide["mainReference"], "Hebrejom 11:1a (SEB)");
    assert_eq!(slide["itemId"], item["id"]);
    assert_eq!(item["slideIds"][0], slide["id"]);
    let (status, today) = call(&app, "GET", "/bible/sermons/today", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(today[0]["id"], id.as_str());
}

#[tokio::test]
async fn an_unknown_sermon_is_404_and_a_bad_id_400() {
    let app = app().await;

    let unknown = format!("/bible/sermons/{}", Uuid::new_v4());
    let (status, _) = call(&app, "GET", &unknown, None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(&app, "GET", "/bible/sermons/not-a-uuid", None, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, today) = call(&app, "GET", "/bible/sermons/today", None, &[]).await;
    assert_eq!((status, today), (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn identity_trusts_a_verified_access_login_only_from_the_tunnel() {
    let app = app().await;
    let token = crate::access::test_support::token("preacher@example.org");
    let header = [("cf-access-jwt-assertion", token.as_str())];

    let (status, tunnel) = call(&app, "GET", "/bible/study/identity", None, &header).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tunnel, json!({ "email": "preacher@example.org" }));
    let spoofed = [("cf-access-authenticated-user-email", "preacher@example.org")];
    let (_, body) = call(&app, "GET", "/bible/study/identity", None, &spoofed).await;
    assert_eq!(body, json!({ "email": null }));
    let mut lan = Request::builder()
        .uri("/bible/study/identity")
        .header(header[0].0, header[0].1)
        .body(Body::empty())
        .expect("request");
    let peer: SocketAddr = "192.0.2.7:40000".parse().expect("peer");
    lan.extensions_mut().insert(ConnectInfo(peer));
    let response = app.clone().oneshot(lan).await.expect("response");
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let body: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(body, json!({ "email": null }));
}

// ---- #851 P4b: create, delete, the slide guard, `sermonDate` -------------------

#[tokio::test]
async fn create_records_the_author_and_delete_is_204_then_404() {
    let app = app().await;
    let token = crate::access::test_support::token("Preacher@Example.org");
    let headers = [
        ("cf-access-jwt-assertion", token.as_str()),
        ("x-forwarded-for", "203.0.113.9"),
    ];
    let body = json!({ "serviceDate": local_today(), "defaultTranslation": "slk-seb",
        "secondaryTranslation": null });

    let (status, created) = call(&app, "POST", "/bible/sermons", Some(body), &headers).await;

    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["authorEmail"], "preacher@example.org");
    assert_eq!(created["revision"], 0);
    assert_eq!(created["items"], json!([]));
    let uri = format!("/bible/sermons/{}", created["id"].as_str().expect("id"));
    let (status, _) = call(&app, "DELETE", &uri, None, &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, "GET", &uri, None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let nlt = json!({ "defaultTranslation": "eng-nlt" });
    let (status, refused) = call(&app, "POST", "/bible/sermons", Some(nlt), &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        refused["message"],
        "NLT sa do kázne neukladá — vyber iný preklad"
    );
}

/// #937: an absent `secondaryTranslation` is no second language even while
/// the Bible preference names one; a named one is kept.
#[tokio::test]
async fn create_takes_a_secondary_only_when_the_request_names_one() {
    let state = seeded_state().await;
    state
        .set_bible_preferences(
            presenter_core::BiblePreferences::default()
                .with_secondary_translation(Some("slk-seb".to_string())),
        )
        .await
        .expect("preferences");
    let app = build_router(state);
    let plain = json!({ "defaultTranslation": "slk-seb" });
    let (status, created) = call(&app, "POST", "/bible/sermons", Some(plain), &[]).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["secondaryTranslation"], Value::Null);
    let null = json!({ "defaultTranslation": "slk-seb", "secondaryTranslation": null });
    let (status, created) = call(&app, "POST", "/bible/sermons", Some(null), &[]).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["secondaryTranslation"], Value::Null);
    let picked = json!({ "defaultTranslation": "slk-seb", "secondaryTranslation": "slk-seb" });
    let (status, created) = call(&app, "POST", "/bible/sermons", Some(picked), &[]).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["secondaryTranslation"], "slk-seb");
}

#[tokio::test]
async fn a_sermons_slides_refuse_the_presentation_slide_routes() {
    let (app, id) = app_with_sermon().await;
    let (_, sermon) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    let slide_id = sermon["slides"][0]["id"]
        .as_str()
        .expect("slide id")
        .to_string();
    let slide_uri = format!("/bible/presentations/{id}/slides/{slide_id}");
    // #917: append, delete and reorder map to the items (tests below); only the
    // slide text stays generated.
    let refused = [(
        "PATCH",
        slide_uri.clone(),
        Some(json!({ "bibleMain": "x", "bibleTranslation": "",
            "bibleMainReference": "", "bibleTranslationReference": "" })),
    )];

    for (method, uri, body) in refused {
        let (status, answer) = call(&app, method, &uri, body, &[]).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {uri}: {answer}");
        assert_eq!(
            answer["message"],
            "Slajdy kázne sa generujú z jej položiek — upravuje sa v /ui/study"
        );
    }
    let rename = json!({ "name": "Premenovaná" });
    let uri = format!("/bible/presentations/{id}");
    let (status, _) = call(&app, "PATCH", &uri, Some(rename), &[]).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "rename stays allowed");
    let (_, list) = call(&app, "GET", "/bible/presentations", None, &[]).await;
    assert_eq!(list[0]["name"], "Premenovaná");
    assert_eq!(list[0]["sermonDate"], json!(local_today()));
    let (_, detail) = call(&app, "GET", &uri, None, &[]).await;
    assert_eq!(detail["sermonDate"], json!(local_today()));
}

// ---- #851 P4c: add and edit items ----------------------------------------------

async fn new_sermon(app: &Router) -> Value {
    let body = json!({ "serviceDate": local_today(), "defaultTranslation": "slk-seb" });
    let (status, sermon) = call(app, "POST", "/bible/sermons", Some(body), &[]).await;
    assert_eq!(status, StatusCode::OK, "{sermon}");
    sermon
}

#[tokio::test]
async fn add_and_edit_an_item_over_http() {
    let app = app().await;
    let id = new_sermon(&app).await["id"]
        .as_str()
        .expect("id")
        .to_string();
    let items = format!("/bible/sermons/{id}/items");
    let item = json!({ "expectedRevision": 0, "translation": "slk-seb", "bookCode": "HEB",
        "chapter": 11, "verseStart": 1, "verseEnd": 1 });

    let (status, added) = call(&app, "POST", &items, Some(item), &[]).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(added["items"][0]["label"], "Hebrejom 11:1 (SEB)");
    let item_id = added["items"][0]["id"]
        .as_str()
        .expect("item id")
        .to_string();
    let text = json!({ "expectedRevision": 1, "text": CUT });
    let uri = format!("/bible/sermons/{id}/items/{item_id}/text");
    let (status, edited) = call(&app, "PUT", &uri, Some(text), &[]).await;

    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["revision"], 2);
    assert_eq!(edited["items"][0]["label"], "Hebrejom 11:1a (SEB)");
    assert_eq!(
        edited["slides"][0]["mainText"],
        "1. VIERA je zárukou toho, v čo dúfame"
    );
}

#[tokio::test]
async fn a_saved_places_text_and_one_more_verse_over_http() {
    let app = app().await;
    let id = new_sermon(&app).await["id"]
        .as_str()
        .expect("id")
        .to_string();
    let items = format!("/bible/sermons/{id}/items");
    let item = json!({ "expectedRevision": 0, "translation": "slk-seb", "bookCode": "HEB",
        "chapter": 11, "verseStart": 1, "verseEnd": 1, "text": CUT });
    let (status, added) = call(&app, "POST", &items, Some(item), &[]).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(added["items"][0]["edited"], CUT);

    let item_id = added["items"][0]["id"].as_str().expect("item id");
    let extend = json!({ "expectedRevision": 1, "side": "before" });
    let uri = format!("{items}/{item_id}/extend");
    let (status, body) = call(&app, "POST", &uri, Some(extend), &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["message"], "Ďalší verš sa pridať nedá");
}

#[tokio::test]
async fn item_refusals_are_422_409_and_404() {
    let app = app().await;
    let id = new_sermon(&app).await["id"]
        .as_str()
        .expect("id")
        .to_string();
    let items = format!("/bible/sermons/{id}/items");
    let nlt = json!({ "expectedRevision": 0, "translation": "eng-nlt", "bookCode": "HEB",
        "chapter": 11, "verseStart": 1, "verseEnd": 1 });
    let stale = json!({ "expectedRevision": 7, "translation": "slk-seb", "bookCode": "HEB",
        "chapter": 11, "verseStart": 1, "verseEnd": 1 });

    let (status, body) = call(&app, "POST", &items, Some(nlt), &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["message"],
        "NLT sa do kázne neukladá — vyber iný preklad"
    );
    let (status, body) = call(&app, "POST", &items, Some(stale), &[]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["message"], "sermon changed on another device");
    let text = json!({ "expectedRevision": 0, "text": null });
    let missing = format!("/bible/sermons/{id}/items/{}/text", Uuid::new_v4());
    let (status, _) = call(&app, "PUT", &missing, Some(text), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---- #851 P4d: item upkeep, reorder, update, regenerate ---------------------------

#[tokio::test]
async fn upkeep_routes_answer_the_whole_sermon() {
    let (app, id) = app_with_sermon().await;
    let (_, sermon) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    let item_id = sermon["items"][0]["id"]
        .as_str()
        .expect("item id")
        .to_string();
    let item_uri = format!("/bible/sermons/{id}/items/{item_id}");

    let refresh = json!({ "expectedRevision": 2, "refreshSource": true });
    let (status, refreshed) = call(&app, "PATCH", &item_uri, Some(refresh), &[]).await;
    assert_eq!(
        (status, refreshed["revision"].clone()),
        (StatusCode::OK, json!(3))
    );
    assert_eq!(refreshed["items"][0]["edited"], CUT);
    let neither = json!({ "expectedRevision": 3 });
    let (status, _) = call(&app, "PATCH", &item_uri, Some(neither), &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let reorder = json!({ "expectedRevision": 3, "itemIds": [item_id] });
    let uri = format!("/bible/sermons/{id}/items/reorder");
    let (status, reordered) = call(&app, "POST", &uri, Some(reorder), &[]).await;
    assert_eq!(
        (status, reordered["revision"].clone()),
        (StatusCode::OK, json!(4))
    );
    let rename = json!({ "expectedRevision": 4, "title": "Viera", "secondaryTranslation": null });
    let (status, renamed) = call(
        &app,
        "PATCH",
        &format!("/bible/sermons/{id}"),
        Some(rename),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["title"], "Viera");
    let regenerate = json!({ "expectedRevision": 5 });
    let uri = format!("/bible/sermons/{id}/regenerate");
    let (status, regenerated) = call(&app, "POST", &uri, Some(regenerate), &[]).await;
    assert_eq!(
        (status, regenerated["revision"].clone()),
        (StatusCode::OK, json!(6))
    );
    let delete = format!("{item_uri}?expectedRevision=6");
    let (status, emptied) = call(&app, "DELETE", &delete, None, &[]).await;
    assert_eq!(status, StatusCode::OK, "{emptied}");
    assert_eq!(
        (emptied["items"].clone(), emptied["slides"].clone()),
        (json!([]), json!([]))
    );
}

/// #850 B2d: "Táto bohoslužba" leaves a sermon's slide out (its text is the
/// preacher's cut, a chip would preview the whole verse) and keeps the slide
/// of an ordinary presentation, whichever device showed it.
#[tokio::test]
async fn shown_today_keeps_a_plain_presentation_slide_but_never_a_sermons() {
    let (app, id) = app_with_sermon().await;
    let (_, sermon) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    let slide = sermon["slides"][0]["id"].as_str().expect("slide id");
    let uri = format!("/bible/presentations/{id}/slides/{slide}/trigger");
    let (status, _) = call(&app, "POST", &uri, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let (_, shown) = call(&app, "GET", "/bible/shown-today", None, &[]).await;
    assert_eq!(shown, json!([]));

    let (_, plain) = call(
        &app,
        "POST",
        "/bible/presentations",
        Some(json!({ "name": "Obyčajná" })),
        &[],
    )
    .await;
    let plain_id = plain["id"].as_str().expect("presentation id");
    let bible = json!({
        "translationCode": "slk-seb", "book": "Hebrejom", "bookCode": "HEB", "bookNumber": 58,
        "chapter": 11, "verses": [{ "start": 1, "end": 1 }],
    });
    let (status, appended) = call(
        &app,
        "POST",
        &format!("/bible/presentations/{plain_id}/append"),
        Some(json!({ "slides": [{
            "bibleMain": HEB_11_1, "bibleTranslation": "",
            "bibleMainReference": "Hebrejom 11:1 (SEB)",
            "metadata": { "bible": bible },
        }] })),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{appended}");
    let slide = appended["slides"][0]["id"].as_str().expect("slide id");
    let uri = format!("/bible/presentations/{plain_id}/slides/{slide}/trigger");
    let (status, _) = call(&app, "POST", &uri, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let (_, shown) = call(&app, "GET", "/bible/shown-today", None, &[]).await;
    assert_eq!(shown[0]["label"], "Hebrejom 11:1");
    assert_eq!(shown[0]["bookCode"], "HEB");
}

/// #917: the operator console adds verses to a sermon (they become items); a
/// slide that is no verse is a 422 with the reason, never a bare 409.
#[tokio::test]
async fn the_console_adds_verses_to_a_sermon_and_an_empty_slide_gets_a_reason() {
    let (app, id) = app_with_sermon().await;
    let sermon_uri = format!("/bible/sermons/{id}");
    let (_, before) = call(&app, "GET", &sermon_uri, None, &[]).await;
    let items_before = before["items"].as_array().expect("items").len();
    let bible = json!({
        "translationCode": "slk-seb", "book": "Hebrejom", "bookCode": "HEB", "bookNumber": 58,
        "chapter": 11, "verses": [{ "start": 1, "end": 1 }],
    });
    let append = format!("/bible/presentations/{id}/append");
    let (status, appended) = call(
        &app,
        "POST",
        &append,
        Some(json!({ "slides": [{
            "bibleMain": HEB_11_1, "bibleTranslation": "",
            "bibleMainReference": "Hebrejom 11:1 (SEB)",
            "metadata": { "bible": bible },
        }] })),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{appended}");
    let (_, after) = call(&app, "GET", &sermon_uri, None, &[]).await;
    assert_eq!(
        after["items"].as_array().expect("items").len(),
        items_before + 1
    );
    assert_eq!(
        appended["slides"].as_array().expect("slides").len(),
        after["slides"].as_array().expect("slides").len()
    );

    let (status, refused) = call(
        &app,
        "POST",
        &append,
        Some(json!({ "slides": [{ "bibleMain": "", "bibleTranslation": "" }] })),
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert_eq!(
        refused["message"],
        "Do kázne sa pridávajú len verše z Biblie"
    );
}

#[tokio::test]
async fn the_console_reorders_and_deletes_a_sermons_slides_through_its_items() {
    let (app, id) = app_with_sermon().await;
    // A second item (Heb 11:1 again — the fixture holds one verse).
    let (_, current) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    let add = json!({ "expectedRevision": current["revision"], "translation": "slk-seb",
        "bookCode": "HEB", "chapter": 11, "verseStart": 1, "verseEnd": 1 });
    let uri = format!("/bible/sermons/{id}/items");
    let (status, sermon) = call(&app, "POST", &uri, Some(add), &[]).await;
    assert_eq!(status, StatusCode::OK, "{sermon}");
    let first = sermon["items"][0]["slideIds"][0]
        .as_str()
        .expect("slide")
        .to_string();
    let second = sermon["items"][1]["slideIds"][0]
        .as_str()
        .expect("slide")
        .to_string();
    let first_item = sermon["items"][0]["id"].clone();
    let second_item = sermon["items"][1]["id"].clone();

    let reorder = json!({ "slideIds": [second, first] });
    let uri = format!("/bible/presentations/{id}/slides/reorder");
    let (status, answer) = call(&app, "POST", &uri, Some(reorder), &[]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, after) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    assert_eq!(after["items"][0]["id"], second_item);

    // The fixture's first item carries the pastor's cuts: refused with the reason.
    let uri = format!("/bible/presentations/{id}/slides/{first}");
    let (status, answer) = call(&app, "DELETE", &uri, None, &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
    assert_eq!(
        answer["message"],
        "Táto snímka patrí k položke kázne s úpravami alebo s viacerými snímkami — zmaž ju v Štúdiu"
    );

    let uri = format!("/bible/presentations/{id}/slides/{second}");
    let (status, answer) = call(&app, "DELETE", &uri, None, &[]).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, after) = call(&app, "GET", &format!("/bible/sermons/{id}"), None, &[]).await;
    assert_eq!(after["items"].as_array().expect("items").len(), 1);
    assert_eq!(after["items"][0]["id"], first_item);
}
