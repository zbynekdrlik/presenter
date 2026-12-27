//! #1043: the operators' "AI tipy" switch. A read tells who needs the
//! transcript now (an operator reads its own switch as "my id is in
//! `tipsOperators`"); a write switches one operator and answers the view after
//! the supervisor decided on it. A bad id or too many operators = 422 with the
//! Slovak text.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Router;
use presenter_api::bible::wall::{ReadTips, SwitchTips};
use presenter_core::listen::ai_tips::{AiTipsError, TranscriptionDemand};
use tracing::instrument;

use super::contract::{Call, Serve};
use super::integrations::extract_actor;
use super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadTips, tips)
        .serve(SwitchTips, switch_tips)
}

#[instrument(skip_all)]
async fn tips(
    State(state): State<AppState>,
    _: Call<ReadTips>,
) -> Result<TranscriptionDemand, AppError> {
    Ok(state.transcription_demand())
}

#[instrument(skip_all)]
async fn switch_tips(
    State(state): State<AppState>,
    headers: HeaderMap,
    call: Call<SwitchTips>,
) -> Result<TranscriptionDemand, AppError> {
    let actor = extract_actor(&headers);
    let demand = state.set_ai_tips(call.ask, &actor).await;
    demand.map_err(|err| match err.downcast_ref::<AiTipsError>() {
        Some(refusal) => AppError::unprocessable(refusal.to_string()),
        None => AppError::from(err),
    })
}
