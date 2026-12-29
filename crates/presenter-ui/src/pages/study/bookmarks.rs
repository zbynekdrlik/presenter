//! Bookmarks (#915, #951, #996), since #1110 the reader's collections of
//! verses: the header's Záložky sheet (`s=zalozky`, the whole screen of a
//! phone) shows one folder, NEWEST FIRST. One line on top: the folder's name
//! (opens the folder list, `bookmark_folders.rs`), "Upraviť", ▶ and ✕; the add
//! button lies at the bottom, under the thumb. A row is the verses' text with
//! the place small over it: three lines, an arrow unfolds one, "Rozbaliť
//! všetky" all; a tap opens the reader there. "Upraviť" makes the folder one
//! page of plain text (`bookmark_edit.rs`), the only place that deletes and that
//! sends a place with its text to a sermon (#1111).
//!
//! The folder is in the URL (`s=zalozky<id>`, #952), so a switch remounts this
//! sheet and every call names its folder. The header opens the folder last
//! used, and the default one after 4 hours without the bookmarks
//! ([`sheet_to_open`]). Every write goes through `bookmark_writes.rs`.

use presenter_api::study::bookmarks::{Bookmark, BookmarkPlace, InFolder, ListBookmarks};
use std::collections::HashSet;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::bookmark_edit::EditRow;
use super::bookmark_folders::{
    folder_by_id, folder_ids, folder_name, fresh, load_folders, show, FolderMenu,
};
use super::bookmark_writes::{self as writes, with_unsent};
use super::place_text::{shown_text, EditHint};
use super::scroll::{self, ScrollPlan};
use super::sheet::Sheet;
use super::{nav, reader, study_error, Chapter, Study};
use crate::api::call::call;
use crate::components::icon::{self, icon};
use crate::state::session;
use crate::state::study::{StudyRoute, StudySheet, StudyView};
use crate::state::study_bookmarks::{
    add_disabled_reason, add_label, folder_gone, folder_to_open, label, offered_name, open_route,
    reading_place, row_tag, used_folder, ReadingPlace,
};

/// The folder last used and when (`state::study_bookmarks::used_folder`).
const KEY_FOLDER: &str = "studyBookmarkFolder";
/// The lines of a folded row; the same number in `study.css`.
const FOLDED_LINES: f64 = 3.0;

/// What the Záložky sheet shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum BookmarkList {
    #[default]
    Loading,
    Ready(Vec<Bookmark>),
    Failed(String),
}

fn kept_folder() -> Option<i64> {
    folder_to_open(
        session::get_persistent(KEY_FOLDER).as_deref(),
        js_sys::Date::now(),
    )
}

/// The folder is in use now: the 4 hours count from here.
pub(super) fn keep_folder(folder: Option<i64>) {
    session::set_persistent(KEY_FOLDER, &used_folder(folder, js_sys::Date::now()));
}

/// The sheet the header's Záložky opens.
pub(super) fn sheet_to_open() -> StudySheet {
    StudySheet::Bookmarks(kept_folder())
}

/// Read the folder's list. An answer for a folder no longer on screen (a
/// quick switch, a closed sheet) is dropped; one read while a write landed is
/// old and is asked again; a text not stored yet lies over the answer.
pub(super) fn load(s: Study, folder: Option<i64>) {
    leptos::task::spawn_local(async move {
        loop {
            let edits = s.bookmark_edits.try_get_untracked();
            let answer = call(ListBookmarks, (), InFolder { folder }).await;
            let shown = s.route.try_with_untracked(|route| route.sheet);
            if shown != Some(Some(StudySheet::Bookmarks(folder))) {
                return;
            }
            if s.bookmark_edits.try_get_untracked() != edits {
                continue;
            }
            s.bookmarks.set(match answer {
                Ok(mut rows) => {
                    with_unsent(s, folder, &mut rows);
                    BookmarkList::Ready(rows)
                }
                Err(err) => BookmarkList::Failed(study_error(&err)),
            });
            return;
        }
    });
}

/// Change one row on screen, if it is there.
pub(super) fn update_row(s: Study, id: i64, change: impl FnOnce(&mut Bookmark)) {
    s.bookmarks.update(|list| {
        if let BookmarkList::Ready(rows) = list {
            if let Some(row) = rows.iter_mut().find(|row| row.id == id) {
                change(row);
            }
        }
    });
}

