//! Dragging over the entries of the open playlist: an entry moves to the place
//! of another one, a song found by the search is added where it is dropped
//! (#274).

use std::cell::Cell;

use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_core::{PlaylistEntryId, PlaylistId, PresentationId};
use wasm_bindgen::JsCast;

use crate::state::app_context::AppContext;
use crate::state::operator::OperatorState;
use crate::state::playlist_edit::{insert_before, move_to};

/// The kind of drag data that holds a song's id.
const SONG: &str = "application/x-presentation-id";
/// The side of a row the line is drawn at while a song is over it.
const LINE: &str = "data-drop-position";

thread_local! {
    /// The entry of the open playlist that is being dragged.
    static DRAGGED: Cell<Option<PlaylistEntryId>> = const { Cell::new(None) };
}

/// What is being dragged is a song: a row of any list, or one the search found.
pub(super) fn carries_song(data: &web_sys::DataTransfer) -> bool {
    data.types().iter().any(|kind| kind == SONG)
}

pub(super) fn drag_song(ev: &web_sys::DragEvent, song: PresentationId, allowed: &str) {
    if let Some(data) = ev.data_transfer() {
        let _ = data.set_data("text/plain", &song.to_string());
        let _ = data.set_data(SONG, &song.to_string());
        data.set_effect_allowed(allowed);
    }
}

pub(super) fn dragged_song(ev: &web_sys::DragEvent) -> Option<PresentationId> {
    let id = ev.data_transfer()?.get_data(SONG).ok()?;
    id.parse().ok()
}

pub(super) fn drag_entry(ev: &web_sys::DragEvent, entry: PlaylistEntryId) {
    if let Some(data) = ev.data_transfer() {
        // Firefox drags nothing that has no data.
        let _ = data.set_data("application/x-entry-id", &entry.to_string());
    }
    DRAGGED.set(Some(entry));
}

pub(super) fn drag_ended() {
    DRAGGED.set(None);
}

/// A row of the open playlist something can be dropped on.
#[derive(Clone, Copy)]
pub(super) enum Target {
    /// An entry and the one after it. A dragged entry takes its place; a song
    /// goes before it or after it, by the half it is dropped on.
    Entry {
        id: PlaylistEntryId,
        next: Option<PlaylistEntryId>,
    },
    /// A place with no entry: a song goes before `next`, `None` = to the end.
    Gap {
        next: Option<PlaylistEntryId>,
        line: &'static str,
    },
}

/// The handlers of a row; they do nothing for a drag that is not theirs.
#[derive(Clone, Copy)]
pub(super) struct DropOn {
    pub ctx: AppContext,
    pub op: OperatorState,
    pub playlist: PlaylistId,
    pub target: Target,
}

impl DropOn {
    fn is_song(self) -> bool {
        self.op.dragging_from_search.get_untracked()
    }

    pub fn over(self, ev: &web_sys::DragEvent) {
        let moves = DRAGGED.get().is_some() && matches!(self.target, Target::Entry { .. });
        if !moves && !self.is_song() {
            return;
        }
        ev.prevent_default();
        // A moved entry takes the row's place, so only a song gets the line.
        if let (true, Some(row)) = (self.is_song(), row_of(ev)) {
            let line = match self.target {
                Target::Entry { .. } => half_under(ev, &row),
                Target::Gap { line, .. } => line,
            };
            let _ = row.set_attribute(LINE, line);
        }
    }

    pub fn left(self, ev: &web_sys::DragEvent) {
        if let Some(row) = row_of(ev) {
            let _ = row.remove_attribute(LINE);
        }
    }

    pub fn dropped(self, ev: &web_sys::DragEvent) {
        ev.prevent_default();
        let above = row_of(ev).and_then(|row| row.get_attribute(LINE));
        self.left(ev);
        let entry = DRAGGED.take();
        if self.is_song() {
            self.op.dragging_from_search.set(false);
            let next = match self.target {
                Target::Entry { id, .. } if above.as_deref() == Some("before") => Some(id),
                Target::Entry { next, .. } | Target::Gap { next, .. } => next,
            };
            self.add(dragged_song(ev), next);
        } else if let (Some(entry), Target::Entry { id, .. }) = (entry, self.target) {
            if entry != id {
                self.ctx
                    .change_playlist(self.playlist, move |entries| move_to(entries, entry, id));
            }
        }
    }

    fn add(self, song: Option<PresentationId>, next: Option<PlaylistEntryId>) {
        let Self { ctx, playlist, .. } = self;
        let Some(song) = song else {
            ctx.show_toast("Pretiahnutý prvok neobsahuje pieseň", "error");
            return;
        };
        leptos::task::spawn_local(async move {
            let add = |entries: &mut Vec<Entry>| insert_before(entries, next, Entry::song(song));
            match ctx.catalog.change_entries(playlist, add).await {
                Ok(()) => ctx.show_toast("Pieseň pridaná do playlistu", "success"),
                Err(err) => ctx.show_toast(&format!("Chyba: {err}"), "error"),
            }
        });
    }
}

/// The dead zone above the first entry and below the last one, about 16 px.
pub(super) fn render_list_spacer(role: &'static str, drop_on: DropOn) -> impl IntoView {
    view! {
        <li
            class="operator__list-spacer"
            data-role=role
            on:dragover=move |ev| drop_on.over(&ev)
            on:dragleave=move |ev| drop_on.left(&ev)
            on:drop=move |ev| drop_on.dropped(&ev)
        >
        </li>
    }
}

fn row_of(ev: &web_sys::DragEvent) -> Option<web_sys::Element> {
    ev.current_target()?.dyn_into().ok()
}

fn half_under(ev: &web_sys::DragEvent, row: &web_sys::Element) -> &'static str {
    let rect = row.get_bounding_client_rect();
    if f64::from(ev.client_y()) < rect.top() + rect.height() / 2.0 {
        "before"
    } else {
        "after"
    }
}
