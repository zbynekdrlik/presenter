//! #843 playback routes, end to end: a playback element in an output names a
//! Drive folder (a wiremock Drive), a sync pass mirrors it into an isolated
//! temp dir, and the playlist / file routes serve it — with Range support.

use crate::drive::DriveClient;
use crate::playback::manifest::{read_manifest, write_manifest, ItemCopy};
use crate::playback::plain::Converter;
use crate::playback::SyncTrigger;
use crate::router::asked::{asked, bytes_of, raw, request, respond};
use crate::state::AppState;
use axum::http::{header, Method, StatusCode};
use chrono::{TimeDelta, Utc};
use presenter_api::stream::files::{Folder, ReadPlayback};
use presenter_core::stream::{
    ContentTransition, Frame, ImageFit, PlaybackMusic, SceneKind, StreamElementProps,
};
use presenter_core::{PlainCopy, PlaybackPlaylist};
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const REFRESH: &str = "/stream/api/playback/refresh";
const FOLDER_ID: &str = "1SynthRootFolderZZZZZZZZZZZZZZZZ9";
const PHOTO: &str = "1SynthPhotoAAAAAAAAAAAAAAAAAAAA1";
const CLIP: &str = "1SynthClipCCCCCCCCCCCCCCCCCCCCCC3";
const CLIP_BYTES: &[u8] = b"0123456789abcdefghij";
const SONG: &str = "1SynthSongDDDDDDDDDDDDDDDDDDDDDD4";
const LAST_MODIFIED: &str = "Mon, 14 Sep 2026 10:09:42 GMT";

fn folder_link() -> String {
    format!("https://drive.google.com/drive/folders/{FOLDER_ID}?usp=sharing")
}

/// An isolated state: own temp asset dir, Drive = the mock.
async fn test_state(drive: &MockServer) -> (AppState, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut state = AppState::in_memory().await.expect("in_memory state");
    state.set_stream_assets_dir(dir.path().join("stream-assets"));
    state.set_playback_drive_client(DriveClient::for_test(&drive.uri()));
    (state, dir)
}

/// The folder has a photo, a subfolder (skipped), a song and a clip.
async fn mount_drive(server: &MockServer) {
    mount_drive_with(server, CLIP_BYTES, LAST_MODIFIED).await;
}

/// The same with this clip, changed at this time.
async fn mount_drive_with(server: &MockServer, clip: &[u8], changed: &str) {
    let entry = |id: &str, mime: &str, name: &str| {
        format!(
            r#"<div class="flip-entry" id="entry-{id}" tabindex="0" role="link"><div class="flip-entry-info"><a href="https://drive.google.com/file/d/{id}/view?usp=drive_web" target="_blank"><div class="flip-entry-list-icon"><img src="https://drive-thirdparty.googleusercontent.com/16/type/{mime}" alt=""/></div><div class="flip-entry-title">{name}</div></a></div></div>"#
        )
    };
    let html = format!(
        r#"<html><body><div class="flip-entries">{}{}{}{}</div></body></html>"#,
        entry(PHOTO, "image/png", "photo.png"),
        r#"<div class="flip-entry" id="entry-1SynthFolderBBBBBBBBBBBBBBBBBBBB2"><a href="https://drive.google.com/drive/folders/1SynthFolderBBBBBBBBBBBBBBBBBBBB2"><div aria-label="Folder"></div><div class="flip-entry-title">Sub</div></a></div>"#,
        entry(SONG, "audio/mpeg", "song.mp3"),
        entry(CLIP, "video/mp4", "clip.mp4"),
    );
    Mock::given(method("GET"))
        .and(path("/embeddedfolderview"))
        .and(query_param("id", FOLDER_ID))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(html.into_bytes(), "text/html; charset=utf-8"),
        )
        .mount(server)
        .await;
    for (id, mime, body) in [
        (PHOTO, "image/png", b"png-photo-bytes".as_slice()),
        (CLIP, "video/mp4", clip),
        (SONG, "audio/mpeg", b"song-bytes"),
    ] {
        Mock::given(method("HEAD"))
            .and(path("/download"))
            .and(query_param("id", id))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", mime)
                    .insert_header("content-length", body.len().to_string().as_str())
                    .insert_header("last-modified", changed),
            )
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/download"))
            .and(query_param("id", id))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body.to_vec(), mime))
            .mount(server)
            .await;
    }
}

