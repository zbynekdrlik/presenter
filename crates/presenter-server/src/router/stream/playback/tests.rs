//! The addresses of the films, photographs and songs of a folder of Drive. How a
//! folder is mirrored, the crate of the graphics tests.

use crate::router::asked::{asked, bytes_of, raw, request, respond, with};
use crate::state::AppState;
use axum::http::{header, Method, StatusCode};
use axum::response::Response;
use presenter_api::stream::files::{Folder, ReadPlayback};
use presenter_api::stream::scenes::NewScene;
use presenter_core::stream::{ImageFit, SceneKind, StreamElementProps};
use presenter_core::{PlainCopy, PlaybackPlaylist};
use presenter_graphics::StandIn;
use serde_json::json;

const REFRESH: &str = "/stream/api/playback/refresh";
const FOLDER: &str = "1SynthRootFolderZZZZZZZZZZZZZZZZ9";
const PHOTO: &str = "1SynthPhotoAAAAAAAAAAAAAAAAAAAA1";
const FILM: &str = "1SynthClipCCCCCCCCCCCCCCCCCCCCCC3";
const LETTERS: &[u8] = b"0123456789abcdefghij";

/// A server that has this folder already: a photograph and a film with a copy.
async fn server() -> (AppState, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::in_memory_with_files(dir.path()).await.unwrap();
    let photo = StandIn {
        id: PHOTO,
        name: "photo.png",
        mime: "image/png",
        bytes: b"a photograph",
        copy: None,
    };
    let film = StandIn {
        id: FILM,
        name: "film.mp4",
        mime: "video/mp4",
        bytes: LETTERS,
        copy: Some(b"a copy"),
    };
    let playback = &state.graphics().playback;
    playback.has(FOLDER, &[photo, film]).await;
    (state, dir)
}

fn folder(url: &str) -> Folder {
    Folder {
        url: url.to_string(),
    }
}

fn link() -> String {
    format!("https://drive.google.com/drive/folders/{FOLDER}?usp=sharing")
}

async fn playlist(state: &AppState) -> PlaybackPlaylist {
    let list = asked(state, ReadPlayback, (), folder(&link())).await;
    list.unwrap()
}

async fn get(state: &AppState, uri: &str) -> Response {
    respond(state, request(Method::GET, uri, None)).await
}

async fn part(state: &AppState, uri: &str, range: &str) -> Response {
    let request = request(Method::GET, uri, None);
    respond(state, with(request, &[("range", range)])).await
}

