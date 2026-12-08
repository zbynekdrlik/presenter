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

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tracing::instrument;

use super::super::stream_playback::{parse_range, ByteRange};
use super::super::AppError;
use crate::state::study_audio::AudioRefusal;
use crate::state::AppState;
use crate::study_audio::{ChapterAudio, StudyAudioError};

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
) -> Result<Json<ChapterAudioDto>, AppError> {
    let voice = body
        .voice
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    match state
        .study_chapter_audio(&body.translation, &body.book_code, body.chapter, voice)
        .await
    {
        Ok(audio) => Ok(Json(audio.into())),
        Err(AudioRefusal::Audio(err)) => Err(AppError::new(
            audio_status(&err),
            anyhow::anyhow!(err.to_string()),
        )),
        Err(AudioRefusal::NotFound) => Err(AppError::not_found("Preklad alebo kniha neexistuje")),
        Err(AudioRefusal::Read(err)) => Err(err.into()),
    }
}

#[instrument(skip_all)]
async fn file(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let Some(key) = name.strip_suffix(".mp3") else {
        return Err(AppError::not_found("Nahrávka neexistuje"));
    };
    let bytes = state
        .study_audio_recording(key)
        .await
        .map_err(|err| AppError::new(audio_status(&err), anyhow::anyhow!(err.to_string())))?
        .ok_or_else(|| AppError::not_found("Nahrávka neexistuje"))?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    Ok(ranged(bytes, range))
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

/// 200, 206 for one range, 416 past the end.
fn ranged(bytes: Vec<u8>, range: Option<&str>) -> Response {
    let len = bytes.len() as u64;
    let (status, start, end) = match parse_range(range, len) {
        ByteRange::Full => (StatusCode::OK, 0, len.saturating_sub(1)),
        ByteRange::Partial { start, end } => (StatusCode::PARTIAL_CONTENT, start, end),
        ByteRange::Unsatisfiable => {
            let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            set(
                &mut response,
                header::CONTENT_RANGE,
                &format!("bytes */{len}"),
            );
            set(&mut response, header::ACCEPT_RANGES, "bytes");
            return response;
        }
    };
    let body = if len == 0 {
        Vec::new()
    } else {
        bytes[start as usize..=end as usize].to_vec()
    };
    let count = body.len();
    let mut response = (status, Body::from(body)).into_response();
    set(&mut response, header::CONTENT_TYPE, "audio/mpeg");
    set(&mut response, header::CONTENT_LENGTH, &count.to_string());
    set(&mut response, header::ACCEPT_RANGES, "bytes");
    // The key names the text and the voice: the bytes behind it never change.
    set(
        &mut response,
        header::CACHE_CONTROL,
        "private, max-age=86400",
    );
    if status == StatusCode::PARTIAL_CONTENT {
        set(
            &mut response,
            header::CONTENT_RANGE,
            &format!("bytes {start}-{end}/{len}"),
        );
    }
    response
}

fn set(response: &mut Response, name: header::HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        response.headers_mut().insert(name, value);
    }
}