/// An own output with one base scene holding a playback element on `link`.
async fn seed_element(state: &AppState, slug: &str, link: &str) {
    seed_with_music(state, slug, link, "").await;
}

/// The same with the folder of its music.
async fn seed_with_music(state: &AppState, slug: &str, link: &str, music: &str) {
    let repo = state.repository();
    repo.create_stream_output(slug, "Playback test")
        .await
        .expect("output");
    let scene = repo
        .create_stream_scene_in(slug, "Base", SceneKind::Base, None)
        .await
        .expect("scene");
    repo.create_stream_element(
        scene.id,
        StreamElementProps::Playback {
            source_url: link.to_string(),
            fit: ImageFit::Contain,
            frame: Frame {
                x_pct: 0.0,
                y_pct: 0.0,
                w_pct: 50.0,
                h_pct: 50.0,
            },
            opacity: 1.0,
            image_seconds: 5,
            muted: true,
            content_transition: ContentTransition::default(),
            music: PlaybackMusic {
                source_url: music.to_string(),
                ..PlaybackMusic::default()
            },
        },
    )
    .await
    .expect("playback element");
}

async fn get(state: &AppState, uri: &str, range: Option<&str>) -> axum::response::Response {
    let mut request = request(Method::GET, uri, None);
    if let Some(range) = range {
        let range = range.parse().unwrap();
        request.headers_mut().insert(header::RANGE, range);
    }
    respond(state, request).await
}

async fn playlist(state: &AppState, link: &str) -> PlaybackPlaylist {
    let folder = Folder {
        url: link.to_string(),
    };
    asked(state, ReadPlayback, (), folder).await.unwrap()
}

fn header_of(response: &axum::response::Response, name: header::HeaderName) -> String {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

#[tokio::test]
async fn a_pass_mirrors_the_folder_and_the_routes_serve_it() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t843-serve", &folder_link()).await;

    // Before any sync: an empty playlist, no error.
    let before = playlist(&state, &folder_link()).await;
    assert!(before.items.is_empty() && before.synced_at.is_none());

    state.run_playback_pass(SyncTrigger::Periodic).await;

    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.folder_id, FOLDER_ID);
    let names: Vec<&str> = list.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        ["photo.png", "clip.mp4"],
        "subfolder skipped, order kept"
    );
    // The song stands apart: nothing that is seen may be a song.
    let songs: Vec<&str> = list.songs.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(songs, ["song.mp3"]);
    let song = get(&state, &list.songs[0].url, None).await;
    assert_eq!(header_of(&song, header::CONTENT_TYPE), "audio/mpeg");
    assert_eq!(bytes_of(song).await, b"song-bytes");
    assert!(list.synced_at.is_some());
    assert_eq!(list.error, None);
    assert!(!list.syncing);

    // The clip, whole.
    let clip_url = list.items[1].url.clone();
    assert!(clip_url.starts_with(&format!("/stream/playback/{FOLDER_ID}/{CLIP}?v=")));
    let whole = get(&state, &clip_url, None).await;
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(header_of(&whole, header::CONTENT_TYPE), "video/mp4");
    assert_eq!(header_of(&whole, header::ACCEPT_RANGES), "bytes");
    assert_eq!(header_of(&whole, header::CONTENT_LENGTH), "20");
    assert_eq!(bytes_of(whole).await, CLIP_BYTES);

    // One range.
    let part = get(&state, &clip_url, Some("bytes=2-5")).await;
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(header_of(&part, header::CONTENT_RANGE), "bytes 2-5/20");
    assert_eq!(header_of(&part, header::CONTENT_LENGTH), "4");
    assert_eq!(bytes_of(part).await, b"2345");

    // A range past the end.
    let past = get(&state, &clip_url, Some("bytes=40-")).await;
    assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(header_of(&past, header::CONTENT_RANGE), "bytes */20");

    // The photo is served with its listing MIME type.
    let photo = get(&state, &list.items[0].url, None).await;
    assert_eq!(header_of(&photo, header::CONTENT_TYPE), "image/png");
    assert_eq!(bytes_of(photo).await, b"png-photo-bytes");
}

