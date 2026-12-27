//! The Bible read aloud (#1051). Asking for a chapter's recording may cost
//! money, so it is a write and no prefetch ever triggers it. Two reads are not
//! requests of the contract:
//!
//! - `GET /bible/study/audio/file/{key}.mp3` — the recording, Range aware
//!   (Safari plays audio only from a server answering ranges).
//! - `GET /bible/study/audio/timing/{key}` — a stored recording's verse starts,
//!   for the other hall (with the file above it copies a recording). Both read
//!   only what is stored: 404 when there is none, never a synthesis.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use presenter_api::study::audio::{Audio, ReadAloud, ReadAudio, Recording};
use presenter_study::ChapterTiming;
use serde::Deserialize;
use tracing::instrument;

use super::super::contract::{Call, Reply, Serve};
use super::super::ranges::{bytes_response, file_response};
use super::super::AppError;
use crate::state::AppState;

const MP3: &str = "audio/mpeg";

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadAudio, offer)
        .serve(ReadAloud, chapter)
        .route("/bible/study/audio/file/{name}", get(file))
        .route("/bible/study/audio/timing/{key}", get(timing))
}

#[instrument(skip_all)]
async fn offer(State(state): State<AppState>, _: Call<ReadAudio>) -> Result<Audio, AppError> {
    Ok(state.study().aloud.offer().await)
}

#[instrument(skip_all, fields(translation = %ask.translation, book = %ask.book_code, chapter = ask.chapter))]
async fn chapter(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ReadAloud>,
) -> Result<Reply<Recording>, AppError> {
    Ok(match state.study().aloud.chapter(&ask).await? {
        ready @ Recording::Ready(_) => ready.into(),
        preparing @ Recording::Preparing(_) => Reply::accepted(preparing),
    })
}

/// `?from=A&to=B` (#1067): verses A..=B as their own file.
#[derive(Debug, Deserialize)]
struct VerseRange {
    from: Option<u16>,
    to: Option<u16>,
}

#[instrument(skip_all, fields(from = ?verses.from, to = ?verses.to))]
async fn file(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(verses): Query<VerseRange>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let Some(key) = name.strip_suffix(".mp3") else {
        return Err(AppError::not_found("Nahrávka neexistuje"));
    };
    let aloud = &state.study().aloud;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match (verses.from, verses.to) {
        (None, None) => file_response(&aloud.file(key).await?, MP3, range).await,
        (Some(from), Some(to)) => {
            let bytes = aloud.verses(key, from, to).await?;
            Ok(bytes_response(bytes, MP3, range))
        }
        _ => Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            anyhow::anyhow!("Úsek nahrávky potrebuje from aj to"),
        )),
    }
}

#[instrument(skip_all)]
async fn timing(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<ChapterTiming>, AppError> {
    Ok(Json(state.study().aloud.timing(&key).await?))
}
