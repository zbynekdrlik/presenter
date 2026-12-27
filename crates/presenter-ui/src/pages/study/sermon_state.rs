//! One open sermon (#1150): its text as this page holds it, and every write of
//! it. All writes share the sermon's revision, so they run one at a time: the
//! text goes out 800 ms after the last key, a change only the server can make
//! waits for it. Another device's change is merged into the text, and a text
//! that could not be stored stays and goes out on the next key, on the button
//! or, unless the server refused it, when the server answers again: nothing
//! written is ever thrown away.
//!
//! The page owns each editor (`editor_for`), so a save on its way finishes
//! after the preacher left the sermon.

use gloo_timers::callback::Timeout;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::bible::sermons::{ReadSermon, Sermon, SermonText, WriteSermon};
use presenter_core::BiblePresentationId;

use super::{end_undo_toast, sermon_error, Study, Undo};
use crate::api::call::{call, call_within, send};
use crate::api::ApiError;
use crate::state::sermon_edit::{SaveState, SermonDraft, TextChange};
use crate::state::study::StudyRoute;

/// The bookmarks' pause: a shorter one would write after every word.
const SAVE_AFTER_MS: u32 = 800;
const WAIT_STEP_MS: u32 = 50;
/// An answer that never comes must not hold the preacher's words back; the
/// server itself may ask the NLT for up to 10 s.
pub(super) const ANSWER_WITHIN_MS: u32 = 20_000;

pub(super) const SAVE_FIRST: &str = "Najprv sa musí uložiť úprava";
pub(super) const CHANGED: &str = "Kázeň sa medzitým zmenila — skús znova";

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Loaded {
    Waiting,
    Ready,
    Missing,
    Failed(String),
}

/// A sermon's state. `Copy` (signals only), passed to every part of the view.
#[derive(Clone, Copy)]
pub(super) struct Editor {
    pub(super) s: Study,
    id: BiblePresentationId,
    pub(super) loaded: RwSignal<Loaded>,
    pub(super) detail: RwSignal<Option<Sermon>>,
    draft: RwSignal<SermonDraft>,
    /// The text on screen.
    pub(super) text: Memo<String>,
    /// "Upraviť" is on: the sermon is one text field.
    pub(super) editing: RwSignal<bool>,
    pub(super) save: RwSignal<SaveState>,
    /// Why the text is not stored.
    pub(super) problem: RwSignal<Option<String>>,
    /// A write is on its way: the next one waits.
    busy: StoredValue<bool>,
    timer: StoredValue<Option<Timeout>, LocalStorage>,
    /// An event came during a write of ours: the sermon reads again after it.
    behind: StoredValue<bool>,
}

/// How a write that only the server can make ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum WriteEnd {
    Landed(TextChange),
    Failed,
}

/// This sermon's editor, created under the page's owner: no view's cleanup
/// cancels its timer or disposes what an answer on its way reads.
pub(super) fn editor_for(s: Study, id: BiblePresentationId) -> Editor {
    if let Some(held) = s.editors.with_value(|editors| editors.get(&id).copied()) {
        return held;
    }
    let e = s.owner.with_value(|owner| {
        owner.with(|| {
            let draft = RwSignal::new(SermonDraft::default());
            Editor {
                s,
                id,
                loaded: RwSignal::new(Loaded::Waiting),
                detail: RwSignal::new(None),
                draft,
                text: Memo::new(move |_| draft.with(|draft| draft.text().to_string())),
                editing: RwSignal::new(false),
                save: RwSignal::new(SaveState::Saved),
                problem: RwSignal::new(None),
                busy: StoredValue::new(false),
                timer: StoredValue::new_local(None),
                behind: StoredValue::new(false),
            }
        })
    });
    s.editors.update_value(|editors| {
        editors.insert(id, e);
    });
    e
}

/// The preacher opened this sermon anew: it opens to read. Not on a mount: a
/// rotation remounts the view.
pub(super) fn open_anew(s: Study, id: BiblePresentationId) {
    editor_for(s, id).editing.set(false);
}

/// This sermon does not exist any more (tracked).
pub(super) fn is_gone(s: Study, id: BiblePresentationId) -> bool {
    editor_for(s, id)
        .loaded
        .with(|loaded| matches!(loaded, Loaded::Missing))
}

/// The editor of the sermon on the route.
pub(super) fn open_editor(s: Study) -> Option<Editor> {
    let id = s.route.with_untracked(StudyRoute::open_sermon)?;
    Some(editor_for(s, id))
}

fn every_editor(s: Study) -> Vec<Editor> {
    s.editors
        .with_value(|editors| editors.values().copied().collect())
}

