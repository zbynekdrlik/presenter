use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};
use tracing::instrument;

use super::super::AppError;
use super::extract_actor;
use crate::state::AppState;
use presenter_core::{VideoSource, VideoSourceDraft, VideoSourceId};
use presenter_persistence::SettingsAuditSource;
use uuid::Uuid;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoSourceDto {
    id: VideoSourceId,
    ndi_name: String,
    is_active: bool,
    created_at: String,
    updated_at: String,
}

impl VideoSourceDto {
    fn from_source(source: VideoSource) -> Self {
        Self {
            id: source.id,
            ndi_name: source.ndi_name,
            is_active: source.is_active,
            created_at: source.created_at.to_rfc3339(),
            updated_at: source.updated_at.to_rfc3339(),
        }
    }
}

/// Create/rename body. #789: the NDI name is the only identity. Deliberately
/// NOT `deny_unknown_fields` — a pre-#789 caller that still sends `label` keeps
/// working and the label is ignored.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoSourceRequest {
    ndi_name: String,
}

/// A blank NDI name is the CLIENT's mistake → 422, never the 500 a bare
/// `anyhow` validation error would fall through to (#789 review).
fn validated_draft(payload: VideoSourceRequest) -> Result<VideoSourceDraft, AppError> {
    let draft = VideoSourceDraft::new(payload.ndi_name);
    draft
        .validate()
        .map_err(|err| AppError::unprocessable(err.to_string()))?;
    Ok(draft)
}

#[instrument(skip_all)]
pub(crate) async fn list_video_sources(
    State(state): State<AppState>,
) -> Result<Json<Vec<VideoSourceDto>>, AppError> {
    let sources = state.list_video_sources().await?;
    let payload = sources
        .into_iter()
        .map(VideoSourceDto::from_source)
        .collect::<Vec<_>>();
    Ok(Json(payload))
}

/// `GET /integrations/video-sources/status` (#546) — is each mapped NDI source
/// actually working right now, and what IS on the network?
///
/// A separate read-only endpoint rather than a field on the CRUD list: the "what is
/// on the network" answer is a page-level fact, not a per-row one, and the existing
/// list contract (a bare array) stays byte-identical.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoSourceStatusResponse {
    ndi_available: bool,
    discovered: Vec<String>,
    sources: Vec<VideoSourceStatusDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoSourceStatusDto {
    id: String,
    ndi_name: String,
    is_active: bool,
    state: String,
    detail: Option<String>,
    /// #925: the address the source is on the network at but this server could not
    /// connect to (`null` unless `state` is `unreachable`).
    unreachable_address: Option<String>,
}

#[instrument(skip_all)]
pub(crate) async fn video_source_status(
    State(state): State<AppState>,
) -> Result<Json<VideoSourceStatusResponse>, AppError> {
    let snapshot = state.video_source_status().await?;
    Ok(Json(VideoSourceStatusResponse {
        ndi_available: snapshot.ndi_available,
        discovered: snapshot.discovered,
        sources: snapshot
            .sources
            .into_iter()
            .map(|s| VideoSourceStatusDto {
                id: s.id,
                ndi_name: s.ndi_name,
                is_active: s.is_active,
                state: s.state.as_str().to_string(),
                detail: s.detail,
                unreachable_address: s.unreachable_address,
            })
            .collect(),
    }))
}

#[instrument(skip_all)]
pub(crate) async fn create_video_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<VideoSourceRequest>,
) -> Result<Json<VideoSourceDto>, AppError> {
    let draft = validated_draft(payload)?;
    let actor = extract_actor(&headers);
    let source = state
        .create_video_source(draft, SettingsAuditSource::HttpSetter, &actor)
        .await?;
    Ok(Json(VideoSourceDto::from_source(source)))
}

#[instrument(skip_all)]
pub(crate) async fn update_video_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(payload): Json<VideoSourceRequest>,
) -> Result<Json<VideoSourceDto>, AppError> {
    let draft = validated_draft(payload)?;
    let actor = extract_actor(&headers);
    // #633: `RepositoryError::NotFound` maps to 404 by default via the
    // centralized `From<anyhow::Error> for AppError`.
    let source = state
        .update_video_source(
            VideoSourceId::from_uuid(id),
            draft,
            SettingsAuditSource::HttpSetter,
            &actor,
        )
        .await?;
    Ok(Json(VideoSourceDto::from_source(source)))
}

#[instrument(skip_all)]
pub(crate) async fn delete_video_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode, AppError> {
    let actor = extract_actor(&headers);
    state
        .delete_video_source(
            VideoSourceId::from_uuid(id),
            SettingsAuditSource::HttpSetter,
            &actor,
        )
        .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[instrument(skip_all)]
pub(crate) async fn activate_video_source(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<VideoSourceDto>, AppError> {
    let actor = extract_actor(&headers);
    let source = state
        .activate_video_source(
            VideoSourceId::from_uuid(id),
            SettingsAuditSource::HttpSetter,
            &actor,
        )
        .await?;
    Ok(Json(VideoSourceDto::from_source(source)))
}

#[instrument(skip_all)]
pub(crate) async fn deactivate_video_sources(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<axum::http::StatusCode, AppError> {
    let actor = extract_actor(&headers);
    state
        .deactivate_video_sources(SettingsAuditSource::HttpSetter, &actor)
        .await?;
    Ok(axum::http::StatusCode::OK)
}
