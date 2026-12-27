//! A slide of the open song goes on the stage: a tap on it, an arrow key.

use std::future::Future;

use leptos::prelude::*;
use presenter_api::stage::{ShowSlide, SlideOnStage};
use presenter_core::{PresentationId, SlideId};

use super::AppContext;
use crate::api::call::call;

/// The song goes on from the entry of the playlist it was opened from, also
/// when it is in the playlist twice (#496).
pub fn show_slide(
    ctx: AppContext,
    song: PresentationId,
    slide: SlideId,
    next: Option<SlideId>,
) -> impl Future<Output = ()> {
    let shown = SlideOnStage {
        presentation_id: song,
        current_slide_id: slide,
        next_slide_id: next,
        playlist_id: ctx.catalog.playlist_id(),
        entry_index: ctx.selected_entry_index.get_untracked(),
    };
    async move {
        if let Err(err) = call(ShowSlide, (), shown).await {
            ctx.show_toast(&format!("Snímka sa nezobrazila: {err}"), "error");
        }
    }
}
