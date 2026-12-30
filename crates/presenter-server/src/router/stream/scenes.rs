//! The scenes of an output and their elements. Every write tells the pages of
//! the output it belongs to.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::stream::scenes::{
    AddElement, AddScene, DeleteElement, DeleteScene, EditElement, EditScene, OrderElements,
    OrderScenes,
};
use presenter_core::{StreamElementDef, StreamSceneDef};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(AddScene, add)
        .serve(OrderScenes, order)
        .serve(EditScene, edit)
        .serve(DeleteScene, delete)
        .serve(AddElement, add_element)
        .serve(OrderElements, order_elements)
        .serve(EditElement, edit_element)
        .serve(DeleteElement, delete_element)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<AddScene>,
) -> Result<StreamSceneDef, AppError> {
    let scenes = state.repository();
    let made = scenes.create_stream_scene_in(&slug, &ask.name, ask.kind, ask.preset_id);
    let made = made.await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(made)
}

#[instrument(skip_all)]
async fn order(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<OrderScenes>,
) -> Result<(), AppError> {
    let scenes = state.repository();
    scenes
        .set_scene_order_in(&slug, ask.preset_id, ask.ids)
        .await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(())
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<EditScene>,
) -> Result<StreamSceneDef, AppError> {
    let scenes = state.repository();
    let slug = scenes.stream_scene_output_slug(id).await?;
    let mut edited = None;
    if let Some(name) = &ask.name {
        edited = Some(scenes.rename_stream_scene(id, name).await?);
    }
    if let Some(ms) = ask.transition_ms {
        edited = Some(scenes.set_stream_scene_transition(id, ms).await?);
    }
    let edited = edited.ok_or_else(|| {
        AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "patch requires name or transitionMs",
        )
    })?;
    state.stream_config_write_notify(&slug).await?;
    Ok(edited)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteScene>,
) -> Result<(), AppError> {
    let scenes = state.repository();
    let slug = scenes.stream_scene_output_slug(id).await?;
    scenes.delete_stream_scene(id).await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(())
}

#[instrument(skip_all)]
async fn add_element(
    State(state): State<AppState>,
    Call { at: scene, ask }: Call<AddElement>,
) -> Result<StreamElementDef, AppError> {
    let scenes = state.repository();
    let made = scenes.create_stream_element(scene, ask).await?;
    let slug = scenes.stream_scene_output_slug(scene).await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(made)
}

#[instrument(skip_all)]
async fn order_elements(
    State(state): State<AppState>,
    Call { at: scene, ask }: Call<OrderElements>,
) -> Result<(), AppError> {
    let scenes = state.repository();
    scenes.set_element_order(scene, ask.ids).await?;
    let slug = scenes.stream_scene_output_slug(scene).await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(())
}

#[instrument(skip_all)]
async fn edit_element(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<EditElement>,
) -> Result<StreamElementDef, AppError> {
    let scenes = state.repository();
    let edited = scenes.update_stream_element(id, ask).await?;
    let slug = scenes.stream_element_output_slug(id).await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(edited)
}

#[instrument(skip_all)]
async fn delete_element(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteElement>,
) -> Result<(), AppError> {
    let scenes = state.repository();
    let slug = scenes.stream_element_output_slug(id).await?;
    scenes.delete_stream_element(id).await?;
    state.stream_config_write_notify(&slug).await?;
    Ok(())
}
