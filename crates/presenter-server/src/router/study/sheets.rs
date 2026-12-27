//! What is known here about a place (#1048), a person (#1102) and a thing of
//! the Bible (#1129).

use axum::extract::State;
use axum::Router;
use presenter_api::study::sheets::{Person, Place, ReadPerson, ReadPlace, ReadThing, Thing};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ReadPlace, place)
        .serve(ReadPerson, person)
        .serve(ReadThing, thing)
}

#[instrument(skip(state))]
async fn place(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPlace>,
) -> Result<Place, AppError> {
    let reader = &state.study().reader;
    Ok(reader.place(&id, ask.translation.as_deref()).await?)
}

#[instrument(skip(state))]
async fn person(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadPerson>,
) -> Result<Person, AppError> {
    let reader = &state.study().reader;
    Ok(reader.person(&id, ask.translation.as_deref()).await?)
}

#[instrument(skip(state))]
async fn thing(
    State(state): State<AppState>,
    Call { at: id, ask }: Call<ReadThing>,
) -> Result<Thing, AppError> {
    let reader = &state.study().reader;
    Ok(reader.thing(&id, ask.translation.as_deref()).await?)
}
