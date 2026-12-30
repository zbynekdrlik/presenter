use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::library::playlists::Entry;
use presenter_core::playlist::PlaylistEntryKind;
use presenter_core::{Playlist, PlaylistEntry, PlaylistEntryId, PresentationId};

use super::icon::{icon, CROSS, PENCIL, PLUS};
use super::modal::{self, Dialog};
use super::presentation_list_drag::{
    drag_ended, drag_entry, drag_song, render_list_spacer, DropOn, Target,
};
use crate::state::app_context::AppContext;
use crate::state::catalog::{Listed, Opened};
use crate::state::mode::Mode;
use crate::state::operator::OperatorState;
use crate::state::playlist_edit::{remove, rename_separator};
use crate::state::song_load;
use crate::utils::dom_attr::bool_attr;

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
    let is_edit = Memo::new(move |_| ctx.mode.get() == Mode::Edit);
    let rows = Rows { ctx, op, on_stage };

    let on_create = move |_| {
        let Some(playlist) = catalog.playlist_id() else {
            modal::open(op, Dialog::NewSong);
            return;
        };
        ctx.talk.ask_name("Nový oddeľovač", "", move |name| {
            ctx.change_playlist(playlist, |entries| entries.push(Entry::separator(name)));
        });
    };

    let rows = move || {
        let is_edit = is_edit.get();
        match catalog.listed.get() {
            Some(Listed::Library(library)) if library.presentations.is_empty() => {
                none("V tejto knižnici nie sú piesne.")
            }
            Some(Listed::Library(library)) => {
                let songs = library.presentations.into_iter();
                songs
                    .map(|song| rows.song_of_library(song.id, song.name, is_edit))
                    .collect_view()
                    .into_any()
            }
            Some(Listed::Playlist(playlist)) => rows.playlist(playlist, is_edit),
            None => none(match catalog.opened.get() {
                None => "Vyber knižnicu alebo playlist.",
                Some(opened) if catalog.is_unread(opened) => "Piesne sa nenačítali.",
                Some(_) => "Načítavam piesne…",
            }),
        }
    };

    view! {
        <div class="lists-songs" data-role="catalog-bottom" data-dropzone-target="presentations">
            <header class="list-head">
                <h2>
                    "Piesne "
                    <span data-role="context-title" hidden=move || catalog.listed.with(Option::is_none)>
                        {move || catalog.title()}
                    </span>
                </h2>
                <button
                    type="button"
                    class="ws-button ws-quiet ws-icon"
                    data-role="presentation-create"
                    aria-label="Pridať pieseň alebo oddeľovač"
                    title=move || {
                        if in_playlist() { "Pridať oddeľovač do playlistu" } else { "Pridať pieseň" }
                    }
                    on:click=on_create
                >
                    {icon(PLUS)}
                </button>
            </header>
            <ul class="list" data-role="presentation-list">{rows}</ul>
        </div>
    }
}

fn none(words: &'static str) -> AnyView {
    view! { <li class="list-none">{words}</li> }.into_any()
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

    fn is_on_stage(self, song: PresentationId) -> bool {
        self.on_stage.get() == Some(song)
    }

    fn song_of_library(self, id: PresentationId, name: String, is_edit: bool) -> impl IntoView {
        let Self { ctx, op, .. } = self;
        view! {
            <li
                class="ws-row"
                class:ws-live=move || self.is_on_stage(id)
                data-role="presentation-item"
                data-type="presentation"
                data-presentation-id=id.to_string()
                data-active=move || bool_attr(self.is_open(id))
                aria-current=move || self.is_open(id).then_some("true")
                draggable="true"
                on:click=move |_| song_load::open(ctx, op, id, None)
                on:dragstart=move |ev: web_sys::DragEvent| drag_song(&ev, id, "copyMove")
            >
                <span>{name}</span>
                {is_edit.then(|| self.rename_song(id))}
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
                    class="list-none"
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
            let songs = libraries.rows().iter().flat_map(|library| {
                let songs = library.presentations.iter();
                songs.map(|song| (song.id, library.name.clone()))
            });
            songs.collect()
        })
    }

    fn rename_song(self, id: PresentationId) -> impl IntoView {
        let op = self.op;
        view! {
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-action="presentation-rename"
                data-presentation-id=id.to_string()
                aria-label="Upraviť pieseň"
                title="Upraviť pieseň"
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    modal::open(op, Dialog::Song(id));
                }
            >
                {icon(PENCIL)}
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
                class="list-break"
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
                <span>{name.clone()}</span>
                {is_edit.then(|| view! {
                    {self.rename_separator(name.clone())}
                    {self.remove()}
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
                class="ws-row"
                class:ws-live=move || rows.is_on_stage(song)
                data-role="presentation-item"
                data-type="presentation"
                data-presentation-id=song.to_string()
                data-entry-id=id.to_string()
                data-entry-index=index
                data-active=move || bool_attr(rows.is_open(song))
                aria-current=move || rows.is_open(song).then_some("true")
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
                <i data-role="presentation-library">{library}</i>
                {is_edit.then(|| view! {
                    {rows.rename_song(song)}
                    {self.remove()}
                })}
            </li>
        }
    }

    fn rename_separator(self, now: String) -> impl IntoView {
        let Self { id, drop_on, .. } = self;
        view! {
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-action="separator-rename"
                data-entry-id=id.to_string()
                aria-label="Premenovať oddeľovač"
                title="Premenovať oddeľovač"
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    drop_on.ctx.talk.ask_name("Premenovať oddeľovač", &now, move |name| {
                        let rename = move |entries: &mut Vec<Entry>| rename_separator(entries, id, &name);
                        drop_on.ctx.change_playlist(drop_on.playlist, rename);
                    });
                }
            >
                {icon(PENCIL)}
            </button>
        }
    }

    fn remove(self) -> impl IntoView {
        let Self { id, drop_on, .. } = self;
        view! {
            <button
                type="button"
                class="ws-button ws-quiet ws-icon"
                data-action="entry-remove"
                data-entry-id=id.to_string()
                aria-label="Odobrať z playlistu"
                title="Odobrať z playlistu"
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    drop_on.ctx.change_playlist(drop_on.playlist, move |entries| remove(entries, id));
                }
            >
                {icon(CROSS)}
            </button>
        }
    }
}
