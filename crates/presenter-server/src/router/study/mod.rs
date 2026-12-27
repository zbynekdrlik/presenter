//! The study's requests, a file for each part of `presenter_study::Study`. The
//! addresses and the types are those of `presenter_api::study`; a refusal gets
//! its status in `AppError`.

mod aloud;
mod bookmarks;
mod reading;
mod sheets;
mod stories;
mod talks;
#[cfg(test)]
pub(super) mod tests;

use axum::Router;

use crate::state::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .merge(reading::routes())
        .merge(sheets::routes())
        .merge(stories::routes())
        .merge(bookmarks::routes())
        .merge(talks::routes())
        .merge(aloud::routes())
}
