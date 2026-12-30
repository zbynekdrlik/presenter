//! Bookmark folders (#952, owner 2026-11-20: "viacej zalozkovych zloziek, ktore
//! si mozem samostatne vyberat"; folders, not tags). The folder's name in the
//! Záložky sheet's head opens the folder list (#1110: a row of chips took more
//! room with every folder): the default one, "Kde som skončil" (the list #951
//! always had), the reader's own folders, each with its count, then "Nový
//! priečinok" and, for an own folder on screen, "Premenovať" and "Zmazať",
//! which asks first and takes the folder's bookmarks with it. A row shows that
//! folder (`s=zalozky<id>`, a `nav::replace`, so Back still closes the sheet in
//! one step).
//!
//! The folders are `Study::bookmark_folders`, read again whenever the sheet
//! opens; the server keeps them per reader, like the bookmarks. The
//! list on screen stays while a new read is on its way (no jumping rows on a
//! switch); only the NEWEST read may land (`Study::folder_reads`), and a sheet
//! judges its URL folder only on an answer asked after it opened ([`fresh`]).

use leptos::prelude::*;
use presenter_api::study::bookmarks::{
    AddFolder, DeleteFolder, Folder, FolderId, FolderName, ListFolders, RenameFolder,
    DEFAULT_FOLDER_NAME, FOLDER_NAME_MAX,
};
use wasm_bindgen::JsCast;

use super::bookmarks::ListUi;
use super::{nav, Study};
use crate::api::call::call;
use crate::components::icon::{self, icon};
use crate::state::read::Read;
use crate::state::study::StudySheet;
use crate::state::study_bookmarks::folder_delete_question;
use crate::utils::tap::is_from_keyboard;

/// The folder reads: how many were asked, and the newest one that answered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct FolderReads {
    asked: u64,
    answered: u64,
}

/// Read the reader's folders again; answers this read's number. An answer
/// older than the newest one asked is dropped.
pub(super) fn load_folders(s: Study) -> u64 {
    let read = s
        .folder_reads
        .try_update(|reads| {
            reads.asked += 1;
            reads.asked
        })
        .unwrap_or(0);
    leptos::task::spawn_local(async move {
        let answer = call(ListFolders, (), ()).await;
        let newest = s.folder_reads.try_with_untracked(|reads| reads.asked) == Some(read);
        if !newest {
            return;
        }
        match answer {
            Ok(list) => {
                s.bookmark_folders.try_set(Some(list));
            }
            Err(err) => s.talk.failed("Priečinky sa nepodarilo načítať", &err),
        }
        s.folder_reads.try_update(|reads| reads.answered = read);
    });
    read
}

/// The folder list on screen answers read `read` or a later one.
pub(super) fn fresh(s: Study, read: u64) -> bool {
    s.folder_reads.with(|reads| reads.answered >= read) && s.bookmark_folders.with(Option::is_some)
}

/// The ids of the reader's folders on screen.
pub(super) fn folder_ids(s: Study) -> Vec<i64> {
    s.bookmark_folders.with_untracked(|folders| {
        folders
            .iter()
            .flat_map(|list| &list.folders)
            .map(|folder| folder.id)
            .collect()
    })
}

/// Show one folder in the sheet, in place (no history step).
pub(super) fn show(s: Study, folder: Option<i64>) {
    let route = s.route.get_untracked();
    let wanted = Some(StudySheet::Bookmarks(folder));
    if route.sheet != wanted {
        nav::replace(s, route.with_sheet(wanted));
    }
}

pub(super) fn folder_by_id(s: Study, id: i64) -> Option<Folder> {
    s.bookmark_folders.with(|folders| {
        folders
            .as_ref()?
            .folders
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
    })
}

/// The name over the list; an own folder's is empty until the folders are read.
pub(super) fn folder_name(s: Study, folder: Option<i64>) -> String {
    match folder {
        None => DEFAULT_FOLDER_NAME.to_string(),
        Some(id) => folder_by_id(s, id)
            .map(|found| found.name)
            .unwrap_or_default(),
    }
}

const NOT_MADE: &str = "Priečinok sa nepodarilo vytvoriť";
const NOT_RENAMED: &str = "Priečinok sa nepodarilo premenovať";

/// "Nový priečinok": a name, then the new folder is shown (empty). `refused`:
/// why the server did not take `now`, as with a name in use.
fn create(s: Study, now: &str, refused: &str) {
    let title = "Nový priečinok";
    let made = move |name: String| {
        leptos::task::spawn_local(async move {
            match call(AddFolder, (), FolderName { name: name.clone() }).await {
                Ok(made) => {
                    s.talk
                        .good(format!("Priečinok „{}“ je vytvorený", made.name));
                    show(s, Some(made.id));
                }
                Err(err) if can_ask_again(s) => create(s, &name, &err.told(NOT_MADE)),
                Err(err) => s.talk.failed(NOT_MADE, &err),
            }
        });
    };
    s.talk
        .ask_name_again(FOLDER_NAME_MAX, title, now, refused, made);
}

fn rename(s: Study, folder: Folder, now: &str, refused: &str) {
    let title = "Premenovať priečinok";
    let renamed = move |name: String| {
        if name == folder.name {
            return;
        }
        let folder = folder.clone();
        leptos::task::spawn_local(async move {
            match call(RenameFolder, folder.id, FolderName { name: name.clone() }).await {
                Ok(renamed) => {
                    s.talk.good(format!("Priečinok sa volá „{}“", renamed.name));
                    load_folders(s);
                }
                Err(err) if can_ask_again(s) => rename(s, folder, &name, &err.told(NOT_RENAMED)),
                Err(err) => s.talk.failed(NOT_RENAMED, &err),
            }
        });
    };
    s.talk
        .ask_name_again(FOLDER_NAME_MAX, title, now, refused, renamed);
}