/// The film of the browser tests: H.264 with AAC.
fn film() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/e2e/fixtures/playback/film.mp4"
    );
    std::fs::read(path).expect("film.mp4")
}

/// #1188: the film gets a copy, a new version of the film a new one, and the
/// picture and the `mp3` need none.
#[tokio::test]
async fn a_film_gets_a_copy_for_a_browser_without_the_licensed_codecs() {
    let drive = MockServer::start().await;
    mount_drive_with(&drive, &film(), LAST_MODIFIED).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t1188-copy", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;

    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.items[0].copy, PlainCopy::NotNeeded);
    assert_eq!(list.songs[0].copy, PlainCopy::NotNeeded);
    assert_eq!(list.items[1].copy, PlainCopy::Making);
    let address = format!("/stream/playback/{FOLDER_ID}/{CLIP}/copy");
    let early = get(&state, &address, None).await;
    assert_eq!(early.status(), StatusCode::NOT_FOUND);

    state.make_playback_copies().await;

    let list = playlist(&state, &folder_link()).await;
    let PlainCopy::Ready { url } = &list.items[1].copy else {
        panic!("no copy: {:?}", list.items[1].copy);
    };
    assert!(url.starts_with(&address), "{url}");
    let copy = get(&state, url, None).await;
    assert_eq!(header_of(&copy, header::CONTENT_TYPE), "video/webm");
    let first = bytes_of(copy).await;
    assert_eq!(first[..4], [0x1a, 0x45, 0xdf, 0xa3], "a webm");
    // The original is still there for OBS.
    let original = get(&state, &list.items[1].url, None).await;
    assert_eq!(bytes_of(original).await, film());

    // A pass that finds nothing new keeps the copy.
    state.run_playback_pass(SyncTrigger::Forced).await;
    let list = playlist(&state, &folder_link()).await;
    assert!(matches!(list.items[1].copy, PlainCopy::Ready { .. }));

    // A new version: its copy is to be made, and a page with the list of a
    // minute ago is still served.
    drive.reset().await;
    let later = "Tue, 15 Sep 2026 08:00:00 GMT";
    mount_drive_with(&drive, &film(), later).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.items[1].copy, PlainCopy::Making);
    assert_eq!(bytes_of(get(&state, url, None).await).await, first);
}

/// #1188: what cannot be converted stays as it is, says why, and is tried again
/// at „Obnoviť", not at every pass.
#[tokio::test]
async fn a_copy_that_cannot_be_made_says_why() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await; // twenty letters are no film
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t1188-no-copy", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    state.playback_converter(Converter::of("/nowhere/ffmpeg"));
    state.make_playback_copies().await;

    let list = playlist(&state, &folder_link()).await;
    let reason = "na počítači chýba program na prevod (ffmpeg)".to_string();
    assert_eq!(list.items[1].copy, PlainCopy::Failed { reason });
    assert_eq!(list.error, None, "the film itself is there");

    state.run_playback_pass(SyncTrigger::Periodic).await;
    let list = playlist(&state, &folder_link()).await;
    assert!(matches!(list.items[1].copy, PlainCopy::Failed { .. }));
    state.run_playback_pass(SyncTrigger::Forced).await;
    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.items[1].copy, PlainCopy::Making);
}

/// A program that never ends, in place of `ffmpeg`.
fn endless(dir: &tempfile::TempDir) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.path().join("endless");
    std::fs::write(&program, "#!/bin/sh\nexec sleep 600\n").expect("write");
    let may_run = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&program, may_run).expect("chmod");
    program
}

