//! Presets: which scenes all outputs show (#1022).

use axum::extract::State;
use axum::Router;
use presenter_api::stream::presets::{
    AddPreset, DeletePreset, ForkScene, ListPresets, RenamePreset, ReshareScene, SwitchPreset,
    UnlinkScene,
};
use presenter_core::{StreamPresetSummary, StreamSceneDef};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListPresets, list)
        .serve(AddPreset, add)
        .serve(RenamePreset, rename)
        .serve(DeletePreset, delete)
        .serve(SwitchPreset, switch)
        .serve(ForkScene, fork)
        .serve(ReshareScene, reshare)
        .serve(UnlinkScene, unlink)
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListPresets>,
) -> Result<Vec<StreamPresetSummary>, AppError> {
    Ok(state.repository().list_stream_presets().await?)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { ask, .. }: Call<AddPreset>,
) -> Result<StreamPresetSummary, AppError> {
    let made = state.stream_create_preset(&ask.name, ask.from_preset_id);
    Ok(made.await?)
}

#[instrument(skip_all)]
async fn rename(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<RenamePreset>,
) -> Result<StreamPresetSummary, AppError> {
    Ok(state.stream_rename_preset(id, &ask.name).await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeletePreset>,
) -> Result<(), AppError> {
    Ok(state.stream_delete_preset(id).await?)
}

#[instrument(skip_all)]
async fn switch(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<SwitchPreset>,
) -> Result<StreamPresetSummary, AppError> {
    Ok(state.stream_switch_preset(id).await?)
}

#[instrument(skip_all)]
async fn fork(
    State(state): State<AppState>,
    Call { at, .. }: Call<ForkScene>,
) -> Result<StreamSceneDef, AppError> {
    let (preset, scene) = at;
    Ok(state.stream_fork_scene(preset, scene).await?)
}

#[instrument(skip_all)]
async fn reshare(
    State(state): State<AppState>,
    Call { at, .. }: Call<ReshareScene>,
) -> Result<(), AppError> {
    let (preset, scene) = at;
    state.stream_reshare_scene(preset, scene).await?;
    Ok(())
}

#[instrument(skip_all)]
async fn unlink(
    State(state): State<AppState>,
    Call { at, .. }: Call<UnlinkScene>,
) -> Result<(), AppError> {
    let (preset, scene) = at;
    state.stream_unlink_scene(preset, scene).await?;
    Ok(())
}
