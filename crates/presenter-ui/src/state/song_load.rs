//! The song that is open on Piesne: opening it (a song-list click, a search
//! result, what the tab had open before) and showing it once its content
//! arrives (#515, #556 F6, #853).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::library::songs::ReadSong;
use presenter_core::{Presentation, PresentationId};

use super::operator::OperatorState;
use super::slide_saves::{with_unsent, SlideSaves};
use super::{is_still_selected, session, AppContext};
use crate::api::call::call;
use crate::components::phone_column;

const SONG_KEY: &str = "currentPresentationId";

/// A load still unanswered after this long (a hung request — fetch has no
/// timeout) no longer holds back another load of the same song from giving up.
const STALE_LOAD_MS: f64 = 5_000.0;

thread_local! {
    /// Loads in flight per song id (`(load number, start time)`): a
    /// double-click loads a song twice, and one failing must not undo the
    /// other, whichever answers first.
    static IN_FLIGHT: RefCell<HashMap<PresentationId, Vec<(u64, f64)>>> = RefCell::new(HashMap::new());
    static NEXT_LOAD: Cell<u64> = const { Cell::new(0) };
}

/// One load of a song counted in `IN_FLIGHT` until it is dropped.
struct InFlight {
    id: PresentationId,
    number: u64,
}

impl InFlight {
    fn start(id: PresentationId) -> Self {
        let number = NEXT_LOAD.with(|next| {
            next.set(next.get() + 1);
            next.get()
        });
        let started = js_sys::Date::now();
        IN_FLIGHT.with(|loads| {
            loads
                .borrow_mut()
                .entry(id)
                .or_default()
                .push((number, started));
        });
        Self { id, number }
    }

    /// How long until no OTHER load of the same song counts any more
    /// (`None` when none counts now): each counts until it answers or for
    /// `STALE_LOAD_MS` (a hung request).
    fn others_count_for_ms(&self) -> Option<f64> {
        let now = js_sys::Date::now();
        IN_FLIGHT.with(|loads| {
            loads.borrow().get(&self.id).and_then(|list| {
                list.iter()
                    .filter(|(number, _)| *number != self.number)
                    .map(|(_, started)| started + STALE_LOAD_MS - now)
                    .filter(|left| *left > 0.0)
                    .reduce(f64::max)
            })
        })
    }
}

/// Loads of `id` on their way that still count (younger than `STALE_LOAD_MS`).
fn counting_loads(id: PresentationId) -> usize {
    let now = js_sys::Date::now();
    IN_FLIGHT.with(|loads| {
        loads.borrow().get(&id).map_or(0, |list| {
            list.iter()
                .filter(|(_, started)| now - started < STALE_LOAD_MS)
                .count()
        })
    })
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.with(|loads| {
            let mut loads = loads.borrow_mut();
            if let Some(list) = loads.get_mut(&self.id) {
                list.retain(|(number, _)| *number != self.number);
                if list.is_empty() {
                    loads.remove(&self.id);
                }
            }
        });
    }
}

/// One song being opened; it is the selected one already.
#[derive(Clone, Copy)]
struct SongLoad {
    id: PresentationId,
    ctx: AppContext,
    op: OperatorState,
    /// `slide_edit_seq` read at the click itself (#515): a `spawn_local` body
    /// runs as a microtask after the rest of the event handler, so a blur-save
    /// fired in the same script would bump the counter first and make a stale
    /// pre-save answer look fresh, blanking the edit.
    seq_at_select: u64,
    /// What to do when the song cannot be shown (failed fetch, saves that
    /// never settle, a second edit race) while it is still selected.
    on_failure: OnFailure,
}

/// A song that could not be shown must not stay selected: an arrow key would
/// send the shown song's slide, and Follow would think the stage song is open.
/// Either way the shown song (if any) becomes the selection again, with the
/// playlist occurrence it is shown as (`shown_entry_index`, #496).
#[derive(Clone, Copy)]
enum OnFailure {
    /// A click or a search result: with nothing shown, the selection and the
    /// session key clear.
    SelectShown,
    /// The session restore: with nothing shown yet, the selection clears but
    /// the session key stays for the next load.
    ClearSelection,
}

/// The song this tab had open before it was loaded again.
pub fn of_the_tab() -> Option<PresentationId> {
    session::get(SONG_KEY)?.parse().ok()
}

/// The operator picked `id`: in a library, in the search, or as the entry
/// `entry_index` of a playlist (#496: a repeated song's own occurrence).
pub fn open(ctx: AppContext, op: OperatorState, id: PresentationId, entry_index: Option<u32>) {
    // #853: the pick replaces any Follow open still loading.
    ctx.follow_pending.set_value(None);
    // #1010: → may start it.
    let on_stage = ctx.on_now.song.with_untracked(|stage| {
        let stage = stage.as_ref()?;
        stage.current_slide_id?;
        stage.presentation_id
    });
    ctx.song_to_start
        .update_value(|to_start| to_start.opened(id, on_stage));
    phone_column::song_picked(ctx.phone_shell, ctx.selected_presentation, id);
    ctx.selected_entry_index.set(entry_index);
    select(ctx, id);
    load(ctx, op, id, OnFailure::SelectShown);
}