pub(super) fn remove_row(s: Study, id: i64) {
    s.bookmarks.update(|list| {
        if let BookmarkList::Ready(rows) = list {
            rows.retain(|row| row.id != id);
        }
    });
}

/// A new place stands on top of the list: show it.
pub(super) fn scroll_to_top() {
    let body = crate::utils::window::document()
        .query_selector("[data-role=\"bookmarks\"] .study-sheet__body")
        .ok()
        .flatten();
    if let Some(body) = body {
        body.set_scroll_top(0);
    }
}

/// The place the add button adds (#996, #1110): the highlighted verses (`v=`),
/// else the verse at the top of the reader, else the chapter's first — with its
/// name ("Hebrejom 11:4–6"). `None` off a chapter, or while the chapter on
/// screen is not the route's yet (its verses would name the wrong place).
/// Tracks the route and the chapter; the verse at the top is read from the page.
fn here(s: Study) -> Option<(ReadingPlace, String)> {
    if !reader::chapter_settled(s) {
        return None;
    }
    let route = s.route.get();
    let in_view = if route.verses.is_none() {
        scroll::verse_in_view(s)
    } else {
        None
    };
    let place = reading_place(&route, s.translation().as_deref(), in_view)?;
    let book = s.chapter.with(|chapter| match chapter {
        Chapter::Ready(_, text) => Some(text.book.clone()),
        _ => None,
    })?;
    let name = offered_name(&book, place.chapter, place.verses);
    Some((place, name))
}

/// Off a chapter (a search, a sermon), the add has nothing to add.
fn reading_a_chapter(s: Study) -> bool {
    s.route
        .with(|route| matches!(route.view, StudyView::Reader { .. }))
}

/// The add button: the place it NAMES goes on top of the folder shown. The
/// sheet stays open and its list is read again, so the new row shows at once.
fn add_here(ui: ListUi, shown: Option<(ReadingPlace, String)>, adding: RwSignal<bool>) {
    let s = ui.s;
    if adding.get_untracked() {
        return;
    }
    let Some((place, name)) = shown else {
        s.tell(add_disabled_reason(untrack(|| reading_a_chapter(s))).to_string());
        return;
    };
    let folder_name = ui
        .folder
        .and_then(|id| untrack(|| folder_by_id(s, id)))
        .map(|found| found.name);
    let place = BookmarkPlace {
        translation: place.translation,
        book_code: place.book,
        chapter: place.chapter,
        verse: place.verses.0,
        verse_end: Some(place.verses.1),
        edited: None,
    };
    writes::create(s, ui.folder, (place, name), folder_name, adding);
}

/// "Pridať Hebrejom 11:4" fixed under the list; off, with the reason over
/// it, while there is no place to add. Not in the edit mode.
#[component]
fn AddHere(ui: ListUi) -> impl IntoView {
    let s = ui.s;
    let adding = RwSignal::new(false);
    // The verse at the top is read from the page, untracked: read it again
    // two frames after the mount, once a landing scroll and the side pane's
    // reflow are on screen.
    let frames = RwSignal::new(0u8);
    request_animation_frame(move || {
        frames.try_set(1);
        request_animation_frame(move || {
            frames.try_set(2);
        });
    });
    let shown = Memo::new(move |_| {
        frames.track();
        here(s)
    });
    let name = move || shown.with(|place| place.as_ref().map(|(_, name)| name.clone()));
    view! {
        <div class="study-sheet__foot" hidden=move || ui.editing.get()>
            <Show when=move || shown.with(Option::is_none)>
                <p class="study-sheet__hint" data-role="bookmarks-add-why">
                    {move || add_disabled_reason(reading_a_chapter(s))}
                </p>
            </Show>
            <button
                type="button"
                class="ws-button ws-main"
                data-role="bookmarks-add"
                disabled=move || shown.with(Option::is_none) || adding.get()
                on:click=move |_| add_here(ui, shown.get_untracked(), adding)
            >
                {icon(icon::PLUS)}
                <span>{move || add_label(name().as_deref())}</span>
            </button>
        </div>
    }
}

/// The rows on screen: none while the list is not `Ready`.
fn with_rows<T>(s: Study, read: impl FnOnce(&[Bookmark]) -> T) -> T {
    s.bookmarks.with(|list| match list {
        BookmarkList::Ready(rows) => read(rows),
        _ => read(&[]),
    })
}

