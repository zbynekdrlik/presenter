//! The Bible's requests: the verse console, the wall, the prepared
//! presentations and the sermons. The addresses and the types are those of
//! `presenter_api::bible`.

use axum::Router;

use crate::state::AppState;

mod console;
#[cfg(test)]
mod console_tests;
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
#[cfg(test)]
mod typed_names_tests;
mod wall;
#[cfg(test)]
mod wall_tests;

pub(super) use console::parse_scope;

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
