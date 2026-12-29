//! Piesne on a phone held upright: the lists, and over the whole of them the
//! song that a tap opened. Back returns to the lists. A phone on its side has
//! room for both, a desktop too.

use leptos::prelude::*;
use presenter_core::PresentationId;
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::page_history::{self, Over};
use crate::state::phone_shell::watch_media;
use crate::state::tap_shield;

/// The lists and the song stand beside each other (the same in `songs.css`).
const BESIDE: &str = "(orientation: landscape) and (min-width: 560px)";

/// The song that lay over the lists before the page was loaded again does so
/// again, and `body[data-song]` always tells the style sheet.
pub fn install(ctx: AppContext) {
    let song_open = ctx.song_open;
    song_open.set(page_history::here().song);
    Effect::new(move |_| {
        let is_open = song_open.get();
        if !is_open {
            leave_the_text();
        }
        if let Some(body) = crate::utils::window::document_body() {
            let what = if is_open { "open" } else { "list" };
            let _ = body.set_attribute("data-song", what);
        }
    });
    watch_media(BESIDE, move |is_beside| {
        let on_songs = || ctx.view.with_untracked(|view| view == "worship");
        if !is_beside && song_open.get_untracked() && on_songs() {
            lies_over(ctx);
        }
    });
}

/// A text is saved as its field is left, and not every browser says so for a
/// field that is only hidden with the song.
fn leave_the_text() {
    let field = crate::utils::window::document()
        .active_element()
        .filter(|field| matches!(field.closest("[data-role='song']"), Ok(Some(_))))
        .and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(field) = field {
        let _ = field.blur();
    }
}

/// The song covers the lists from now on: the phone's own Back takes it away,
/// and a second tap of the same finger falls on nothing.
fn lies_over(ctx: AppContext) {
    if !ctx.phone_shell.get_untracked() {
        return;
    }
    tap_shield::raise(ctx);
    let over = page_history::here();
    if !over.song {
        page_history::lay(Over { song: true, ..over });
    }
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
/// nobody tapped, and a finger on its way to a list would hit a slide. So does
/// one that somebody asked for and went elsewhere before it came.
pub fn song_shown(ctx: AppContext, song: PresentationId) {
    if ctx.song_asked_for.get_value() != Some(song) {
        return;
    }
    ctx.song_asked_for.set_value(None);
    if ctx.song_open.get_untracked() || !ctx.phone_shell.get_untracked() {
        return;
    }
    let is_elsewhere = ctx.view.with_untracked(|view| view != "worship");
    if is_elsewhere || page_history::here().sheet {
        return;
    }
    ctx.song_open.set(true);
    let window = crate::utils::window::window();
    let beside = window.match_media(BESIDE).ok().flatten();
    if !beside.is_some_and(|media| media.matches()) {
        lies_over(ctx);
    }
}

/// Back to the lists.
pub fn close(ctx: AppContext) {
    if ctx.song_open.get_untracked() {
        ctx.song_open.set(false);
        page_history::take_away(Over::default());
    }
}
