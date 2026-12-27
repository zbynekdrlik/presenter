//! The study reader's requests (#851): a chapter, a word, what refers to a
//! verse. Every verse is read by `state/study_reading.rs`.

use axum::extract::State;
use axum::Router;
use presenter_api::study::reading::{Chapter, CrossReferences, ReadChapter, ReadCrossReferences};
use presenter_api::study::words::{Occurrences, ReadOccurrences, ReadWord, Word};
use presenter_core::bible::{normalize_strongs, BookScope};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

const MAX_OCCURRENCES_PAGE: u32 = 100;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadChapter, chapter)
        .serve(ReadCrossReferences, cross_references)
        .serve(ReadWord, word)
        .serve(ReadOccurrences, occurrences)
}

/// The `scope` parameter of the Strong's view and `/bible/search`.
pub(super) fn parse_scope(scope: Option<&str>) -> Result<BookScope, AppError> {
    BookScope::parse(scope.unwrap_or_default())
        .ok_or_else(|| AppError::bad_request_message("Neznámy rozsah hľadania"))
}

fn parse_strongs(raw: &str) -> Result<String, AppError> {
    normalize_strongs(raw).ok_or_else(|| AppError::bad_request_message("Neplatné Strongovo číslo"))
}

fn no_such_book() -> AppError {
    AppError::not_found("Preklad alebo kniha neexistuje")
}

#[instrument(skip(state))]
async fn chapter(
    State(state): State<AppState>,
    call: Call<ReadChapter>,
) -> Result<Chapter, AppError> {
    let chapter = state.study_chapter(&call.ask).await?;
    chapter.ok_or_else(no_such_book)
}

#[instrument(skip(state))]
async fn cross_references(
    State(state): State<AppState>,
    call: Call<ReadCrossReferences>,
) -> Result<CrossReferences, AppError> {
    let references = state.study_cross_references(&call.ask).await?;
    references.ok_or_else(no_such_book)
}

#[instrument(skip(state))]
async fn word(State(state): State<AppState>, call: Call<ReadWord>) -> Result<Word, AppError> {
    let word = state.study_word(&parse_strongs(&call.at)?).await?;
    word.ok_or_else(|| AppError::not_found("Heslo v slovníku neexistuje"))
}

#[instrument(skip(state))]
async fn occurrences(
    State(state): State<AppState>,
    Call { at, ask }: Call<ReadOccurrences>,
) -> Result<Occurrences, AppError> {
    let strongs = parse_strongs(&at)?;
    let scope = parse_scope(ask.scope.as_deref())?;
    let limit = ask.limit.unwrap_or(MAX_OCCURRENCES_PAGE);
    let limit = limit.clamp(1, MAX_OCCURRENCES_PAGE);
    Ok(state
        .study_occurrences(&strongs, scope, ask.offset, limit)
        .await?)
}

#[cfg(test)]
mod tests;
