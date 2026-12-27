//! The televisions of the stage.

use axum::extract::State;
use axum::Router;
use presenter_api::devices::displays::{
    AddDisplay, AndroidStageDisplayStatusSnapshot, DeleteDisplay, Display, DisplayDraft,
    EditDisplay, LaunchDisplay, ListDisplays,
};
use presenter_core::{
    AndroidStageDisplay, AndroidStageDisplayDraft, AndroidStageDisplayValidationError,
    DEFAULT_LAUNCH_PACKAGE,
};
use presenter_persistence::SettingsAuditSource;
use tracing::instrument;

use crate::router::client::ClientIp;
use crate::router::contract::{Call, Serve};
use crate::router::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListDisplays, displays)
        .serve(AddDisplay, add_display)
        .serve(EditDisplay, edit_display)
        .serve(DeleteDisplay, delete_display)
        .serve(LaunchDisplay, launch_display)
}

fn display(row: AndroidStageDisplay, status: AndroidStageDisplayStatusSnapshot) -> Display {
    Display {
        id: row.id,
        label: row.label,
        host: row.host,
        port: row.port,
        launch_component: row.launch_component,
        is_enabled: row.is_enabled,
        created_at: row.created_at,
        updated_at: row.updated_at,
        status,
        device_bound: row.device_id.is_some(),
        announced_host: row.announced_host,
        announced_at: row.announced_at,
    }
}

/// `opened` = what is opened on it when `ask` does not say.
fn draft(ask: DisplayDraft, opened: Option<String>) -> AndroidStageDisplayDraft {
    let component = ask.launch_component.or(opened).unwrap_or_default();
    let component = match component.trim() {
        "" => DEFAULT_LAUNCH_PACKAGE,
        component => component,
    };
    AndroidStageDisplayDraft {
        label: ask.label,
        host: ask.host,
        port: ask.port,
        launch_component: component.to_string(),
        is_enabled: ask.is_enabled,
    }
}

#[instrument(skip_all)]
async fn displays(
    State(state): State<AppState>,
    _: Call<ListDisplays>,
) -> Result<Vec<Display>, AppError> {
    let rows = state.list_android_stage_displays().await?;
    let mut statuses = state.android_stage_status_snapshot().await;
    let with_status = |row: AndroidStageDisplay| {
        let status = statuses.remove(&row.id);
        display(
            row,
            status.unwrap_or_else(AndroidStageDisplayStatusSnapshot::disabled),
        )
    };
    Ok(rows.into_iter().map(with_status).collect())
}

#[instrument(skip_all)]
async fn add_display(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { ask, .. }: Call<AddDisplay>,
) -> Result<Display, AppError> {
    let added = state
        .create_android_stage_display(draft(ask, None), SettingsAuditSource::HttpSetter, &actor)
        .await
        .map_err(AppError::by_rule::<AndroidStageDisplayValidationError>)?;
    let status = state.android_stage_status_for(added.id).await;
    Ok(display(added, status))
}

#[instrument(skip_all)]
async fn edit_display(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { at, ask }: Call<EditDisplay>,
) -> Result<Display, AppError> {
    let rows = state.list_android_stage_displays().await?;
    let stored = rows.into_iter().find(|row| row.id == at);
    let draft = draft(ask, stored.map(|row| row.launch_component));
    let edited = state
        .update_android_stage_display(at, draft, SettingsAuditSource::HttpSetter, &actor)
        .await
        .map_err(AppError::by_rule::<AndroidStageDisplayValidationError>)?;
    let status = state.android_stage_status_for(at).await;
    Ok(display(edited, status))
}

#[instrument(skip_all)]
async fn delete_display(
    State(state): State<AppState>,
    ClientIp(actor): ClientIp,
    Call { at, .. }: Call<DeleteDisplay>,
) -> Result<(), AppError> {
    Ok(state
        .delete_android_stage_display(at, SettingsAuditSource::HttpSetter, &actor)
        .await?)
}

#[instrument(skip_all)]
async fn launch_display(
    State(state): State<AppState>,
    Call { at, .. }: Call<LaunchDisplay>,
) -> Result<(), AppError> {
    state
        .launch_now_android_stage_display(at)
        .await
        .map_err(|err| AppError::bad_request_message(err.to_string()))
}
