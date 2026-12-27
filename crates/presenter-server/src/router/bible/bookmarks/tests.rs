//! #915: the bookmark API over HTTP — status codes, the camelCase shape and
//! whose list a request reaches. The rules are pinned in
//! `state/study_bookmarks/tests.rs`.

use crate::access::test_support;
use crate::router::asked::{request, sent};
use crate::state::AppState;
use axum::extract::ConnectInfo;
use axum::http::{HeaderValue, Method, StatusCode};
use presenter_core::bible::BibleIngestionBatch;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::LazyLock;

/// A verified Access login of the preacher (#915: the e-mail header alone counts for nothing).
static TOKEN: LazyLock<String> = LazyLock::new(|| test_support::token("Preacher@Example.org"));

fn email() -> (&'static str, &'static str) {
    ("cf-access-jwt-assertion", TOKEN.as_str())
}

async fn state() -> AppState {
    let mut state = AppState::in_memory().await.expect("state");
    state.set_access_identity(test_support::identity());
    let seb = BibleTranslation::new("slk-seb", "Slovenský ekumenický preklad", "sk");
    let passages = (1..=4)
        .map(|verse| {
            let reference = BibleReference::new_with_code("Hebrejom", "HEB", 58, 11, verse, verse)
                .expect("reference");
            BiblePassage::new(reference, seb.clone(), format!("verš {verse}"))
        })
        .collect();
    let batch = BibleIngestionBatch::new(seb, passages).expect("batch");
    state
        .repository()
        .replace_bible_translation_passages(&batch)
        .await
        .expect("seed");
    state
}

/// A request from the tunnel (no peer) or, with `lan`, from a LAN peer.
async fn call(
    state: &AppState,
    method: Method,
    uri: &str,
    body: Option<Value>,
    headers: &[(&'static str, &'static str)],
    lan: bool,
) -> (StatusCode, Value) {
    let mut request = request(method, uri, body.map(|body| body.to_string()));
    for (name, value) in headers {
        let value = HeaderValue::from_static(value);
        request.headers_mut().insert(*name, value);
    }
    if lan {
        let peer: SocketAddr = "192.0.2.7:40000".parse().expect("peer");
        request.extensions_mut().insert(ConnectInfo(peer));
    }
    sent(state, request).await
}

fn heb(verse: u16) -> Value {
    json!({ "name": "Kázeň", "translation": "slk-seb", "bookCode": "HEB", "chapter": 11, "verse": verse })
}

