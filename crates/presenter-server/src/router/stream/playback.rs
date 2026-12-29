//! The films and photos of a Google Drive folder the server keeps a copy of
//! (#843): their list, a new look into the folder, and the files.
//!
//! A file is found by its two Drive ids in the list the server made itself; no
//! text of a client becomes a part of a path.

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use presenter_api::stream::files::{ReadPlayback, RefreshPlayback};
use presenter_core::{
    is_valid_drive_file_id, is_valid_drive_folder_id, parse_drive_folder_url, DriveFolder,
    PlaybackPlaylist,
};
use tracing::instrument;

use super::super::contract::{Call, Reply, Serve};
use super::super::ranges::file_response;
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPlayback, read)
        .serve(RefreshPlayback, refresh)
        .route("/stream/playback/{folder_id}/{file_id}", get(serve_file))
        .route(
            "/stream/playback/{folder_id}/{file_id}/copy",
            get(serve_copy),
        )
}

fn folder_of(url: &str) -> Result<DriveFolder, AppError> {
    parse_drive_folder_url(url).map_err(|err| {
        AppError::unprocessable(format!("neplatný odkaz na priečinok Google Drive: {err}"))
    })
}

#[instrument(skip_all)]
async fn read(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ReadPlayback>,
) -> Result<PlaybackPlaylist, AppError> {
    let folder = folder_of(&ask.url)?;
    Ok(state.playback_playlist(&folder).await)
}

/// A folder no saved element names yet is read as well.
#[instrument(skip_all)]
async fn refresh(
    State(state): State<AppState>,
    Call { ask, .. }: Call<RefreshPlayback>,
) -> Result<Reply<()>, AppError> {
    let url = ask.url.unwrap_or_default();
    let folder = match url.trim() {
        "" => None,
        url => Some(folder_of(url)?),
    };
    state.request_playback_refresh(folder).await;
    Ok(Reply::accepted(()))
}

/// `GET /stream/playback/{folder_id}/{file_id}` — a cached file (Range aware).
#[instrument(skip_all)]
async fn serve_file(
    State(state): State<AppState>,
    Path(ids): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve(&state, ids, &headers, false).await
}

/// `…/copy` — the same file for a browser without the licensed codecs (#1188).
#[instrument(skip_all)]
async fn serve_copy(
    State(state): State<AppState>,
    Path(ids): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve(&state, ids, &headers, true).await
}

async fn serve(
    state: &AppState,
    (folder_id, file_id): (String, String),
    headers: &HeaderMap,
    copy: bool,
) -> Result<Response, AppError> {
    if !is_valid_drive_folder_id(&folder_id) || !is_valid_drive_file_id(&file_id) {
        return Err(AppError::not_found("playback file not found"));
    }
    let (path, mime) = state
        .playback_file(&folder_id, &file_id, copy)
        .await
        .ok_or_else(|| AppError::not_found("playback file not found"))?;
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    file_response(&path, &mime, range).await
}

#[cfg(test)]
mod tests;
