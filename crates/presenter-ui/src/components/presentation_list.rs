use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{Playlist, PlaylistEntry, PlaylistEntryId, PresentationId};

use super::modal::{ask_for_name, Dialog};
use super::presentation_list_drag::{
    drag_ended, drag_entry, drag_song, render_list_spacer, DropOn, Target,
};
use crate::state::app_context::AppContext;
use crate::state::catalog::{Listed, Opened};
use crate::state::operator::OperatorState;
use crate::state::playlist_edit::{remove, rename_separator};
use crate::state::song_load;

/// The songs of the open library, or the entries of the open playlist.
#[component]
pub fn PresentationList() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let op = use_ctx!(OperatorState);
    let catalog = ctx.catalog;
    let in_playlist = move || matches!(catalog.opened.get(), Some(Opened::Playlist(_)));

    // #853: the song on stage, as its own memo — the list highlights it, but a
    // stage SLIDE change (every few seconds while AbleSet drives a rehearsal)
    // must not touch every row; only a song change does.
    let on_stage = Memo::new(move |_| {
        ctx.on_now
            .song
            .with(|snapshot| snapshot.as_ref().and_then(|stage| stage.presentation_id))
    });
    let is_edit = Memo::new(move |_| ctx.mode.with(|mode| mode == "edit"));
    let rows = Rows { ctx, op, on_stage };

    let on_create = move |_| {
        let Some(playlist) = catalog.playlist_id() else {
            op.dialog.set(Some(Dialog::NewSong));
            return;
        };
        if let Some(name) = ask_for_name("Názov oddeľovača:") {
            ctx.change_playlist(playlist, |entries| entries.push(Entry::separator(name)));
        }
    };

    view! {
        <div class="operator__catalog-bottom" data-role="catalog-bottom" data-dropzone-target="presentations">
            // #875 mockup v3: a desktop shows "Piesne v knižnici" / "Piesne v
            // playliste" and the open library or playlist name after it
            // (muted; flex `order`). A phone keeps its old heading: the name
            // alone (the kind only while nothing is open) and the count.
            <header class="operator__group-header operator__presentations-header">
                <h2 class="operator__presentations-title">
                    <span
                        class="operator__presentations-context"
                        data-role="context-title"
                        hidden=move || catalog.listed.with(Option::is_none)
                    >
                        {move || catalog.title()}
                    </span>
                    <span class="operator__presentations-kind">
                        {move || if in_playlist() { "Piesne v playliste" } else { "Piesne v knižnici" }}
                    </span>
                </h2>
                <div class="operator__group-controls">
                    <span class="operator__group-count operator__group-count--static" data-role="presentation-count">
                        {move || match catalog.number_of_songs() {
                            0 => "\u{2014}".to_string(),
                            count => count.to_string(),
                        }}
                    </span>
                    <button
                        type="button"
                        data-role="presentation-create"
                        aria-label="Pridať pieseň alebo oddeľovač"
                        title=move || {
                            if in_playlist() { "Pridať oddeľovač do playlistu" } else { "Pridať pieseň" }
                        }
                        on:click=on_create
                    >
                        "+"
                    </button>
                </div>
            </header>
            <ul class="operator__presentation-list" data-role="presentation-list">
                {move || {
                    let is_edit = is_edit.get();
                    match catalog.listed.get() {
                        Some(Listed::Library(library)) if library.presentations.is_empty() => {
                            view! { <li class="empty">"V tejto knižnici nie sú piesne."</li> }.into_any()
                        }
                        Some(Listed::Library(library)) => {
                            let name = library.name;
                            library.presentations.into_iter()
                                .map(|song| rows.song_of_library(song.id, song.name, name.clone(), is_edit))
                                .collect_view()
                                .into_any()
                        }
                        Some(Listed::Playlist(playlist)) => rows.playlist(playlist, is_edit),
                        None if catalog.opened.get().is_some() => {
                            view! { <li class="empty">"Načítavam piesne…"</li> }.into_any()
                        }
                        None => {
                            view! { <li class="empty">"Vyber knižnicu alebo playlist."</li> }.into_any()
                        }
                    }
                }}
            </ul>
        </div>
    }
}

