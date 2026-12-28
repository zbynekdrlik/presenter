//! The one way a library or a playlist is opened on Piesne: from its list, from
//! the dialog with all of them and from the search.

use leptos::prelude::*;
use presenter_core::{LibraryId, PlaylistId};

use super::phone_column::show_songs;
use crate::state::app_context::AppContext;
use crate::state::catalog::Opened;

/// A library was tapped: its songs are listed, on a phone brought to the top.
pub fn open_library(ctx: AppContext, id: LibraryId) {
    read_library(ctx, id, true);
}

/// The library of a song picked in the search: on a phone the song's slides
/// are what is shown, not the list.
pub fn open_library_of_song(ctx: AppContext, id: LibraryId) {
    read_library(ctx, id, false);
}

fn read_library(ctx: AppContext, id: LibraryId, show: bool) {
    let opened = Opened::Library(id);
    ctx.catalog.open(opened);
    leptos::task::spawn_local(async move {
        let read = ctx.catalog.read_libraries().await;
        // Another one was tapped while this one was loading.
        if ctx.catalog.opened.get_untracked() != Some(opened) {
            return;
        }
        match read {
            Ok(()) if show => show_songs(ctx.phone_shell),
            Ok(()) => {}
            Err(err) => ctx.show_toast(&format!("Piesne sa nenačítali: {err}"), "error"),
        }
    });
}

/// A playlist was tapped: its entries are listed, on a phone brought to the top.
pub fn open_playlist(ctx: AppContext, id: PlaylistId) {
    let opened = Opened::Playlist(id);
    ctx.catalog.open(opened);
    leptos::task::spawn_local(async move {
        let read = ctx.catalog.read_playlists().await;
        if ctx.catalog.opened.get_untracked() != Some(opened) {
            return;
        }
        match read {
            Ok(()) => show_songs(ctx.phone_shell),
            Err(err) => ctx.show_toast(&format!("Playlist sa nenačítal: {err}"), "error"),
        }
    });
}
