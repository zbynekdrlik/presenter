//! A chapter, what refers to a verse, a word of the original, a reading plan
//! (#851, #1067).

use axum::extract::State;
use axum::Router;
use presenter_api::study::reading::{
    Chapter, CrossReferences, ReadChapter, ReadCrossReferences, ReadPlan,
};
use presenter_api::study::words::{Occurrences, ReadOccurrences, ReadWord, Word};
use presenter_core::bible::normalize_strongs;
use presenter_core::bible::reading_plan::BoundPlan;
use tracing::instrument;

use super::super::bible::parse_scope;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

const MAX_OCCURRENCES_PAGE: u32 = 100;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadChapter, chapter)
        .serve(ReadCrossReferences, cross_references)
        .serve(ReadWord, word)
        .serve(ReadOccurrences, occurrences)
        .serve(ReadPlan, plan)
}

fn parse_strongs(raw: &str) -> Result<String, AppError> {
    normalize_strongs(raw).ok_or_else(|| AppError::bad_request_message("Neplatné Strongovo číslo"))
}

#[instrument(skip(state))]
async fn chapter(
    State(state): State<AppState>,
    call: Call<ReadChapter>,
) -> Result<Chapter, AppError> {
    Ok(state.study().reader.chapter(&call.ask).await?)
}

#[instrument(skip(state))]
async fn cross_references(
    State(state): State<AppState>,
    call: Call<ReadCrossReferences>,
) -> Result<CrossReferences, AppError> {
    Ok(state.study().reader.cross_references(&call.ask).await?)
}

#[instrument(skip(state))]
async fn word(State(state): State<AppState>, call: Call<ReadWord>) -> Result<Word, AppError> {
    let strongs = parse_strongs(&call.at)?;
    Ok(state.study().reader.word(&strongs).await?)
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
    let reader = &state.study().reader;
    Ok(reader
        .occurrences(&strongs, scope, ask.offset, limit)
        .await?)
}

#[instrument(skip(state))]
async fn plan(State(state): State<AppState>, call: Call<ReadPlan>) -> Result<BoundPlan, AppError> {
    Ok(state.study().reader.plan(&call.at).await?)
}
