//! `GET /listen/transcripts/{date}` (#1163): what the microphones heard on one
//! day, each word with the time it was spoken. Another program reads it (the one
//! that cuts clips from the recordings), with a key of its own
//! (`access::ProgramKeys`), because it is people's speech. A day is kept as long
//! as the transcript is (7 days). Only the main address has it.

use axum::extract::{Path, State};
use axum::http::{header::WWW_AUTHENTICATE, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, NaiveDate, Utc};
use presenter_core::listen::transcript::{HeardWord, KeptSentence};
use serde::Serialize;

use super::client::ClientIp;
use super::AppError;
use crate::state::AppState;

pub(super) const PATH: &str = "/listen/transcripts/{date}";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DayTranscript {
    date: NaiveDate,
    /// Of all the microphones, in the order they were finished.
    sentences: Vec<Sentence>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Sentence {
    id: u64,
    mic_id: String,
    language: Option<String>,
    text: String,
    translation: Option<String>,
    closed_at: DateTime<Utc>,
    words: Vec<HeardWord>,
}

impl From<KeptSentence> for Sentence {
    fn from(KeptSentence { sentence, words }: KeptSentence) -> Self {
        Self {
            id: sentence.id,
            mic_id: sentence.mic_id,
            language: sentence.language,
            text: sentence.text,
            translation: sentence.translation,
            closed_at: sentence.closed_at,
            words,
        }
    }
}

pub(super) async fn read_day(
    State(state): State<AppState>,
    ClientIp(client): ClientIp,
    headers: HeaderMap,
    Path(asked): Path<String>,
) -> Result<Response, AppError> {
    let readers = state.transcript_readers();
    if readers.is_empty() {
        return Err(AppError::not_found("nobody reads the transcripts here"));
    }
    let Some(reader) = readers.who(&headers) else {
        tracing::warn!(client, day = ?asked, "a transcript was asked for without a valid key");
        let refused = AppError::new(
            StatusCode::UNAUTHORIZED,
            anyhow::anyhow!("a transcript needs `Authorization: Bearer <key>`"),
        );
        return Ok(([(WWW_AUTHENTICATE, "Bearer")], refused).into_response());
    };
    let Ok(date) = asked.parse::<NaiveDate>() else {
        return Err(AppError::bad_request_message(
            "the day is written like 2026-12-31",
        ));
    };
    let kept = state.transcript_of(date).await?;
    tracing::info!(reader, client, %date, sentences = kept.len(), "a transcript was read");
    let sentences = kept.into_iter().map(Sentence::from).collect();
    Ok(Json(DayTranscript { date, sentences }).into_response())
}

#[cfg(test)]
mod tests;