#[tokio::test]
async fn a_page_gets_the_files_of_its_list() {
    let (state, _dir) = server().await;
    let list = playlist(&state).await;
    assert_eq!(list.folder_id, FOLDER);
    let names: Vec<_> = list.items.iter().map(|item| &item.name).collect();
    assert_eq!(names, ["photo.png", "film.mp4"]);

    let photo = get(&state, &list.items[0].url).await;
    assert_eq!(photo.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(bytes_of(photo).await, b"a photograph");

    let film = get(&state, &list.items[1].url).await;
    assert_eq!(film.status(), StatusCode::OK);
    assert_eq!(film.headers()[header::CONTENT_TYPE], "video/mp4");
    assert_eq!(film.headers()[header::ACCEPT_RANGES], "bytes");
    assert_eq!(film.headers()[header::CONTENT_LENGTH], "20");
    assert_eq!(bytes_of(film).await, LETTERS);

    // #1188: for a browser without the licensed codecs.
    let PlainCopy::Ready { url } = &list.items[1].copy else {
        panic!("{:?}", list.items[1].copy);
    };
    let copy = get(&state, url).await;
    assert_eq!(copy.headers()[header::CONTENT_TYPE], "video/webm");
    assert_eq!(bytes_of(copy).await, b"a copy");
}

/// A browser moves in a film by its ranges.
#[tokio::test]
async fn a_part_of_a_film_is_sent() {
    let (state, _dir) = server().await;
    let film = format!("/stream/playback/{FOLDER}/{FILM}");
    let some = part(&state, &film, "bytes=2-5").await;
    assert_eq!(some.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(some.headers()[header::CONTENT_RANGE], "bytes 2-5/20");
    assert_eq!(some.headers()[header::CONTENT_LENGTH], "4");
    assert_eq!(bytes_of(some).await, b"2345");

    let past = part(&state, &film, "bytes=40-").await;
    assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(past.headers()[header::CONTENT_RANGE], "bytes */20");
}

#[tokio::test]
async fn only_a_file_of_the_list_is_given_out() {
    let (state, _dir) = server().await;
    for file in [
        // Nobody has it.
        "1SynthFolderBBBBBBBBBBBBBBBBBBBB2",
        "nope",
        // Never joined into a path.
        "manifest.json",
        "..%2F..%2Fpresenter.db",
        // It needs no copy.
        &format!("{PHOTO}/copy"),
    ] {
        let response = get(&state, &format!("/stream/playback/{FOLDER}/{file}")).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{file}");
    }
    let response = get(&state, &format!("/stream/playback/short/{FILM}")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_link_that_is_not_a_drive_folder_is_refused() {
    let (state, _dir) = server().await;
    let elsewhere = folder("https://example.com/x");
    let refused = asked(&state, ReadPlayback, (), elsewhere).await;
    let (status, words) = refused.unwrap_err();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(words.contains("Google Drive"), "{words}");
}

/// Nothing plays the folder yet: the editor asks for the link it has open.
#[tokio::test]
async fn a_new_look_into_a_folder_is_asked_for() {
    let (state, _dir) = server().await;
    assert!(!playlist(&state).await.syncing);
    let ask = Some(json!({ "url": link() }));
    let (status, _) = raw(&state, Method::POST, REFRESH, ask).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(playlist(&state).await.syncing);
    // Into all of them.
    let (status, _) = raw(&state, Method::POST, REFRESH, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
}

/// The words of an element on the way to the server and back: `kind` beside its
/// fields, and what a page leaves out.
#[tokio::test]
async fn an_element_is_written_as_the_pages_write_it() {
    let (state, _dir) = server().await;
    let scene = NewScene {
        name: "Úvod".to_string(),
        kind: SceneKind::Base,
        preset_id: None,
    };
    let scenes = &state.graphics().scenes;
    let scene = scenes.add("stream", scene).await.unwrap().id;
    let mut element = json!({
        "kind": "playback",
        "source_url": link(),
        "fit": "cover",
        "frame": { "xPct": 5, "yPct": 5, "wPct": 40, "hPct": 40 },
        "opacity": 0.9
    });
    let elements = format!("/stream/api/scenes/{scene}/elements");
    let (status, made) = raw(&state, Method::POST, &elements, Some(element.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(made["props"]["kind"], "playback");
    assert_eq!(made["props"]["image_seconds"], 5);
    assert_eq!(made["props"]["muted"], true);

    let address = format!("/stream/api/elements/{}", made["id"]);
    element["fit"] = json!("contain");
    element["image_seconds"] = json!(12);
    element["muted"] = json!(false);
    element["content_transition"] = json!({ "mode": "fade_through", "duration_ms": 600 });
    let (status, _) = raw(&state, Method::PATCH, &address, Some(element.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let output = state.graphics().outputs.read("stream", None).await.unwrap();
    let StreamElementProps::Playback {
        image_seconds,
        muted,
        fit,
        ..
    } = &output.scenes[0].elements[0].props
    else {
        panic!("{output:?}");
    };
    let stored = (*image_seconds, *muted, *fit);
    assert_eq!(stored, (12, false, ImageFit::Contain));

    element["source_url"] = json!("https://example.com/photos");
    let (status, _) = raw(&state, Method::PATCH, &address, Some(element)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}
