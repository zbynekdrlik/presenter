//! What lies over the operator's page on a phone. Held upright, a phone shows the
//! lists, and over the whole of them what a tap opened: a song on Piesne, a
//! prepared presentation on Biblia. A phone on its side has room for both, a
//! computer too. Over all that come the sheet "Viac", a dialog, a question.
//!
//! The phone's own Back closes them one by one (`state::page_history`). Whoever
//! opens or closes one here only says so in its signal.

use leptos::prelude::*;
use presenter_core::{BiblePresentationId, PresentationId};
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::page_history::{self, Page, Thing};
use crate::state::phone_shell::watch_media;
use crate::state::session;
use crate::state::view_nav::{view_from_path, view_path};

/// The lists and the song stand beside each other (the same in `songs.css`).
const BESIDE: &str = "(orientation: landscape) and (min-width: 560px)";

#[derive(Clone, Copy)]
struct OperatorsPage {
    ctx: AppContext,
    op: OperatorState,
    /// There is room for the lists and the song.
    is_beside: RwSignal<bool>,
}

impl Page for OperatorsPage {
    fn address(self) -> String {
        self.ctx.view.with(|view| view_path(view))
    }

    fn over(self) -> Vec<Thing> {
        let ctx = self.ctx;
        let mut over = Vec::new();
        if !ctx.phone_shell.get() {
            return over;
        }
        if !self.is_beside.get() {
            match ctx.view.get().as_str() {
                "worship" if ctx.song_open.get() => over.push(Thing::Song),
                "bible" if is_prepared_over(ctx) => over.push(Thing::Prepared),
                _ => {}
            }
        }
        if ctx.sheet_open.get() {
            over.push(Thing::Sheet);
        }
        let boxes = usize::from(self.op.dialog.with(Option::is_some)) + ctx.talk.asked() as usize;
        over.extend(std::iter::repeat_n(Thing::Box, boxes));
        over
    }

    fn go_to(self, address: &str) {
        let view = view_from_path(address);
        session::set("view", &view);
        self.ctx.view.set(view);
    }

    fn close(self, thing: Thing) {
        match thing {
            Thing::Song => close_song(self.ctx),
            Thing::Prepared => prepared_gone(self.ctx),
            Thing::Sheet => self.ctx.sheet_open.set(false),
            Thing::Box if self.ctx.talk.take_back() => {}
            Thing::Box => self.op.dialog.set(None),
            Thing::Scene => {}
        }
    }

    /// Which prepared presentation was open nobody remembers after the page is
    /// loaded again, so its list is there.
    fn open(self, thing: Thing) {
        let ctx = self.ctx;
        match thing {
            Thing::Song if ctx.selected_presentation_id.with_untracked(Option::is_some) => {
                ctx.song_open.set(true);
            }
            Thing::Prepared if ctx.prepared_name.with_untracked(Option::is_some) => {
                ctx.prepared_open.set(true);
            }
            _ => {}
        }
    }
}

/// `body[data-song]` and `body[data-prepared]` always tell the style sheet what
/// is open.
pub fn install(ctx: AppContext, op: OperatorState) {
    let is_beside = RwSignal::new(false);
    watch_media(BESIDE, move |beside| is_beside.set(beside));
    let page = OperatorsPage { ctx, op, is_beside };
    page_history::follow(page);
    tell_the_style_sheet("data-song", move || ctx.song_open.get());
    tell_the_style_sheet("data-prepared", move || is_prepared_over(ctx));
    // What came or went under a finger does not take the second tap of a double
    // tap. A dialog on a computer lies over the page too.
    let over = Memo::new(move |_| page.over());
    Effect::new(move |was: Option<()>| {
        over.get();
        op.dialog.track();
        if was.is_some() {
            ctx.talk.shield.raise();
        }
    });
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

/// The operator went elsewhere before it came: into the sheet "Viac" or to
/// another section.
fn is_elsewhere(ctx: AppContext, section: &str) -> bool {
    ctx.sheet_open.get_untracked() || ctx.view.with_untracked(|view| view != section)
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
}

/// Back to the lists of the section that is shown.
pub fn close(ctx: AppContext) {
    match ctx.view.get_untracked().as_str() {
        "worship" => close_song(ctx),
        "bible" => prepared_gone(ctx),
        _ => {}
    }
}

pub fn close_song(ctx: AppContext) {
    ctx.song_open.set(false);
}

/// No prepared presentation is shown any more: it was deleted elsewhere, or
/// another tab of Biblia is there. The next one is to come as the first did, with
/// its slides.
pub fn prepared_gone(ctx: AppContext) {
    ctx.prepared_open.set(false);
}