/// Open again what the tab had open before it was loaded again.
pub fn restore(ctx: AppContext, op: OperatorState) {
    if let Some(id) = ctx.selected_presentation_id.get_untracked() {
        load(ctx, op, id, OnFailure::ClearSelection);
    }
}

/// A song that was just made is the open one; its content is here already.
pub fn show_new(ctx: AppContext, song: Presentation) {
    select(ctx, song.id);
    ctx.selected_presentation.set(Some(song));
}

/// `id` was deleted: if it is open, nothing is.
pub fn close_deleted(ctx: AppContext, id: PresentationId) {
    if is_still_selected(ctx.selected_presentation_id, id) {
        ctx.selected_presentation_id.set(None);
        ctx.selected_presentation.set(None);
        session::remove(SONG_KEY);
    }
}

/// `id` is the open song from now on, also after the tab is loaded again.
pub fn select(ctx: AppContext, id: PresentationId) {
    ctx.selected_presentation_id.set(Some(id));
    session::set(SONG_KEY, &id.to_string());
}

fn load(ctx: AppContext, op: OperatorState, id: PresentationId, on_failure: OnFailure) {
    let load = SongLoad {
        id,
        ctx,
        op,
        seq_at_select: op.slide_edit_seq.get_untracked(),
        on_failure,
    };
    leptos::task::spawn_local(show_when_loaded(load));
}

/// Fetch the song and show it — only while it is still the selected song (a
/// later click or a Follow open wins, #853) and only if no slide edit landed
/// since the fetch began (#515: the answer would carry pre-edit content).
///
/// #556 F6: reorder/insert/duplicate/delete also bump `slide_edit_seq`, so an
/// edit landing during the fetch is likely; a bare drop would leave the song
/// never loading. Retry ONCE with a fresh seq, but only after in-flight saves
/// have been answered (`no_save_on_its_way`): a retry issued at once can be
/// served from pre-save state and blank the just-typed edit.
async fn show_when_loaded(load: SongLoad) {
    let SongLoad { id, ctx, op, .. } = load;
    let flight = InFlight::start(id);
    let mut seq_at_fetch = load.seq_at_select;
    for attempt in 0..2 {
        let Ok(song) = call(ReadSong, id, ()).await else {
            give_up(load, &flight);
            return;
        };
        if !is_still_selected(ctx.selected_presentation_id, id) {
            return;
        }
        if op.slide_edit_seq.get_untracked() == seq_at_fetch {
            // The occurrence selected now: the click's, or the one the stage
            // moved to while the song was loading (#496).
            ctx.shown_entry_index
                .set_value(ctx.selected_entry_index.get_untracked());
            let song = with_unsent(ctx.slide_saves, song.presentation);
            ctx.selected_presentation.set(Some(song));
            return;
        }
        // Still saving after the bounded wait: keep the always-safe drop.
        let saves = SlideSaves { ctx, op };
        if attempt == 1 || !saves.no_save_on_its_way(3_000).await {
            give_up(load, &flight);
            return;
        }
        seq_at_fetch = op.slide_edit_seq.get_untracked();
    }
}

/// The song could not be shown. While another load of it still counts, that
/// load decides (it shows the song or gives up itself); if it hangs, the
/// give-up is checked again once it stops counting (`STALE_LOAD_MS`). Then
/// `give_up_now`.
fn give_up(load: SongLoad, flight: &InFlight) {
    if let Some(wait_ms) = flight.others_count_for_ms() {
        // Another load of this song is on its way: it shows the song or gives
        // up itself — and if it hangs, check again once it no longer counts.
        leptos::task::spawn_local(async move {
            TimeoutFuture::new(wait_ms.ceil() as u32 + 50).await;
            if counting_loads(load.id) == 0 {
                give_up_now(load);
            }
        });
        return;
    }
    give_up_now(load);
}

/// If the song is still selected, the shown song becomes the selection again
/// (`OnFailure`). A load of the song that is already shown (a re-click of its
/// other occurrence) gives up nothing: the clicked occurrence stays and is
/// recorded as the shown one.
fn give_up_now(load: SongLoad) {
    let SongLoad { id, ctx, .. } = load;
    if !is_still_selected(ctx.selected_presentation_id, id) {
        return;
    }
    let shown = ctx
        .selected_presentation
        .with_untracked(|p| p.as_ref().map(|p| p.id));
    if shown == Some(id) {
        ctx.shown_entry_index
            .set_value(ctx.selected_entry_index.get_untracked());
        return;
    }
    // A Follow open that started while this song was selected follows the
    // selection (the move is no operator pick). If the selection becomes the
    // open's own song, its answer moves the selection, the occurrence and the
    // library context but never the content (`stage_follow`, #515).
    ctx.follow_pending.update_value(|pending| {
        if let Some(open) = pending {
            if open.selected_at_start == Some(id) {
                open.selected_at_start = shown;
            }
        }
    });
    match (shown, load.on_failure) {
        (None, OnFailure::ClearSelection) => {}
        (Some(shown), _) => {
            session::set(SONG_KEY, &shown.to_string());
            ctx.selected_entry_index
                .set(ctx.shown_entry_index.get_value());
        }
        (None, OnFailure::SelectShown) => {
            session::remove(SONG_KEY);
            ctx.selected_entry_index
                .set(ctx.shown_entry_index.get_value());
        }
    }
    ctx.selected_presentation_id.set(shown);
}
