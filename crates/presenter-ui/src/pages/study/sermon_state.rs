//! One open sermon (#1150): its text as this page holds it, and every write of
//! it. The text is on its way as every other text of the pages
//! (`state/saves.rs`): it goes in the pause of the typing and again after a
//! failure. All writes share the sermon's revision, so they run one at a time:
//! a change only the server can make waits for the text, and the text for it.
//! Another device's change is merged into the text. A text the server refuses
//! stays on screen and goes out on the next key or on the button: nothing
//! written is ever thrown away.
//!
//! The page owns each editor (`editor_for`), so a save on its way finishes
//! after the preacher left the sermon.

use std::future::Future;

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::bible::sermons::{ReadSermon, Sermon, SermonText, WriteSermon};
use presenter_core::BiblePresentationId;

use super::Study;
use crate::api::call::{call, call_within, send};
use crate::api::ApiError;
use crate::state::read::NOT_READ;
use crate::state::saves::page::look_after;
use crate::state::saves::run::{self, Kept, SavesOf};
use crate::state::saves::{End, Sending, Step};
use crate::state::sermon_edit::{SaveState, SermonDraft, TextChange};
use crate::state::study::StudyRoute;

const WAIT_STEP_MS: u32 = 50;
const UNDO_FAILED: &str = "Nepodarilo sa vrátiť späť";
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

/// The sermons' texts on their way.
#[derive(Clone, Copy)]
struct Texts(Study);

impl Kept for Texts {
    type Key = BiblePresentationId;
    type Text = String;
    /// The sermon as the server has it: with this text, or, when another device
    /// was first, with what that one wrote.
    type Answer = Sermon;

    const WHAT: &'static str = "sermon";
    /// Each write names the revision it was written on.
    const MAY_GO_BESIDE: bool = false;

    fn saves(self) -> SavesOf<Self> {
        self.0.sermon_texts
    }

    fn send(
        self,
        id: BiblePresentationId,
        text: String,
    ) -> impl Future<Output = Result<Sermon, ApiError>> + 'static {
        let e = editor_for(self.0, id);
        let _ = e.draft.try_update_untracked(SermonDraft::send);
        let expected_revision = e.revision();
        let written = SermonText {
            expected_revision,
            text: text.clone(),
        };
        let sent = send(WriteSermon, id, written);
        async move {
            match sent.await {
                Err(err) if err.is_conflict() => {
                    let fresh = call_within(ReadSermon, id, (), ANSWER_WITHIN_MS).await?;
                    // Not newer (a restored backup): asked again it would
                    // conflict without end.
                    if fresh.revision <= expected_revision {
                        return Err(err);
                    }
                    Ok(fresh)
                }
                Err(err) if err.is_refused_write() => {
                    e.draft.update_untracked(|draft| draft.refuse(text));
                    Err(err)
                }
                answer => answer,
            }
        }
    }

    /// Where another device was first, the two are one text now and it goes out
    /// next.
    fn taken(
        self,
        id: BiblePresentationId,
        sent: Sending<String>,
        answer: Sermon,
    ) -> Option<Step<String>> {
        let e = editor_for(self.0, id);
        e.apply(answer);
        e.draft.update(SermonDraft::answered);
        let (stored, text) = e.stored_and_text();
        let merged = self
            .saves()
            .try_update_value(|saves| saves.merged(id, sent.token, stored, text));
        merged.flatten()
    }

    fn changed(self, id: BiblePresentationId, step: &Step<String>, error: Option<&ApiError>) {
        let e = editor_for(self.0, id);
        // The sermon is gone: `reload` says so.
        if step.end == Some(End::Gone) {
            reload(e);
            return;
        }
        let failures = e.failures();
        let is_refused = matches!(step.end, Some(End::Refused(_)));
        let is_news = !step.on_its_way && (failures > 0 || is_refused);
        if let Some(error) = error.filter(|_| is_news) {
            let message = error.told("Kázeň sa neuložila");
            e.problem.set(Some(message.clone()));
            if failures <= 1 {
                e.s.talk.bad(message);
            }
        }
        e.show_state();
        if !e.is_writing() {
            catch_up(e);
        }
    }
}

/// The page-wide moments an unsaved text must not wait for.
pub(super) fn install(s: Study) {
    look_after(Texts(s), || ());
    // Also over a text the server refused: it is stored nowhere.
    let _ = window_event_listener(leptos::ev::beforeunload, move |event| {
        if every_editor(s).into_iter().any(Editor::is_unsaved) {
            event.prevent_default();
        }
    });
}