/// The page-wide moments an unsaved text must not wait for: the network came
/// back, the phone left the app, the tab goes away.
pub(super) fn install(s: Study) {
    let save_all = move || every_editor(s).into_iter().for_each(try_again);
    let _ = window_event_listener(leptos::ev::online, move |_| save_all());
    let _ = window_event_listener(leptos::ev::pagehide, move |_| save_all());
    let _ = window_event_listener_untyped("visibilitychange", move |_| {
        if crate::utils::window::document().hidden() {
            save_all();
        }
    });
    let _ = window_event_listener(leptos::ev::beforeunload, move |event| {
        if every_editor(s).into_iter().any(Editor::is_unsaved) {
            event.prevent_default();
        }
    });
}

impl Editor {
    pub(super) fn id(self) -> BiblePresentationId {
        self.id
    }

    fn is_unsaved(self) -> bool {
        self.draft.with_untracked(SermonDraft::is_unsaved)
    }

    fn is_refused(self) -> bool {
        self.draft
            .with_untracked(|draft| draft.is_unsaved() && draft.is_refused())
    }

    /// The preacher wrote after `sent` went out, and no timer waits for it.
    fn is_written_since(self, sent: &str) -> bool {
        self.timer.with_value(Option::is_none) && self.text.with_untracked(|text| text != sent)
    }

    /// "Ukladá sa…" with no write on its way and no timer to send one.
    fn is_waiting_for_nothing(self) -> bool {
        let is_idle = !self.busy.get_value() && self.timer.with_value(Option::is_none);
        is_idle && self.save.get_untracked() == SaveState::Saving
    }

    fn revision(self) -> i64 {
        self.detail
            .with_untracked(|detail| detail.as_ref().map_or(0, |held| held.revision))
    }

    /// Another device wrote: read again, after a write of ours is back.
    pub(super) fn follow(self) {
        if self.busy.get_value() {
            self.behind.set_value(true);
        } else {
            reload(self);
        }
    }

    /// The server's sermon. An answer older than what is held is ignored: it
    /// would take back a stored text.
    pub(super) fn apply(self, detail: Sermon) {
        if detail.revision < self.revision() {
            return;
        }
        let merged = self
            .draft
            .try_update(|draft| draft.follow(&detail.text))
            .unwrap_or(false);
        self.detail.set(Some(detail));
        if merged {
            self.s
                .tell("Pridali sa zmeny z iného zariadenia".to_string());
        }
    }

    /// The preacher's text; it is stored after the last key.
    pub(super) fn write(self, text: String) {
        if self.text.with_untracked(|held| *held == text) {
            return;
        }
        self.draft.update(|draft| draft.write(text));
        self.save.set(SaveState::Saving);
        let out = move || {
            self.timer.set_value(None);
            flush(self);
        };
        self.timer.set_value(Some(Timeout::new(SAVE_AFTER_MS, out)));
    }

    /// One change of the text with a Späť.
    pub(super) fn change(self, text: String, told: &str) {
        let change = TextChange {
            before: self.text.get_untracked(),
            after: text.clone(),
        };
        self.write(text);
        self.offer_undo(told.to_string(), change);
    }

    pub(super) fn offer_undo(self, told: String, change: TextChange) {
        let undo = Undo::Sermon {
            sermon: self.id,
            change: Box::new(change),
        };
        self.s.tell_undo(told, undo);
    }
}

/// Out now, whatever the timer planned.
pub(super) fn save_now(e: Editor) {
    if e.is_unsaved() {
        flush(e);
    }
}

/// The server answers again: what it did not refuse goes out, and a text it
/// holds by now is stored.
fn try_again(e: Editor) {
    if !e.is_refused() {
        flush(e);
    }
}

/// Store the text, and what was typed meanwhile after it.
fn flush(e: Editor) {
    if e.busy.get_value() {
        return;
    }
    e.timer.set_value(None);
    if !e.is_unsaved() {
        e.save.set(SaveState::Saved);
        e.problem.set(None);
        catch_up(e);
        return;
    }
    e.busy.set_value(true);
    e.save.set(SaveState::Saving);
    leptos::task::spawn_local(async move {
        let sent = e.draft.try_update_untracked(SermonDraft::send);
        let sent = sent.unwrap_or_default();
        let stored = store_text(e, sent.clone()).await;
        e.busy.set_value(false);
        match stored {
            Ok(()) => flush(e),
            // The sermon is gone: `reload` says so.
            Err(err) if err.is_not_found() => reload(e),
            // Another text by now, and its timer found this one on its way; or
            // a read said meanwhile that the server has it.
            Err(_) if e.is_written_since(&sent) || !e.is_unsaved() => flush(e),
            Err(err) => {
                let message = sermon_error(&err);
                e.save.set(SaveState::Error);
                e.problem.set(Some(message.clone()));
                e.s.tell(message);
                catch_up(e);
            }
        }
    });
}

