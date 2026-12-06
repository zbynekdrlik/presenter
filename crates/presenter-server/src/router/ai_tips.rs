//! #1043: the operators' "AI tipy" switch. `GET /bible/suggestions/tips` =
//! who needs the transcript now (an operator reads its own switch as "my id
//! is in `tipsOperators`"); `PUT` `{operatorId, enabled}` switches one
//! operator, answers the view after the supervisor decided on it. A bad id or
//! too many operators = 422 with the Slovak text.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use presenter_core::listen::ai_tips::{AiTipsError, AiTipsSwitch, TranscriptionDemand};
use tracing::instrument;

use super::integrations::extract_actor;
use super::AppError;
use crate::state::AppState;

#[instrument(skip_all)]
pub(super) async fn get_tips(State(state): State<AppState>) -> Json<TranscriptionDemand> {
    Json(state.transcription_demand())
}

#[instrument(skip_all)]
pub(super) async fn put_tips(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(switch): Json<AiTipsSwitch>,
) -> Result<Json<TranscriptionDemand>, AppError> {
    let actor = extract_actor(&headers);
    state
        .set_ai_tips(switch, &actor)
        .await
        .map(Json)
        .map_err(|err| match err.downcast_ref::<AiTipsError>() {
            Some(refusal) => AppError::unprocessable(refusal.to_string()),
            None => AppError::from(err),
        })
}