/// The reader is still at the bookmarks, and nothing else was asked meanwhile.
fn can_ask_again(s: Study) -> bool {
    let sheet = s.route.try_with_untracked(|route| route.sheet);
    matches!(sheet, Some(Some(StudySheet::Bookmarks(_)))) && !s.talk.is_asking()
}

/// Closes the list of folders before something is asked. The question gives the
/// keyboard back to what had it, and the pressed row will be gone by then.
fn leave_the_list(ui: ListUi, ev: &web_sys::MouseEvent) {
    ui.menu.set(false);
    if !is_from_keyboard(ev) {
        return;
    }
    let key = crate::utils::window::document()
        .query_selector("[data-role=\"bookmarks-folder\"]")
        .ok()
        .flatten()
        .and_then(|key| key.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(key) = key {
        let _ = key.focus();
    }
}

/// The bookmarks the folder holds now: the list on screen when it answered
/// (it is this folder's), else the count the folder list read.
fn held_count(s: Study, read: usize) -> usize {
    s.bookmarks.with(|list| match list {
        Read::Here(rows) => rows.len(),
        _ => read,
    })
}

/// "Zmazať priečinok": asks (naming how many bookmarks go with it), then the
/// default folder shows.
fn delete(s: Study, folder: Folder) {
    let question = folder_delete_question(&folder.name, untrack(|| held_count(s, folder.count)));
    let id = folder.id;
    s.talk.ask(question, "Zmazať", move || {
        leptos::task::spawn_local(async move {
            match call(DeleteFolder, (), FolderId { id }).await {
                Ok(gone) => {
                    s.talk.good(format!("Priečinok „{}“ je zmazaný", gone.name));
                    show(s, None);
                }
                Err(err) => {
                    s.talk.failed("Priečinok sa nepodarilo zmazať", &err);
                    load_folders(s);
                }
            }
        });
    });
}

/// The folder list under the head. A press beside it closes it.
#[component]
pub(super) fn FolderMenu(ui: ListUi) -> impl IntoView {
    let s = ui.s;
    let shown = ui.folder;
    let choice = move |id: Option<i64>, name: String| {
        let count = move || {
            let read = s.bookmark_folders.with(|list| {
                let list = list.as_ref()?;
                match id {
                    None => Some(list.default_count),
                    Some(id) => Some(list.folders.iter().find(|held| held.id == id)?.count),
                }
            })?;
            // The folder on screen is counted there: a write may be newer.
            Some(if shown == id {
                held_count(s, read)
            } else {
                read
            })
        };
        view! {
            <button
                type="button"
                class="ws-row study-folders__row"
                data-role="bookmark-folder"
                data-folder=id.map(|id| id.to_string()).unwrap_or_default()
                aria-pressed=(shown == id).to_string()
                on:click=move |_| {
                    // Another folder is another sheet, its list closed: a write
                    // to this one's signals would wake readers already gone.
                    if shown == id {
                        ui.menu.set(false);
                    } else {
                        show(s, id);
                    }
                }
            >
                <span>{name}</span>
                <i>{count}</i>
            </button>
        }
    };
    let current = Memo::new(move |_| shown.and_then(|id| folder_by_id(s, id)));
    let own = move || {
        current.get().map(|folder| {
            let (renamed, deleted) = (folder.clone(), folder.clone());
            view! {
                <button
                    type="button"
                    class="ws-row study-folders__row"
                    data-role="bookmark-folder-rename"
                    on:click=move |ev| {
                        leave_the_list(ui, &ev);
                        rename(s, renamed.clone(), &renamed.name, "");
                    }
                >
                    {icon(icon::PENCIL)}
                    <span>{format!("Premenovať „{}“", folder.name)}</span>
                </button>
                <button
                    type="button"
                    class="ws-row study-folders__row study-link--delete"
                    data-role="bookmark-folder-delete"
                    on:click=move |ev| {
                        leave_the_list(ui, &ev);
                        delete(s, deleted.clone());
                    }
                >
                    {icon(icon::BIN)}
                    <span>{format!("Zmazať „{}“", folder.name)}</span>
                </button>
            }
        })
    };
    view! {
        <div class="study-folders" data-role="bookmark-folders">
            <div
                class="study-folders__beside"
                data-role="bookmark-folders-close"
                on:click=move |_| ui.menu.set(false)
            ></div>
            <div class="study-folders__list">
                {choice(None, DEFAULT_FOLDER_NAME.to_string())}
                <For
                    each=move || {
                        s.bookmark_folders
                            .with(|list| {
                                list.as_ref().map(|list| list.folders.clone()).unwrap_or_default()
                            })
                    }
                    key=|folder| (folder.id, folder.name.clone())
                    children=move |folder| choice(Some(folder.id), folder.name)
                />
                <div class="study-folders__manage">
                    <button
                        type="button"
                        class="ws-row study-folders__row"
                        data-role="bookmark-folder-new"
                        on:click=move |ev| {
                            leave_the_list(ui, &ev);
                            create(s, "", "");
                        }
                    >
                        {icon(icon::PLUS)}
                        <span>"Nový priečinok"</span>
                    </button>
                    {own}
                </div>
            </div>
        </div>
    }
}
