use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_core::Playlist;
use wasm_bindgen::JsCast;

use super::icon::{icon, DOTS_DOWN};
use super::list_head::{list_head, unread, Kind};
use crate::components::catalog_open::open_playlist;
use crate::components::modal::{self, Dialog};
use crate::components::presentation_list_drag::{carries_song, dragged_song};
use crate::state::app_context::AppContext;
use crate::state::catalog::Opened;
use crate::state::operator::OperatorState;
use crate::state::read::Read;
use crate::utils::dom_attr::bool_attr;

const KIND: Kind = Kind {
    title: "Playlisty",
    all: "Všetky playlisty",
    all_role: "playlist-more",
    all_dialog: Dialog::Playlists,
    new: "Nový playlist",
    new_role: "playlist-create",
    new_dialog: Dialog::NewPlaylist,
};

/// Those picked for this list and the open one; with none picked all, by name.
#[component]
pub fn PlaylistList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;

    let rows = move || {
        let mut playlists = match catalog.playlists.get() {
            Read::Here(playlists) if playlists.is_empty() => {
                return none("Zatiaľ žiadny playlist. Vytvor si poradie bohoslužby.");
            }
            Read::Here(playlists) => playlists,
            Read::Underway => return none("Načítavam playlisty…"),
            Read::Failed(words) => {
                let view = unread(catalog, "playlist-list-unread", words);
                return view! { <li>{view}</li> }.into_any();
            }
        };
        let opened = catalog.opened.get().and_then(Opened::playlist);
        let is_picked =
            |playlist: &Playlist| playlist.show_in_dashboard || opened == Some(playlist.id);
        if playlists.iter().any(is_picked) {
            playlists.retain(is_picked);
        } else {
            playlists.sort_by_key(|playlist| playlist.name.to_lowercase());
        }
        let rows = playlists.into_iter().map(|playlist| row(ctx, op, playlist));
        rows.collect_view().into_any()
    };

    view! {
        {list_head(op, KIND, move || catalog.playlists.with(|read| read.here().map(Vec::len)))}
        <ul class="list" data-role="playlist-list">{rows}</ul>
    }
}

fn none(words: &'static str) -> AnyView {
    view! { <li class="list-none">{words}</li> }.into_any()
}

/// A song dropped on the row is added at the end of the playlist.
fn row(ctx: AppContext, op: OperatorState, playlist: Playlist) -> impl IntoView {
    let id = playlist.id;
    let is_open = move || ctx.catalog.is_open(Opened::Playlist(id));
    view! {
        <li
            class="list-row"
            data-playlist-id=id.to_string()
            on:dragover=song_over
            on:dragleave=move |ev: web_sys::DragEvent| mark_row(&ev, false)
            on:drop=move |ev: web_sys::DragEvent| {
                ev.prevent_default();
                mark_row(&ev, false);
                if let Some(song) = dragged_song(&ev) {
                    ctx.change_playlist(id, move |entries| entries.push(Entry::song(song)));
                }
            }
        >
            <button
                type="button"
                class="ws-row"
                data-role="playlist-item"
                data-playlist-id=id.to_string()
                data-active=move || bool_attr(is_open())
                aria-current=move || is_open().then_some("true")
                on:click=move |_| open_playlist(ctx, id)
            >
                <span>{playlist.name}</span>
                <i data-role="playlist-count">{playlist.entries.len()}</i>
            </button>
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-action="playlist-edit"
                data-role="playlist-edit"
                data-playlist-id=id.to_string()
                aria-label="Upraviť playlist"
                title="Upraviť playlist"
                on:click=move |_| modal::open(op, Dialog::Playlist(id))
            >
                {icon(DOTS_DOWN)}
            </button>
        </li>
    }
}

/// A song from a library, from another playlist or from the search is over a row.
fn song_over(ev: web_sys::DragEvent) {
    let Some(dragged) = ev.data_transfer().filter(carries_song) else {
        return;
    };
    ev.prevent_default();
    // A song found by the search allows only a copy, and Chromium drops nothing
    // when the two differ; a row of a list allows both.
    dragged.set_drop_effect("copy");
    mark_row(&ev, true);
}

fn mark_row(ev: &web_sys::DragEvent, over: bool) {
    let row = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|element| element.closest(".list-row").ok().flatten());
    if let Some(row) = row {
        let _ = row.class_list().toggle_with_force("is-over", over);
    }
}
