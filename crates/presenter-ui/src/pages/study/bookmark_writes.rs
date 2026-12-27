//! The bookmark writes of the page (#951, #1110): ONE at a time, owned by the
//! page, so a write still waiting when the sheet closes is sent. A typed text
//! waits [`SAVE_AFTER_MS`] after the last key; everything else goes at once,
//! after the texts typed before it. A text that failed to go out stays here
//! and is tried again; every list read lays the unsent texts over the answer.

use presenter_api::study::bookmarks::{
    AddBookmark, Bookmark, BookmarkPlace, Bookmarks, DeleteBookmarks, Extend, ExtendBookmark,
    NewBookmark, OwnText, RewriteBookmark, Side,
};
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;

use gloo_timers::callback::Timeout;
use leptos::prelude::*;

use super::bookmarks::{keep_folder, load, scroll_to_top, update_row};
use super::{end_undo_toast, sermon_error, Study, Undo};
use crate::api::call::send;
use crate::api::ApiError;
use crate::state::study_bookmarks::{added_notice, label};

/// After the last key, as a sermon's edits.
const SAVE_AFTER_MS: u32 = 800;
/// A text that could not be sent is tried again after this.
const RETRY_AFTER_MS: u32 = 5_000;

/// The reader's own text of a bookmark (`None` = the Bible's again).
#[derive(Debug, Clone, PartialEq, Eq)]
struct TextWrite {
    folder: Option<i64>,
    text: Option<String>,
}

#[derive(Default)]
pub(super) struct BookmarkWrites {
    /// A write on its way.
    sending: bool,
    /// The newest unsent text per bookmark.
    texts: BTreeMap<i64, TextWrite>,
    /// The text on its way.
    sent: Option<(i64, TextWrite)>,
    waiting: VecDeque<Write>,
    timer: Option<Timeout>,
    /// The preacher was told that texts are not stored.
    told: bool,
}

/// The busy flags belong to the sheet that asked: it may be gone when the
/// answer comes, so they are written with `try_set`.
enum Write {
    Create {
        folder: Option<i64>,
        name: String,
        place: BookmarkPlace,
        folder_name: Option<String>,
        busy: RwSignal<bool>,
    },
    Delete {
        folder: Option<i64>,
        id: i64,
        busy: RwSignal<bool>,
    },
    Extend {
        folder: Option<i64>,
        id: i64,
        side: Side,
        busy: RwSignal<bool>,
    },
}

enum Next {
    Text(i64, TextWrite),
    Other(Write),
}

/// The page-wide moments an unsent text must not wait for, as the sermon's.
pub(super) fn install(s: Study) {
    let _ = window_event_listener(leptos::ev::online, move |_| flush(s));
    let _ = window_event_listener(leptos::ev::pagehide, move |_| leave(s));
    let _ = window_event_listener_untyped("visibilitychange", move |_| {
        if crate::utils::window::document().hidden() {
            leave(s);
        }
    });
    let _ = window_event_listener(leptos::ev::beforeunload, move |event| {
        let unsaved = s.bookmark_writes.with_value(|writes| {
            !writes.texts.is_empty() || writes.sent.is_some() || !writes.waiting.is_empty()
        });
        if unsaved {
            event.prevent_default();
        }
    });
}

/// The texts typed and not stored yet, laid over what the server answered.
pub(super) fn with_unsent(s: Study, rows: &mut [Bookmark]) {
    s.bookmark_writes.with_value(|writes| {
        for row in rows {
            let sent = writes
                .sent
                .as_ref()
                .filter(|(id, _)| *id == row.id)
                .map(|(_, write)| write);
            if let Some(write) = writes.texts.get(&row.id).or(sent) {
                row.edited.clone_from(&write.text);
            }
        }
    });
}

/// The reader's text of a place changed: on screen at once, stored soon.
pub(super) fn write_text(s: Study, folder: Option<i64>, id: i64, text: Option<String>) {
    keep_folder(folder);
    update_row(s, id, |row| row.edited.clone_from(&text));
    s.bookmark_writes.update_value(|writes| {
        writes.texts.insert(id, TextWrite { folder, text });
    });
    save_in(s, SAVE_AFTER_MS);
}

