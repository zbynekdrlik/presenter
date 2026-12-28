use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use wasm_bindgen::JsCast;

use crate::components::catalog_open::open_playlist;
use crate::components::modal::Dialog;
use crate::components::presentation_list_drag::{carries_song, dragged_song};
use crate::state::app_context::AppContext;
use crate::state::catalog::Opened;
use crate::state::operator::OperatorState;

#[component]
pub fn PlaylistList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);

    let catalog = ctx.catalog;

    view! {
        <section class="operator__group operator__group--playlists">
            <header class="operator__group-header">
                <h2>"Playlisty"</h2>
                <div class="operator__group-controls">
                    <button
                        type="button"
                        class="operator__group-count"
                        data-role="playlist-more"
                        aria-label="Zobraziť všetky playlisty"
                        title=move || format!("Všetky playlisty ({})", catalog.playlists.with(Vec::len))
                        on:click=move |_| op.dialog.set(Some(Dialog::Playlists))
                    >
                        // #875: a phone shows the count, a desktop the ⋯ (mockup v3).
                        <span class="operator__group-count-value">
                            {move || catalog.playlists.with(Vec::len).to_string()}
                        </span>
                        <span class="operator__group-more-icon" aria-hidden="true">"\u{22ef}"</span>
                    </button>
                    <button
                        type="button"
                        data-role="playlist-create"
                        aria-label="Nový playlist"
                        title="Nový playlist"
                        on:click=move |_| op.dialog.set(Some(Dialog::NewPlaylist))
                    >"+"</button>
                </div>
            </header>
            <ul class="operator__list" data-role="playlist-list">
                {move || {
                    let playlists = catalog.playlists.get();
                    let opened = catalog.opened.get().and_then(Opened::playlist);

                    if playlists.is_empty() {
                        return view! {
                            <li class="operator__favorites-empty">
                                "Zatiaľ žiadny playlist. Vytvor si poradie bohoslužby."
                            </li>
                        }.into_any();
                    }

                    // Filter to dashboard + active playlist only
                    let dashboard_visible: Vec<_> = playlists
                        .iter()
                        .filter(|pl| pl.show_in_dashboard || opened == Some(pl.id))
                        .cloned()
                        .collect();

                    // If no dashboard items, show full sorted list
                    let visible = if dashboard_visible.is_empty() {
                        let mut sorted = playlists;
                        sorted.sort_by_key(|a| a.name.to_lowercase());
                        sorted
                    } else {
                        dashboard_visible
                    };

                    view! {
                        <div class="operator__favorites">
                            {visible.into_iter().map(|pl| {
                                let id = pl.id;
                                let is_active = move || catalog.is_open(Opened::Playlist(id));

                                view! {
                                    <li
                                        class="operator__list-item operator__list-row"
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
                                            class="operator__list-button"
                                            data-role="playlist-item"
                                            data-playlist-id=id.to_string()
                                            data-active=move || if is_active() { "true" } else { "false" }
                                            on:click=move |_| open_playlist(ctx, id)
                                        >
                                            <span class="operator__list-label">{pl.name}</span>
                                            <span class="operator__list-meta" data-role="playlist-count">{pl.entries.len()}</span>
                                        </button>
                                        <div class="operator__list-actions">
                                            <button
                                                type="button"
                                                class="operator__list-action operator__list-action--icon operator__list-action--menu"
                                                data-action="playlist-edit"
                                                data-role="playlist-edit"
                                                data-playlist-id=id.to_string()
                                                aria-label="Upraviť playlist"
                                                on:click=move |ev: leptos::ev::MouseEvent| {
                                                    ev.stop_propagation();
                                                    op.dialog.set(Some(Dialog::Playlist(id)));
                                                }
                                            >
                                                "\u{22ee}"
                                            </button>
                                        </div>
                                    </li>
                                }
                            }).collect_view()}
                        </div>
                    }.into_any()
                }}
            </ul>
        </section>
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
        .and_then(|element| element.closest(".operator__list-item").ok().flatten());
    if let Some(row) = row {
        let _ = row.class_list().toggle_with_force("drag-over", over);
    }
}
