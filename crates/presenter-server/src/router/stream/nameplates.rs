//! The names of guests (#779): the list of an output, and the one on air.

use axum::extract::State;
use axum::http::StatusCode;
use axum::Router;
use presenter_api::stream::nameplates::{
    AddNameplate, DeleteNameplate, EditNameplate, ListNameplates, OrderNameplates, ReadSample,
    ReadShown, Show,
};
use presenter_core::{ActiveNameplate, Nameplate, NameplateSource};
use presenter_graphics::Plate;
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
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

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ListNameplates>,
) -> Result<Vec<Nameplate>, AppError> {
    Ok(state.graphics().nameplates.list(&slug).await?)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<AddNameplate>,
) -> Result<Nameplate, AppError> {
    Ok(state.graphics().nameplates.add(&slug, ask).await?)
}

#[instrument(skip_all)]
async fn order(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<OrderNameplates>,
) -> Result<(), AppError> {
    Ok(state.graphics().nameplates.order(&slug, ask.ids).await?)
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<EditNameplate>,
) -> Result<Nameplate, AppError> {
    Ok(state.graphics().nameplates.edit(id, ask).await?)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    Call { at: id, .. }: Call<DeleteNameplate>,
) -> Result<(), AppError> {
    Ok(state.graphics().nameplates.delete(id).await?)
}

#[instrument(skip_all)]
async fn read_shown(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ReadShown>,
) -> Result<Option<ActiveNameplate>, AppError> {
    Ok(state.graphics().nameplates.on_air(&slug))
}

#[instrument(skip_all)]
async fn read_sample(
    State(state): State<AppState>,
    Call { at: slug, .. }: Call<ReadSample>,
) -> Result<Option<ActiveNameplate>, AppError> {
    Ok(state.graphics().nameplates.sample(&slug).await?)
}

#[instrument(skip_all)]
async fn show(
    State(state): State<AppState>,
    Call { at: slug, ask }: Call<Show>,
) -> Result<Option<ActiveNameplate>, AppError> {
    let plates = &state.graphics().nameplates;
    let plate = match (ask.source, ask.id) {
        (None, _) => {
            plates.hide(&slug).await?;
            return Ok(None);
        }
        (Some(NameplateSource::Song), _) => Plate::Song,
        (Some(NameplateSource::Person), Some(id)) => Plate::Person(id),
        (Some(NameplateSource::Person), None) => {
            return Err(AppError::not_understood(
                StatusCode::UNPROCESSABLE_ENTITY,
                "source `person` needs an id",
            ))
        }
    };
    Ok(Some(plates.show(&slug, plate).await?))
}