fn save_in(s: Study, wait_ms: u32) {
    s.bookmark_writes.update_value(|writes| {
        writes.timer = Some(Timeout::new(wait_ms, move || flush(s)));
    });
}

/// Out now, whatever the timer planned.
pub(super) fn flush(s: Study) {
    s.bookmark_writes.update_value(|writes| writes.timer = None);
    pump(s);
}

/// The page may be gone in a moment: every unsent text goes out now, also past
/// a write still on its way. They stay in the queue, for a page that lives on
/// stores them again and learns the answer.
fn leave(s: Study) {
    flush(s);
    s.bookmark_writes.with_value(|writes| {
        for (id, write) in &writes.texts {
            drop(send_text(*id, write));
        }
    });
}

/// On its way before this returns.
fn send_text(id: i64, write: &TextWrite) -> impl Future<Output = Result<(), ApiError>> {
    let TextWrite { folder, text } = write.clone();
    send(RewriteBookmark, (), OwnText { id, folder, text })
}

fn queue(s: Study, write: Write) {
    s.bookmark_writes
        .update_value(|writes| writes.waiting.push_back(write));
    pump(s);
}

/// The add button's place, on top of its folder.
pub(super) fn create(
    s: Study,
    folder: Option<i64>,
    (place, name): (BookmarkPlace, String),
    folder_name: Option<String>,
    busy: RwSignal<bool>,
) {
    keep_folder(folder);
    busy.set(true);
    queue(
        s,
        Write::Create {
            folder,
            name,
            place,
            folder_name,
            busy,
        },
    );
}

/// The bin of a row.
pub(super) fn delete(s: Study, folder: Option<i64>, id: i64, busy: RwSignal<bool>) {
    keep_folder(folder);
    busy.set(true);
    queue(s, Write::Delete { folder, id, busy });
}

/// "+ verš N", after the texts typed before it: the server adds the verse to
/// the text it holds. A Späť of "Pôvodný" would bring back a text without it.
pub(super) fn extend(s: Study, folder: Option<i64>, id: i64, side: Side, busy: RwSignal<bool>) {
    let stale = s.undo.with_untracked(
        |undo| matches!(undo, Some(Undo::BookmarkText { id: held, .. }) if *held == id),
    );
    if stale {
        end_undo_toast(s);
    }
    keep_folder(folder);
    busy.set(true);
    queue(
        s,
        Write::Extend {
            folder,
            id,
            side,
            busy,
        },
    );
}

/// Send the next waiting write, if none is on its way: the texts first, so a
/// delete's Späť holds the newest one.
fn pump(s: Study) {
    let next = s.bookmark_writes.try_update_value(|writes| {
        if writes.sending {
            return None;
        }
        let next = match writes.texts.pop_first() {
            Some((id, write)) => {
                writes.sent = Some((id, write.clone()));
                Some(Next::Text(id, write))
            }
            None => writes.waiting.pop_front().map(Next::Other),
        };
        writes.sending = next.is_some();
        next
    });
    let Some(next) = next.flatten() else {
        return;
    };
    // Sent before the task: a page being closed never polls it.
    let sent = match &next {
        Next::Text(id, write) => Some(send_text(*id, write)),
        Next::Other(_) => None,
    };
    leptos::task::spawn_local(async move {
        let go_on = match (next, sent) {
            (Next::Text(id, write), Some(sent)) => text_sent(s, id, write, sent.await),
            (Next::Text(..), None) => true,
            (Next::Other(write), _) => {
                other_sent(s, write).await;
                true
            }
        };
        s.bookmark_writes
            .update_value(|writes| writes.sending = false);
        if go_on {
            pump(s);
        } else {
            save_in(s, RETRY_AFTER_MS);
        }
    });
}

/// A bookmark write landed (or was refused): a folder view on screen reads
/// its folder again (#1070), and a list read before it is read again.
fn edited(s: Study) {
    s.bookmark_edits
        .try_update(|edits| *edits = edits.wrapping_add(1));
}