/// What every row needs.
#[derive(Clone, Copy)]
struct Rows {
    ctx: AppContext,
    op: OperatorState,
    /// The song that is on the stage.
    on_stage: Memo<Option<PresentationId>>,
}

impl Rows {
    fn is_open(self, song: PresentationId) -> bool {
        self.ctx.selected_presentation_id.get() == Some(song)
    }

    fn class_of(self, song: PresentationId) -> String {
        let mut class = "operator__presentation-item".to_string();
        if self.is_open(song) {
            class.push_str(" is-active");
        }
        if self.on_stage.get() == Some(song) {
            class.push_str(" is-stage-active");
        }
        class
    }

    fn song_of_library(
        self,
        id: PresentationId,
        name: String,
        library: String,
        is_edit: bool,
    ) -> impl IntoView {
        let Self { ctx, op, .. } = self;
        view! {
            <li
                class=move || self.class_of(id)
                data-role="presentation-item"
                data-type="presentation"
                data-presentation-id=id.to_string()
                data-active=move || self.is_open(id).to_string()
                draggable="true"
                on:click=move |_| song_load::open(ctx, op, id, None)
                on:dragstart=move |ev: web_sys::DragEvent| drag_song(&ev, id, "copyMove")
            >
                <span>{name}</span>
                // #875: a desktop hides this repeat of the open
                // library's name (presentation-meta--library).
                <span class="operator__presentation-meta operator__presentation-meta--library">{library}</span>
                {is_edit.then(|| view! {
                    <div class="operator__presentation-actions">{self.rename_song(id)}</div>
                })}
            </li>
        }
    }

    fn playlist(self, playlist: Playlist, is_edit: bool) -> AnyView {
        let Self { ctx, op, .. } = self;
        let ids: Vec<_> = playlist.entries.iter().map(|entry| entry.id).collect();
        let playlist_id = playlist.id;
        let drop_on = move |target| DropOn {
            ctx,
            op,
            playlist: playlist_id,
            target,
        };
        let above = drop_on(Target::Gap {
            next: ids.first().copied(),
            line: "after",
        });
        let below = drop_on(Target::Gap {
            next: None,
            line: "before",
        });
        if ids.is_empty() {
            return view! {
                <li
                    class="empty operator__list-empty-drop"
                    data-role="presentation-empty-drop"
                    on:dragover=move |ev| below.over(&ev)
                    on:dragleave=move |ev| below.left(&ev)
                    on:drop=move |ev| below.dropped(&ev)
                >
                    "Playlist je prázdny. Pretiahni sem piesne z knižnice alebo pridaj oddeľovač."
                </li>
            }
            .into_any();
        }

        let library_of = self.libraries_by_song();
        let rows = playlist.entries.into_iter().enumerate();
        let rows = rows.map(|(index, PlaylistEntry { id, kind })| {
            let next = ids.get(index + 1).copied();
            let row = EntryRow {
                rows: self,
                index,
                id,
                drop_on: drop_on(Target::Entry { id, next }),
                is_edit,
            };
            match kind {
                PlaylistEntryKind::Separator { name } => row.separator(name).into_any(),
                PlaylistEntryKind::Presentation {
                    presentation_id,
                    presentation_name,
                    ..
                } => {
                    let library = library_of.get(&presentation_id).cloned();
                    row.song(presentation_id, presentation_name, library)
                        .into_any()
                }
            }
        });
        let rows = rows.collect_view();
        view! {
            {render_list_spacer("head-spacer", above)}
            {rows}
            {render_list_spacer("tail-spacer", below)}
        }
        .into_any()
    }

    /// The name of the library every song is in.
    fn libraries_by_song(self) -> HashMap<PresentationId, String> {
        self.ctx.catalog.libraries.with(|libraries| {
            let songs = libraries.iter().flat_map(|library| {
                let songs = library.presentations.iter();
                songs.map(|song| (song.id, library.name.clone()))
            });
            songs.collect()
        })
    }