/// #1188: a film that is replaced while it is converted would hold up every
/// other copy for nothing.
#[tokio::test]
async fn a_copy_of_a_film_that_is_gone_is_given_up() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, dir) = test_state(&drive).await;
    seed_element(&state, "t1188-gone", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    state.playback_converter(Converter::of(endless(&dir)));
    let at_work = tokio::spawn({
        let state = state.clone();
        async move { state.make_playback_copies().await }
    });
    // Give it a moment to begin; a pass that finds the same film changes nothing.
    tokio::time::sleep(Duration::from_millis(300)).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    assert!(!at_work.is_finished());

    drive.reset().await; // Drive has no such folder any more: still the last film
    state.run_playback_pass(SyncTrigger::Periodic).await;
    assert!(!at_work.is_finished());
    state
        .repository()
        .delete_stream_output("t1188-gone")
        .await
        .expect("delete");
    let folder = state.playback_dir().join(FOLDER_ID);
    std::fs::remove_dir_all(&folder).expect("remove the mirror");
    state.run_playback_pass(SyncTrigger::Periodic).await;
    let ended = tokio::time::timeout(Duration::from_secs(10), at_work).await;
    ended.expect("the program was ended").expect("no panic");
}

/// #1188: a film that takes too long would take as long at every try.
#[tokio::test]
async fn a_film_that_takes_too_long_is_not_tried_again_by_itself() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, dir) = test_state(&drive).await;
    seed_element(&state, "t1188-long", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    let hasty = Converter::of(endless(&dir)).within(Duration::from_millis(200));
    state.playback_converter(hasty);
    state.make_playback_copies().await;

    let manifest = read_manifest(&state.playback_dir().join(FOLDER_ID)).await;
    let clip = &manifest.expect("manifest").items[2];
    assert!(matches!(clip.copy, Some(ItemCopy::Failed { .. })));
    assert!(!clip.wants_copy(Utc::now() + TimeDelta::days(3650)));
    // Somebody asks for it: once more.
    state.run_playback_pass(SyncTrigger::Forced).await;
    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.items[1].copy, PlainCopy::Making);
}

/// #1188: a copy that a power cut left half written is made again, and a film
/// that the folder names twice gets its copy once.
#[tokio::test]
async fn a_broken_copy_is_made_again_and_a_film_named_twice_once() {
    let drive = MockServer::start().await;
    mount_drive_with(&drive, &film(), LAST_MODIFIED).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t1188-again", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    let folder = state.playback_dir().join(FOLDER_ID);
    let mut manifest = read_manifest(&folder).await.expect("manifest");
    manifest.items.push(manifest.items[2].clone());
    write_manifest(&folder, &manifest).await.expect("write");
    let copies = state.make_playback_copies();
    let made = tokio::time::timeout(Duration::from_secs(60), copies).await;
    made.expect("not again and again");
    let items = read_manifest(&folder).await.expect("manifest").items;
    assert_eq!(items[2].copy, items[3].copy);
    let Some(ItemCopy::Ready { size }) = items[2].copy else {
        panic!("no copy: {:?}", items[2].copy);
    };

    let copy = folder.join(items[2].copy_name());
    std::fs::write(&copy, b"half").expect("write");
    state.make_playback_copies().await;
    assert_eq!(std::fs::metadata(&copy).expect("copy").len(), size);
}

/// #1185: a folder that only the music names is copied as well.
#[tokio::test]
async fn a_folder_of_music_is_mirrored() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_with_music(&state, "t1185-music", "", &folder_link()).await;

    state.run_playback_pass(SyncTrigger::Periodic).await;

    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.songs.len(), 1);
    assert_eq!(list.error, None);
}

