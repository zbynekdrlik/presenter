//! A phone held upright shows the lists, and over the whole of them what a tap
//! opened: a song on Piesne, a prepared presentation on Biblia. Back returns to
//! the lists. A phone on its side has room for both, a desktop too.

use leptos::prelude::*;
use presenter_core::{BiblePresentationId, PresentationId};

use crate::state::app_context::AppContext;
use crate::state::page_history::{self, Over};

/// The lists and the song stand beside each other (the same in `songs.css`).
const BESIDE: &str = "(orientation: landscape) and (min-width: 560px)";

/// The song that lay over the lists before the page was loaded again does so
/// again, and `body[data-song]` always tells the style sheet. Which prepared
/// presentation was open nobody remembers, so its list is there.
pub fn install(ctx: AppContext) {
    let song_open = ctx.song_open;
    let over = page_history::here();
    song_open.set(over.song);
    ctx.prepared_open.set(over.prepared);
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
    lay_over(Over {
        song: true,
        ..page_history::here()
    });
}

fn lay_over(over: Over) {
    let window = crate::utils::window::window();
    let beside = window.match_media(BESIDE).ok().flatten();
    if !beside.is_some_and(|media| media.matches()) {
        page_history::lay(Over {
            sheet: false,
            ..over
        });
    }
}

/// The same for a prepared presentation of Biblia.
pub fn ask_for_prepared(ctx: AppContext, presentation: BiblePresentationId) {
    if !ctx.phone_shell.get_untracked() {
        return;
    }
    if ctx.prepared_shown.get_value() == Some(presentation) {
        open_prepared(ctx);
    } else {
        ctx.prepared_asked_for.set_value(Some(presentation));
    }
}

/// The slides of `presentation` are on the page now.
pub fn prepared_shown(ctx: AppContext, presentation: BiblePresentationId) {
    ctx.prepared_shown.set_value(Some(presentation));
    if ctx.prepared_asked_for.get_value() == Some(presentation) {
        ctx.prepared_asked_for.set_value(None);
        open_prepared(ctx);
    }
}

fn open_prepared(ctx: AppContext) {
    if ctx.prepared_open.get_untracked() || !ctx.phone_shell.get_untracked() {
        return;
    }
    ctx.prepared_open.set(true);
    lay_over(Over {
        prepared: true,
        ..page_history::here()
    });
}

/// Back to the lists of the section that is shown.
pub fn close(ctx: AppContext) {
    let of_bible = ctx.view.with_untracked(|view| view == "bible");
    let open = if of_bible {
        ctx.prepared_open
    } else {
        ctx.song_open
    };
    if !open.get_untracked() {
        return;
    }
    open.set(false);
    let mut rest = page_history::here();
    if of_bible {
        rest.prepared = false;
    } else {
        rest.song = false;
    }
    page_history::take_away(rest);
}
