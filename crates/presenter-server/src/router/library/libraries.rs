//! The libraries, and the search over everything in them.

use axum::extract::State;
use axum::Router;
use presenter_api::library::libraries::{
    AddLibrary, DeleteLibrary, Favorites, ListLibraries, ListTrashedLibraries, ReadFavorites,
    ReadLibraries, RenameLibrary, RestoreLibrary, Search, SetFavorite, TrashedLibrary,
};
use presenter_core::{Library, LibrarySummary, SearchResult};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::name;
use crate::state::AppState;

const DEFAULT_HITS: u32 = 25;
const MOST_HITS: u32 = 100;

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
    Ok(state.library_summaries(call.ask.q.as_deref()).await?)
}

#[instrument(skip_all)]
async fn read_all(
    State(state): State<AppState>,
    _: Call<ReadLibraries>,
) -> Result<Vec<Library>, AppError> {
    Ok(state.libraries().await?)
}

#[instrument(skip_all)]
async fn add(State(state): State<AppState>, call: Call<AddLibrary>) -> Result<Library, AppError> {
    Ok(state.create_library(name(&call.ask.name)?).await?)
}

#[instrument(skip_all)]
async fn rename(State(state): State<AppState>, call: Call<RenameLibrary>) -> Result<(), AppError> {
    let name = name(&call.ask.name)?;
    Ok(state.rename_library(call.at, name).await?)
}

#[instrument(skip_all)]
async fn delete(State(state): State<AppState>, call: Call<DeleteLibrary>) -> Result<(), AppError> {
    Ok(state.delete_library(call.at).await?)
}

#[instrument(skip_all)]
async fn list_trashed(
    State(state): State<AppState>,
    _: Call<ListTrashedLibraries>,
) -> Result<Vec<TrashedLibrary>, AppError> {
    let rows = state.list_trashed_libraries().await?;
    let rows = rows.into_iter().map(|row| TrashedLibrary {
        id: row.id,
        name: row.name,
        deleted_at: row.deleted_at,
    });
    Ok(rows.collect())
}

#[instrument(skip_all)]
async fn restore(
    State(state): State<AppState>,
    call: Call<RestoreLibrary>,
) -> Result<(), AppError> {
    Ok(state.restore_library(call.at).await?)
}

#[instrument(skip_all)]
async fn favorites(
    State(state): State<AppState>,
    _: Call<ReadFavorites>,
) -> Result<Favorites, AppError> {
    let ids = state.library_favorites().await?;
    Ok(Favorites {
        ids: ids.into_iter().collect(),
    })
}

#[instrument(skip_all)]
async fn set_favorite(
    State(state): State<AppState>,
    call: Call<SetFavorite>,
) -> Result<(), AppError> {
    let favorite = call.ask.favorite;
    Ok(state.set_library_favorite(call.at, favorite).await?)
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
    let limit = ask.limit.unwrap_or(DEFAULT_HITS).clamp(1, MOST_HITS);
    Ok(state.search_presenter(query, u64::from(limit)).await?)
}