/// The sheet's own state, `Copy` for the rows.
#[derive(Clone, Copy)]
pub(super) struct ListUi {
    pub(super) s: Study,
    /// The folder on screen (`None` = the default one).
    pub(super) folder: Option<i64>,
    /// "Upraviť" is on: the texts are written into.
    editing: RwSignal<bool>,
    /// The folder list under the head is open.
    pub(super) menu: RwSignal<bool>,
    /// The unfolded rows.
    unfolded: RwSignal<HashSet<i64>>,
    /// The width changed: a text may take other lines now.
    resized: RwSignal<u32>,
}

impl ListUi {
    /// `back` = the row whose "Do kázne" just ended: the editing goes on there.
    fn new(s: Study, folder: Option<i64>, back: Option<i64>) -> Self {
        Self {
            s,
            folder,
            editing: RwSignal::new(back.is_some()),
            menu: RwSignal::new(false),
            unfolded: RwSignal::new(HashSet::new()),
            resized: RwSignal::new(0),
        }
    }

    fn set_editing(self, on: bool) {
        keep_folder(self.folder);
        self.menu.set(false);
        self.editing.set(on);
        if !on {
            writes::list_left(self.s);
        }
    }

    fn all_unfolded(self) -> bool {
        with_rows(self.s, |rows| {
            self.unfolded
                .with(|open| rows.iter().all(|row| open.contains(&row.id)))
        })
    }

    fn toggle_all(self) {
        keep_folder(self.folder);
        let open = if untrack(|| self.all_unfolded()) {
            HashSet::new()
        } else {
            untrack(|| with_rows(self.s, |rows| rows.iter().map(|row| row.id).collect()))
        };
        self.unfolded.set(open);
    }
}

/// The text takes more lines than a folded row shows.
fn is_long(text: &web_sys::HtmlElement) -> bool {
    let line = crate::utils::window::window()
        .get_computed_style(text)
        .ok()
        .flatten()
        .and_then(|style| style.get_property_value("line-height").ok())
        .and_then(|height| height.trim_end_matches("px").parse::<f64>().ok());
    line.is_some_and(|line| f64::from(text.scroll_height()) > line * FOLDED_LINES + 4.0)
}

/// A row to read: the place over the text, both open the reader there; the
/// arrow only where three lines are not enough.
#[component]
fn ReadRow(ui: ListUi, id: i64, row: Memo<Option<Bookmark>>) -> impl IntoView {
    let s = ui.s;
    let text_ref = NodeRef::<leptos::html::Span>::new();
    let long = RwSignal::new(false);
    let open = Memo::new(move |_| ui.unfolded.with(|open| open.contains(&id)));
    Effect::new(move |_| {
        row.track();
        ui.resized.track();
        text_ref.track();
        request_animation_frame(move || {
            let element = text_ref
                .try_get_untracked()
                .flatten()
                .and_then(|text| text.dyn_into::<web_sys::HtmlElement>().ok());
            if let Some(element) = element {
                long.try_set(is_long(&element));
            }
        });
    });
    let on_open = move |_| {
        if let Some(row) = row.get_untracked() {
            nav::go(s, open_route(&row), ScrollPlan::Verse(row.verse));
        }
    };
    view! {
        <button type="button" class="saved-place__open" data-role="bookmark-open" on:click=on_open>
            <span class="saved-place__place">
                <span class="saved-place__label">
                    {move || row.try_with(|row| row.as_ref().map(label))}
                </span>
                <span class="saved-place__tag">
                    {move || row.try_with(|row| row.as_ref().map(row_tag))}
                </span>
            </span>
            <span
                class="saved-place__text"
                data-role="bookmark-text"
                data-folded=move || (!open.get()).to_string()
                node_ref=text_ref
            >
                {move || row.try_with(|row| row.as_ref().map(|row| shown_text(row.shown(), row.verses())))}
            </span>
        </button>
        <button
            type="button"
            class="ws-button ws-icon saved-place__arrow"
            data-role="bookmark-unfold"
            aria-expanded=move || open.get().to_string()
            aria-label=move || if open.get() { "Zbaliť" } else { "Rozbaliť" }
            hidden=move || !long.try_get().unwrap_or(false)
            on:click=move |_| {
                keep_folder(ui.folder);
                ui.unfolded
                    .update(|open| {
                        if !open.remove(&id) {
                            open.insert(id);
                        }
                    })
            }
        >
            {icon(icon::CARET)}
        </button>
    }
}

