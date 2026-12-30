//! Outputs: made, renamed, deleted, read, and what is on air there.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::stream::outputs::{
    AddOutput, ClearOutput, DeleteOutput, EditOutput, ListOutputs, OutputEdit, ReadOutput,
    ShowOverlay, ShowScene,
};
use presenter_core::{StreamOutputDef, StreamOutputSummary, StreamShowState};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListOutputs, list)
        .serve(AddOutput, add)
        .serve(EditOutput, edit)
        .serve(DeleteOutput, delete)
        .serve(ReadOutput, read)
        .serve(ShowScene, show_scene)
        .serve(ShowOverlay, show_overlay)
        .serve(ClearOutput, clear)
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListOutputs>,
) -> Result<Vec<StreamOutputSummary>, AppError> {
    Ok(state.graphics().outputs.list().await?)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { ask, .. }: Call<AddOutput>,
) -> Result<StreamOutputSummary, AppError> {
    Ok(state.graphics().outputs.add(ask).await?)
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<EditOutput>,
) -> Result<StreamOutputSummary, AppError> {
    if ask == OutputEdit::default() {
        return Err(AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "patch requires name, defaultTransitionMs, baseTransitionMs, or overlayTransitionMs",
        ));
    }
    Ok(state.graphics().outputs.edit(&slug, ask).await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<DeleteOutput>,
) -> Result<(), AppError> {
    Ok(state.graphics().outputs.delete(&slug).await?)
}

#[instrument(skip_all)]
async fn read(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<ReadOutput>,
) -> Result<StreamOutputDef, AppError> {
    Ok(state.graphics().outputs.read(&slug, ask.preset).await?)
}

#[instrument(skip_all)]
async fn show_scene(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<ShowScene>,
) -> Result<StreamShowState, AppError> {
    Ok(state.graphics().on_air.show(&slug, ask.scene_id).await?)
}

#[instrument(skip_all)]
async fn show_overlay(
    State(state): State<AppState>,
    Call { at, ask }: Call<ShowOverlay>,
) -> Result<StreamShowState, AppError> {
    let (slug, scene) = at;
    let on_air = &state.graphics().on_air;
    Ok(on_air.overlay(&slug, scene, ask.active).await?)
}

#[instrument(skip_all)]
async fn clear(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ClearOutput>,
) -> Result<StreamShowState, AppError> {
    Ok(state.graphics().on_air.clear(&slug).await?)
}
