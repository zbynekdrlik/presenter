//! The summaries of recorded talks (#1080). A start answers at once and the job
//! runs on.

use axum::extract::State;
use axum::Router;
use presenter_api::study::talks::{ListTalks, ReadTalk, StartTalk};
use presenter_core::talk_summary::{TalkSummary, TalkSummaryList};
use tracing::instrument;

use super::super::access_identity::AccessEmail;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListTalks, list)
        .serve(ReadTalk, one)
        .serve(StartTalk, start)
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListTalks>,
) -> Result<TalkSummaryList, AppError> {
    Ok(state.study().talks.list().await?)
}

#[instrument(skip(state))]
async fn one(State(state): State<AppState>, call: Call<ReadTalk>) -> Result<TalkSummary, AppError> {
    Ok(state.study().talks.read(call.at).await?)
}

#[instrument(skip_all, fields(again = ask.again))]
async fn start(
    State(state): State<AppState>,
    AccessEmail(email): AccessEmail,
    Call { ask, .. }: Call<StartTalk>,
) -> Result<TalkSummary, AppError> {
    let talks = &state.study().talks;
    Ok(talks.start(&ask.url, ask.again, email.as_deref()).await?)
}
