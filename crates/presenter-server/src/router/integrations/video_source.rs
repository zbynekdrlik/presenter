//! The NDI sources of the stage displays.

use axum::extract::State;
use axum::Router;
use presenter_api::devices::cameras::{
    ActivateCamera, AddCamera, Cameras, DeactivateCameras, DeleteCamera, ListCameras, ReadCameras,
};
use presenter_core::{VideoSource, VideoSourceValidationError};
use tracing::instrument;

use crate::router::client::ClientIp;
use crate::router::contract::{Call, Serve};
use crate::router::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListCameras, cameras)
        .serve(AddCamera, add_camera)
        .serve(DeleteCamera, delete_camera)
        .serve(ActivateCamera, activate_camera)
        .serve(DeactivateCameras, deactivate_cameras)
        .serve(ReadCameras, camera_status)
}

#[instrument(skip_all)]
async fn cameras(
    State(state): State<AppState>,
    _: Call<ListCameras>,
) -> Result<Vec<VideoSource>, AppError> {
    Ok(state.cameras().list().await?)
}

#[instrument(skip_all)]
async fn camera_status(
    State(state): State<AppState>,
    _: Call<ReadCameras>,
) -> Result<Cameras, AppError> {
    let now = state.cameras().status().await?;
    Ok(Cameras {
        ndi_available: now.ndi_available,
        discovered: now.discovered,
        sources: now.sources.into_iter().map(|row| row.camera).collect(),
    })
}

#[instrument(skip_all)]
async fn add_camera(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<AddCamera>,
) -> Result<VideoSource, AppError> {
    let added = state.cameras().add(ask, &actor).await;
    added.map_err(AppError::by_rule::<VideoSourceValidationError>)
}

#[instrument(skip_all)]
async fn delete_camera(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { at, .. }: Call<DeleteCamera>,
) -> Result<(), AppError> {
    Ok(state.cameras().remove(at, &actor).await?)
}

#[instrument(skip_all)]
async fn activate_camera(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { at, .. }: Call<ActivateCamera>,
) -> Result<VideoSource, AppError> {
    Ok(state.cameras().switch_on(at, &actor).await?)
}

#[instrument(skip_all)]
async fn deactivate_cameras(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    _: Call<DeactivateCameras>,
) -> Result<(), AppError> {
    Ok(state.cameras().switch_off(&actor).await?)
}