#[component]
fn Row(ui: ListUi, id: i64) -> impl IntoView {
    // The row follows the list, never captured: an edit keeps its field.
    let row =
        Memo::new(move |_| with_rows(ui.s, |rows| rows.iter().find(|row| row.id == id).cloned()));
    view! {
        <div class="study-bookmark" data-role="bookmark-row" data-bookmark-id=id.to_string()>
            {move || {
                if ui.editing.get() {
                    view! { <EditRow ui=ui id=id row=row /> }.into_any()
                } else {
                    view! { <ReadRow ui=ui id=id row=row /> }.into_any()
                }
            }}
        </div>
    }
}

const EMPTY_DEFAULT: &str =
    "Zatiaľ žiadne záložky. Miesto, kde čítaš, pridáš tlačidlom „Pridať …“ dole.";
const EMPTY_FOLDER: &str =
    "Priečinok je prázdny. Miesto, kde čítaš, sem pridáš tlačidlom „Pridať …“ dole.";

#[component]
fn ListState(s: Study, folder: Option<i64>) -> impl IntoView {
    move || match s.bookmarks.get() {
        BookmarkList::Loading => view! {
            <p class="study-empty" data-role="bookmarks-loading">"Načítavam…"</p>
        }
        .into_any(),
        BookmarkList::Failed(message) => view! {
            <div class="study-error" data-role="bookmarks-error" role="alert">
                <p>{message}</p>
                <button
                    type="button"
                    class="ws-button"
                    data-role="bookmarks-retry"
                    on:click=move |_| load(s, folder)
                >
                    "Skúsiť znova"
                </button>
            </div>
        }
        .into_any(),
        BookmarkList::Ready(rows) if rows.is_empty() => view! {
            <p class="study-empty" data-role="bookmarks-empty">
                {if folder.is_some() { EMPTY_FOLDER } else { EMPTY_DEFAULT }}
            </p>
        }
        .into_any(),
        BookmarkList::Ready(_) => ().into_any(),
    }
}

/// The one line on top: the folder's name ▾, "Upraviť", ▶ (✕ is the sheet's).
/// ▶ (#1070) opens the folder as a reading view, read aloud like a plan day;
/// never while editing, and not over that folder's own view (✕ goes back there).
#[component]
fn Head(ui: ListUi, any: Memo<bool>, read: u64) -> impl IntoView {
    let s = ui.s;
    let folder = ui.folder;
    let readable = Memo::new(move |_| {
        let behind = s
            .route
            .with(|route| route.view == StudyView::Folder { folder });
        any.get() && !behind && !ui.editing.get()
    });
    let toggle_menu = move |_| {
        let on = !ui.menu.get_untracked();
        if on {
            load_folders(s);
        }
        ui.menu.set(on);
    };
    let read_aloud = move |_| {
        let translation = s.route.with_untracked(|route| route.translation.clone());
        nav::go(s, StudyRoute::folder(translation, folder), ScrollPlan::Keep);
    };
    view! {
        <button
            type="button"
            class="study-bookmarks__folder"
            data-role="bookmarks-folder"
            data-loaded=move || fresh(s, read).then_some("true")
            aria-haspopup="true"
            aria-expanded=move || ui.menu.get().to_string()
            on:click=toggle_menu
        >
            <span>{move || folder_name(s, folder)}</span>
            {icon(icon::CARET)}
        </button>
        <Show when=move || any.get() || ui.editing.get()>
            <button
                type="button"
                class="ws-button ws-quiet study-link study-writing"
                data-role="bookmarks-edit"
                aria-pressed=move || ui.editing.get().to_string()
                on:click=move |_| ui.set_editing(!ui.editing.get_untracked())
            >
                {move || if ui.editing.get() { "Hotovo" } else { "Upraviť" }}
            </button>
        </Show>
        <Show when=move || readable.get()>
            <button
                type="button"
                class="ws-button ws-icon"
                data-role="bookmarks-read"
                aria-label="Čítať a počúvať"
                on:click=read_aloud
            >
                {icon(icon::PLAY)}
            </button>
        </Show>
        <Show when=move || ui.menu.get()>
            <FolderMenu ui=ui />
        </Show>
    }
}

