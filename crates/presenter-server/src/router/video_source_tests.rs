//! #789: an NDI video source is identified by its NDI name alone. The REST API
//! accepts `{ndiName}` with no `label`, tolerates (and ignores) a legacy body that
//! still carries one, and never returns a `label`.

use crate::router::asked::raw;
use crate::state::AppState;
use axum::http::{Method, StatusCode};
use serde_json::json;

const BASE: &str = "/integrations/video-sources";

#[tokio::test]
async fn create_accepts_ndi_name_alone_and_returns_no_label() {
    let state = AppState::in_memory().await.unwrap();

    let (status, created) = raw(
        &state,
        Method::POST,
        BASE,
        Some(json!({ "ndiName": "RESOLUME-PP (cg-obs)" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {created}");
    assert_eq!(created["ndiName"], "RESOLUME-PP (cg-obs)");
    assert_eq!(created["isActive"], false);
    assert!(
        created.get("label").is_none(),
        "no label on the wire: {created}"
    );

    let (status, list) = raw(&state, Method::GET, BASE, None).await;
    assert_eq!(status, StatusCode::OK);
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == created["id"])
        .expect("created source is listed");
    assert_eq!(row["ndiName"], "RESOLUME-PP (cg-obs)");
    assert!(row.get("label").is_none(), "no label in the list: {row}");
}

#[tokio::test]
async fn create_trims_the_ndi_name() {
    let state = AppState::in_memory().await.unwrap();
    let (status, created) = raw(
        &state,
        Method::POST,
        BASE,
        Some(json!({ "ndiName": "  STREAM-SNV (stream)  " })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {created}");
    assert_eq!(created["ndiName"], "STREAM-SNV (stream)");
}

#[tokio::test]
async fn legacy_body_with_label_is_accepted_and_the_label_ignored() {
    let state = AppState::in_memory().await.unwrap();

    let (status, created) = raw(
        &state,
        Method::POST,
        BASE,
        Some(json!({ "label": "Main Camera", "ndiName": "CAM1 (usb)" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {created}");
    assert_eq!(created["ndiName"], "CAM1 (usb)");
    assert!(created.get("label").is_none(), "label ignored: {created}");

    // An EMPTY legacy label used to be refused ("label cannot be empty") — it is
    // simply ignored now.
    let id = created["id"].as_str().unwrap().to_string();
    let (status, updated) = raw(
        &state,
        Method::PUT,
        &format!("{BASE}/{id}"),
        Some(json!({ "label": "", "ndiName": "CAM2 (usb)" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {updated}");
    assert_eq!(updated["ndiName"], "CAM2 (usb)");
    assert!(updated.get("label").is_none(), "label ignored: {updated}");
}

#[tokio::test]
async fn update_accepts_ndi_name_alone() {
    let state = AppState::in_memory().await.unwrap();
    let (_, created) = raw(
        &state,
        Method::POST,
        BASE,
        Some(json!({ "ndiName": "CAM1 (usb)" })),
    )
    .await;
    let id = created["id"].as_str().unwrap().to_string();

    let (status, updated) = raw(
        &state,
        Method::PUT,
        &format!("{BASE}/{id}"),
        Some(json!({ "ndiName": "CAM3 (hdmi)" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body: {updated}");
    assert_eq!(updated["ndiName"], "CAM3 (hdmi)");
}

#[tokio::test]
async fn create_with_blank_ndi_name_is_rejected() {
    let state = AppState::in_memory().await.unwrap();
    let (status, body) = raw(
        &state,
        Method::POST,
        BASE,
        Some(json!({ "ndiName": "   " })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a blank NDI name is the client's mistake (422), never a 500: {body}"
    );
    let (_, list) = raw(&state, Method::GET, BASE, None).await;
    assert!(
        list.as_array().unwrap().is_empty(),
        "nothing was created: {list}"
    );
}