/// What another device wrote during our write.
fn catch_up(e: Editor) {
    if e.behind.get_value() {
        e.behind.set_value(false);
        reload(e);
    }
}

/// The text out. Where another device was first, the two are one text now and
/// it goes out next.
async fn store_text(e: Editor, text: String) -> Result<(), ApiError> {
    let expected_revision = e.revision();
    let written = SermonText {
        expected_revision,
        text: text.clone(),
    };
    let answer = match send(WriteSermon, e.id, written).await {
        Err(err) if err.is_conflict() => {
            let fresh = call_within(ReadSermon, e.id, (), ANSWER_WITHIN_MS).await?;
            // Not newer (a restored backup): asked again it would conflict
            // without end.
            if fresh.revision <= expected_revision {
                return Err(err);
            }
            fresh
        }
        Err(err) if err.is_refused_write() => {
            e.draft.update_untracked(|draft| draft.refuse(text));
            return Err(err);
        }
        answer => answer?,
    };
    e.apply(answer);
    e.draft.update(SermonDraft::answered);
    Ok(())
}

/// The text is stored and nothing is on its way. `false` when it cannot be
/// stored now; what waits for it waits for the preacher.
pub(super) async fn settle_saves(e: Editor) -> bool {
    loop {
        if e.save.get_untracked() == SaveState::Error {
            return false;
        }
        if !e.busy.get_value() && !e.is_unsaved() {
            return true;
        }
        save_now(e);
        TimeoutFuture::new(WAIT_STEP_MS).await;
    }
}

/// A refused write changes nothing, but a control the preacher moved (a
/// translation select) must read what is held again.
fn show_held(e: Editor) {
    e.detail.update(|_| {});
}

/// A change only the server can make, on the text as it stands on screen. It
/// is never repeated by itself: another device's change may have moved what
/// it names.
pub(super) async fn run_write<F, Fut>(e: Editor, op: F) -> WriteEnd
where
    F: FnOnce(BiblePresentationId, i64) -> Fut + 'static,
    Fut: std::future::Future<Output = Result<Sermon, ApiError>> + 'static,
{
    if !settle_saves(e).await {
        e.s.tell(SAVE_FIRST.to_string());
        show_held(e);
        return WriteEnd::Failed;
    }
    e.busy.set_value(true);
    let before = e.text.get_untracked();
    let answer = op(e.id, e.revision()).await;
    let end = match answer {
        Ok(detail) => {
            let after = detail.text.clone();
            e.apply(detail);
            WriteEnd::Landed(TextChange { before, after })
        }
        Err(err) => {
            let stale = err.is_conflict() || err.is_not_found();
            e.s.tell(if stale {
                CHANGED.to_string()
            } else {
                sermon_error(&err)
            });
            show_held(e);
            if stale {
                reload(e);
            }
            WriteEnd::Failed
        }
    };
    // A text typed during the write has only this to wake it.
    e.busy.set_value(false);
    flush(e);
    end
}

pub(super) fn reload(e: Editor) {
    leptos::task::spawn_local(async move {
        match call_within(ReadSermon, e.id, (), ANSWER_WITHIN_MS).await {
            Ok(detail) => {
                e.apply(detail);
                e.loaded.set(Loaded::Ready);
                if e.timer.with_value(Option::is_none) {
                    try_again(e);
                }
            }
            Err(err) if err.is_not_found() => {
                e.timer.set_value(None);
                e.detail.set(None);
                e.draft.set(SermonDraft::default());
                e.save.set(SaveState::Saved);
                e.problem.set(None);
                e.loaded.set(Loaded::Missing);
            }
            // A sermon on screen stays: only a first load has nothing to show.
            Err(err) => {
                let message = sermon_error(&err);
                if e.detail.with_untracked(Option::is_none) {
                    e.loaded.set(Loaded::Failed(message));
                } else if e.is_waiting_for_nothing() {
                    e.save.set(SaveState::Error);
                    e.problem.set(Some(message));
                }
            }
        }
    });
}

/// Späť: the text without the change, with all that was written since. The
/// sermon may be off screen, so it is read first; what failed is offered again.
pub(super) fn undo(s: Study, sermon: BiblePresentationId, change: TextChange) {
    end_undo_toast(s);
    let e = editor_for(s, sermon);
    leptos::task::spawn_local(async move {
        let stored = match call(ReadSermon, sermon, ()).await {
            Ok(held) => {
                e.apply(held);
                e.write(change.undone(&e.text.get_untracked()));
                settle_saves(e).await
            }
            Err(err) if err.is_not_found() => {
                s.tell("Kázeň už neexistuje".to_string());
                return;
            }
            Err(_) => false,
        };
        if stored {
            s.tell("Vrátené späť".to_string());
        } else {
            e.offer_undo("Nepodarilo sa vrátiť späť — skús znova".to_string(), change);
        }
    });
}