/// "Uložené miesta: N" and "Rozbaliť všetky" over the rows.
#[component]
fn Info(ui: ListUi) -> impl IntoView {
    let count = Memo::new(move |_| with_rows(ui.s, <[Bookmark]>::len));
    // A memo, not a read in the view: the next sheet empties the page's list
    // while this one goes, and a view woken by that would read `unfolded` gone.
    let all = Memo::new(move |_| ui.all_unfolded());
    view! {
        <div class="study-bookmarks__info">
            <span data-role="bookmarks-count">{move || format!("Uložené miesta: {}", count.get())}</span>
            <button
                type="button"
                class="ws-button ws-quiet study-link"
                data-role="bookmarks-unfold-all"
                on:click=move |_| ui.toggle_all()
            >
                {move || if all.get() { "Zbaliť všetky" } else { "Rozbaliť všetky" }}
            </button>
        </div>
    }
}

/// Reads the folder once it is known to be the reader's: a folder gone (deleted
/// elsewhere, a stale link or memory) shows the default one instead, asking
/// nothing for it.
fn read_folder(s: Study, folder: Option<i64>) -> u64 {
    let read = load_folders(s);
    if folder.is_none() {
        keep_folder(None);
        load(s, None);
        return read;
    }
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) || !fresh(s, read) {
            return done.unwrap_or(false);
        }
        if folder_gone(folder, &folder_ids(s)) {
            show(s, None);
        } else {
            keep_folder(folder);
            load(s, folder);
        }
        true
    });
    read
}

/// Once the list is here: the row the reader left for the sermon.
fn go_back_to(s: Study, id: i64) {
    Effect::new(move |done: Option<bool>| {
        if done == Some(true) || !with_rows(s, |rows| !rows.is_empty()) {
            return done.unwrap_or(false);
        }
        request_animation_frame(move || {
            let row = crate::utils::window::document()
                .query_selector(&format!("[data-bookmark-id=\"{id}\"]"))
                .ok()
                .flatten();
            if let Some(row) = row {
                row.scroll_into_view();
            }
        });
        true
    });
}

#[component]
pub(super) fn BookmarksSheet(s: Study, folder: Option<i64>) -> impl IntoView {
    // A list from an earlier visit (or folder) is never shown as this one's answer.
    s.bookmarks.set(BookmarkList::Loading);
    let read = read_folder(s, folder);
    let back = s.bookmark_back.try_update_value(Option::take).flatten();
    let ui = ListUi::new(s, folder, back);
    if let Some(id) = back {
        go_back_to(s, id);
    }
    let resize = window_event_listener(leptos::ev::resize, move |_| {
        ui.resized
            .try_update(|count| *count = count.wrapping_add(1));
    });
    on_cleanup(move || {
        resize.remove();
        // The last use of the bookmarks is now; a switch has kept the new folder
        // already or keeps it next.
        keep_folder(kept_folder());
        writes::list_left(s);
    });
    // The settle marker of the specs: `ready` once this visit's list answered.
    let state = Signal::derive(move || {
        s.bookmarks.with(|list| match list {
            BookmarkList::Loading => "loading",
            BookmarkList::Ready(_) => "ready",
            BookmarkList::Failed(_) => "error",
        })
    });
    let any = Memo::new(move |_| with_rows(s, |rows| !rows.is_empty()));
    view! {
        <Sheet
            s=s
            role="bookmarks"
            title=Signal::derive(|| "Záložky".to_string())
            modal=true
            state=state
            head=ViewFn::from(move || view! { <Head ui=ui any=any read=read /> })
            footer=ViewFn::from(move || view! { <AddHere ui=ui /> })
        >
            <Show when=move || any.get() && !ui.editing.get()>
                <Info ui=ui />
            </Show>
            <Show when=move || ui.editing.get()>
                <EditHint role="bookmarks-edit-hint" />
            </Show>
            <ListState s=s folder=folder />
            <div
                class="study-bookmarks"
                data-role="bookmarks-list"
                data-editing=move || ui.editing.get().then_some("true")
            >
                <For
                    each=move || with_rows(s, |rows| rows.iter().map(|row| row.id).collect::<Vec<_>>())
                    key=|id| *id
                    children=move |id| view! { <Row ui=ui id=id /> }
                />
            </div>
        </Sheet>
    }
}
