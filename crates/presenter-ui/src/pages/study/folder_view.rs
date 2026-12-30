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
use presenter_api::study::bookmarks::{Bookmark, InFolder, ListBookmarks};

use super::audio::stop_if_stale;
use super::bookmark_folders::{folder_by_id, load_folders};
use super::passages::{follow_reading, ListCopy, ListenButton, PassageList, Texts};
use super::{nav, study_error, Study};
use crate::api::call::call;
use crate::api::ApiError;
use crate::components::icon::{self, icon};
use crate::state::reading_plan::play_items;
use crate::state::study::{StudySheet, StudyView};
use crate::state::study_bookmarks::{
    folder_key_family, folder_passages, folder_reading_key, folder_title, places_count,
};

/// The folder view's roles (`folder-…`) and words.
const COPY: ListCopy = ListCopy {
    prefix: "folder",
    listen: "Počúvať priečinok",
    nothing: "Priečinok sa nedá čítať nahlas",
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Load {
    Loading,
    Ready(Vec<Bookmark>),
    Failed(String),
}

/// The folder's reads: only the newest one asked may land.
#[derive(Clone, Copy)]
struct Reads {
    folder: Option<i64>,
    list: RwSignal<Load>,
    asked: StoredValue<u64>,
}

impl Reads {
    /// Reads the folder's bookmarks (the server's order = the sheet's).
    fn load(self) {
        let Some(read) = self.asked.try_update_value(|asked| {
            *asked += 1;
            *asked
        }) else {
            return;
        };
        leptos::task::spawn_local(async move {
            let answer = call(
                ListBookmarks,
                (),
                InFolder {
                    folder: self.folder,
                },
            )
            .await;
            // The view may be gone (Biblia, Back) or a newer read asked.
            if self.asked.try_get_value() != Some(read) {
                return;
            }
            let next = match answer {
                Ok(rows) => Load::Ready(rows),
                Err(ApiError::Refused(404, _) | ApiError::Status(404, _)) => {
                    Load::Failed("Taký priečinok už nemáš.".to_string())
                }
                Err(err) => Load::Failed(study_error(&err)),
            };
            let _ = self.list.try_set(next);
        });
    }
}

/// "‹ Záložky": the sheet on this folder, over the view (Back closes it).
fn open_sheet(s: Study, folder: Option<i64>) {
    let route = s.route.get_untracked();
    nav::open_sheet(s, route.with_sheet(Some(StudySheet::Bookmarks(folder))));
}

/// The folder is read again when the Záložky sheet over the view closes and
/// when a bookmark write lands while it is shown (a Späť on the page's toast,
/// a write still queued when the sheet closed) — never once the view is left.
fn reload_on_edits(s: Study, reads: Reads) {
    let folder = reads.folder;
    let shown = Memo::new(move |_| {
        s.route.with(|route| {
            route.view == StudyView::Folder { folder }
                && !matches!(route.sheet, Some(StudySheet::Bookmarks(_)))
        })
    });
    Effect::new(move |before: Option<(bool, u64)>| {
        let now = (shown.get(), s.bookmark_edits.get());
        if let Some(before) = before {
            if now.0 && now != before {
                reads.load();
            }
        }
        now
    });
}

#[component]
pub(super) fn FolderView(s: Study, folder: Option<i64>) -> impl IntoView {
    let list = RwSignal::new(Load::Loading);
    let reads = Reads {
        folder,
        list,
        asked: StoredValue::new(0),
    };
    reads.load();
    let load_names = move || {
        if folder.is_some() && s.bookmark_folders.with_untracked(Option::is_none) {
            load_folders(s);
        }
    };
    load_names();
    reload_on_edits(s, reads);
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
                        class="ws-button ws-quiet"
                        data-role="folder-bookmarks"
                        on:click=move |_| open_sheet(s, folder)
                    >
                        {icon(icon::BACK)}
                        <span>"Záložky"</span>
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
                                        class="ws-button"
                                        data-role="folder-retry"
                                        on:click=move |_| {
                                            list.set(Load::Loading);
                                            reads.load();
                                            load_names();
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
    let key = folder_reading_key(folder, &rows);
    // A reading of this folder as it was before the sheet changed it stops.
    // Deferred: no signal is written while this view is being built.
    let (family, current) = (folder_key_family(folder), key.clone());
    leptos::task::spawn_local(async move { stop_if_stale(s, &family, &current) });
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
    let view_ref = NodeRef::<leptos::html::Div>::new();
    follow_reading(s, COPY, key.clone(), view_ref);
    let items = play_items(&passages);
    let failed = move || texts.state.get() == "error";
    view! {
        <div data-role="folder-passages" data-state=move || texts.state.get() node_ref=view_ref>
            <p class="study-plan__topic" data-role="folder-count">{places_count(rows.len())}</p>
            <ListenButton s=s copy=COPY key=key.clone() items=items.clone() />
            {move || {
                failed()
                    .then(|| {
                        view! {
                            <div class="study-error" role="alert">
                                <p>"Text sa nepodarilo načítať."</p>
                                <button type="button" class="ws-button" data-role="folder-text-retry" on:click=move |_| texts.retry(s)>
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
