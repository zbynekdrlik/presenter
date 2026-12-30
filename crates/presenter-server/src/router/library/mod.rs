//! The songs: libraries, songs, their slides and playlists. The addresses and
//! the types are those of `presenter_api::library`.

use axum::Router;

use crate::state::AppState;

mod libraries;
#[cfg(test)]
mod libraries_tests;
#[cfg(test)]
mod libraries_trash_tests;
mod playlists;
#[cfg(test)]
mod playlists_tests;
mod slides;
#[cfg(test)]
mod slides_edit_tests;
#[cfg(test)]
mod slides_layout_tests;
#[cfg(test)]
mod slides_paste_tests;
mod songs;
#[cfg(test)]
mod songs_copy_tests;
#[cfg(test)]
mod songs_tests;

pub(super) fn routes() -> Router<AppState> {
    libraries::routes()
        .merge(playlists::routes())
        .merge(slides::routes())
        .merge(songs::routes())
}
