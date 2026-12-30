//! The graphics over the video (#718): the page of an output and everything the
//! editor changes. The addresses and the types are those of
//! `presenter_api::stream`; files are served by `assets`, `fonts` and `playback`.
//!
//! `/stream/api`, `/stream/assets`, `/stream/fonts` and `/stream/playback` stand
//! beside `/stream/{slug}`: a fixed part of an address wins over a variable one,
//! and no output can have one of these names (`RESERVED_STREAM_SLUGS`).

use axum::routing::get;
use axum::Router;

use crate::state::AppState;

mod assets;
mod fonts;
mod nameplates;
mod outputs;
mod page;
mod playback;
mod presets;
#[cfg(test)]
mod presets_tests;
mod scenes;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod whole_tests;

pub(super) fn routes() -> Router<AppState> {
    outputs::routes()
        .route("/stream/{slug}", get(page::stream_page))
        .merge(scenes::routes())
        .merge(presets::routes())
        .merge(nameplates::routes())
        .merge(assets::routes())
        .merge(fonts::routes())
        .merge(playback::routes())
}
