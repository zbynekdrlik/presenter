//! The study page's bookmarks (#915, #951, #1110) and their folders (#952).
//! Whose list it is: the reader's e-mail (`AccessEmail`: a verified Access login
//! or a remembered device), nobody = the shared list. An id of another list
//! answers 404, never its row; a folder's name in use 409, a bad name, place or
//! a full list 422.

use axum::extract::State;
use axum::Router;
use presenter_api::study::bookmarks::{
    AddBookmark, AddFolder, Bookmark, DeleteBookmarks, DeleteFolder, DeletedBookmark,
    ExtendBookmark, Folder, Folders, ListBookmarks, ListFolders, OrderFolders, RenameFolder,
    RewriteBookmark,
};
use tracing::instrument;

use super::super::access_identity::AccessEmail;
use super::super::contract::{Call, Serve};
use super::super::AppError;
use crate::state::study_bookmarks::BookmarkRefusal;
use crate::state::AppState;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListBookmarks, list)
        .serve(AddBookmark, add)
        .serve(RewriteBookmark, rewrite)
        .serve(ExtendBookmark, extend)
        .serve(DeleteBookmarks, delete)
        .serve(ListFolders, folders)
        .serve(AddFolder, add_folder)
        // The static `/order` and `/delete` win over `/{id}`.
        .serve(OrderFolders, order_folders)
        .serve(DeleteFolder, delete_folder)
        .serve(RenameFolder, rename_folder)
}

/// `BookmarkRefusal` → 422 with its Slovak message; everything else through the
/// central mapping (an unknown id is the repository's `NotFound` → 404).
fn refusal(err: anyhow::Error) -> AppError {
    tracing::warn!(
        target: "presenter::bible::bookmark",
        error = %err,
        "bookmark request refused"
    );
    match err.downcast_ref::<BookmarkRefusal>() {
        Some(refusal) => AppError::unprocessable(refusal.0.clone()),
        None => AppError::from(err),
    }
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<ListBookmarks>,
) -> Result<Vec<Bookmark>, AppError> {
    let answer = state.list_study_bookmarks(owner.as_deref(), ask.folder);
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn add(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<AddBookmark>,
) -> Result<Bookmark, AppError> {
    let answer = state.create_study_bookmark(
        owner.as_deref(),
        ask.folder,
        &ask.name,
        &ask.place,
        ask.index,
    );
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn rewrite(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<RewriteBookmark>,
) -> Result<(), AppError> {
    let answer =
        state.set_study_bookmark_text(owner.as_deref(), ask.folder, ask.id, ask.text.as_deref());
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn extend(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<ExtendBookmark>,
) -> Result<Bookmark, AppError> {
    let answer = state.extend_study_bookmark(owner.as_deref(), ask.folder, ask.id, ask.side);
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn delete(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<DeleteBookmarks>,
) -> Result<Vec<DeletedBookmark>, AppError> {
    let answer = state.delete_study_bookmarks(owner.as_deref(), ask.folder, &ask.ids);
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn folders(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    _: Call<ListFolders>,
) -> Result<Folders, AppError> {
    let answer = state.study_bookmark_folders(owner.as_deref());
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn add_folder(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<AddFolder>,
) -> Result<Folder, AppError> {
    let answer = state.create_study_bookmark_folder(owner.as_deref(), &ask.name);
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn rename_folder(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { at: id, ask }: Call<RenameFolder>,
) -> Result<Folder, AppError> {
    let answer = state.rename_study_bookmark_folder(owner.as_deref(), id, &ask.name);
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn delete_folder(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<DeleteFolder>,
) -> Result<Folder, AppError> {
    let answer = state.delete_study_bookmark_folder(owner.as_deref(), ask.id);
    answer.await.map_err(refusal)
}

#[instrument(skip_all)]
async fn order_folders(
    State(state): State<AppState>,
    AccessEmail(owner): AccessEmail,
    Call { ask, .. }: Call<OrderFolders>,
) -> Result<(), AppError> {
    let answer = state.reorder_study_bookmark_folders(owner.as_deref(), &ask.ids);
    answer.await.map_err(refusal)
}

#[cfg(test)]
mod tests;
