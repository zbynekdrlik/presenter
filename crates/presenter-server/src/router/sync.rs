//! What the other hall reads of the songs here (#555), and how the exchange is
//! doing.

use axum::{
    extract::{Path, State},
    Json,
};
use presenter_core::{LibraryMark, SongCopy, SongMark};
use presenter_library::SyncStatus;
use tracing::instrument;

use super::AppError;
use crate::state::AppState;

#[instrument(skip_all)]
pub(super) async fn get_sync_manifest(
    State(state): State<AppState>,
) -> Result<Json<Vec<SongMark>>, AppError> {
    Ok(Json(state.songbook().exchange.songs().await?))
}

#[instrument(skip_all)]
pub(super) async fn get_sync_library_manifest(
    State(state): State<AppState>,
) -> Result<Json<Vec<LibraryMark>>, AppError> {
    Ok(Json(state.songbook().exchange.libraries().await?))
}

#[instrument(skip_all)]
pub(super) async fn get_sync_presentation(
    Path(sync_id): Path<String>,
    State(state): State<AppState>,
) -> Result<Json<SongCopy>, AppError> {
    let song = state.songbook().exchange.song(&sync_id).await?;
    let missing = || AppError::not_found(format!("sync presentation {sync_id} not found"));
    song.map(Json).ok_or_else(missing)
}

#[instrument(skip_all)]
pub(super) async fn get_sync_status(State(state): State<AppState>) -> Json<SyncStatus> {
    Json(state.songbook().exchange.status())
}
