//! The Bible's requests: the verse console, the wall, the prepared
//! presentations, the sermons and the study. The addresses and the types are
//! those of `presenter_api::bible` and `presenter_api::study`.

use axum::Router;

use crate::state::AppState;

pub(super) mod bookmarks;
mod console;
#[cfg(test)]
mod console_tests;
pub(super) mod people;
pub(super) mod places;
#[cfg(test)]
mod presentation_order_tests;
mod presentations;
#[cfg(test)]
mod presentations_tests;
#[cfg(test)]
mod repack_tests;
mod resolve;
#[cfg(test)]
mod resolve_reference_tests;
mod sermons;
pub(super) mod study;
pub(super) mod study_audio;
#[cfg(test)]
mod study_audio_tests;
pub(super) mod study_plan;
pub(super) mod things;
#[cfg(test)]
mod typed_names_tests;
mod wall;
#[cfg(test)]
mod wall_tests;

/// Only at the main address.
pub(super) fn routes() -> Router<AppState> {
    console::routes()
        .merge(presentations::routes())
        .merge(wall::routes())
}

/// What the study asks too.
pub(super) fn study_routes() -> Router<AppState> {
    console::study_routes().merge(sermons::routes())
}
