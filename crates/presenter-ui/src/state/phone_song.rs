//! Piesne on a phone held upright: the lists, and over the whole of them the
//! song that a tap opened. Back returns to the lists. A phone on its side has
//! room for both, a desktop too.

use leptos::prelude::*;
use presenter_core::PresentationId;

use crate::state::app_context::AppContext;
use crate::state::page_history::{self, Over};

/// The lists and the song stand beside each other (the same in `songs.css`).
const BESIDE: &str = "(orientation: landscape) and (min-width: 560px)";

/// The song that lay over the lists before the page was loaded again does so
/// again, and `body[data-song]` always tells the style sheet.
pub fn install(ctx: AppContext) {
    let song_open = ctx.song_open;
    song_open.set(page_history::here().song);
    Effect::new(move |_| {
        if let Some(body) = crate::utils::window::document_body() {
            let what = if song_open.get() { "open" } else { "list" };
            let _ = body.set_attribute("data-song", what);
        }
    });
}

/// The operator asked for `song`. It lies over the lists once it is loaded:
/// until then the slides of the song before are there, and a second tap of the
/// same finger would send one of them to the wall.
pub fn ask_for(ctx: AppContext, song: PresentationId) {
    if !ctx.phone_shell.get_untracked() {
        return;
    }
    ctx.song_asked_for.set_value(Some(song));
    let shown = ctx
        .selected_presentation
        .with_untracked(|shown| shown.as_ref().map(|shown| shown.id));
    if let Some(shown) = shown {
        song_shown(ctx, shown);
    }
}

/// `song` is on the page now. A song that AbleSet opened stays under the lists:
/// nobody tapped, and a finger on its way to a list would hit a slide.
pub fn song_shown(ctx: AppContext, song: PresentationId) {
    if ctx.song_asked_for.get_value() != Some(song) {
        return;
    }
    ctx.song_asked_for.set_value(None);
    if ctx.song_open.get_untracked() || !ctx.phone_shell.get_untracked() {
        return;
    }
    ctx.song_open.set(true);
    let window = crate::utils::window::window();
    let beside = window.match_media(BESIDE).ok().flatten();
    if !beside.is_some_and(|media| media.matches()) {
        page_history::lay(Over {
            song: true,
            sheet: false,
        });
    }
}

/// Back to the lists.
pub fn close(ctx: AppContext) {
    if ctx.song_open.get_untracked() {
        ctx.song_open.set(false);
        page_history::take_away(Over::default());
    }
}
