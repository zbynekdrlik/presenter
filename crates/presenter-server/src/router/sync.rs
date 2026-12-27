//! #555 song-sync HTTP surface: what the other site reads, and the status of
//! the last cycle.
use axum::{
    extract::{Path, State},
    Json,
};
use tracing::instrument;

use super::AppError;
use crate::state::sync::{
    SyncLibraryManifestEntryDto, SyncManifestEntryDto, SyncPresentationDto, SyncStatus,
};
use crate::state::AppState;

#[instrument(skip_all)]
pub(super) async fn get_sync_manifest(
    State(state): State<AppState>,
) -> Result<Json<Vec<SyncManifestEntryDto>>, AppError> {
    let rows = state.repository().list_sync_manifest().await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| SyncManifestEntryDto {
                sync_id: r.sync_id,
                library_name: r.library_name,
                library_sync_id: r.library_sync_id,
                name: r.name,
                updated_at: r.updated_at,
                deleted_at: r.deleted_at,
            })
            .collect(),
    ))
}

#[instrument(skip_all)]
pub(super) async fn get_sync_library_manifest(
    State(state): State<AppState>,
) -> Result<Json<Vec<SyncLibraryManifestEntryDto>>, AppError> {
    let rows = state.repository().list_library_sync_manifest().await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| SyncLibraryManifestEntryDto {
                sync_id: r.sync_id,
                name: r.name,
                updated_at: r.updated_at,
                deleted_at: r.deleted_at,
            })
            .collect(),
    ))
}

#[instrument(skip_all)]
pub(super) async fn get_sync_presentation(
    Path(sync_id): Path<String>,
    State(state): State<AppState>,
) -> Result<Json<SyncPresentationDto>, AppError> {
    match state.repository().fetch_sync_presentation(&sync_id).await? {
        Some(p) => Ok(Json(SyncPresentationDto {
            sync_id: p.sync_id,
            library_name: p.library_name,
            library_sync_id: p.library_sync_id,
            name: p.name,
            updated_at: p.updated_at,
            deleted_at: p.deleted_at,
            slides: p.slides,
        })),
        None => Err(AppError::not_found(format!(
            "sync presentation {sync_id} not found"
        ))),
    }
}

#[instrument(skip_all)]
pub(super) async fn get_sync_status(
    State(state): State<AppState>,
) -> Result<Json<SyncStatus>, AppError> {
    Ok(Json(state.sync_status_snapshot().await))
}
