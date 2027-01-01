//! The Bible read aloud (#1051). Asking for a chapter's recording may cost
//! money, so it is a write and no prefetch ever triggers it. Three reads are not
//! requests of the contract:
//!
//! - `GET /bible/study/audio/file/{key}.mp3` — the recording, Range aware
//!   (Safari plays audio only from a server answering ranges).
//! - `GET /bible/study/audio/timing/{key}` — a stored recording's verse starts,
//!   for the other hall (with the file above it copies a recording). Both read
//!   only what is stored: 404 when there is none, never a synthesis.
//! - `GET /bible/study/audio/voices` — in which voices there are recordings, so
//!   that the other hall knows under which keys to ask (#1213).

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use presenter_api::study::audio::{Audio, ReadAloud, ReadAudio, Recording};
use presenter_study::{ChapterTiming, Speaker};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::time::Duration;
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
        .route("/bible/study/audio/voices", get(voices))
}

#[instrument(skip_all)]
async fn offer(State(state): State<AppState>, _: Call<ReadAudio>) -> Result<Audio, AppError> {
    Ok(state.study().aloud.offer())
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

/// `?from=A&to=B` (#1067): verses A..=B as their own file; with `&place=KEY`
/// (#1171) after the recording of their place.
#[derive(Debug, Deserialize)]
struct VerseRange {
    from: Option<u16>,
    to: Option<u16>,
    place: Option<String>,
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
        (None, None) => file_response(&aloud.file(key).await?, MP3, range, Duration::ZERO).await,
        cut => {
            let bytes = aloud.verses(key, cut, verses.place.as_deref()).await?;
            Ok(bytes_response(bytes, MP3, range))
        }
    }
}

#[instrument(skip_all)]
async fn timing(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<ChapterTiming>, AppError> {
    Ok(Json(state.study().aloud.timing(&key).await?))
}

#[instrument(skip_all)]
async fn voices(State(state): State<AppState>) -> Result<Json<BTreeSet<Speaker>>, AppError> {
    Ok(Json(state.study().aloud.voices().await?))
}
