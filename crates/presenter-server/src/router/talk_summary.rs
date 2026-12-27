//! #1080: the talk summaries of the Study page. A start answers at once and the
//! job runs on; it is refused with 409 where the site makes none, 422 for what
//! is no YouTube link and 429 past the day's cap of paid runs.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::study::talks::{ListTalks, ReadTalk, StartTalk};
use presenter_core::talk_summary::{video_id, TalkSummary, TalkSummaryList};
use tracing::instrument;

use super::access_identity::AccessEmail;
use super::contract::{Call, Serve};
use super::AppError;
use crate::state::AppState;
use crate::talk_summary::TalkRefusal;

pub(crate) fn routes() -> Router<AppState> {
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
    Ok(state.list_talk_summaries().await?)
}

#[instrument(skip(state))]
async fn one(State(state): State<AppState>, call: Call<ReadTalk>) -> Result<TalkSummary, AppError> {
    let summary = state.talk_summary(call.at).await?;
    summary.ok_or_else(|| AppError::not_found("Zhrnutie neexistuje"))
}

#[instrument(skip_all, fields(again = ask.again))]
async fn start(
    State(state): State<AppState>,
    AccessEmail(email): AccessEmail,
    Call { ask, .. }: Call<StartTalk>,
) -> Result<TalkSummary, AppError> {
    // The refusals that need no database come first: the AI settings are
    // read only for a request that may start a job.
    if !state.talk_summaries_enabled() {
        return Err(refusal(&TalkRefusal::Off));
    }
    if video_id(&ask.url).is_none() {
        return Err(refusal(&TalkRefusal::NotYoutube));
    }
    let settings = super::ai::resolve_effective_settings(&state).await?;
    match state
        .start_talk_summary(&ask.url, ask.again, email.as_deref(), settings)
        .await
    {
        Ok(summary) => Ok(summary),
        Err(err) => match err.downcast_ref::<TalkRefusal>() {
            Some(refused) => Err(refusal(refused)),
            None => Err(err.into()),
        },
    }
}

/// A refusal's status; its text is the page's Slovak sentence.
fn refusal(refused: &TalkRefusal) -> AppError {
    let status = match refused {
        TalkRefusal::Off => StatusCode::CONFLICT,
        TalkRefusal::NotYoutube => StatusCode::UNPROCESSABLE_ENTITY,
        TalkRefusal::DailyCap(_) => StatusCode::TOO_MANY_REQUESTS,
    };
    AppError::new(status, anyhow::anyhow!(refused.to_string()))
}

#[cfg(test)]
mod tests;
