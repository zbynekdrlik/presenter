//! The addresses of the pictures. What is a picture, and when one may be
//! deleted, the crate of the graphics tests.

use super::{attachment_disposition, MAX_BYTES};
use crate::router::asked::{asked, bytes_of, raw, request, respond, sent, upload};
use crate::state::AppState;
use axum::http::{header, Method, StatusCode};
use axum::response::Response;
use presenter_api::stream::files::{DeleteAsset, ListAssets};
use presenter_api::stream::scenes::NewScene;
use presenter_core::stream::{Frame, ImageFit, SceneKind, StreamAsset, StreamElementProps};

const UPLOAD: &str = "/stream/assets";

fn png(w: u32, h: u32) -> Vec<u8> {
    let head = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";
    let colours = [8, 6, 0, 0, 0];
    [&head[..], &w.to_be_bytes(), &h.to_be_bytes(), &colours].concat()
}

async fn with_picture(name: &str, bytes: &[u8]) -> (AppState, StreamAsset, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let state = AppState::in_memory_with_files(folder.path()).await.unwrap();
    let (status, picture) = sent(&state, upload(UPLOAD, name, bytes)).await;
    assert_eq!(status, StatusCode::OK, "{picture}");
    (state, serde_json::from_value(picture).unwrap(), folder)
}

async fn get(state: &AppState, uri: String) -> Response {
    let response = respond(state, request(Method::GET, &uri, None)).await;
    assert_eq!(response.status(), StatusCode::OK, "{uri}");
    response
}

#[tokio::test]
async fn a_picture_is_kept_by_the_browser_for_ever() {
    let bytes = png(1920, 1080);
    let (state, picture, _folder) = with_picture("logo.png", &bytes).await;
    assert_eq!((picture.width, picture.height), (Some(1920), Some(1080)));
    let list = asked(&state, ListAssets, (), ()).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, picture.id);

    let served = get(&state, format!("/stream/assets/{}", picture.id)).await;
    let headers = served.headers();
    let for_ever = "public, max-age=31536000, immutable";
    assert_eq!(headers[header::CACHE_CONTROL], for_ever);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(headers.get(header::CONTENT_DISPOSITION).is_none());
    assert_eq!(bytes_of(served).await, bytes);
}

/// #1071: under the name it was uploaded with, with its accents.
#[tokio::test]
async fn a_picture_is_downloaded_under_its_own_name() {
    let bytes = png(1071, 3);
    let (state, picture, _folder) = with_picture("Účet banky.png", &bytes).await;
    let served = get(&state, format!("/stream/assets/{}/download", picture.id)).await;
    let headers = served.headers();
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "attachment; filename=\"__et banky.png\"; filename*=UTF-8''%C3%9A%C4%8Det%20banky.png"
    );
    assert_eq!(bytes_of(served).await, bytes);
}

#[tokio::test]
async fn what_cannot_be_kept_is_refused() {
    let (state, _, _folder) = with_picture("a.png", &png(2, 2)).await;
    let (status, _) = sent(&state, upload(UPLOAD, "a.png", b"these are words")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut large = png(8, 8);
    large.resize(MAX_BYTES + 1, 0);
    let (status, refusal) = sent(&state, upload(UPLOAD, "a.png", &large)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(refusal["message"], "Obrázok je priveľký, najviac 20 MB");

    let no_file = upload(UPLOAD, "a.png", b"").map(|_| "--EDGE--\r\n".into());
    assert_eq!(sent(&state, no_file).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_picture_that_a_scene_draws_is_not_deleted() {
    let (state, picture, _folder) = with_picture("a.png", &png(24, 24)).await;
    let scenes = &state.graphics().scenes;
    let scene = NewScene {
        name: "Úvod".to_string(),
        kind: SceneKind::Base,
        preset_id: None,
    };
    let scene = scenes.add("stream", scene).await.unwrap().id;
    let (x_pct, y_pct, w_pct, h_pct) = (0.0, 0.0, 50.0, 50.0);
    let element = StreamElementProps::Image {
        asset_id: picture.id,
        fit: ImageFit::Contain,
        frame: Frame {
            x_pct,
            y_pct,
            w_pct,
            h_pct,
        },
        opacity: 1.0,
    };
    let element = scenes.add_element(scene, element).await.unwrap().id;
    let refused = asked(&state, DeleteAsset, picture.id, ()).await;
    let (status, words) = refused.unwrap_err();
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(words.contains("Úvod"), "{words}");

    scenes.delete_element(element).await.unwrap();
    asked(&state, DeleteAsset, picture.id, ()).await.unwrap();
    let address = format!("/stream/assets/{}", picture.id);
    let download = format!("{address}/download");
    for (method, uri) in [
        (Method::GET, &address),
        (Method::GET, &download),
        (Method::DELETE, &address),
    ] {
        let (status, _) = raw(&state, method, uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[test]
fn attachment_disposition_keeps_the_header_safe() {
    // A quote, a backslash path and control characters never reach the quoted
    // fallback; only the last path segment is the name.
    assert_eq!(
        attachment_disposition("C:\\fakepath\\a\"b\tc.jpg", "jpg"),
        "attachment; filename=\"a_b_c.jpg\"; filename*=UTF-8''a%22b%09c.jpg"
    );
    assert_eq!(
        attachment_disposition("dir/logo 2.webp", "webp"),
        "attachment; filename=\"logo 2.webp\"; filename*=UTF-8''logo%202.webp"
    );
    assert_eq!(
        attachment_disposition("  ", "png"),
        "attachment; filename=\"obrazok.png\"; filename*=UTF-8''obrazok.png"
    );
}

/// Review finding (#1071): the saved file always ends in the stored image's
/// extension, and a `%` never reaches the quoted fallback.
#[test]
fn attachment_disposition_forces_the_image_extension() {
    assert_eq!(
        attachment_disposition("evil.html", "png"),
        "attachment; filename=\"evil.html.png\"; filename*=UTF-8''evil.html.png"
    );
    assert_eq!(
        attachment_disposition("README", "webp"),
        "attachment; filename=\"README.webp\"; filename*=UTF-8''README.webp"
    );
    // jpg and jpeg are one type, any case.
    assert_eq!(
        attachment_disposition("Foto.JPEG", "jpg"),
        "attachment; filename=\"Foto.JPEG\"; filename*=UTF-8''Foto.JPEG"
    );
    assert_eq!(
        attachment_disposition("100%.png", "png"),
        "attachment; filename=\"100_.png\"; filename*=UTF-8''100%25.png"
    );
}
