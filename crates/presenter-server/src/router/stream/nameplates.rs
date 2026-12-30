//! The names of guests (#779): the list of an output, and the one on air. A
//! write of the list is told as `StreamNameplatesChanged`, not as a new revision
//! of the output; what is on air is kept by the `NameplateManager`, which also
//! hides it after its time.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::stream::nameplates::{
    AddNameplate, DeleteNameplate, EditNameplate, ListNameplates, OrderNameplates, ReadSample,
    ReadShown, Show,
};
use presenter_core::{ActiveNameplate, Nameplate, NameplateSource};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::stream_nameplates::NameplateError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListNameplates, list)
        .serve(AddNameplate, add)
        .serve(OrderNameplates, order)
        .serve(EditNameplate, edit)
        .serve(DeleteNameplate, delete)
        .serve(ReadShown, read_shown)
        .serve(Show, show)
        .serve(ReadSample, read_sample)
}

/// An empty plate cannot go on air.
fn unshowable(err: anyhow::Error) -> AppError {
    if err.downcast_ref::<NameplateError>().is_some() {
        return AppError::conflict(err.to_string());
    }
    AppError::from(err)
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ListNameplates>,
) -> Result<Vec<Nameplate>, AppError> {
    Ok(state.repository().list_stream_nameplates(&slug).await?)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<AddNameplate>,
) -> Result<Nameplate, AppError> {
    let plates = state.repository();
    let made = plates.create_stream_nameplate(&slug, &ask.primary_text, &ask.secondary_text);
    let made = made.await?;
    state.stream_nameplates_changed(&slug);
    Ok(made)
}

#[instrument(skip_all)]
async fn order(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<OrderNameplates>,
) -> Result<(), AppError> {
    let plates = state.repository();
    plates.set_nameplate_order(&slug, ask.ids).await?;
    state.stream_nameplates_changed(&slug);
    Ok(())
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<EditNameplate>,
) -> Result<Nameplate, AppError> {
    let plates = state.repository();
    let edited = plates.update_stream_nameplate(id, &ask.primary_text, &ask.secondary_text);
    let edited = edited.await?;
    let slug = plates.stream_nameplate_output_slug(id).await?;
    state.stream_nameplates_changed(&slug);
    Ok(edited)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteNameplate>,
) -> Result<(), AppError> {
    let plates = state.repository();
    let slug = plates.stream_nameplate_output_slug(id).await?;
    plates.delete_stream_nameplate(id).await?;
    state.stream_nameplates_changed(&slug);
    Ok(())
}

#[instrument(skip_all)]
async fn read_shown(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ReadShown>,
) -> Result<Option<ActiveNameplate>, AppError> {
    Ok(state.stream_nameplate_active(&slug).await)
}

#[instrument(skip_all)]
async fn read_sample(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ReadSample>,
) -> Result<Option<ActiveNameplate>, AppError> {
    Ok(state.stream_nameplate_sample(&slug).await?)
}

#[instrument(skip_all)]
async fn show(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<Show>,
) -> Result<Option<ActiveNameplate>, AppError> {
    match (ask.source, ask.id) {
        (None, _) => Ok(state.stream_nameplate_hide(&slug).await?),
        (Some(NameplateSource::Song), _) => {
            let shown = state.stream_nameplate_show_song(&slug).await;
            shown.map_err(unshowable)
        }
        (Some(NameplateSource::Person), Some(id)) => {
            let shown = state.stream_nameplate_show_person(&slug, id).await;
            shown.map_err(unshowable)
        }
        (Some(NameplateSource::Person), None) => Err(AppError::not_understood(
            StatusCode::UNPROCESSABLE_ENTITY,
            "source `person` needs an id",
        )),
    }
}
