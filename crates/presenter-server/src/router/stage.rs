//! The stage: `presenter_api::stage`, for the operator's page, the displays
//! and the programs that put their own texts on it.

use axum::extract::State;
use axum::Router;
use presenter_api::stage::{
    BroadcastLive, ClearStage, ReadBroadcastLive, ReadConnections, ReadLayout, ReadLayouts,
    ReadSnapshot, ReadTextMode, SelectLayout, Selected, SetBroadcastLive, SetTextMode, ShowSlide,
    ShowTexts, TextMode,
};
use presenter_core::{StageClientSnapshot, StageDisplayLayout, StageDisplaySnapshot};
use tracing::instrument;

use super::contract::{Call, Serve};
use super::AppError;
use crate::state::AppState;

#[cfg(test)]
mod tests;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadLayouts, layouts)
        .serve(ReadLayout, layout)
        .serve(SelectLayout, select_layout)
        .serve(ReadConnections, connections)
        .serve(ReadSnapshot, snapshot)
        .serve(ShowSlide, show_slide)
        .serve(ShowTexts, show_texts)
        .serve(ClearStage, clear)
        .serve(ReadBroadcastLive, broadcast_live)
        .serve(SetBroadcastLive, set_broadcast_live)
        .serve(ReadTextMode, text_mode)
        .serve(SetTextMode, set_text_mode)
}

#[instrument(skip_all)]
async fn layouts(_: Call<ReadLayouts>) -> Result<Vec<StageDisplayLayout>, AppError> {
    // Not the camera crew's: that is a page of its own, whatever the displays
    // show.
    Ok(StageDisplayLayout::operator_selectable())
}

#[instrument(skip_all)]
async fn layout(State(state): State<AppState>, _: Call<ReadLayout>) -> Result<Selected, AppError> {
    Ok(selected(state.program().shown().layout))
}

#[instrument(skip_all)]
async fn select_layout(
    State(state): State<AppState>,
    call: Call<SelectLayout>,
) -> Result<Selected, AppError> {
    let code = call.ask.code.trim();
    if code.is_empty() {
        return Err(AppError::bad_request_message("code cannot be empty"));
    }
    let chosen = state.program().choose_layout(code).await;
    chosen
        .map(selected)
        .map_err(|refusal| AppError::not_found(refusal.to_string()))
}

fn selected(layout: StageDisplayLayout) -> Selected {
    Selected {
        code: layout.code.clone(),
        layout,
    }
}

#[instrument(skip_all)]
async fn connections(
    State(state): State<AppState>,
    _: Call<ReadConnections>,
) -> Result<Vec<StageClientSnapshot>, AppError> {
    Ok(state.stage_connections_snapshot().await)
}

#[instrument(skip_all)]
async fn snapshot(
    State(state): State<AppState>,
    call: Call<ReadSnapshot>,
) -> Result<StageDisplaySnapshot, AppError> {
    let shown = state.program().shown();
    let picture = match call.ask.layout {
        Some(code) => shown.picture(&code),
        None => Some(shown.on_the_displays()),
    };
    picture.ok_or_else(|| AppError::not_found("Stage display unavailable"))
}

#[instrument(skip_all)]
async fn show_slide(State(state): State<AppState>, call: Call<ShowSlide>) -> Result<(), AppError> {
    Ok(state.program().choose(call.ask).await?)
}

#[instrument(skip_all)]
async fn show_texts(State(state): State<AppState>, call: Call<ShowTexts>) -> Result<(), AppError> {
    state.program().show_texts(call.ask).await;
    Ok(())
}

#[instrument(skip_all)]
async fn clear(State(state): State<AppState>, _: Call<ClearStage>) -> Result<(), AppError> {
    state.program().sweep().await;
    Ok(())
}

#[instrument(skip_all)]
async fn broadcast_live(
    State(state): State<AppState>,
    _: Call<ReadBroadcastLive>,
) -> Result<BroadcastLive, AppError> {
    let enabled = state.program().shown().live;
    Ok(BroadcastLive { enabled })
}

#[instrument(skip_all)]
async fn set_broadcast_live(
    State(state): State<AppState>,
    call: Call<SetBroadcastLive>,
) -> Result<(), AppError> {
    state.program().set_live(call.ask.enabled);
    Ok(())
}

async fn text_mode(
    State(state): State<AppState>,
    _: Call<ReadTextMode>,
) -> Result<TextMode, AppError> {
    let mode = state.program().shown().text_mode;
    Ok(TextMode { mode })
}

#[instrument(skip_all)]
async fn set_text_mode(
    State(state): State<AppState>,
    call: Call<SetTextMode>,
) -> Result<TextMode, AppError> {
    let mode = call.ask.mode;
    state.program().choose_text_mode(mode).await;
    Ok(TextMode { mode })
}