/// `false` = the server could not be reached: the text waits for the next try.
fn text_sent(s: Study, id: i64, write: TextWrite, answer: Result<(), ApiError>) -> bool {
    s.bookmark_writes.update_value(|writes| writes.sent = None);
    match answer {
        Ok(()) => {
            s.bookmark_writes.update_value(|writes| writes.told = false);
            edited(s);
            true
        }
        // Refused for good (deleted on another device): the list as stored.
        Err(err @ (ApiError::Refused(400..=499, _) | ApiError::Status(400..=499, _))) => {
            s.tell(sermon_error(&err));
            edited(s);
            load(s, write.folder);
            true
        }
        Err(_) => {
            let folder = write.folder;
            let told = s.bookmark_writes.try_update_value(|writes| {
                writes.texts.entry(id).or_insert(write);
                std::mem::replace(&mut writes.told, true)
            });
            leptos::logging::warn!("bookmark {id} in {folder:?}: text not stored, trying again");
            if told == Some(false) {
                s.tell("Úprava sa zatiaľ neuložila, skúšam znova".to_string());
            }
            false
        }
    }
}

async fn other_sent(s: Study, write: Write) {
    match write {
        Write::Create {
            folder,
            name,
            place,
            folder_name,
            busy,
        } => {
            let answer = send(
                AddBookmark,
                (),
                NewBookmark {
                    name,
                    place,
                    index: None,
                    folder,
                },
            )
            .await;
            edited(s);
            match answer {
                Ok(made) => {
                    s.tell(added_notice(&made.name, folder_name.as_deref()));
                    load(s, folder);
                    scroll_to_top();
                }
                // A lost answer: the place may be stored all the same.
                Err(err) => {
                    s.tell(sermon_error(&err));
                    load(s, folder);
                }
            }
            busy.try_set(false);
        }
        Write::Delete { folder, id, busy } => {
            let answer = send(
                DeleteBookmarks,
                (),
                Bookmarks {
                    ids: vec![id],
                    folder,
                },
            )
            .await;
            edited(s);
            match answer {
                Ok(gone) => {
                    super::bookmarks::remove_row(s, id);
                    if let Some(gone) = gone.into_iter().next() {
                        s.tell_undo(
                            format!("Zmazané: {}", label(&gone.bookmark)),
                            Undo::Bookmark {
                                folder,
                                bookmark: Box::new(gone.bookmark),
                                index: gone.index,
                            },
                        );
                    }
                }
                Err(err) => {
                    s.tell(sermon_error(&err));
                    load(s, folder);
                    // Only here: on a row on its way out a write wakes readers
                    // that run after their signals are gone (a WASM panic).
                    busy.try_set(false);
                }
            }
        }
        Write::Extend {
            folder,
            id,
            side,
            busy,
        } => {
            let answer = send(ExtendBookmark, (), Extend { id, side, folder }).await;
            edited(s);
            match answer {
                Ok(grown) => update_row(s, id, |row| *row = grown),
                Err(err) => {
                    s.tell(sermon_error(&err));
                    // A lost answer: the verse may be stored all the same.
                    load(s, folder);
                }
            }
            busy.try_set(false);
        }
    }
}

/// Späť on "Zmazané …": the place comes back where it stood, with its text.
pub(super) fn undo_delete(s: Study, folder: Option<i64>, bookmark: Bookmark, index: usize) {
    leptos::task::spawn_local(async move {
        let place = BookmarkPlace {
            translation: bookmark.translation.clone(),
            book_code: bookmark.book_code.clone(),
            chapter: bookmark.chapter,
            verse: bookmark.verse,
            verse_end: Some(bookmark.verse_end),
            edited: bookmark.edited.clone(),
        };
        let back = send(
            AddBookmark,
            (),
            NewBookmark {
                name: bookmark.name.clone(),
                place,
                index: Some(index),
                folder,
            },
        )
        .await;
        edited(s);
        match back {
            Ok(_) => s.tell("Záložka je späť".to_string()),
            // The folder itself is gone (deleted meanwhile): another Späť would
            // fail the same way.
            Err(err @ (ApiError::Refused(404, _) | ApiError::Status(404, _))) => {
                s.tell(sermon_error(&err));
                return;
            }
            Err(err) => s.tell_undo(
                sermon_error(&err),
                Undo::Bookmark {
                    folder,
                    bookmark: Box::new(bookmark),
                    index,
                },
            ),
        }
        load(s, folder);
    });
}
