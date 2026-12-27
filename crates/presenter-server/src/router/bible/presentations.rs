//! The prepared presentations with verses: the list, their slides and their
//! order. A sermon's slides are changed in its text (#1150), so its refusals
//! answer here too.

use axum::extract::State;
use axum::Router;
use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::{
    AddPrepared, AppendSlides, ArchivePrepared, DeletePrepared, DeleteSlide, EditSlide,
    ListPrepared, OrderPrepared, OrderSlides, Prepared, PreparedRow, ReadPrepared, RenamePrepared,
    RepackPrepared, Repacked, RestorePrepared,
};
use presenter_core::bible::CHARACTER_LIMIT_RANGE;
use tracing::instrument;

use super::super::client::WhoWrites;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::sermons::sermon_error;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListPrepared, list)
        .serve(AddPrepared, add)
        .serve(ReadPrepared, read)
        .serve(RenamePrepared, rename)
        .serve(DeletePrepared, delete)
        .serve(OrderPrepared, order)
        .serve(ArchivePrepared, archive)
        .serve(RestorePrepared, restore)
        .serve(RepackPrepared, repack)
        .serve(AppendSlides, append)
        .serve(OrderSlides, order_slides)
        .serve(EditSlide, edit_slide)
        .serve(DeleteSlide, delete_slide)
}

fn name(sent: &str) -> Result<&str, AppError> {
    let name = sent.trim();
    if name.is_empty() {
        return Err(AppError::bad_request_message("name cannot be empty"));
    }
    Ok(name)
}

#[instrument(skip(state))]
async fn list(
    State(state): State<AppState>,
    call: Call<ListPrepared>,
) -> Result<Vec<PreparedRow>, AppError> {
    let presentations = &state.preparation().presentations;
    Ok(presentations.list(call.ask.archived).await?)
}

#[instrument(skip(state, by))]
async fn add(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<AddPrepared>,
) -> Result<Prepared, AppError> {
    let presentations = &state.preparation().presentations;
    let name = name(&call.ask.name)?;
    Ok(presentations.add(name, Vec::new(), &by).await?)
}

#[instrument(skip(state))]
async fn read(
    State(state): State<AppState>,
    call: Call<ReadPrepared>,
) -> Result<Prepared, AppError> {
    let found = state.preparation().presentations.find(call.at).await?;
    found.ok_or_else(|| AppError::not_found("presentation not found"))
}

#[instrument(skip(state, by))]
async fn rename(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<RenamePrepared>,
) -> Result<(), AppError> {
    let name = name(&call.ask.name)?;
    let presentations = &state.preparation().presentations;
    Ok(presentations.rename(call.at, name, &by).await?)
}

#[instrument(skip(state, by))]
async fn delete(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<DeletePrepared>,
) -> Result<(), AppError> {
    let presentations = &state.preparation().presentations;
    Ok(presentations.delete(call.at, &by).await?)
}

#[instrument(skip(state, by))]
async fn order(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<OrderPrepared>,
) -> Result<(), AppError> {
    let presentations = &state.preparation().presentations;
    Ok(presentations.order(&call.ask.ids, &by).await?)
}

#[instrument(skip(state, by))]
async fn archive(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<ArchivePrepared>,
) -> Result<(), AppError> {
    let presentations = &state.preparation().presentations;
    Ok(presentations.archive(call.at, &by).await?)
}

#[instrument(skip(state, by))]
async fn restore(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<RestorePrepared>,
) -> Result<(), AppError> {
    let presentations = &state.preparation().presentations;
    Ok(presentations.restore(call.at, &by).await?)
}

/// A limit outside the range, also a saved one, is refused.
#[instrument(skip(state, by))]
async fn repack(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<RepackPrepared>,
) -> Result<Repacked, AppError> {
    let limit = match call.ask.character_limit {
        Some(limit) => limit,
        None => state.scripture().preferences().await?.character_limit,
    };
    if !CHARACTER_LIMIT_RANGE.contains(&limit) {
        return Err(AppError::unprocessable(format!(
            "characterLimit must be between {} and {}",
            CHARACTER_LIMIT_RANGE.start(),
            CHARACTER_LIMIT_RANGE.end()
        )));
    }
    let presentations = &state.preparation().presentations;
    Ok(presentations.divide_again(limit, &by).await?)
}

/// The NLT and verses a translation lacks are refused by a sermon in its own
/// words.
#[instrument(skip_all)]
async fn append(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<AppendSlides>,
) -> Result<Prepared, AppError> {
    if ask.slides.is_empty() {
        return Err(AppError::bad_request_message("slides cannot be empty"));
    }
    let presentations = &state.preparation().presentations;
    let longer = presentations.add_slides(at, ask, &by).await;
    longer.map_err(sermon_error)
}

#[instrument(skip(state, by))]
async fn order_slides(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<OrderSlides>,
) -> Result<Prepared, AppError> {
    let presentations = &state.preparation().presentations;
    let ordered = presentations.order_slides(at, &ask.slide_ids, &by).await;
    ordered.map_err(sermon_error)
}

#[instrument(skip_all)]
async fn edit_slide(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    Call { at, ask }: Call<EditSlide>,
) -> Result<BibleSlide, AppError> {
    let presentations = &state.preparation().presentations;
    let edited = presentations.edit_slide(at, ask, &by).await;
    edited.map_err(sermon_error)
}

#[instrument(skip(state, by))]
async fn delete_slide(
    State(state): State<AppState>,
    WhoWrites(by): WhoWrites,
    call: Call<DeleteSlide>,
) -> Result<Prepared, AppError> {
    let presentations = &state.preparation().presentations;
    let shorter = presentations.delete_slide(call.at, &by).await;
    shorter.map_err(sermon_error)
}
