//! The playlists: songs of a service in their order, with separators.

use std::collections::HashSet;

use axum::extract::State;
use axum::Router;
use presenter_api::library::playlists::{
    AddPlaylist, DeletePlaylist, EditPlaylist, Entry, ListPlaylists, ReadPlaylist, WriteEntries,
};
use presenter_core::playlist::{MidiBinding, PlaylistEntryKind};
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

/// A playlist goes out with the names of its songs.
async fn named(state: &AppState, playlist: Playlist) -> Result<Playlist, AppError> {
    Ok(state.enrich_playlist_with_names(playlist).await?)
}

fn entry(sent: Entry) -> Result<PlaylistEntry, AppError> {
    let (id, kind) = match sent {
        Entry::Presentation {
            entry_id,
            presentation_id,
            midi_note,
        } => {
            let midi_binding = midi_note.map(MidiBinding::new).transpose();
            let kind = PlaylistEntryKind::Presentation {
                presentation_id,
                midi_binding: midi_binding.map_err(AppError::bad_request)?,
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
    let playlists = state.playlists().await?;
    Ok(state.enrich_playlists_with_names(playlists).await?)
}

#[instrument(skip_all)]
async fn add(State(state): State<AppState>, call: Call<AddPlaylist>) -> Result<Playlist, AppError> {
    let name = name(&call.ask.name)?;
    let shown = call.ask.show_in_dashboard;
    Ok(state.create_playlist(name, shown).await?)
}

#[instrument(skip_all)]
async fn read(
    State(state): State<AppState>,
    call: Call<ReadPlaylist>,
) -> Result<Playlist, AppError> {
    let found = state.get_playlist(call.at).await?;
    let found = found.ok_or_else(|| AppError::not_found("playlist not found"))?;
    named(&state, found).await
}

/// The name first: when it is taken, nothing is changed.
#[instrument(skip_all)]
async fn edit(
    State(state): State<AppState>,
    Call { at, ask }: Call<EditPlaylist>,
) -> Result<Playlist, AppError> {
    if let Some(sent) = &ask.name {
        state.rename_playlist(at, name(sent)?).await?;
    }
    if let Some(shown) = ask.show_in_dashboard {
        state.set_playlist_favorite(at, shown).await?;
    }
    let edited = state.get_playlist(at).await?;
    let edited = edited.ok_or_else(|| AppError::not_found("playlist not found"))?;
    named(&state, edited).await
}

#[instrument(skip_all)]
async fn delete(State(state): State<AppState>, call: Call<DeletePlaylist>) -> Result<(), AppError> {
    Ok(state.delete_playlist(call.at).await?)
}

#[instrument(skip_all)]
async fn write_entries(
    State(state): State<AppState>,
    Call { at, ask }: Call<WriteEntries>,
) -> Result<Playlist, AppError> {
    let entries = ask.entries.into_iter().map(entry);
    let entries = entries.collect::<Result<Vec<_>, _>>()?;
    // #652: twice the same id would end as a failure of the database.
    let mut ids = HashSet::new();
    if !entries.iter().all(|entry| ids.insert(entry.id)) {
        return Err(AppError::unprocessable("duplicate playlist entry id"));
    }
    let written = state.replace_playlist_entries(at, entries).await?;
    named(&state, written).await
}