/// The server is back.
pub(super) fn send_again(s: Study) {
    run::again(Texts(s), "the server is back");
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

    /// A write is on its way: the next one waits.
    fn is_writing(self) -> bool {
        let texts = self.s.sermon_texts;
        texts
            .with_value(|saves| saves.is_held(self.id) || saves.in_flight(self.id).next().is_some())
    }

    /// The text is on its way, or waits for its pause or another try.
    fn is_busy(self) -> bool {
        let texts = self.s.sermon_texts;
        texts.with_value(|saves| saves.is_busy(self.id))
    }

    fn failures(self) -> u32 {
        let texts = self.s.sermon_texts;
        texts.with_value(|saves| saves.failures(self.id))
    }

    fn stored_and_text(self) -> (String, String) {
        self.draft
            .with_untracked(|draft| (draft.stored().to_string(), draft.text().to_string()))
    }

    /// The text the server is known to have.
    fn on_server(self) -> Option<String> {
        self.draft
            .with_untracked(|draft| draft.on_server().map(str::to_owned))
    }

    /// The word next to the text. After a failure it stays until the text is
    /// stored.
    fn show_state(self) {
        let state = match (self.is_busy(), self.is_unsaved()) {
            (true, _) if self.failures() == 0 => SaveState::Saving,
            (true, _) | (false, true) => SaveState::Error,
            (false, false) => SaveState::Saved,
        };
        self.save.set(state);
        if state == SaveState::Saved {
            self.problem.set(None);
        }
    }

    fn revision(self) -> i64 {
        self.detail
            .with_untracked(|detail| detail.as_ref().map_or(0, |held| held.revision))
    }

    /// Another device wrote: read again, after a write of ours is back.
    pub(super) fn follow(self) {
        if self.is_writing() {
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
        if let Some(stored) = self.on_server() {
            let (_, text) = self.stored_and_text();
            run::read(Texts(self.s), self.id, stored, text);
        }
        self.show_state();
        if merged {
            self.s.talk.plain("Pridali sa zmeny z iného zariadenia");
        }
    }

    /// The preacher's text; it is stored after the last key.
    pub(super) fn write(self, text: String) {
        if self.text.with_untracked(|held| *held == text) {
            return;
        }
        self.draft.update(|draft| draft.write(text.clone()));
        run::typed(Texts(self.s), self.id, text, self.on_server());
    }

    /// One change of the text with a Späť.
    pub(super) fn change(self, text: String, told: &str) {
        let change = TextChange {
            before: self.text.get_untracked(),
            after: text.clone(),
        };
        self.write(text);
        self.offer_undo(told, change);
    }

    pub(super) fn offer_undo(self, told: impl Into<String>, change: TextChange) {
        let Self { s, id, .. } = self;
        s.talk.undoable(told, move || undo(s, id, change.clone()));
    }
}

/// Out now, whatever it waits for.
pub(super) fn save_now(e: Editor) {
    if e.is_unsaved() {
        let (_, text) = e.stored_and_text();
        run::commit(Texts(e.s), e.id, text, e.on_server());
    }
}

/// What another device wrote during our write.
fn catch_up(e: Editor) {
    if e.behind.get_value() {
        e.behind.set_value(false);
        reload(e);
    }
}

/// The text is stored and nothing is on its way. `false` when it cannot be
/// stored now; what waits for it waits for the preacher.
pub(super) async fn settle_saves(e: Editor) -> bool {
    let mut is_tried = false;
    loop {
        if !e.is_writing() {
            if !e.is_unsaved() {
                return true;
            }
            let has_failed = is_tried && e.save.get_untracked() == SaveState::Error;
            if has_failed || e.is_refused() {
                return false;
            }
            save_now(e);
            is_tried = true;
        }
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
    Fut: Future<Output = Result<Sermon, ApiError>> + 'static,
{
    if !settle_saves(e).await {
        e.s.talk.bad(SAVE_FIRST);
        show_held(e);
        return WriteEnd::Failed;
    }
    run::hold(Texts(e.s), e.id);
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
            e.s.talk.bad(if stale {
                CHANGED.to_string()
            } else {
                err.told("Verše sa nepridali")
            });
            show_held(e);
            if stale {
                reload(e);
            }
            WriteEnd::Failed
        }
    };
    // A text typed during the write goes after it, and what another device
    // wrote meanwhile is read once nothing is on its way.
    run::free(Texts(e.s), e.id);
    if !e.is_writing() {
        catch_up(e);
    }
    end
}

pub(super) fn reload(e: Editor) {
    leptos::task::spawn_local(async move {
        match call_within(ReadSermon, e.id, (), ANSWER_WITHIN_MS).await {
            Ok(detail) => {
                e.apply(detail);
                e.loaded.set(Loaded::Ready);
                // The server answers: what failed goes, and what was given up
                // on an answer that is no more true.
                let is_waiting = e.is_busy() && e.failures() == 0;
                if !is_waiting && !e.is_refused() {
                    save_now(e);
                }
            }
            Err(err) if err.is_not_found() => {
                e.s.sermon_texts.update_value(|saves| saves.forget(e.id));
                e.detail.set(None);
                e.draft.set(SermonDraft::default());
                e.show_state();
                e.loaded.set(Loaded::Missing);
            }
            // A sermon on screen stays: only a first load has nothing to show.
            Err(err) => {
                let message = err.told(NOT_READ);
                if e.detail.with_untracked(Option::is_none) {
                    e.loaded.set(Loaded::Failed(message));
                } else if !e.is_busy() && e.save.get_untracked() == SaveState::Saving {
                    e.save.set(SaveState::Error);
                    e.problem.set(Some(message));
                }
            }
        }
    });
}

/// Späť: the text without the change, with all that was written since. The
/// sermon may be off screen, so it is read first; what failed is offered again.
fn undo(s: Study, sermon: BiblePresentationId, change: TextChange) {
    let e = editor_for(s, sermon);
    leptos::task::spawn_local(async move {
        let why = match call(ReadSermon, sermon, ()).await {
            Ok(held) => {
                e.apply(held);
                e.write(change.undone(&e.text.get_untracked()));
                (!settle_saves(e).await).then(|| UNDO_FAILED.to_string())
            }
            Err(err) if err.is_not_found() => {
                s.talk.bad("Kázeň už neexistuje");
                return;
            }
            Err(err) => Some(err.told(UNDO_FAILED)),
        };
        match why {
            None => s.talk.good("Vrátené späť"),
            Some(why) => {
                let again = move || undo(s, sermon, change.clone());
                s.talk.undo_failed(why, again);
            }
        }
    });
}
