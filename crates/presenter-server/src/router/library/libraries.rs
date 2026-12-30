//! The libraries, and the search over everything in them.

use axum::extract::State;
use axum::Router;
use presenter_api::library::libraries::{
    AddLibrary, DeleteLibrary, Favorites, ListLibraries, ListTrashedLibraries, ReadFavorites,
    ReadLibraries, RenameLibrary, RestoreLibrary, Search, SetFavorite, TrashedLibrary,
};
use presenter_core::{Library, LibrarySummary, SearchResult};
use tracing::instrument;

use super::super::app_error::{typed_name, AppError};
use super::super::contract::{Call, Serve};
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListLibraries, list)
        .serve(ReadLibraries, read_all)
        .serve(AddLibrary, add)
        .serve(RenameLibrary, rename)
        .serve(DeleteLibrary, delete)
        .serve(ListTrashedLibraries, list_trashed)
        .serve(RestoreLibrary, restore)
        .serve(ReadFavorites, favorites)
        .serve(SetFavorite, set_favorite)
        .serve(Search, search)
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    call: Call<ListLibraries>,
) -> Result<Vec<LibrarySummary>, AppError> {
    Ok(state
        .songbook()
        .libraries
        .list(call.ask.q.as_deref())
        .await?)
}

#[instrument(skip_all)]
async fn read_all(
    State(state): State<AppState>,
    _: Call<ReadLibraries>,
) -> Result<Vec<Library>, AppError> {
    Ok(state.songbook().libraries.read_all().await?)
}

#[instrument(skip_all)]
async fn add(State(state): State<AppState>, call: Call<AddLibrary>) -> Result<Library, AppError> {
    let name = typed_name(&call.ask.name)?;
    Ok(state.songbook().libraries.add(name).await?)
}

#[instrument(skip_all)]
async fn rename(State(state): State<AppState>, call: Call<RenameLibrary>) -> Result<(), AppError> {
    let name = typed_name(&call.ask.name)?;
    Ok(state.songbook().libraries.rename(call.at, name).await?)
}

#[instrument(skip_all)]
async fn delete(State(state): State<AppState>, call: Call<DeleteLibrary>) -> Result<(), AppError> {
    Ok(state.songbook().libraries.delete(call.at).await?)
}

#[instrument(skip_all)]
async fn list_trashed(
    State(state): State<AppState>,
    _: Call<ListTrashedLibraries>,
) -> Result<Vec<TrashedLibrary>, AppError> {
    Ok(state.songbook().libraries.in_the_bin().await?)
}

#[instrument(skip_all)]
async fn restore(
    State(state): State<AppState>,
    call: Call<RestoreLibrary>,
) -> Result<(), AppError> {
    Ok(state.songbook().libraries.restore(call.at).await?)
}

#[instrument(skip_all)]
async fn favorites(
    State(state): State<AppState>,
    _: Call<ReadFavorites>,
) -> Result<Favorites, AppError> {
    let ids = state.songbook().libraries.favorites().await?;
    Ok(Favorites {
        ids: ids.into_iter().collect(),
    })
}

#[instrument(skip_all)]
async fn set_favorite(
    State(state): State<AppState>,
    call: Call<SetFavorite>,
) -> Result<(), AppError> {
    let libraries = &state.songbook().libraries;
    Ok(libraries.set_favorite(call.at, call.ask.favorite).await?)
}

#[instrument(skip_all)]
async fn search(
    State(state): State<AppState>,
    Call { ask, .. }: Call<Search>,
) -> Result<Vec<SearchResult>, AppError> {
    let query = ask.query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    Ok(state.songbook().libraries.search(query, ask.limit).await?)
}
