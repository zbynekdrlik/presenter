//! #1080: the talk summaries of the Study page.
//! - `GET /study/talk-summaries` = whether the site runs them + the newest 50
//!   (no bodies);
//! - `POST /study/talk-summaries` `{url, again?}` = start one, or the stored
//!   one of that video (unless `again`); answers at once, the job runs on
//!   (409 off, 422 not a YouTube link, 429 the day's cap of paid runs);
//! - `GET /study/talk-summaries/{id}` = one with its body (404 unknown).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use presenter_core::talk_summary::{video_id, TalkSummary, TalkSummaryList, TalkSummaryRequest};
use tracing::instrument;

use super::access_identity::AccessEmail;
use super::AppError;
use crate::state::AppState;
use crate::talk_summary::TalkRefusal;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/study/talk-summaries", get(list).post(start))
        .route("/study/talk-summaries/{id}", get(one))
}

#[instrument(skip_all)]
async fn list(State(state): State<AppState>) -> Result<Json<TalkSummaryList>, AppError> {
    Ok(Json(state.list_talk_summaries().await?))
}

#[instrument(skip(state))]
async fn one(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<TalkSummary>, AppError> {
    state
        .talk_summary(id)
        .await?
        .map(Json)
        .ok_or_else(|| AppError::not_found("Zhrnutie neexistuje"))
}

#[instrument(skip_all, fields(again = body.again))]
async fn start(
    State(state): State<AppState>,
    AccessEmail(email): AccessEmail,
    Json(body): Json<TalkSummaryRequest>,
) -> Result<Json<TalkSummary>, AppError> {
    // The refusals that need no database come first: the AI settings are
    // read only for a request that may start a job.
    if !state.talk_summaries_enabled() {
        return Err(refusal(&TalkRefusal::Off));
    }
    if video_id(&body.url).is_none() {
        return Err(refusal(&TalkRefusal::NotYoutube));
    }
    let settings = super::ai::resolve_effective_settings(&state).await?;
    match state
        .start_talk_summary(&body.url, body.again, email.as_deref(), settings)
        .await
    {
        Ok(summary) => Ok(Json(summary)),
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
