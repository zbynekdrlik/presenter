//! `view=folder` (#1070, owner 10.12.2026: "si robim zalozky o uzdraveni do
//! priecinku health a chcel by som si tie verse citat/pocuvat"): a bookmark
//! folder read like a reading-plan day — its bookmarked verses in the folder's
//! order, each under its place, and "▶ Počúvať priečinok", which reads them
//! one after another over the same player (`passages.rs` +
//! `audio/playlist.rs`, no second player, no second verse renderer).
//!
//! Entry: the Záložky sheet's "Čítať a počúvať" (`bookmarks-read`) on the
//! folder shown. "‹ Záložky" opens that sheet again over the view; when it
//! closes, the folder is read again (a bookmark added, moved or deleted there
//! shows at once). Settle marker
//! `folder-view[data-folder][data-state=loading|ready|error]`.

use leptos::prelude::*;

use super::bookmark_folders::{folder_by_id, load_folders};
use super::passages::{follow_reading, ListCopy, ListenButton, PassageList, Texts};
use super::{nav, study_error, Study};
use crate::api::bookmarks::{self as api, Bookmark};
use crate::api::sermons::is_not_found;
use crate::state::reading_plan::play_items;
use crate::state::study::StudySheet;
use crate::state::study_bookmarks::{
    folder_passages, folder_reading_key, folder_title, places_count,
};

/// The folder view's roles (`folder-…`) and words.
const COPY: ListCopy = ListCopy {
    prefix: "folder",
    listen: "\u{25B6} Počúvať priečinok",
    nothing: "Priečinok sa nedá čítať nahlas",
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Load {
    Loading,
    Ready(Vec<Bookmark>),
    Failed(String),
}

/// Reads the folder's bookmarks (the server's order = the sheet's).
fn load(folder: Option<i64>, list: RwSignal<Load>) {
    leptos::task::spawn_local(async move {
        let answer = api::list(folder).await;
        let next = match answer {
            Ok(rows) => Load::Ready(rows),
            Err(err) if is_not_found(&err) => Load::Failed("Taký priečinok už nemáš.".to_string()),
            Err(err) => Load::Failed(study_error(&err)),
        };
        // The view may be gone (Biblia, Back): nothing to land on.
        let _ = list.try_set(next);
    });
}

/// "‹ Záložky": the sheet on this folder, over the view (Back closes it).
fn open_sheet(s: Study, folder: Option<i64>) {
    let route = s.route.get_untracked();
    nav::open_sheet(s, route.with_sheet(Some(StudySheet::Bookmarks(folder))));
}

#[component]
pub(super) fn FolderView(s: Study, folder: Option<i64>) -> impl IntoView {
    let list = RwSignal::new(Load::Loading);
    load(folder, list);
    if folder.is_some() && s.bookmark_folders.with_untracked(Option::is_none) {
        load_folders(s);
    }
    // The Záložky sheet over the view closed: what it changed shows.
    let sheet_open = Memo::new(move |_| {
        s.route
            .with(|route| matches!(route.sheet, Some(StudySheet::Bookmarks(_))))
    });
    Effect::new(move |was_open: Option<bool>| {
        let open = sheet_open.get();
        if was_open == Some(true) && !open {
            load(folder, list);
        }
        open
    });
    let title = move || {
        folder_title(
            folder,
            folder
                .and_then(|id| folder_by_id(s, id))
                .as_ref()
                .map(|f| f.name.as_str()),
        )
    };
    let state = move || {
        list.with(|load| match load {
            Load::Loading => "loading",
            Load::Failed(_) => "error",
            Load::Ready(_) => "ready",
        })
    };
    let rows = Memo::new(move |_| {
        list.with(|load| match load {
            Load::Ready(rows) => Some(rows.clone()),
            _ => None,
        })
    });
    let failure = move || {
        list.with(|load| match load {
            Load::Failed(message) => Some(message.clone()),
            _ => None,
        })
    };
    view! {
        <main
            class="study-plan"
            data-role="study-folder"
            on:wheel=move |_| super::audio::touched(s)
            on:pointerdown=move |_| super::audio::touched(s)
        >
            <div
                class="study-plan__day-view"
                data-role="folder-view"
                data-folder=folder.map(|id| id.to_string()).unwrap_or_default()
                data-state=state
            >
                <nav class="study-plan__bar">
                    <button
                        type="button"
                        class="study-plan__nav"
                        data-role="folder-bookmarks"
                        on:click=move |_| open_sheet(s, folder)
                    >
                        "\u{2039} Záložky"
                    </button>
                </nav>
                <h1 class="study-plan__title" data-role="folder-title">{title}</h1>
                {move || {
                    failure()
                        .map(|message| {
                            view! {
                                <div class="study-error" role="alert" data-role="folder-error">
                                    <p>{message}</p>
                                    <button
                                        type="button"
                                        class="study-button"
                                        data-role="folder-retry"
                                        on:click=move |_| {
                                            list.set(Load::Loading);
                                            load(folder, list);
                                        }
                                    >
                                        "Skúsiť znova"
                                    </button>
                                </div>
                            }
                        })
                }}
                {move || match rows.get() {
                    Some(rows) => view! { <FolderBody s=s folder=folder rows=rows /> }.into_any(),
                    None if failure().is_none() => {
                        view! { <p class="study-plan__note">"Načítavam záložky…"</p> }.into_any()
                    }
                    None => ().into_any(),
                }}
            </div>
        </main>
    }
}

/// The folder's places: a count, "▶ Počúvať priečinok", the passages.
#[component]
fn FolderBody(s: Study, folder: Option<i64>, rows: Vec<Bookmark>) -> impl IntoView {
    if rows.is_empty() {
        return view! {
            <p class="study-plan__note" data-role="folder-empty">
                "Priečinok je prázdny. Miesto pridáš v Záložkách tlačidlom „Pridať …“."
            </p>
        }
        .into_any();
    }
    let passages = folder_passages(&rows);
    let texts = Texts::load(s, &passages);
    let key = folder_reading_key(folder);
    let view_ref = NodeRef::<leptos::html::Div>::new();
    follow_reading(s, COPY, key.clone(), view_ref);
    let items = play_items(&passages);
    let failed = move || texts.state.get() == "error";
    view! {
        <div class="study-plan__passages" data-role="folder-passages" data-state=move || texts.state.get() node_ref=view_ref>
            <p class="study-plan__week-topic" data-role="folder-count">{places_count(rows.len())}</p>
            <ListenButton s=s copy=COPY key=key.clone() items=items.clone() />
            {move || {
                failed()
                    .then(|| {
                        view! {
                            <div class="study-error" role="alert">
                                <p>"Text sa nepodarilo načítať."</p>
                                <button type="button" class="study-button" data-role="folder-text-retry" on:click=move |_| texts.retry(s)>
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                    })
            }}
            <PassageList s=s copy=COPY key=key passages=passages items=items texts=texts home=None />
        </div>
    }
    .into_any()
}
