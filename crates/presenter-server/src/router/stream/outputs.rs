//! Outputs: made, renamed, deleted, read, and what is on air there. Every write
//! of the configuration tells the open pages (`stream_config_write_notify`).

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::stream::outputs::{
    AddOutput, ClearOutput, DeleteOutput, EditOutput, ListOutputs, ReadOutput, ShowOverlay,
    ShowScene,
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
    Ok(state.repository().list_stream_outputs().await?)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { ask, .. }: Call<AddOutput>,
) -> Result<StreamOutputSummary, AppError> {
    let outputs = state.repository();
    let made = outputs.create_stream_output(&ask.slug, &ask.name).await?;
    state.stream_config_write_notify(&made.slug).await?;
    Ok(made)
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<EditOutput>,
) -> Result<StreamOutputSummary, AppError> {
    let outputs = state.repository();
    let mut edited = None;
    if let Some(name) = &ask.name {
        edited = Some(outputs.rename_stream_output(&slug, name).await?);
    }
    if let Some(ms) = ask.default_transition_ms {
        edited = Some(outputs.set_stream_output_transition(&slug, ms).await?);
    }
    let (base, overlay) = (ask.base_transition_ms, ask.overlay_transition_ms);
    if base.is_some() || overlay.is_some() {
        let set = outputs.set_stream_output_kind_transitions(&slug, base, overlay);
        edited = Some(set.await?);
    }
    let edited = edited.ok_or_else(|| {
        AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "patch requires name, defaultTransitionMs, baseTransitionMs, or overlayTransitionMs",
        )
    })?;
    state.stream_config_write_notify(&slug).await?;
    Ok(edited)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<DeleteOutput>,
) -> Result<(), AppError> {
    state.repository().delete_stream_output(&slug).await?;
    state.stream_evict_output(&slug).await;
    // A plate on air must not come back on an output made later under this name (#779).
    state.stream_nameplate_evict(&slug).await;
    if slug == crate::companion::NAMEPLATE_OUTPUT {
        // Its plates went with it. Companion knows the plates of this output
        // only (#870); an editor still on another deleted output would ask for
        // its list and log a 404.
        state.stream_nameplates_changed(&slug);
    }
    Ok(())
}

#[instrument(skip_all)]
async fn read(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<ReadOutput>,
) -> Result<StreamOutputDef, AppError> {
    let read = state.repository().load_output_def_for(&slug, ask.preset);
    Ok(read.await?)
}

#[instrument(skip_all)]
async fn show_scene(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<ShowScene>,
) -> Result<StreamShowState, AppError> {
    Ok(state.stream_activate_scene(&slug, ask.scene_id).await?)
}

#[instrument(skip_all)]
async fn show_overlay(
    State(state): State<AppState>,
    Call { at, ask }: Call<ShowOverlay>,
) -> Result<StreamShowState, AppError> {
    let (slug, scene) = at;
    Ok(state.stream_set_overlay(&slug, scene, ask.active).await?)
}

#[instrument(skip_all)]
async fn clear(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ClearOutput>,
) -> Result<StreamShowState, AppError> {
    Ok(state.stream_clear(&slug).await?)
}
