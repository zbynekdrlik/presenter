//! What Playback plays: the films, photographs and songs of a Google Drive folder
//! the server keeps a copy of (#843), and uploaded ones (#1202). Their lists, a new
//! look into the folder, the upload in pieces, and the files.

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use presenter_api::stream::files::{
    Arrived, BeginUpload, ReadPlayback, ReadUploaded, RefreshPlayback, SendPiece, StopUpload,
    PIECE_BYTES,
};
use presenter_core::missing;
use presenter_core::{
    parse_drive_folder_url, DriveFolder, PlaybackPlaylist, PLAYBACK_UPLOADED_MAX,
};
use presenter_graphics::Version;
use std::time::Duration;
use tracing::instrument;

use super::super::contract::{Call, Reply, Serve, Upload};
use super::super::ranges::file_response;
use super::super::AppError;
use crate::state::AppState;

/// The form around a piece takes some room too.
const BODY_LIMIT: usize = PIECE_BYTES as usize + 64 * 1024;

/// A file goes to the computer of the stream beside the live picture. At the full
/// speed of the cable it pushed the picture out (#1206); with this rest it takes
/// about 130 megabits a second.
const REST: Duration = Duration::from_millis(4);

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(SendPiece, take_piece)
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .serve(BeginUpload, begin_upload)
        .serve(StopUpload, stop_upload)
        .serve(ReadUploaded, read_uploaded)
        .serve(ReadPlayback, read)
        .serve(RefreshPlayback, refresh)
        .route("/stream/playback/{folder_id}/{file_id}", get(serve_file))
        .route(
            "/stream/playback/{folder_id}/{file_id}/copy",
            get(serve_copy),
        )
        .route(
            "/stream/playback/{folder_id}/{file_id}/small",
            get(serve_small),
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

#[instrument(skip_all)]
async fn read_uploaded(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ReadUploaded>,
) -> Result<PlaybackPlaylist, AppError> {
    let ids = ask.ids().take(PLAYBACK_UPLOADED_MAX);
    Ok(state.graphics().playback.uploaded(ids).await?)
}

#[instrument(skip_all)]
async fn begin_upload(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<BeginUpload>,
) -> Result<(), AppError> {
    Ok(state.graphics().playback.begin_upload(id, ask).await?)
}

#[instrument(skip_all)]
async fn take_piece(
    State(state): State<AppState>,
    Upload { at, bytes, .. }: Upload<SendPiece>,
) -> Result<Arrived, AppError> {
    let (id, from) = at;
    let playback = &state.graphics().playback;
    Ok(playback.piece_of_upload(id, from, bytes).await?)
}

#[instrument(skip_all)]
async fn stop_upload(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<StopUpload>,
) -> Result<(), AppError> {
    state.graphics().playback.stop_upload(id).await;
    Ok(())
}

/// `GET /stream/playback/{folder_id}/{file_id}` — a cached file (Range aware).
#[instrument(skip_all)]
async fn serve_file(
    State(state): State<AppState>,
    Path(ids): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve(&state, ids, &headers, Version::Itself).await
}

/// `…/copy` — the same file for a browser without the licensed codecs (#1188).
#[instrument(skip_all)]
async fn serve_copy(
    State(state): State<AppState>,
    Path(ids): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve(&state, ids, &headers, Version::Copy).await
}

/// `…/small` — its small picture, for the editor's list (#1202).
#[instrument(skip_all)]
async fn serve_small(
    State(state): State<AppState>,
    Path(ids): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    serve(&state, ids, &headers, Version::Small).await
}

async fn serve(
    state: &AppState,
    (folder_id, file_id): (String, String),
    headers: &HeaderMap,
    version: Version,
) -> Result<Response, AppError> {
    let file = state
        .graphics()
        .playback
        .file(&folder_id, &file_id, version);
    let file = file.await;
    let file = file.ok_or_else(|| AppError::not_found(missing::FILE))?;
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    file_response(&file.path, &file.mime, range, REST).await
}

#[cfg(test)]
mod tests;
