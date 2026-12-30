//! #851 P4a–P4d: the sermon API over HTTP (spec §11, §12): status codes, the
//! JSON shape (camelCase) and the author / client-IP wiring. The write
//! semantics are pinned at the state level (`presenter-sermons`).

use crate::router::asked::{raw, request, sent, with};
use crate::state::AppState;
use axum::extract::ConnectInfo;
use axum::http::{Method, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_kit::local_today;
use presenter_persistence::SERMON_CONFLICT;
use serde_json::{json, Value};
use std::net::SocketAddr;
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

/// Heb 11:1 cut to `1a` with "Viera" emphasized.
const CUT: &str = "Hebrejom 11:1 (SEB)\n#Viera# je zárukou toho, v čo dúfame";

async fn new_sermon(state: &AppState) -> String {
    let body = json!({ "serviceDate": local_today(), "defaultTranslation": "slk-seb" });
    let (status, sermon) = raw(state, Method::POST, "/bible/sermons", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{sermon}");
    sermon["id"].as_str().expect("id").to_string()
}

async fn write(state: &AppState, id: &str, revision: i64, text: &str) -> Value {
    let uri = format!("/bible/sermons/{id}/text");
    let body = json!({ "expectedRevision": revision, "text": text });
    let (status, sermon) = raw(state, Method::PUT, &uri, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{sermon}");
    sermon
}

/// A state with one sermon dated today holding `CUT` (revision 1); returns the
/// sermon id.
async fn with_a_sermon() -> (AppState, String) {
    let state = seeded_state().await;
    let id = new_sermon(&state).await;
    write(&state, &id, 0, CUT).await;
    (state, id)
}

#[tokio::test]
async fn the_reads_answer_camel_case_json() {
    let (state, id) = with_a_sermon().await;

    let (status, list) = raw(&state, Method::GET, "/bible/sermons", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["today"], json!(local_today()));
    assert!(list["defaultServiceDate"].is_string());
    assert_eq!(list["sermons"][0]["id"], id.as_str());
    assert_eq!(list["sermons"][0]["placeCount"], 1);
    assert_eq!(list["sermons"][0]["slideCount"], 1);
    let (status, sermon) = raw(&state, Method::GET, &format!("/bible/sermons/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sermon["revision"], 1);
    assert_eq!(sermon["text"], CUT);
    assert_eq!(sermon["defaultTranslation"], "slk-seb");
    assert_eq!(sermon["secondaryTranslation"], Value::Null);
    assert_eq!(
        sermon["places"][0],
        json!({
            "label": "Hebrejom 11:1a (SEB)", "translation": "slk-seb", "bookCode": "HEB",
            "chapter": 11, "verseStart": 1, "verseEnd": 1, "verseBefore": null,
            "verseAfter": null, "bibleText": false,
        })
    );
    let slide = &sermon["slides"][0];
    assert_eq!(slide["mainText"], "1. VIERA je zárukou toho, v čo dúfame");
    assert_eq!(slide["mainReference"], "Hebrejom 11:1a (SEB)");
    assert_eq!(slide["place"], 0);
    let (status, today) = raw(&state, Method::GET, "/bible/sermons/today", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(today[0]["id"], id.as_str());
}

#[tokio::test]
async fn an_unknown_sermon_is_404_and_a_bad_id_400() {
    let state = seeded_state().await;

    let unknown = format!("/bible/sermons/{}", Uuid::new_v4());
    let (status, _) = raw(&state, Method::GET, &unknown, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = raw(&state, Method::GET, "/bible/sermons/not-a-uuid", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, today) = raw(&state, Method::GET, "/bible/sermons/today", None).await;
    assert_eq!((status, today), (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn identity_trusts_a_verified_access_login_only_from_the_tunnel() {
    let state = seeded_state().await;
    let token = crate::access::test_support::token("preacher@example.org");
    let header = [("cf-access-jwt-assertion", token.as_str())];

    let (status, tunnel) = sent(
        &state,
        with(request(Method::GET, "/bible/study/identity", None), &header),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tunnel, json!({ "email": "preacher@example.org" }));
    let spoofed = [("cf-access-authenticated-user-email", "preacher@example.org")];
    let (_, body) = sent(
        &state,
        with(
            request(Method::GET, "/bible/study/identity", None),
            &spoofed,
        ),
    )
    .await;
    assert_eq!(body, json!({ "email": null }));
    let mut lan = with(request(Method::GET, "/bible/study/identity", None), &header);
    let peer: SocketAddr = "192.0.2.7:40000".parse().expect("peer");
    lan.extensions_mut().insert(ConnectInfo(peer));
    let (_, body) = sent(&state, lan).await;
    assert_eq!(body, json!({ "email": null }));
}

// ---- #851 P4b: create, delete, the slide guard, `sermonDate` -------------------

#[tokio::test]
async fn create_records_the_author_and_delete_is_204_then_404() {
    let state = seeded_state().await;
    let token = crate::access::test_support::token("Preacher@Example.org");
    let headers = [
        ("cf-access-jwt-assertion", token.as_str()),
        ("x-forwarded-for", "203.0.113.9"),
    ];
    let body = json!({ "serviceDate": local_today(), "defaultTranslation": "slk-seb",
        "secondaryTranslation": null });

    let (status, created) = sent(
        &state,
        with(
            request(Method::POST, "/bible/sermons", Some(body.to_string())),
            &headers,
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["authorEmail"], "preacher@example.org");
    assert_eq!(created["revision"], 0);
    assert_eq!(
        (&created["text"], &created["places"]),
        (&json!(""), &json!([]))
    );
    let uri = format!("/bible/sermons/{}", created["id"].as_str().expect("id"));
    let (status, _) = raw(&state, Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = raw(&state, Method::GET, &uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let nlt = json!({ "defaultTranslation": "eng-nlt" });
    let (status, refused) = raw(&state, Method::POST, "/bible/sermons", Some(nlt)).await;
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
        .preparation()
        .change_preferences(presenter_core::BiblePreferencesDraft {
            secondary_translation: Some("slk-seb".to_string()),
            ..Default::default()
        })
        .await
        .expect("preferences");
    let plain = json!({ "defaultTranslation": "slk-seb" });
    let (status, created) = raw(&state, Method::POST, "/bible/sermons", Some(plain)).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["secondaryTranslation"], Value::Null);
    let null = json!({ "defaultTranslation": "slk-seb", "secondaryTranslation": null });
    let (status, created) = raw(&state, Method::POST, "/bible/sermons", Some(null)).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["secondaryTranslation"], Value::Null);
    let picked = json!({ "defaultTranslation": "slk-seb", "secondaryTranslation": "slk-seb" });
    let (status, created) = raw(&state, Method::POST, "/bible/sermons", Some(picked)).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["secondaryTranslation"], "slk-seb");
}

/// #1150 (owner 27.12.2026): the preacher parts his topics by empty slides, and
/// Presenter's own slide editor changes a sermon like any other presentation.
#[tokio::test]
async fn the_slide_editor_changes_a_sermon() {
    let (state, id) = with_a_sermon().await;
    let uri = format!("/bible/presentations/{id}");
    let (_, before) = raw(&state, Method::GET, &uri, None).await;
    let slide_id = before["slides"][0]["id"].as_str().expect("slide id");
    let slide_uri = format!("{uri}/slides/{slide_id}");

    let text = json!({ "bibleMain": "1. VIERA je zárukou", "bibleTranslation": "",
        "bibleMainReference": "", "bibleTranslationReference": "" });
    let (status, edited) = raw(&state, Method::PATCH, &slide_uri, Some(text)).await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["bibleMain"], "1. VIERA je zárukou");
    assert_eq!(edited["bibleMainReference"], "Hebrejom 11:1a (SEB)");

    let empty = json!({ "slides": [{ "bibleMain": "", "bibleTranslation": "",
        "bibleMainReference": "", "bibleTranslationReference": "" }] });
    let append = format!("{uri}/append");
    let (status, longer) = raw(&state, Method::POST, &append, Some(empty)).await;
    assert_eq!(status, StatusCode::OK, "{longer}");
    assert_eq!(longer["slides"][0]["bibleMain"], "1. VIERA je zárukou");
    assert_eq!(longer["slides"][1]["bibleMain"], "");

    let rename = json!({ "name": "Premenovaná" });
    let (status, _) = raw(&state, Method::PATCH, &uri, Some(rename)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = raw(&state, Method::GET, "/bible/presentations", None).await;
    assert_eq!(list[0]["name"], "Premenovaná");
    assert_eq!(list[0]["sermonDate"], json!(local_today()));
}

/// An empty slide is the pause between two topics: shown, it takes the verse
/// off the wall.
#[tokio::test]
async fn an_empty_slide_clears_the_wall() {
    let (state, id) = with_a_sermon().await;
    let sermon = write(&state, &id, 1, &format!("{CUT}\n\n\nTéma")).await;
    let show = |index: usize| {
        let slide = sermon["slides"][index]["id"].as_str().expect("slide id");
        let uri = format!("/bible/presentations/{id}/slides/{slide}/trigger");
        let state = state.clone();
        async move {
            let (status, _) = raw(&state, Method::POST, &uri, None).await;
            assert_eq!(status, StatusCode::OK);
            raw(&state, Method::GET, "/bible/active-slide", None)
                .await
                .1
        }
    };
    assert_eq!(show(0).await["mainReference"], "Hebrejom 11:1a (SEB)");
    assert_eq!(show(1).await, Value::Null);
    assert_eq!(show(2).await["mainText"], "Téma");
}

// ---- the writes of the preacher's page -------------------------------------------

#[tokio::test]
async fn a_passage_and_the_bibles_words_over_http() {
    let state = seeded_state().await;
    let id = new_sermon(&state).await;
    let passage = json!({ "expectedRevision": 0, "translation": "slk-seb", "bookCode": "HEB",
        "chapter": 11, "verseStart": 1, "verseEnd": 1, "text": "moje znenie" });
    let uri = format!("/bible/sermons/{id}/passages");
    let (status, added) = raw(&state, Method::POST, &uri, Some(passage)).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(added["text"], "Hebrejom 11:1 (SEB)\nmoje znenie");

    let place = format!("/bible/sermons/{id}/places/0");
    let more = json!({ "expectedRevision": 1, "change": { "oneMoreVerse": "before" } });
    let (status, body) = raw(&state, Method::POST, &place, Some(more)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["message"], "Ďalší verš sa pridať nedá");
    let bible = json!({ "expectedRevision": 1,
        "change": { "bibleText": { "translation": "slk-seb" } } });
    let (status, whole) = raw(&state, Method::POST, &place, Some(bible)).await;
    assert_eq!(status, StatusCode::OK, "{whole}");
    assert_eq!(whole["text"], format!("Hebrejom 11:1 (SEB)\n{HEB_11_1}"));
    assert_eq!(whole["places"][0]["bibleText"], true);
}

#[tokio::test]
async fn refusals_are_422_409_and_404() {
    let state = seeded_state().await;
    let id = new_sermon(&state).await;
    let uri = format!("/bible/sermons/{id}/passages");
    let nlt = json!({ "expectedRevision": 0, "translation": "eng-nlt", "bookCode": "HEB",
        "chapter": 11, "verseStart": 1, "verseEnd": 1 });
    let (status, body) = raw(&state, Method::POST, &uri, Some(nlt)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body["message"],
        "NLT sa do kázne neukladá — vyber iný preklad"
    );
    let stale = json!({ "expectedRevision": 7, "text": "iné" });
    let uri = format!("/bible/sermons/{id}/text");
    let (status, body) = raw(&state, Method::PUT, &uri, Some(stale)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["message"], SERMON_CONFLICT);
    let bible = json!({ "expectedRevision": 0,
        "change": { "bibleText": { "translation": null } } });
    let uri = format!("/bible/sermons/{id}/places/0");
    let (status, _) = raw(&state, Method::POST, &uri, Some(bible)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn title_and_slides_made_again_answer_the_whole_sermon() {
    let (state, id) = with_a_sermon().await;
    let uri = format!("/bible/sermons/{id}");
    let rename = json!({ "expectedRevision": 1, "title": "Viera", "secondaryTranslation": null });
    let (status, renamed) = raw(&state, Method::PATCH, &uri, Some(rename)).await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["title"], "Viera");
    let again = json!({ "expectedRevision": 2 });
    let uri = format!("{uri}/regenerate");
    let (status, regenerated) = raw(&state, Method::POST, &uri, Some(again)).await;
    assert_eq!(status, StatusCode::OK, "{regenerated}");
    assert_eq!(regenerated["revision"], 3);
    assert_eq!(regenerated["slides"], renamed["slides"]);
}

/// #850 B2d: "Táto bohoslužba" leaves a sermon's slide out (its text is the
/// preacher's cut, a chip would preview the whole verse) and keeps the slide
/// of an ordinary presentation, whichever device showed it.
#[tokio::test]
async fn shown_today_keeps_a_plain_presentation_slide_but_never_a_sermons() {
    let (state, id) = with_a_sermon().await;
    let (_, sermon) = raw(&state, Method::GET, &format!("/bible/sermons/{id}"), None).await;
    let slide = sermon["slides"][0]["id"].as_str().expect("slide id");
    let uri = format!("/bible/presentations/{id}/slides/{slide}/trigger");
    let (status, _) = raw(&state, Method::POST, &uri, None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, shown) = raw(&state, Method::GET, "/bible/shown-today", None).await;
    assert_eq!(shown, json!([]));

    let (_, plain) = raw(
        &state,
        Method::POST,
        "/bible/presentations",
        Some(json!({ "name": "Obyčajná" })),
    )
    .await;
    let plain_id = plain["id"].as_str().expect("presentation id");
    let bible = json!({
        "translationCode": "slk-seb", "book": "Hebrejom", "bookCode": "HEB", "bookNumber": 58,
        "chapter": 11, "verses": [{ "start": 1, "end": 1 }],
    });
    let (status, appended) = raw(
        &state,
        Method::POST,
        &format!("/bible/presentations/{plain_id}/append"),
        Some(json!({ "slides": [{
            "bibleMain": HEB_11_1, "bibleTranslation": "",
            "bibleMainReference": "Hebrejom 11:1 (SEB)",
            "metadata": { "bible": bible },
        }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{appended}");
    let slide = appended["slides"][0]["id"].as_str().expect("slide id");
    let uri = format!("/bible/presentations/{plain_id}/slides/{slide}/trigger");
    let (status, _) = raw(&state, Method::POST, &uri, None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, shown) = raw(&state, Method::GET, "/bible/shown-today", None).await;
    assert_eq!(shown[0]["label"], "Hebrejom 11:1");
    assert_eq!(shown[0]["bookCode"], "HEB");
}

/// #917, #1150: the operator console adds, orders and deletes a sermon's
/// slides like any other presentation's.
#[tokio::test]
async fn the_console_adds_orders_and_deletes_a_sermons_slides() {
    let (state, id) = with_a_sermon().await;
    let uri = format!("/bible/presentations/{id}");
    let slides = |answer: &Value| -> Vec<(String, String)> {
        let all = answer["slides"].as_array().expect("slides").iter();
        all.map(|slide| {
            let text = |name: &str| slide[name].as_str().expect("text").to_string();
            (text("id"), text("bibleMainReference"))
        })
        .collect()
    };
    let (_, before) = raw(&state, Method::GET, &uri, None).await;
    let first = slides(&before).remove(0).0;
    let bible = json!({
        "translationCode": "slk-seb", "book": "Hebrejom", "bookCode": "HEB", "bookNumber": 58,
        "chapter": 11, "verses": [{ "start": 1, "end": 1 }],
    });
    let sent = json!({ "after": first, "slides": [
        { "bibleMain": "", "bibleTranslation": "" },
        { "bibleMain": HEB_11_1, "bibleTranslation": "", "metadata": { "bible": bible } },
    ] });
    let append = format!("{uri}/append");
    let (status, longer) = raw(&state, Method::POST, &append, Some(sent)).await;
    assert_eq!(status, StatusCode::OK, "{longer}");
    let all = slides(&longer);
    let named: Vec<&str> = all
        .iter()
        .map(|(_, reference)| reference.as_str())
        .collect();
    assert_eq!(named, ["Hebrejom 11:1a (SEB)", "", "Hebrejom 11:1 (SEB)"]);

    let order = json!({ "slideIds": [all[2].0, all[1].0, all[0].0] });
    let reorder = format!("{uri}/slides/reorder");
    let (status, ordered) = raw(&state, Method::POST, &reorder, Some(order)).await;
    assert_eq!(status, StatusCode::OK, "{ordered}");
    let turned: Vec<_> = all.iter().rev().cloned().collect();
    assert_eq!(slides(&ordered), turned);

    let delete = format!("{uri}/slides/{}", all[2].0);
    let (status, left) = raw(&state, Method::DELETE, &delete, None).await;
    assert_eq!(status, StatusCode::OK, "{left}");
    assert_eq!(slides(&left), turned[1..]);
    let (_, sermon) = raw(&state, Method::GET, &format!("/bible/sermons/{id}"), None).await;
    assert_eq!(sermon["text"], format!("\n\n{CUT}"));

    let unknown = json!({ "after": all[2].0, "slides": [
        { "bibleMain": "", "bibleTranslation": "" },
    ] });
    let (status, _) = raw(&state, Method::POST, &append, Some(unknown)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
