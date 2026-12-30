//! The bookmark writes of the page (#951, #1110), owned by the page, so what
//! still waits when the sheet closes is sent.
//!
//! The reader's own texts are on their way as every other text of the pages
//! (`state/saves.rs`): one that did not go out stays and is tried again, and
//! every list read lays the unsent ones over the answer. The other writes go
//! ONE at a time; one of a place goes after the text typed there before it.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;

use leptos::ev;
use leptos::prelude::*;
use presenter_api::study::bookmarks::{
    AddBookmark, Bookmark, BookmarkPlace, Bookmarks, DeleteBookmarks, Extend, ExtendBookmark,
    InFolder, ListBookmarks, NewBookmark, OwnText, RewriteBookmark, Side,
};

use super::bookmarks::{keep_folder, load, scroll_to_top, update_row};
use super::{end_undo_toast, Study, Undo};
use crate::api::call::{call_within, send};
use crate::api::ApiError;
use crate::state::read::Read;
use crate::state::saves::page::look_after;
use crate::state::saves::run::{self, go, Kept, Looked, SavesOf, LOOK_WITHIN_MS};
use crate::state::saves::{End, Saves, Step};
use crate::state::study_bookmarks::{added_notice, label};

/// A saved place, in the list it was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PlaceAt {
    folder: Option<i64>,
    id: i64,
}

impl fmt::Display for PlaceAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.id)
    }
}

/// The reader's own texts on their way (`None` = the Bible's again).
pub(super) type UnsentTexts = Saves<PlaceAt, Option<String>>;

/// No line to the server is held open for the bookmarks, so nothing says that
/// it is back: a text that did not go out is tried again as long as it takes.
pub(super) const TRY_EVERY_MS: u32 = 15_000;

const OVERTAKEN: &str =
    "Miesto medzitým zmenilo iné zariadenie. Tvoja úprava ostala tu; uloží sa, \
     keď v nej niečo zmeníš.";
/// The page looked and the place is not there (a refused save has the server's
/// own words).
const DELETED: &str = "Miesto medzitým zmazalo iné zariadenie, úprava sa neuložila.";

#[derive(Default)]
pub(super) struct BookmarkWrites {
    /// A write on its way.
    sending: bool,
    waiting: VecDeque<Write>,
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
        at: PlaceAt,
        busy: RwSignal<bool>,
    },
    Extend {
        at: PlaceAt,
        side: Side,
        busy: RwSignal<bool>,
    },
}

impl Write {
    /// The place whose text goes first: a delete's Späť holds the newest one,
    /// and "+ verš N" adds to the text the server has.
    fn after_the_text_of(&self) -> Option<PlaceAt> {
        match self {
            Self::Create { .. } => None,
            Self::Delete { at, .. } | Self::Extend { at, .. } => Some(*at),
        }
    }
}

#[derive(Clone, Copy)]
struct Texts(Study);

impl Kept for Texts {
    type Key = PlaceAt;
    type Text = Option<String>;
    type Answer = ();

    const WHAT: &'static str = "bookmark";
    const MAY_GO_BESIDE: bool = true;

    fn saves(self) -> SavesOf<Self> {
        self.0.bookmark_texts
    }

    fn send(
        self,
        PlaceAt { folder, id }: PlaceAt,
        text: Option<String>,
    ) -> impl Future<Output = Result<(), ApiError>> + 'static {
        send(RewriteBookmark, (), OwnText { id, folder, text })
    }

    fn look(
        self,
        PlaceAt { folder, id }: PlaceAt,
    ) -> Option<impl Future<Output = Looked<Option<String>>> + 'static> {
        Some(async move {
            let ask = InFolder { folder };
            let rows = call_within(ListBookmarks, (), ask, LOOK_WITHIN_MS).await?;
            let row = rows.into_iter().find(|row| row.id == id);
            Ok(row.map(|row| row.edited))
        })
    }

    fn changed(self, at: PlaceAt, step: &Step<Option<String>>, error: Option<&ApiError>) {
        let Self(s) = self;
        if step.waits_after_failure {
            tell_once(s);
        }
        if step.is_overtaken {
            s.tell(OVERTAKEN.to_string());
        }
        match step.end {
            None => return,
            Some(End::Stored(_)) => {
                let _ = s
                    .bookmark_writes
                    .try_update_value(|writes| writes.told = false);
                edited(s);
            }
            // Deleted on another device, or a text the server does not take:
            // the list as stored.
            Some(_) => {
                s.tell(error.map_or_else(
                    || DELETED.to_string(),
                    |err| err.told("Záložka sa neuložila"),
                ));
                edited(s);
                load(s, at.folder);
            }
        }
        pump(s);
    }
}

