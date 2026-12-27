//! #1022 presets over HTTP: create-from links, fork + edit leaves the owner
//! alone, def `?preset=`, switch, refusals (409 / 404 / 422).

use crate::router::asked::raw;
use crate::state::AppState;
use axum::http::{Method, StatusCode};
use serde_json::{json, Value};

fn color(hex: &str) -> Value {
    json!({"kind": "color", "color": hex, "opacity": 1.0,
           "frame": {"xPct": 0.0, "yPct": 0.0, "wPct": 100.0, "hPct": 100.0}})
}

/// The seeded preset, an output `h-pre` with one scene (one element) and a
/// preset "PP" made from the seeded one. Returns `(state, seeded, scene, pp)`.
async fn seed() -> (AppState, i64, i64, i64) {
    let state = AppState::in_memory().await.unwrap();
    let (s, _) = raw(
        &state,
        Method::POST,
        "/stream/api/outputs",
        Some(json!({"slug": "h-pre", "name": "Pre"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, list) = raw(&state, Method::GET, "/stream/api/presets", None).await;
    let snv = list[0]["id"].as_i64().unwrap();
    assert_eq!(list[0]["isActive"], true);
    let (_, scene) = raw(
        &state,
        Method::POST,
        "/stream/api/outputs/h-pre/scenes",
        Some(json!({"name": "pre-snv", "kind": "base"})),
    )
    .await;
    let scene_id = scene["id"].as_i64().unwrap();
    let (_, el) = raw(
        &state,
        Method::POST,
        &format!("/stream/api/scenes/{scene_id}/elements"),
        Some(color("#111111")),
    )
    .await;
    assert!(el["id"].is_i64());

    let (s, pp) = raw(
        &state,
        Method::POST,
        "/stream/api/presets",
        Some(json!({"name": "PP", "fromPresetId": snv})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(pp["isActive"], false);
    let pp_id = pp["id"].as_i64().unwrap();
    let (_, def) = raw(
        &state,
        Method::GET,
        &format!("/stream/api/outputs/h-pre/def?preset={pp_id}"),
        None,
    )
    .await;
    assert_eq!(def["presetId"], pp_id);
    assert_eq!(def["scenes"][0]["id"], scene_id);
    assert_eq!(def["scenes"][0]["sharedFrom"]["name"], "Predvolený");
    (state, snv, scene_id, pp_id)
}

#[tokio::test]
async fn a_scene_created_in_a_preset_stays_there_and_cannot_go_on_air() {
    let (state, _snv, _scene, pp_id) = seed().await;
    // A scene created in PP belongs to PP only.
    let (s, own) = raw(
        &state,
        Method::POST,
        "/stream/api/outputs/h-pre/scenes",
        Some(json!({"name": "pre-pp", "kind": "base", "presetId": pp_id})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, live) = raw(&state, Method::GET, "/stream/api/outputs/h-pre/def", None).await;
    assert_eq!(live["scenes"].as_array().unwrap().len(), 1);
    // A scene outside the active preset cannot go on air.
    let (s, _) = raw(
        &state,
        Method::PUT,
        "/stream/api/outputs/h-pre/active-scene",
        Some(json!({"sceneId": own["id"]})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn fork_edit_reorder_and_switch_over_http() {
    let (state, _snv, scene_id, pp_id) = seed().await;
    let (_, own) = raw(
        &state,
        Method::POST,
        "/stream/api/outputs/h-pre/scenes",
        Some(json!({"name": "pre-pp", "kind": "base", "presetId": pp_id})),
    )
    .await;
    // Fork, edit the copy: the owner keeps its element.
    let (s, copy) = raw(
        &state,
        Method::POST,
        &format!("/stream/api/presets/{pp_id}/scenes/{scene_id}/fork"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(copy["forkedFromSceneId"], scene_id);
    let copy_el = copy["elements"][0]["id"].as_i64().unwrap();
    let (s, _) = raw(
        &state,
        Method::PATCH,
        &format!("/stream/api/elements/{copy_el}"),
        Some(color("#222222")),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (_, live) = raw(&state, Method::GET, "/stream/api/outputs/h-pre/def", None).await;
    assert_eq!(
        live["scenes"][0]["elements"][0]["props"]["color"],
        "#111111"
    );

    // Order within PP: the full set of the scenes PP shows.
    let ids = json!([own["id"], copy["id"]]);
    let (s, _) = raw(
        &state,
        Method::PUT,
        "/stream/api/outputs/h-pre/scenes/order",
        Some(json!({"ids": ids, "presetId": pp_id})),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    // Switch: the output now shows PP.
    let (s, active) = raw(
        &state,
        Method::POST,
        &format!("/stream/api/presets/{pp_id}/switch"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(active["id"], pp_id);
    let (_, live) = raw(&state, Method::GET, "/stream/api/outputs/h-pre/def", None).await;
    let names: Vec<&str> = live["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(names, vec!["pre-pp", "pre-snv"]);
}

#[tokio::test]
async fn preset_refusals_over_http() {
    let (state, snv, _scene, _pp) = seed().await;
    // The active preset cannot be deleted; an unused inactive one can.
    let (s, _) = raw(
        &state,
        Method::DELETE,
        &format!("/stream/api/presets/{snv}"),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, spare) = raw(
        &state,
        Method::POST,
        "/stream/api/presets",
        Some(json!({"name": "Navyše"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = raw(
        &state,
        Method::DELETE,
        &format!("/stream/api/presets/{}", spare["id"]),
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = raw(
        &state,
        Method::POST,
        "/stream/api/presets/999999/switch",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = raw(
        &state,
        Method::POST,
        "/stream/api/presets",
        Some(json!({"name": "X", "fromPresetId": 999999})),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = raw(
        &state,
        Method::POST,
        "/stream/api/presets",
        Some(json!({"name": "pp"})),
    )
    .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, renamed) = raw(
        &state,
        Method::PATCH,
        &format!("/stream/api/presets/{snv}"),
        Some(json!({"name": "SNV"})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(renamed["name"], "SNV");
}