#[tokio::test]
async fn files_are_id_addressed_only() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t843-ids", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;

    for uri in [
        // Not in the manifest (the skipped subfolder) / unknown.
        format!("/stream/playback/{FOLDER_ID}/1SynthFolderBBBBBBBBBBBBBBBBBBBB2"),
        format!("/stream/playback/{FOLDER_ID}/nope"),
        // Not Drive ids: never joined into a path.
        format!("/stream/playback/{FOLDER_ID}/manifest.json"),
        format!("/stream/playback/{FOLDER_ID}/..%2F..%2Fpresenter.db"),
        format!("/stream/playback/short/{CLIP}"),
    ] {
        let response = get(&state, &uri, None).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn a_file_that_left_the_folder_is_still_served_for_a_while() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t843-retire", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;
    let photo_url = playlist(&state, &folder_link()).await.items[0].url.clone();

    // The photo leaves the folder: only the clip is listed now.
    drive.reset().await;
    Mock::given(method("GET"))
        .and(path("/embeddedfolderview"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            format!(
                r#"<html><body><div class="flip-entries"><div class="flip-entry" id="entry-{CLIP}"><a href="https://drive.google.com/file/d/{CLIP}/view"><div class="flip-entry-list-icon"><img src="https://drive-thirdparty.googleusercontent.com/16/type/video/mp4" alt=""/></div><div class="flip-entry-title">clip.mp4</div></a></div></div></body></html>"#
            )
            .into_bytes(),
            "text/html; charset=utf-8",
        ))
        .mount(&drive)
        .await;
    Mock::given(method("HEAD"))
        .and(query_param("id", CLIP))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "video/mp4")
                .insert_header("content-length", CLIP_BYTES.len().to_string().as_str())
                .insert_header("last-modified", LAST_MODIFIED),
        )
        .mount(&drive)
        .await;
    state.run_playback_pass(SyncTrigger::Periodic).await;

    let names: Vec<String> = playlist(&state, &folder_link())
        .await
        .items
        .into_iter()
        .map(|i| i.name)
        .collect();
    assert_eq!(names, ["clip.mp4"]);
    // An output whose playlist is up to 60 s old still gets the photo.
    let response = get(&state, &photo_url, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(bytes_of(response).await, b"png-photo-bytes");
}

#[tokio::test]
async fn a_link_that_is_not_a_drive_folder_is_refused() {
    let drive = MockServer::start().await;
    let (state, _dir) = test_state(&drive).await;
    let folder = Folder {
        url: "https://example.com/x".to_string(),
    };
    let refused = asked(&state, ReadPlayback, (), folder).await;
    let (status, words) = refused.unwrap_err();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(words.contains("Google Drive"), "{words}");
}

#[tokio::test]
async fn a_refresh_shows_syncing_until_the_pass_ran() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;

    // No element names the folder yet: the refresh still syncs the editor's link.
    let folder = Some(json!({ "url": folder_link() }));
    let (status, _) = raw(&state, Method::POST, REFRESH, folder).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(playlist(&state, &folder_link()).await.syncing);

    // (The worker is not running in tests — run its pass by hand.)
    state.run_playback_pass(SyncTrigger::Forced).await;

    let list = playlist(&state, &folder_link()).await;
    assert!(!list.syncing);
    assert_eq!(list.items.len(), 2);
}