async fn list(state: &AppState, headers: &[(&'static str, &'static str)], lan: bool) -> Value {
    let (status, list) = call(
        state,
        Method::GET,
        "/bible/study/bookmarks",
        None,
        headers,
        lan,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list
}

fn verses(list: &Value) -> Vec<i64> {
    list.as_array()
        .expect("array")
        .iter()
        .map(|row| row["verse"].as_i64().expect("verse"))
        .collect()
}

#[tokio::test]
async fn save_list_edit_extend_and_delete_answer_camel_case_newest_first() {
    let state = state().await;
    let (status, made) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks",
        Some(heb(4)),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    assert_eq!(made["name"], "Kázeň");
    assert_eq!(made["translation"], "slk-seb");
    assert_eq!(made["bookCode"], "HEB");
    assert_eq!(made["book"], "Hebrejom");
    assert_eq!(
        (made["chapter"].clone(), made["verse"].clone()),
        (json!(11), json!(4))
    );
    // A write answers no text; the list carries it.
    assert_eq!(made["text"], Value::Null);
    let mut ids = vec![made["id"].as_i64().expect("id")];
    for verse in [1, 2] {
        let (_, row) = call(
            &state,
            Method::POST,
            "/bible/study/bookmarks",
            Some(heb(verse)),
            &[email()],
            false,
        )
        .await;
        ids.push(row["id"].as_i64().expect("id"));
    }
    let shown = list(&state, &[email()], false).await;
    assert_eq!(verses(&shown), [2, 1, 4]);
    assert_eq!(shown[2]["text"], "verš 4");
    assert_eq!(shown[2]["id"], made["id"]);

    // The reader's own text (#1110), then one more verse after the place.
    let (status, _) = call(
        &state,
        Method::PUT,
        "/bible/study/bookmarks/text",
        Some(json!({ "id": ids[2], "text": "môj #text#" })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let shown = list(&state, &[email()], false).await;
    assert_eq!(shown[0]["edited"], "môj #text#");
    assert_eq!(shown[0]["text"], "verš 2");
    assert_eq!(shown[0]["textTranslation"], "slk-seb");
    assert_eq!(shown[0]["verseBefore"], 1);
    assert_eq!(shown[0]["verseAfter"], 3);
    let (status, grown) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks/extend",
        Some(json!({ "id": ids[2], "side": "after" })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{grown}");
    assert_eq!(grown["verseEnd"], 3);
    assert_eq!(grown["edited"], "2 môj #text#\n3 verš 3");
    assert_eq!(grown["text"], "2 verš 2\n3 verš 3");

    // Delete two at once: each with its old index, ascending.
    let (status, deleted) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks/delete",
        Some(json!({ "ids": [ids[1], ids[0]] })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deleted}");
    assert_eq!(deleted[0]["index"], 1);
    assert_eq!(deleted[0]["bookmark"]["verse"], 1);
    assert_eq!(deleted[1]["index"], 2);
    assert_eq!(deleted[1]["bookmark"]["verse"], 4);
    assert_eq!(verses(&list(&state, &[email()], false).await), [2]);
    let (status, _) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks/delete",
        Some(json!({ "ids": [ids[0]] })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The rename / move route is gone (#951).
    let (status, _) = call(
        &state,
        Method::PATCH,
        &format!("/bible/study/bookmarks/{}", ids[2]),
        Some(json!({ "name": "x" })),
        &[email()],
        false,
    )
    .await;
    assert!(
        status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED,
        "{status}"
    );
}

#[tokio::test]
async fn the_lan_has_its_own_shared_list_and_cannot_reach_a_tunnel_list() {
    let state = state().await;
    let (_, mine) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks",
        Some(heb(1)),
        &[email()],
        false,
    )
    .await;
    // The LAN may send the header itself: it is not trusted from a LAN peer.
    assert_eq!(list(&state, &[email()], true).await, json!([]));
    let ids = json!({ "ids": [mine["id"]] });
    let (status, _) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks/delete",
        Some(ids),
        &[],
        true,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &state,
        Method::PUT,
        "/bible/study/bookmarks/text",
        Some(json!({ "id": mine["id"], "text": "cudzie" })),
        &[],
        true,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, shared) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks",
        Some(heb(2)),
        &[],
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let lan = list(&state, &[], true).await;
    assert_eq!(lan[0]["id"], shared["id"]);
    assert_eq!(lan.as_array().map(Vec::len), Some(1));
    let tunnel = list(&state, &[email()], false).await;
    assert_eq!(tunnel[0]["id"], mine["id"]);
    assert_eq!(tunnel.as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn a_refusal_is_422_with_the_slovak_sentence() {
    let state = state().await;
    let cases = [
        (
            json!({ "name": " ", "translation": "slk-seb", "bookCode": "HEB", "chapter": 11, "verse": 1 }),
            "Záložka potrebuje názov",
        ),
        (
            json!({ "name": "x", "translation": "slk-seb", "bookCode": "HEB", "chapter": 11, "verse": 9 }),
            "Hebrejom 11:9 v preklade SEB nie je",
        ),
        (
            json!({ "name": "x", "translation": "slk-seb", "bookCode": "QQQ", "chapter": 1, "verse": 1 }),
            "Neznáma kniha QQQ",
        ),
    ];
    for (body, message) in cases {
        let (status, answer) = call(
            &state,
            Method::POST,
            "/bible/study/bookmarks",
            Some(body),
            &[],
            true,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
        assert_eq!(answer["message"], message);
    }
    let (status, answer) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks/delete",
        Some(json!({ "ids": [] })),
        &[],
        true,
    )
    .await;
    assert_eq!(
        (status, answer["message"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("Nie je čo zmazať"))
    );
}

/// #952: a folder over HTTP — create, its own list, rename, delete with its
/// bookmarks; the default folder (no `folder`) keeps the rest.
#[tokio::test]
async fn folders_hold_their_own_list_and_a_delete_takes_it_whole() {
    let state = state().await;
    let folders = "/bible/study/bookmark-folders";
    let (status, viera) = call(
        &state,
        Method::POST,
        folders,
        Some(json!({ "name": " Viera " })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{viera}");
    assert_eq!(viera["name"], "Viera");
    assert_eq!(viera["count"], 0);
    let id = viera["id"].as_i64().expect("id");

    let mut in_folder = heb(2);
    in_folder["folder"] = json!(id);
    let (status, made) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks",
        Some(in_folder),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let (status, _) = call(
        &state,
        Method::POST,
        "/bible/study/bookmarks",
        Some(heb(3)),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(verses(&list(&state, &[email()], false).await), [3]);
    let (status, shown) = call(
        &state,
        Method::GET,
        &format!("/bible/study/bookmarks?folder={id}"),
        None,
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(verses(&shown), [2]);
    assert_eq!(shown[0]["text"], "verš 2");

    let (status, renamed) = call(
        &state,
        Method::PUT,
        &format!("{folders}/{id}"),
        Some(json!({ "name": "Viera a nádej" })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["name"], "Viera a nádej");

    let (status, listed) = call(&state, Method::GET, folders, None, &[email()], false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        listed,
        json!({
            "defaultCount": 1,
            "folders": [{ "id": id, "name": "Viera a nádej", "count": 1 }]
        })
    );

    let (status, gone) = call(
        &state,
        Method::POST,
        &format!("{folders}/delete"),
        Some(json!({ "id": id })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{gone}");
    assert_eq!(gone["count"], 1);
    let (status, listed) = call(&state, Method::GET, folders, None, &[email()], false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["folders"], json!([]));
    let (status, _) = call(
        &state,
        Method::GET,
        &format!("/bible/study/bookmarks?folder={id}"),
        None,
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(verses(&list(&state, &[email()], false).await), [3]);
}

/// #952: a folder of another reader is 404 for every use; the LAN has its own.
#[tokio::test]
async fn another_readers_folder_is_404() {
    let state = state().await;
    let folders = "/bible/study/bookmark-folders";
    let (_, mine) = call(
        &state,
        Method::POST,
        folders,
        Some(json!({ "name": "Moje" })),
        &[email()],
        false,
    )
    .await;
    let id = mine["id"].as_i64().expect("id");
    // The LAN (nobody) does not see it and cannot touch it.
    let (status, listed) = call(&state, Method::GET, folders, None, &[], true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["folders"], json!([]));
    let mut into = heb(1);
    into["folder"] = json!(id);
    for (method, uri, body) in [
        (
            Method::GET,
            format!("/bible/study/bookmarks?folder={id}"),
            None,
        ),
        (
            Method::POST,
            "/bible/study/bookmarks".to_string(),
            Some(into),
        ),
        (
            Method::PUT,
            "/bible/study/bookmarks/text".to_string(),
            Some(json!({ "id": 1, "folder": id })),
        ),
        (
            Method::PUT,
            format!("{folders}/{id}"),
            Some(json!({ "name": "Cudzie" })),
        ),
        (
            Method::POST,
            format!("{folders}/delete"),
            Some(json!({ "id": id })),
        ),
    ] {
        let (status, answer) = call(&state, method.clone(), &uri, body, &[], true).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {answer}");
    }
    // A folder order that is not the whole list is a stale 409.
    let (status, _) = call(
        &state,
        Method::PUT,
        &format!("{folders}/order"),
        Some(json!({ "ids": [] })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = call(
        &state,
        Method::PUT,
        &format!("{folders}/order"),
        Some(json!({ "ids": [id] })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, listed) = call(&state, Method::GET, folders, None, &[email()], false).await;
    assert_eq!(listed["folders"][0]["name"], "Moje");
}

/// A folder's name in use (case-blind) is 409, an empty one 422.
#[tokio::test]
async fn a_folder_name_in_use_is_409_and_an_empty_one_422() {
    let state = state().await;
    let folders = "/bible/study/bookmark-folders";
    let (status, made) = call(
        &state,
        Method::POST,
        folders,
        Some(json!({ "name": "Viera a nádej" })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let (status, _) = call(
        &state,
        Method::POST,
        folders,
        Some(json!({ "name": "viera A NÁDEJ" })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, refusal) = call(
        &state,
        Method::POST,
        folders,
        Some(json!({ "name": "  " })),
        &[email()],
        false,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refusal["message"], "Priečinok potrebuje názov");
}
