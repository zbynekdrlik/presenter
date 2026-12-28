//! The playlists: songs of a service in their order, with separators.

use axum::extract::State;
use axum::Router;
use presenter_api::library::playlists::{
    AddPlaylist, DeletePlaylist, EditPlaylist, Entry, ListPlaylists, ReadPlaylist, WriteEntries,
};
use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{Playlist, PlaylistEntry, PlaylistEntryId};
use tracing::instrument;

use super::super::contract::{Call, Serve};
use super::super::AppError;
use super::name;
use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .serve(ListPlaylists, list)
        .serve(AddPlaylist, add)
        .serve(ReadPlaylist, read)
        .serve(EditPlaylist, edit)
        .serve(DeletePlaylist, delete)
        .serve(WriteEntries, write_entries)
}

fn entry(sent: Entry) -> Result<PlaylistEntry, AppError> {
    let (id, kind) = match sent {
        Entry::Presentation {
            entry_id,
            presentation_id,
        } => {
            let kind = PlaylistEntryKind::Presentation {
                presentation_id,
                presentation_name: None,
            };
            (entry_id, kind)
        }
        Entry::Separator { entry_id, name } => {
            let name = name.trim().to_string();
            if name.is_empty() {
                return Err(AppError::bad_request_message(
                    "separator name cannot be empty",
                ));
            }
            (entry_id, PlaylistEntryKind::Separator { name })
        }
    };
    let id = id.unwrap_or_else(PlaylistEntryId::new);
    Ok(PlaylistEntry { id, kind })
}

#[instrument(skip_all)]
async fn list(
    State(state): State<AppState>,
    _: Call<ListPlaylists>,
) -> Result<Vec<Playlist>, AppError> {
    Ok(state.songbook().playlists.list().await?)
}

#[instrument(skip_all)]
async fn add(State(state): State<AppState>, call: Call<AddPlaylist>) -> Result<Playlist, AppError> {
    let name = name(&call.ask.name)?;
    let shown = call.ask.show_in_dashboard;
    Ok(state.songbook().playlists.add(name, shown).await?)
}

#[instrument(skip_all)]
async fn read(
    State(state): State<AppState>,
    call: Call<ReadPlaylist>,
) -> Result<Playlist, AppError> {
    let found = state.songbook().playlists.read(call.at).await?;
    found.ok_or_else(|| AppError::not_found("playlist not found"))
}

#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at, ask }: Call<EditPlaylist>,
) -> Result<Playlist, AppError> {
    let name = ask.name.as_deref().map(name).transpose()?;
    let playlists = &state.songbook().playlists;
    Ok(playlists.edit(at, name, ask.show_in_dashboard).await?)
}

#[instrument(skip_all)]
async fn delete(State(state): State<AppState>, call: Call<DeletePlaylist>) -> Result<(), AppError> {
    Ok(state.songbook().playlists.delete(call.at).await?)
}

#[instrument(skip_all)]
async fn write_entries(
    State(state): State<AppState>,
    Call { at, ask }: Call<WriteEntries>,
) -> Result<Playlist, AppError> {
    let entries = ask.entries.into_iter().map(entry);
    let entries = entries.collect::<Result<Vec<_>, _>>()?;
    Ok(state.songbook().playlists.write(at, &entries).await?)
}
