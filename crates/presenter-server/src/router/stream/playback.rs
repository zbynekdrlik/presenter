//! The films and photos of a Google Drive folder the server keeps a copy of
//! (#843): their list, a new look into the folder, and the files.

use axum::extract::{Path, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use presenter_api::stream::files::{ReadPlayback, RefreshPlayback};
use presenter_core::missing;
use presenter_core::{parse_drive_folder_url, DriveFolder, PlaybackPlaylist};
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
    parse_drive_folder_url(url).map_err(|err| AppError::unprocessable(err.to_string()))
}

#[instrument(skip_all)]
async fn read(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ReadPlayback>,
) -> Result<PlaybackPlaylist, AppError> {
    let folder = folder_of(&ask.url)?;
    Ok(state.graphics().playback.playlist(&folder).await)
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
    state.graphics().playback.refresh(folder).await;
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
    let file = state.graphics().playback.file(&folder_id, &file_id, copy);
    let file = file.await;
    let file = file.ok_or_else(|| AppError::not_found(missing::FILE))?;
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    file_response(&file.path, &file.mime, range).await
}

#[cfg(test)]
mod tests;