fn tell_once(s: Study) {
    let told = s
        .bookmark_writes
        .try_update_value(|writes| std::mem::replace(&mut writes.told, true));
    if told == Some(false) {
        s.tell("Úprava sa zatiaľ neuložila, skúšam znova".to_string());
    }
}

/// The page-wide moments a write must not wait for.
pub(super) fn install(s: Study) {
    look_after(Texts(s), || ());
    let _ = window_event_listener(ev::beforeunload, move |event| {
        if s.bookmark_writes
            .with_value(|writes| !writes.waiting.is_empty())
        {
            event.prevent_default();
        }
    });
}

/// The texts typed and not stored yet, laid over what the server answered.
pub(super) fn with_unsent(s: Study, folder: Option<i64>, rows: &mut [Bookmark]) {
    s.bookmark_texts.with_value(|texts| {
        for row in rows {
            if let Some(text) = texts.newest(PlaceAt { folder, id: row.id }) {
                row.edited.clone_from(text);
            }
        }
    });
}

/// The reader's text of a place changed: on screen at once, stored soon.
pub(super) fn write_text(s: Study, folder: Option<i64>, id: i64, text: Option<String>) {
    keep_folder(folder);
    let saved = s.bookmarks.with_untracked(|list| match list {
        Read::Here(rows) => {
            let row = rows.iter().find(|row| row.id == id)?;
            Some(row.edited.clone())
        }
        _ => None,
    });
    update_row(s, id, |row| row.edited.clone_from(&text));
    run::typed(Texts(s), PlaceAt { folder, id }, text, saved);
}

/// The field of a place was left: what was typed goes now.
pub(super) fn field_left(s: Study, folder: Option<i64>, id: i64) {
    run::left(Texts(s), PlaceAt { folder, id });
}

/// The list is left: the texts that wait go now.
pub(super) fn list_left(s: Study) {
    run::again(Texts(s), "the list was left");
}

fn queue(s: Study, write: Write) {
    let first = write.after_the_text_of();
    s.bookmark_writes
        .update_value(|writes| writes.waiting.push_back(write));
    if let Some(at) = first {
        go(Texts(s), at);
    }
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
    let at = PlaceAt { folder, id };
    queue(s, Write::Delete { at, busy });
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
    let at = PlaceAt { folder, id };
    queue(s, Write::Extend { at, side, busy });
}

/// Send the first waiting write whose place has no unsent text, if none is on
/// its way.
fn pump(s: Study) {
    let next = s.bookmark_writes.try_update_value(|writes| {
        if writes.sending {
            return None;
        }
        let is_ready = |write: &Write| {
            let is_unsent = |at| s.bookmark_texts.with_value(|texts| texts.is_busy(at));
            !write.after_the_text_of().is_some_and(is_unsent)
        };
        let next = writes.waiting.iter().position(is_ready)?;
        writes.sending = true;
        writes.waiting.remove(next)
    });
    let Some(write) = next.flatten() else {
        return;
    };
    leptos::task::spawn_local(async move {
        write_out(s, write).await;
        s.bookmark_writes
            .update_value(|writes| writes.sending = false);
        pump(s);
    });
}

/// A bookmark write landed (or was refused): a folder view on screen reads
/// its folder again (#1070), and a list read before it is read again.
fn edited(s: Study) {
    s.bookmark_edits
        .try_update(|edits| *edits = edits.wrapping_add(1));
}

async fn write_out(s: Study, write: Write) {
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
                    s.failed("Záložka sa nepridala", &err);
                    load(s, folder);
                }
            }
            busy.try_set(false);
        }
        Write::Delete { at, busy } => {
            let PlaceAt { folder, id } = at;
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
                    // The rows under it move up: the second tap of a double one
                    // would take the next bookmark too.
                    s.talk.shield.raise();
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
                    s.failed("Záložku sa nepodarilo zmazať", &err);
                    load(s, folder);
                    // Only here: on a row on its way out a write wakes readers
                    // that run after their signals are gone (a WASM panic).
                    busy.try_set(false);
                }
            }
        }
        Write::Extend { at, side, busy } => {
            let PlaceAt { folder, id } = at;
            let answer = send(ExtendBookmark, (), Extend { id, side, folder }).await;
            edited(s);
            match answer {
                Ok(grown) => update_row(s, id, |row| *row = grown),
                Err(err) => {
                    s.failed("Verš sa nepridal", &err);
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
                s.failed("Záložku sa nepodarilo vrátiť", &err);
                return;
            }
            Err(err) => s.tell_undo(
                err.told("Záložku sa nepodarilo vrátiť"),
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