#[tokio::test]
async fn a_playback_element_is_created_and_patched_through_the_stream_api() {
    let drive = MockServer::start().await;
    let (state, _dir) = test_state(&drive).await;
    let repo = state.repository();
    repo.create_stream_output("t843-api", "Playback API")
        .await
        .expect("output");
    let scene = repo
        .create_stream_scene_in("t843-api", "Base", SceneKind::Base, None)
        .await
        .expect("scene");

    // The element body is the flattened props enum (tag `kind`, snake_case).
    let (status, element) = raw(
        &state,
        Method::POST,
        &format!("/stream/api/scenes/{}/elements", scene.id),
        Some(json!({
            "kind": "playback",
            "source_url": folder_link(),
            "fit": "cover",
            "frame": { "xPct": 5, "yPct": 5, "wPct": 40, "hPct": 40 },
            "opacity": 0.9
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(element["props"]["kind"], "playback");
    // Omitted fields take their defaults.
    assert_eq!(element["props"]["image_seconds"], 5);
    assert_eq!(element["props"]["muted"], true);
    let id = element["id"].as_i64().expect("element id");

    let (status, _) = raw(
        &state,
        Method::PATCH,
        &format!("/stream/api/elements/{id}"),
        Some(json!({
            "kind": "playback",
            "source_url": folder_link(),
            "fit": "contain",
            "frame": { "xPct": 5, "yPct": 5, "wPct": 40, "hPct": 40 },
            "opacity": 1.0,
            "image_seconds": 12,
            "muted": false,
            "content_transition": { "mode": "fade_through", "duration_ms": 600 }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let def = state
        .repository()
        .load_output_def("t843-api")
        .await
        .expect("def");
    match &def.scenes[0].elements[0].props {
        StreamElementProps::Playback {
            image_seconds,
            muted,
            fit,
            ..
        } => {
            assert_eq!(
                (*image_seconds, *muted, *fit),
                (12, false, ImageFit::Contain)
            );
        }
        other => panic!("expected playback, got {other:?}"),
    }

    // A link that is not a Drive folder: 422 from core validation.
    let (status, _) = raw(
        &state,
        Method::PATCH,
        &format!("/stream/api/elements/{id}"),
        Some(json!({
            "kind": "playback",
            "source_url": "https://example.com/photos",
            "fit": "contain",
            "frame": { "xPct": 5, "yPct": 5, "wPct": 40, "hPct": 40 },
            "opacity": 1.0
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn a_bare_refresh_post_marks_every_referenced_folder() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t843-bare", &folder_link()).await;

    let (status, _) = raw(&state, Method::POST, REFRESH, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(playlist(&state, &folder_link()).await.syncing);
}

#[tokio::test]
async fn a_refresh_mark_whose_element_vanished_does_not_stay_syncing() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t843-stale", &folder_link()).await;

    // "Obnoviť" without a link marks every referenced folder…
    state.request_playback_refresh(None).await;
    assert!(playlist(&state, &folder_link()).await.syncing);
    // …but the element is deleted before the worker runs.
    state
        .repository()
        .delete_stream_output("t843-stale")
        .await
        .expect("delete output");
    state.run_playback_pass(SyncTrigger::Forced).await;

    assert!(!playlist(&state, &folder_link()).await.syncing);
}

#[tokio::test]
async fn a_failed_sync_is_reported_and_the_items_keep_playing() {
    let drive = MockServer::start().await;
    mount_drive(&drive).await;
    let (state, _dir) = test_state(&drive).await;
    seed_element(&state, "t843-fail", &folder_link()).await;
    state.run_playback_pass(SyncTrigger::Periodic).await;

    // The folder stops being shared publicly.
    drive.reset().await;
    Mock::given(method("GET"))
        .and(path("/embeddedfolderview"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&drive)
        .await;
    state.run_playback_pass(SyncTrigger::Periodic).await;

    let list = playlist(&state, &folder_link()).await;
    assert_eq!(list.items.len(), 2, "the last good playlist stays");
    let error = list.error.unwrap_or_default();
    assert!(error.contains("nie je verejný"), "{error}");
}

#[tokio::test]
async fn an_unused_mirror_is_removed_after_its_grace_period() {
    let drive = MockServer::start().await;
    let (state, _dir) = test_state(&drive).await;
    let root = state.playback_dir();
    let write = |id: &str, synced_hours_ago: i64| {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let synced = chrono::Utc::now() - chrono::Duration::hours(synced_hours_ago);
        let manifest = json!({ "folderId": id, "items": [], "syncedAt": synced });
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).expect("manifest");
        dir
    };
    let stale = write("1StaleFolderXXXXXXXXXXXXXXXXXXXX1", 48);
    let recent = write("1RecentFolderXXXXXXXXXXXXXXXXXXX2", 1);

    state.run_playback_pass(SyncTrigger::Periodic).await;

    assert!(!stale.exists(), "unused for 2 days: removed");
    assert!(recent.exists(), "synced an hour ago: kept");
}
