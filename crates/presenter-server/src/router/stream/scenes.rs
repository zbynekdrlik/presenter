//! The scenes of an output and their elements.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::stream::scenes::{
    AddElement, AddScene, DeleteElement, DeleteScene, EditElement, EditScene, OrderElements,
    OrderScenes, SceneEdit,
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
    Ok(state.graphics().scenes.add(&slug, ask).await?)
}

#[instrument(skip_all)]
async fn order(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<OrderScenes>,
) -> Result<(), AppError> {
    Ok(state.graphics().scenes.order(&slug, ask).await?)
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<EditScene>,
) -> Result<StreamSceneDef, AppError> {
    if ask == SceneEdit::default() {
        return Err(AppError::not_understood(
            StatusCode::BAD_REQUEST,
            "patch requires name or transitionMs",
        ));
    }
    Ok(state.graphics().scenes.edit(id, ask).await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteScene>,
) -> Result<(), AppError> {
    Ok(state.graphics().scenes.delete(id).await?)
}

#[instrument(skip_all)]
async fn add_element(
    State(state): State<AppState>,
    Call { at: scene, ask }: Call<AddElement>,
) -> Result<StreamElementDef, AppError> {
    Ok(state.graphics().scenes.add_element(scene, ask).await?)
}

#[instrument(skip_all)]
async fn order_elements(
    State(state): State<AppState>,
    Call { at: scene, ask }: Call<OrderElements>,
) -> Result<(), AppError> {
    let scenes = &state.graphics().scenes;
    Ok(scenes.order_elements(scene, ask.ids).await?)
}

#[instrument(skip_all)]
async fn edit_element(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<EditElement>,
) -> Result<StreamElementDef, AppError> {
    Ok(state.graphics().scenes.edit_element(id, ask).await?)
}

#[instrument(skip_all)]
async fn delete_element(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteElement>,
) -> Result<(), AppError> {
    Ok(state.graphics().scenes.delete_element(id).await?)
}
