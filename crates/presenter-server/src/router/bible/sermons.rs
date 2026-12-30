//! The sermons (#851). A write names the revision its page has seen and answers
//! the whole sermon.

use axum::extract::State;
use axum::Router;
use presenter_api::bible::sermons::{
    AddPassage, AddSermon, ChangePlace, DeleteSermon, EditSermon, Identity, ListSermons,
    ReadIdentity, ReadSermon, ReadTodaysSermons, RemakeSlides, Sermon, Sermons, WriteSermon,
};
use presenter_core::missing;
use presenter_kit::local_today;
use tracing::instrument;

use super::super::access_identity::AccessEmail;
use super::super::client::WhoWrites;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListSermons, list)
        .serve(AddSermon, add)
        .serve(ReadTodaysSermons, todays)
        .serve(ReadSermon, read)
        .serve(EditSermon, edit)
        .serve(DeleteSermon, delete)
        .serve(WriteSermon, write)
        .serve(AddPassage, add_passage)
        .serve(ChangePlace, change_place)
        .serve(RemakeSlides, remake_slides)
        .serve(ReadIdentity, identity)
}

/// What a sermon does not do is also in the journal (spec §12).
pub(crate) fn sermon_error(err: anyhow::Error) -> AppError {
    tracing::warn!(
        target: "presenter::bible::sermon",
        error = %err,
        "sermon request refused"
    );
    AppError::from(err)
}

#[instrument(skip_all)]
async fn list(State(state): State<AppState>, _: Call<ListSermons>) -> Result<Sermons, AppError> {
    let list = state.preparation().sermons.list(local_today()).await;
    list.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { ask, .. }: Call<AddSermon>,
) -> Result<Sermon, AppError> {
    let sermons = &state.preparation().sermons;
    let added = sermons.add(ask, local_today(), &by).await;
    added.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn todays(
    State(state): State<AppState>,
    _: Call<ReadTodaysSermons>,
) -> Result<Vec<Sermon>, AppError> {
    let sermons = state.preparation().sermons.on(local_today()).await;
    sermons.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn read(State(state): State<AppState>, call: Call<ReadSermon>) -> Result<Sermon, AppError> {
    let sermon = state.preparation().sermons.find(call.at).await;
    let sermon = sermon.map_err(sermon_error)?;
    sermon.ok_or_else(|| AppError::not_found(missing::SERMON))
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<EditSermon>,
) -> Result<Sermon, AppError> {
    let edited = state.preparation().sermons.edit(at, ask, &by).await;
    edited.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<DeleteSermon>,
) -> Result<(), AppError> {
    let deleted = state.preparation().sermons.delete(call.at, &by).await;
    deleted.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn write(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<WriteSermon>,
) -> Result<Sermon, AppError> {
    let written = state.preparation().sermons.write(at, ask, &by).await;
    written.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn add_passage(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<AddPassage>,
) -> Result<Sermon, AppError> {
    let longer = state.preparation().sermons.add_passage(at, ask, &by).await;
    longer.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn change_place(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<ChangePlace>,
) -> Result<Sermon, AppError> {
    let sermons = &state.preparation().sermons;
    let changed = sermons.change_place(at, ask, &by).await;
    changed.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn remake_slides(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<RemakeSlides>,
) -> Result<Sermon, AppError> {
    let remade = state.preparation().sermons.remake(at, ask, &by).await;
    remade.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn identity(
    AccessEmail(email): AccessEmail,
    _: Call<ReadIdentity>,
) -> Result<Identity, AppError> {
    Ok(Identity { email })
}

#[cfg(test)]
mod tests;
