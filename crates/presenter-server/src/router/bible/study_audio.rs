//! The study page's read-aloud API (#1051). JSON camelCase like the other
//! study routes:
//!
//! - `GET /bible/study/audio` — on or off (and why), the voices per language,
//!   the characters used this month and the cap.
//! - `POST /bible/study/audio/chapter` `{translation, bookCode, chapter, voice?}`
//!   — the chapter's recording (synthesised on the first ask; a POST because
//!   it may cost money, so no prefetch ever triggers it).
//! - `GET /bible/study/audio/file/{key}.mp3` — the recording, Range aware
//!   (Safari plays audio only from a server answering ranges).
//! - `GET /bible/study/audio/timing/{key}` — a stored recording's verse starts,
//!   for the other site (with the file above: the peer copy). Both read only
//!   the cache: 404 when it has none, never a synthesis.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tracing::instrument;

use super::super::stream_playback::{bytes_response, file_response};
use super::super::AppError;
use crate::state::study_audio::AudioRefusal;
use crate::state::AppState;
use crate::study_audio::cache::range_times;
use crate::study_audio::mp3::slice;
use crate::study_audio::{ChapterAudio, ChapterOutcome, StudyAudioError};

/// What the page shows while a chapter is synthesised (#1067).
const PREPARING: &str = "Pripravujem čítanie…";

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/bible/study/audio", get(status))
        .route("/bible/study/audio/chapter", post(chapter))
        .route("/bible/study/audio/file/{name}", get(file))
        .route("/bible/study/audio/timing/{key}", get(timing))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VoiceDto {
    /// What the server is asked for (`Adrian`).
    name: String,
    /// What the page shows (today the same name).
    label: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusDto {
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    voices: BTreeMap<String, Vec<VoiceDto>>,
    used_characters: u64,
    monthly_characters: u64,
}

#[instrument(skip_all)]
async fn status(State(state): State<AppState>) -> Json<StatusDto> {
    let status = state.study_audio_status().await;
    Json(StatusDto {
        enabled: status.enabled,
        reason: status.reason,
        voices: status
            .voices
            .into_iter()
            .map(|(language, names)| {
                let list = names
                    .into_iter()
                    .map(|name| VoiceDto {
                        label: name.clone(),
                        name,
                    })
                    .collect();
                (language, list)
            })
            .collect(),
        used_characters: status.used,
        monthly_characters: status.cap,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterBody {
    translation: String,
    book_code: String,
    chapter: u16,
    #[serde(default)]
    voice: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VerseStartDto {
    verse: u16,
    start: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChapterAudioDto {
    url: String,
    voice: String,
    duration: f64,
    cached: bool,
    verses: Vec<VerseStartDto>,
}

impl From<ChapterAudio> for ChapterAudioDto {
    fn from(audio: ChapterAudio) -> Self {
        Self {
            url: format!("/bible/study/audio/file/{}.mp3", audio.key),
            voice: audio.timing.voice,
            duration: audio.timing.duration,
            cached: audio.cached,
            verses: audio
                .timing
                .verses
                .into_iter()
                .map(|v| VerseStartDto {
                    verse: v.verse,
                    start: v.start,
                })
                .collect(),
        }
    }
}

/// The HTTP status of a refusal; its text is the page's sentence.
pub(super) fn audio_status(err: &StudyAudioError) -> StatusCode {
    match err {
        StudyAudioError::Off(_) => StatusCode::CONFLICT,
        StudyAudioError::NoVoice | StudyAudioError::UnknownVoice | StudyAudioError::Empty => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        StudyAudioError::Cap { .. } => StatusCode::TOO_MANY_REQUESTS,
        StudyAudioError::Provider(_) => StatusCode::BAD_GATEWAY,
        StudyAudioError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[instrument(skip_all, fields(translation = %body.translation, book = %body.book_code, chapter = body.chapter))]
async fn chapter(
    State(state): State<AppState>,
    Json(body): Json<ChapterBody>,
) -> Result<Response, AppError> {
    let voice = body
        .voice
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    match state
        .study_chapter_audio(&body.translation, &body.book_code, body.chapter, voice)
        .await
    {
        Ok(ChapterOutcome::Ready(audio)) => Ok(Json(ChapterAudioDto::from(audio)).into_response()),
        // #1067: a synthesis still running — never one request past the
        // tunnel's 100 s; the page asks again.
        Ok(ChapterOutcome::Preparing) => Ok((
            StatusCode::ACCEPTED,
            Json(serde_json::json!({"preparing": true, "message": PREPARING})),
        )
            .into_response()),
        Err(AudioRefusal::Audio(err)) => Err(AppError::new(
            audio_status(&err),
            anyhow::anyhow!(err.to_string()),
        )),
        Err(AudioRefusal::NotFound) => Err(AppError::not_found("Preklad alebo kniha neexistuje")),
        Err(AudioRefusal::Read(err)) => Err(err.into()),
    }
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
    let path = state
        .study_audio_recording(key)
        .await
        .map_err(|err| AppError::new(audio_status(&err), anyhow::anyhow!(err.to_string())))?
        .ok_or_else(|| AppError::not_found("Nahrávka neexistuje"))?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match (verses.from, verses.to) {
        (None, None) => file_response(&path, "audio/mpeg", range).await,
        (Some(from), Some(to)) => {
            let bytes = verse_range(&state, key, &path, from, to).await?;
            Ok(bytes_response(bytes, "audio/mpeg", range))
        }
        _ => Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            anyhow::anyhow!("Úsek nahrávky potrebuje from aj to"),
        )),
    }
}

/// The frames of verses `from..=to` of a stored recording, cut at their
/// frame boundaries (cache only: never a synthesis).
async fn verse_range(
    state: &AppState,
    key: &str,
    path: &std::path::Path,
    from: u16,
    to: u16,
) -> Result<Vec<u8>, AppError> {
    let missing = || AppError::not_found("Taký úsek nahrávka nemá");
    let timing = state
        .study_audio_timing(key)
        .await
        .map_err(|err| AppError::new(audio_status(&err), anyhow::anyhow!(err.to_string())))?
        .ok_or_else(missing)?;
    let (start, end) = range_times(&timing.verses, from, to).ok_or_else(missing)?;
    let file = tokio::fs::read(path)
        .await
        .map_err(|err| AppError::internal(format!("study audio unreadable: {err}")))?;
    let cut = tokio::task::spawn_blocking(move || slice(&file, start, end))
        .await
        .map_err(|err| AppError::internal(format!("study audio cut failed: {err}")))?;
    tracing::debug!(
        target: "presenter::study::audio",
        key, from, to, start, end = ?end, bytes = cut.as_ref().map(Vec::len),
        "verse range cut"
    );
    cut.ok_or_else(missing)
}

#[instrument(skip_all)]
async fn timing(
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<crate::study_audio::cache::ChapterTiming>, AppError> {
    state
        .study_audio_timing(&key)
        .await
        .map_err(|err| AppError::new(audio_status(&err), anyhow::anyhow!(err.to_string())))?
        .map(Json)
        .ok_or_else(|| AppError::not_found("Nahrávka neexistuje"))
}
