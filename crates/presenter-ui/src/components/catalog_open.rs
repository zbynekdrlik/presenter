//! The one way a library or a playlist is opened on Piesne: from its list, from
//! the dialog with all of them and from the search.

use leptos::prelude::*;
use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{Playlist, PresentationSummary};

use super::phone_column::show_songs;
use crate::state::{is_still_selected, session, AppContext};

/// The signals an open writes; `Copy`, so every row's handler can hold it.
#[derive(Clone, Copy)]
pub struct CatalogOpen {
    library_id: RwSignal<Option<String>>,
    playlist_id: RwSignal<Option<String>>,
    playlist: RwSignal<Option<Playlist>>,
    title: RwSignal<String>,
    songs: RwSignal<Vec<PresentationSummary>>,
    phone: RwSignal<bool>,
    toast_variant: RwSignal<String>,
    toast_message: RwSignal<Option<String>>,
}

impl CatalogOpen {
    pub fn of(ctx: &AppContext) -> Self {
        Self {
            library_id: ctx.selected_library_id,
            playlist_id: ctx.selected_playlist_id,
            playlist: ctx.selected_playlist,
            title: ctx.context_title,
            songs: ctx.presentations,
            phone: ctx.phone_shell,
            toast_variant: ctx.toast_variant,
            toast_message: ctx.toast_message,
        }
    }

    /// A library was tapped: its songs are listed, on a phone brought to the top.
    pub fn library(self, id: String, name: String) {
        self.load_library(id, name, true);
    }

    /// The library of a song picked in the search: on a phone the song's slides
    /// are what is shown, not the list.
    pub fn library_of_song(self, id: String, name: String) {
        self.load_library(id, name, false);
    }

    fn load_library(self, id: String, name: String, show: bool) {
        self.library_id.set(Some(id.clone()));
        self.playlist_id.set(None);
        self.playlist.set(None);
        self.title.set(name);
        session::set("activeLibraryId", &id);
        session::remove("activePlaylistId");
        leptos::task::spawn_local(async move {
            let answer = crate::api::libraries::list_presentations(&id).await;
            // Another one was tapped while this one was loading.
            if !is_still_selected(self.library_id, &id) {
                return;
            }
            match answer {
                Ok(songs) => {
                    self.songs.set(songs);
                    if show {
                        show_songs(self.phone);
                    }
                }
                Err(err) => self.say_failed(format!("Piesne sa nenačítali: {err}")),
            }
        });
    }

    /// A playlist was tapped: its entries are listed, on a phone brought to the top.
    pub fn playlist(self, id: String, name: String) {
        self.playlist_id.set(Some(id.clone()));
        self.library_id.set(None);
        self.title.set(name);
        session::set("activePlaylistId", &id);
        session::remove("activeLibraryId");
        leptos::task::spawn_local(async move {
            let answer = crate::api::playlists::get_playlist(&id).await;
            if !is_still_selected(self.playlist_id, &id) {
                return;
            }
            match answer {
                Ok(playlist) => {
                    self.songs.set(songs_of(&playlist));
                    self.playlist.set(Some(playlist));
                    show_songs(self.phone);
                }
                Err(err) => self.say_failed(format!("Playlist sa nenačítal: {err}")),
            }
        });
    }

    fn say_failed(self, message: String) {
        self.toast_variant.set("error".to_string());
        self.toast_message.set(Some(message));
    }
}

fn songs_of(playlist: &Playlist) -> Vec<PresentationSummary> {
    let songs = playlist
        .entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            PlaylistEntryKind::Presentation {
                presentation_id, ..
            } => Some(PresentationSummary::new(*presentation_id, String::new())),
            _ => None,
        });
    songs.collect()
}
