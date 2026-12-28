//! The countdown to the start and the preacher's time: `presenter_api::timers`.

use axum::extract::State;
use axum::Router;
use presenter_api::timers::{CommandTimers, ReadTimers};
use presenter_core::timer::TimerError;
use presenter_core::TimersOverview;
use tracing::instrument;

use super::contract::{Call, Serve};
use super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadTimers, timers)
        .serve(CommandTimers, command)
}

#[instrument(skip_all)]
async fn timers(
    State(state): State<AppState>,
    _: Call<ReadTimers>,
) -> Result<TimersOverview, AppError> {
    Ok(state.program().shown().timers())
}

#[instrument(skip_all)]
async fn command(
    State(state): State<AppState>,
    call: Call<CommandTimers>,
) -> Result<TimersOverview, AppError> {
    let done = state.program().command_timers(&call.ask).await;
    done.map_err(|err| match err.downcast_ref::<TimerError>() {
        Some(refusal) => AppError::bad_request_message(refusal.to_string()),
        None => err.into(),
    })
}

#[cfg(test)]
mod tests;