    fn rename_song(self, id: PresentationId) -> impl IntoView {
        let dialog = self.op.dialog;
        view! {
            <button
                type="button"
                class="operator__presentation-action"
                data-action="presentation-rename"
                data-presentation-id=id.to_string()
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    dialog.set(Some(Dialog::Song(id)));
                }
            >
                "\u{270e}"
            </button>
        }
    }
}

/// An entry of the open playlist, the `index`-th.
#[derive(Clone, Copy)]
struct EntryRow {
    rows: Rows,
    index: usize,
    id: PlaylistEntryId,
    drop_on: DropOn,
    is_edit: bool,
}

impl EntryRow {
    fn separator(self, name: String) -> impl IntoView {
        let Self {
            index,
            id,
            drop_on,
            is_edit,
            ..
        } = self;
        view! {
            <li
                class="operator__presentation-item operator__presentation-item--separator"
                data-role="presentation-item"
                data-type="separator"
                data-entry-id=id.to_string()
                data-entry-index=index
                draggable=is_edit.to_string()
                on:dragstart=move |ev: web_sys::DragEvent| {
                    if is_edit {
                        drag_entry(&ev, id);
                    }
                }
                on:dragend=move |_| drag_ended()
                on:dragover=move |ev| drop_on.over(&ev)
                on:dragleave=move |ev| drop_on.left(&ev)
                on:drop=move |ev| drop_on.dropped(&ev)
            >
                <span>{name}</span>
                <span class="operator__presentation-meta">"Oddeľovač"</span>
                {is_edit.then(|| view! {
                    <div class="operator__presentation-actions">
                        {self.rename_separator()}
                        {self.remove()}
                    </div>
                })}
            </li>
        }
    }

    fn song(
        self,
        song: PresentationId,
        name: Option<String>,
        library: Option<String>,
    ) -> impl IntoView {
        let Self {
            rows,
            index,
            id,
            drop_on,
            is_edit,
        } = self;
        view! {
            <li
                class=move || rows.class_of(song)
                data-role="presentation-item"
                data-type="presentation"
                data-presentation-id=song.to_string()
                data-entry-id=id.to_string()
                data-entry-index=index
                data-active=move || rows.is_open(song).to_string()
                draggable="true"
                on:click=move |_| song_load::open(rows.ctx, rows.op, song, Some(index as u32))
                on:dragstart=move |ev: web_sys::DragEvent| {
                    drag_song(&ev, song, "copyMove");
                    drag_entry(&ev, id);
                }
                on:dragend=move |_| drag_ended()
                on:dragover=move |ev| drop_on.over(&ev)
                on:dragleave=move |ev| drop_on.left(&ev)
                on:drop=move |ev| drop_on.dropped(&ev)
            >
                <span>{name}</span>
                <span class="operator__presentation-meta">{library}</span>
                {is_edit.then(|| view! {
                    <div class="operator__presentation-actions">
                        {rows.rename_song(song)}
                        {self.remove()}
                    </div>
                })}
            </li>
        }
    }

    fn rename_separator(self) -> impl IntoView {
        let Self { id, drop_on, .. } = self;
        view! {
            <button
                type="button"
                class="operator__presentation-action"
                data-action="separator-rename"
                data-entry-id=id.to_string()
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    if let Some(name) = ask_for_name("Premenovať oddeľovač:") {
                        let rename = move |entries: &mut Vec<Entry>| rename_separator(entries, id, &name);
                        drop_on.ctx.change_playlist(drop_on.playlist, rename);
                    }
                }
            >
                "\u{270e}"
            </button>
        }
    }

    fn remove(self) -> impl IntoView {
        let Self { id, drop_on, .. } = self;
        view! {
            <button
                type="button"
                class="operator__presentation-action operator__presentation-action--remove"
                data-action="entry-remove"
                data-entry-id=id.to_string()
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    drop_on.ctx.change_playlist(drop_on.playlist, move |entries| remove(entries, id));
                }
            >
                "\u{00d7}"
            </button>
        }
    }
}
