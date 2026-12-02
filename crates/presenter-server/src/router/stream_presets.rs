//! Composition presets REST API (#1022) under `/stream/api/presets*`.
//!
//! - `GET /stream/api/presets` — every preset (`isActive` marks the one on air).
//! - `POST /stream/api/presets` `{name, fromPresetId?}` — a new preset that
//!   LINKS every scene of `fromPresetId` (empty without it). Activates nothing.
//! - `PATCH /stream/api/presets/{id}` `{name}` / `DELETE` (409 for the active
//!   one or one whose scenes another preset still links).
//! - `POST /stream/api/presets/{id}/switch` — every output shows that preset.
//! - `POST /stream/api/presets/{id}/scenes/{scene_id}/fork` — "upraviť
//!   samostatne"; `…/reshare` — "znova zdieľať"; `DELETE …/scenes/{scene_id}`
//!   drops a linked scene from the preset.
//!
//! Refusals map through the central `From<anyhow::Error> for AppError`.

use super::AppError;
use crate::state::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, patch, post},
    Json, Router,
};
use presenter_core::{StreamPresetSummary, StreamSceneDef};
use serde::Deserialize;
use tracing::instrument;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/stream/api/presets", get(list_presets).post(create_preset))
        .route(
            "/stream/api/presets/{id}",
            patch(rename_preset).delete(delete_preset),
        )
        .route("/stream/api/presets/{id}/switch", post(switch_preset))
        .route(
            "/stream/api/presets/{id}/scenes/{scene_id}/fork",
            post(fork_scene),
        )
        .route(
            "/stream/api/presets/{id}/scenes/{scene_id}/reshare",
            post(reshare_scene),
        )
        .route(
            "/stream/api/presets/{id}/scenes/{scene_id}",
            delete(unlink_scene),
        )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreatePresetRequest {
    name: String,
    #[serde(default)]
    from_preset_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RenamePresetRequest {
    name: String,
}

#[instrument(skip_all)]
pub(super) async fn list_presets(
    State(state): State<AppState>,
) -> Result<Json<Vec<StreamPresetSummary>>, AppError> {
    Ok(Json(state.repository().list_stream_presets().await?))
}

#[instrument(skip_all)]
pub(super) async fn create_preset(
    State(state): State<AppState>,
    Json(req): Json<CreatePresetRequest>,
) -> Result<Json<StreamPresetSummary>, AppError> {
    Ok(Json(
        state
            .stream_create_preset(&req.name, req.from_preset_id)
            .await?,
    ))
}

#[instrument(skip_all)]
pub(super) async fn rename_preset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(req): Json<RenamePresetRequest>,
) -> Result<Json<StreamPresetSummary>, AppError> {
    Ok(Json(state.stream_rename_preset(id, &req.name).await?))
}

#[instrument(skip_all)]
pub(super) async fn delete_preset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    state.stream_delete_preset(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[instrument(skip_all)]
pub(super) async fn switch_preset(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<StreamPresetSummary>, AppError> {
    Ok(Json(state.stream_switch_preset(id).await?))
}

#[instrument(skip_all)]
pub(super) async fn fork_scene(
    State(state): State<AppState>,
    Path((id, scene_id)): Path<(i64, i64)>,
) -> Result<Json<StreamSceneDef>, AppError> {
    Ok(Json(state.stream_fork_scene(id, scene_id).await?))
}

#[instrument(skip_all)]
pub(super) async fn reshare_scene(
    State(state): State<AppState>,
    Path((id, scene_id)): Path<(i64, i64)>,
) -> Result<StatusCode, AppError> {
    state.stream_reshare_scene(id, scene_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[instrument(skip_all)]
pub(super) async fn unlink_scene(
    State(state): State<AppState>,
    Path((id, scene_id)): Path<(i64, i64)>,
) -> Result<StatusCode, AppError> {
    state.stream_unlink_scene(id, scene_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
