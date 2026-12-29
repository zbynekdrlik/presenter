//! A phone held upright shows the lists, and over the whole of them what a tap
//! opened: a song on Piesne, a prepared presentation on Biblia. Back returns to
//! the lists. A phone on its side has room for both, a desktop too.

use leptos::prelude::*;
use presenter_core::{BiblePresentationId, PresentationId};
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::page_history::{self, Over};
use crate::state::phone_shell::watch_media;
use crate::state::tap_shield;

/// The lists and the song stand beside each other (the same in `songs.css`).
const BESIDE: &str = "(orientation: landscape) and (min-width: 560px)";

/// The song that lay over the lists before the page was loaded again does so
/// again, and `body[data-song]` always tells the style sheet. Which prepared
/// presentation was open nobody remembers, so its list is there
/// ([`prepared_gone`]).
pub fn install(ctx: AppContext) {
    went_to(ctx, page_history::here());
    tell_the_style_sheet("data-song", move || ctx.song_open.get());
    tell_the_style_sheet("data-prepared", move || is_prepared_over(ctx));
    // Turned upright, it covers the lists.
    watch_media(BESIDE, move |is_beside| {
        if is_beside {
            return;
        }
        let here = page_history::here();
        let view = ctx.view.get_untracked();
        if view == "worship" && ctx.song_open.get_untracked() {
            lies_over(ctx, Over { song: true, ..here });
        } else if view == "bible" && untrack(|| is_prepared_over(ctx)) {
            lies_over(
                ctx,
                Over {
                    prepared: true,
                    ..here
                },
            );
        }
    });
}

/// The tab is on an entry of its history that says `over`. A presentation that
/// is not there any more does not lie over the lists.
pub fn went_to(ctx: AppContext, over: Over) {
    ctx.song_open.set(over.song);
    let is_there = ctx.prepared_name.with_untracked(Option::is_some);
    ctx.prepared_open.set(over.prepared && is_there);
}

/// It has a name only while Pripravené shows it.
fn is_prepared_over(ctx: AppContext) -> bool {
    ctx.prepared_open.get() && ctx.prepared_name.with(Option::is_some)
}

fn tell_the_style_sheet(name: &'static str, is_over: impl Fn() -> bool + 'static) {
    Effect::new(move |was: Option<bool>| {
        let is_over = is_over();
        if was == Some(true) && !is_over {
            leave_the_text();
        }
        if let Some(body) = crate::utils::window::document_body() {
            let _ = body.set_attribute(name, if is_over { "open" } else { "list" });
        }
        is_over
    });
}

/// A text is saved as its field is left, and not every browser says so for a
/// field that is only hidden with its slide.
fn leave_the_text() {
    let field = crate::utils::window::document()
        .active_element()
        .filter(|field| matches!(field.closest("[data-slide-id]"), Ok(Some(_))))
        .and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(field) = field {
        let _ = field.blur();
    }
}

/// `over` covers the lists from now on: the phone's own Back takes it away, and
/// a second tap of the same finger falls on nothing.
fn lies_over(ctx: AppContext, over: Over) {
    if !ctx.phone_shell.get_untracked() {
        return;
    }
    tap_shield::raise(ctx);
    if page_history::here() != over {
        page_history::lay(over);
    }
}

/// The operator went elsewhere before it came: into the sheet "Viac" or to
/// another section.
fn is_elsewhere(ctx: AppContext, section: &str) -> bool {
    page_history::here().sheet || ctx.view.with_untracked(|view| view != section)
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
    if is_elsewhere(ctx, "worship") {
        return;
    }
    ctx.song_open.set(true);
    open_over(
        ctx,
        Over {
            song: true,
            ..page_history::here()
        },
    );
}

/// On its side a phone has room for both.
fn open_over(ctx: AppContext, over: Over) {
    let window = crate::utils::window::window();
    let beside = window.match_media(BESIDE).ok().flatten();
    if !beside.is_some_and(|media| media.matches()) {
        lies_over(ctx, over);
    }
}

/// The same for a prepared presentation of Biblia.
pub fn ask_for_prepared(ctx: AppContext, presentation: BiblePresentationId) {
    if !ctx.phone_shell.get_untracked() {
        return;
    }
    if ctx.prepared_shown.get_untracked() == Some(presentation) {
        open_prepared(ctx);
    } else {
        ctx.prepared_asked_for.set_value(Some(presentation));
    }
}

/// The slides of `presentation` are on the page now.
pub fn prepared_shown(ctx: AppContext, presentation: BiblePresentationId) {
    ctx.prepared_shown
        .maybe_update(|shown| shown.replace(presentation) != Some(presentation));
    if ctx.prepared_asked_for.get_value() == Some(presentation) {
        ctx.prepared_asked_for.set_value(None);
        open_prepared(ctx);
    }
}

fn open_prepared(ctx: AppContext) {
    if ctx.prepared_open.get_untracked() || !ctx.phone_shell.get_untracked() {
        return;
    }
    if is_elsewhere(ctx, "bible") {
        return;
    }
    ctx.prepared_open.set(true);
    open_over(
        ctx,
        Over {
            prepared: true,
            ..page_history::here()
        },
    );
}

/// Back to the lists of the section that is shown.
pub fn close(ctx: AppContext) {
    match ctx.view.get_untracked().as_str() {
        "worship" => close_song(ctx),
        "bible" if ctx.prepared_open.get_untracked() => prepared_gone(ctx),
        _ => {}
    }
}

pub fn close_song(ctx: AppContext) {
    if !ctx.song_open.get_untracked() {
        return;
    }
    ctx.song_open.set(false);
    page_history::take_away(Over {
        song: false,
        ..page_history::here()
    });
}

/// No prepared presentation is shown any more: the page was loaded again, it was
/// deleted elsewhere, or another tab of Biblia is there. The next one is to come
/// as the first did, with its slides.
pub fn prepared_gone(ctx: AppContext) {
    ctx.prepared_open.set(false);
    let here = page_history::here();
    if here.prepared {
        page_history::take_away(Over {
            prepared: false,
            ..here
        });
    }
}
