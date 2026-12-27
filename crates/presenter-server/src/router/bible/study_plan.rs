//! A committed reading plan (#1067), every
//! reference bound to the installed translations (the plan's own first, then
//! its fallbacks) with the one resolver. References only: the page reads the
//! text like any chapter.

use axum::extract::State;
use axum::Router;
use presenter_api::study::reading::ReadPlan;
use presenter_core::bible::reading_plan::{bind_plan, committed_plan, BoundPlan};
use presenter_core::bible::resolver::Versification;
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new().serve(ReadPlan, plan)
}

#[instrument(skip(state))]
async fn plan(State(state): State<AppState>, call: Call<ReadPlan>) -> Result<BoundPlan, AppError> {
    let plan = committed_plan(&call.at)
        .map_err(|err| anyhow::anyhow!("committed reading plan does not parse: {err}"))?
        .ok_or_else(|| AppError::not_found("Plán čítania neexistuje"))?;
    let mut structures = Vec::new();
    for code in plan.source_codes() {
        // A translation that is not installed has no rows: nothing binds to it.
        let rows = state.bible_book_chapter_summaries(code).await?;
        structures.push((code, Versification::from_chapter_summaries(&rows)));
    }
    let sources: Vec<(&str, &Versification)> = structures
        .iter()
        .map(|(code, structure)| (*code, structure))
        .collect();
    let bound = bind_plan(&plan, &sources);
    let unbound: Vec<&str> = bound
        .days
        .iter()
        .flat_map(|day| &day.passages)
        .filter(|passage| passage.translation.is_none())
        .map(|passage| passage.label.as_str())
        .collect();
    if unbound.is_empty() {
        tracing::debug!(target: "presenter::study::plan", plan = %plan.id, "plan bound");
    } else {
        tracing::warn!(
            target: "presenter::study::plan",
            plan = %plan.id,
            missing = unbound.len(),
            first = unbound[0],
            "plan passages no installed translation has"
        );
    }
    Ok(bound)
}

#[cfg(test)]
mod tests;
