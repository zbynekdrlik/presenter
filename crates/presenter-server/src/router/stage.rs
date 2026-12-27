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
use crate::state::stage_display::StageLayoutRefusal;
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
async fn layouts(
    State(state): State<AppState>,
    _: Call<ReadLayouts>,
) -> Result<Vec<StageDisplayLayout>, AppError> {
    Ok(state.stage_displays().await?)
}

#[instrument(skip_all)]
async fn layout(State(state): State<AppState>, _: Call<ReadLayout>) -> Result<Selected, AppError> {
    let code = state.stage_layout_code().await;
    let layouts = state.stage_displays().await?;
    let layout = layouts
        .into_iter()
        .find(|layout| layout.code == code)
        .or_else(|| StageDisplayLayout::built_in().into_iter().next())
        .ok_or_else(|| AppError::internal("no stage layouts available"))?;
    Ok(selected(layout))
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
    let set = state.set_stage_layout_code(code).await;
    // Only a layout that cannot be chosen is a 404. A failure while the stage is
    // sent out again is the server's own (#588).
    set.map(selected)
        .map_err(|err| match err.downcast_ref::<StageLayoutRefusal>() {
            Some(refusal) => AppError::not_found(refusal.to_string()),
            None => err.into(),
        })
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
    let snapshot = match call.ask.layout {
        Some(code) => state.stage_display_snapshot(&code).await?,
        None => state.selected_stage_display_snapshot().await?,
    };
    snapshot.ok_or_else(|| AppError::not_found("Stage display unavailable"))
}

#[instrument(skip_all)]
async fn show_slide(
    State(state): State<AppState>,
    Call { ask, .. }: Call<ShowSlide>,
) -> Result<(), AppError> {
    Ok(state
        .update_stage_state(
            ask.presentation_id,
            ask.current_slide_id,
            ask.next_slide_id,
            ask.playlist_id,
            ask.entry_index,
        )
        .await?)
}

#[instrument(skip_all)]
async fn show_texts(State(state): State<AppState>, call: Call<ShowTexts>) -> Result<(), AppError> {
    state.show_texts(call.ask).await;
    Ok(())
}

#[instrument(skip_all)]
async fn clear(State(state): State<AppState>, _: Call<ClearStage>) -> Result<(), AppError> {
    Ok(state.clear_stage().await?)
}

#[instrument(skip_all)]
async fn broadcast_live(
    State(state): State<AppState>,
    _: Call<ReadBroadcastLive>,
) -> Result<BroadcastLive, AppError> {
    let enabled = state.broadcast_live();
    Ok(BroadcastLive { enabled })
}

#[instrument(skip_all)]
async fn set_broadcast_live(
    State(state): State<AppState>,
    call: Call<SetBroadcastLive>,
) -> Result<(), AppError> {
    state.set_broadcast_live(call.ask.enabled);
    Ok(())
}

async fn text_mode(
    State(state): State<AppState>,
    _: Call<ReadTextMode>,
) -> Result<TextMode, AppError> {
    let mode = state.stage_text_mode();
    Ok(TextMode { mode })
}

#[instrument(skip_all)]
async fn set_text_mode(
    State(state): State<AppState>,
    call: Call<SetTextMode>,
) -> Result<TextMode, AppError> {
    state.set_stage_text_mode(call.ask.mode).await;
    let mode = state.stage_text_mode();
    Ok(TextMode { mode })
}
