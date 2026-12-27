//! One sermon's editor (spec §7.6): the cards, the save queue and every write.
//! It opens to read; "Upraviť" makes the whole sermon one page of plain text
//! (#1111). All writes share the sermon's revision, so they run one at a time: a
//! text waits 800 ms after the last key, a structural write waits for the edits
//! before it. The page owns each editor (`editor_for`), so a save on its way
//! finishes after the preacher left the sermon, and a failed one is still there
//! when he returns. A failed save keeps the local state and tries again on the
//! next key, on the button or when the network returns.

use presenter_core::bible::running_text::Side;
use std::collections::{BTreeSet, HashMap};

use gloo_timers::callback::Timeout;
use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;
use presenter_api::bible::sermons::{
    DeleteItem, ExtendItem, ItemText, OneMoreVerse, ReadSermon, Seen, Sermon, SermonItem, WriteItem,
};
use presenter_core::bible::sermon::SourceVerse;
use presenter_core::BiblePresentationId;
use uuid::Uuid;

use super::place_text::EditHint;
use super::scroll::ScrollPlan;
use super::sermon_add::AddVerse;
use super::sermon_item::SermonItemCard;
use super::sermon_live::listen_live;
use super::sermon_reorder::{order_moved, send_order};
use super::sermon_secondary::SecondaryChoice;
use super::{end_undo_toast, ensure_structure, nav, sermon_error, Study, Undo};
use crate::api::call::{call, send};
use crate::api::ApiError;
use crate::state::sermon_edit::{ItemDraft, SaveState};
use crate::state::sermon_list::{count_text, short_date};
use crate::state::study::{StudyRoute, StudySheet};

/// The bookmarks' pause: a shorter one would write after every word.
const SAVE_AFTER_MS: u32 = 800;
const WAIT_STEP_MS: u32 = 50;

#[derive(Clone, PartialEq, Eq)]
enum Loaded {
    Waiting,
    Ready,
    Missing,
    Failed(String),
}

/// A sermon's state. `Copy` (signals only), passed to every card.
#[derive(Clone, Copy)]
pub(super) struct Editor {
    pub(super) s: Study,
    id: BiblePresentationId,
    loaded: RwSignal<Loaded>,
    pub(super) detail: RwSignal<Option<Sermon>>,
    pub(super) drafts: RwSignal<HashMap<Uuid, ItemDraft>>,
    /// "Upraviť" is on: every text is a field.
    pub(super) editing: RwSignal<bool>,
    pub(super) save: RwSignal<SaveState>,
    dirty: StoredValue<BTreeSet<Uuid>>,
    /// A write is on its way: the next one waits.
    busy: StoredValue<bool>,
    /// Items whose delete is on its way: a double tap deletes once.
    removing: StoredValue<BTreeSet<Uuid>>,
    timer: StoredValue<Option<Timeout>, LocalStorage>,
    /// The order on Poradie: the sheet's rows, and what is sent as it leaves. It
    /// outlives the sheet until it is stored.
    pub(super) order: RwSignal<Option<OrderDraft>>,
    /// That order failed to go out: it waits for the retry button.
    pub(super) order_failed: RwSignal<bool>,
    pub(super) order_sending: StoredValue<bool>,
    /// Poradie is on screen.
    pub(super) order_open: StoredValue<bool>,
    /// The newest change this page could not store, for ✕ to name.
    refused: StoredValue<Option<String>>,
    /// An event came during a write of ours: the sermon reads again after it.
    behind: StoredValue<bool>,
}

/// Poradie's rows, and the order they started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OrderDraft {
    pub(super) base: Vec<Uuid>,
    pub(super) ids: Vec<Uuid>,
}

/// How a queued write ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WriteEnd {
    Landed,
    /// The server said no: trying the same again cannot help.
    Refused,
    /// It may work later.
    Failed,
}

/// This sermon's editor, created under the page's owner: no view's cleanup
/// cancels its timer or disposes what an answer on its way reads.
pub(super) fn editor_for(s: Study, id: BiblePresentationId) -> Editor {
    if let Some(held) = s.editors.with_value(|editors| editors.get(&id).copied()) {
        return held;
    }
    let e = s.owner.with_value(|owner| {
        owner.with(|| Editor {
            s,
            id,
            loaded: RwSignal::new(Loaded::Waiting),
            detail: RwSignal::new(None),
            drafts: RwSignal::new(HashMap::new()),
            editing: RwSignal::new(false),
            save: RwSignal::new(SaveState::Saved),
            dirty: StoredValue::new(BTreeSet::new()),
            busy: StoredValue::new(false),
            removing: StoredValue::new(BTreeSet::new()),
            timer: StoredValue::new_local(None),
            order: RwSignal::new(None),
            order_failed: RwSignal::new(false),
            order_sending: StoredValue::new(false),
            order_open: StoredValue::new(false),
            refused: StoredValue::new(None),
            behind: StoredValue::new(false),
        })
    });
    s.editors.update_value(|editors| {
        editors.insert(id, e);
    });
    e
}

/// The preacher opened this sermon anew: it opens to read, and an old refusal is
/// no longer news. Not on a mount: a rotation remounts the editor, and a refusal
/// lives until ✕ has named it.
pub(super) fn open_anew(s: Study, id: BiblePresentationId) {
    let e = editor_for(s, id);
    e.editing.set(false);
    e.refused.set_value(None);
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

/// Out now, whatever the timer planned.
pub(super) fn save_now(e: Editor) {
    if !e.dirty.with_value(BTreeSet::is_empty) {
        e.timer.set_value(None);
        flush(e);
    }
}

/// The page-wide moments an unsaved edit must not wait for: the network came
/// back, the phone left the app, the tab goes away.
pub(super) fn install(s: Study) {
    let save_all = move || {
        for e in every_editor(s) {
            save_now(e);
            send_order(e);
        }
    };
    let _ = window_event_listener(leptos::ev::online, move |_| save_all());
    let _ = window_event_listener(leptos::ev::pagehide, move |_| save_all());
    let _ = window_event_listener_untyped("visibilitychange", move |_| {
        let hidden = crate::utils::window::document().hidden();
        if hidden {
            save_all();
        }
    });
    let _ = window_event_listener(leptos::ev::beforeunload, move |event| {
        let unsaved = every_editor(s)
            .into_iter()
            .any(|e| !e.dirty.with_value(BTreeSet::is_empty) || order_moved(e));
        if unsaved {
            event.prevent_default();
        }
    });
}

impl Editor {
    pub(super) fn id(self) -> BiblePresentationId {
        self.id
    }

    /// Another device wrote: read again, after a write of ours is back.
    pub(super) fn follow(self) {
        if self.busy.get_value() {
            self.behind.set_value(true);
        } else {
            reload(self);
        }
    }

    /// The items' ids in the stored order.
    pub(super) fn held_order(self) -> Vec<Uuid> {
        self.detail.with_untracked(|detail| {
            detail
                .as_ref()
                .map(|held| held.items.iter().map(|item| item.id).collect())
                .unwrap_or_default()
        })
    }

    fn revision(self) -> i64 {
        self.detail
            .with_untracked(|detail| detail.as_ref().map_or(0, |held| held.revision))
    }

    /// The server's sermon. An item with an unsaved text keeps it, unless the
    /// Bible's text under it changed. An answer older than
    /// what is held is ignored: it would take back a saved edit.
    pub(super) fn apply(self, detail: Sermon) {
        if detail.revision < self.revision() {
            return;
        }
        let dirty = self.dirty.get_value();
        let mut lost = Vec::new();
        self.drafts.update(|drafts| {
            let mut next = HashMap::with_capacity(detail.items.len());
            for item in &detail.items {
                let draft = match drafts.remove(&item.id) {
                    Some(held) if dirty.contains(&item.id) && held.source == item.source => held,
                    Some(_) => {
                        if dirty.contains(&item.id) {
                            lost.push(item.id);
                        }
                        ItemDraft::new(item.source.clone(), item.edited.clone())
                    }
                    None => ItemDraft::new(item.source.clone(), item.edited.clone()),
                };
                next.insert(item.id, draft);
            }
            *drafts = next;
        });
        self.dirty.update_value(|dirty| {
            dirty.retain(|id| detail.items.iter().any(|item| item.id == *id) && !lost.contains(id));
        });
        if !lost.is_empty() {
            refuse(self, CHANGED_ELSEWHERE);
        }
        // What failed to save is gone: nothing is unsaved any more.
        if self.dirty.with_value(BTreeSet::is_empty)
            && self.save.get_untracked() == SaveState::Error
        {
            self.save.set(SaveState::Saved);
        }
        self.detail.set(Some(detail));
    }

    pub(super) fn item(self, id: Uuid) -> Option<SermonItem> {
        self.detail.with_untracked(|detail| {
            detail
                .as_ref()?
                .items
                .iter()
                .find(|item| item.id == id)
                .cloned()
        })
    }

    /// Change a draft with a gesture; a change is saved after the last key.
    pub(super) fn edit(self, id: Uuid, gesture: impl FnOnce(&mut ItemDraft) -> bool) {
        let mut changed = false;
        self.drafts.update(|drafts| {
            if let Some(draft) = drafts.get_mut(&id) {
                changed = gesture(draft);
            }
        });
        if changed {
            self.dirty.update_value(|dirty| {
                dirty.insert(id);
            });
            self.save.set(SaveState::Saving);
            self.timer
                .set_value(Some(Timeout::new(SAVE_AFTER_MS, move || {
                    flush(self);
                })));
        }
    }
}

/// Say what did not get stored, and keep it for ✕.
pub(super) fn refuse(e: Editor, message: &str) {
    e.refused.set_value(Some(message.to_string()));
    e.s.tell(message.to_string());
}

const REFUSED_EDIT: &str = "Úpravu server neprijal — položka sa načítala znova";
const CHANGED_ELSEWHERE: &str =
    "Položka sa medzitým zmenila na inom zariadení — tvoja úprava sa neuložila";

/// The item's text as it is on screen; the outer `None` = no such item.
fn drafted_text(e: Editor, id: Uuid) -> Option<Option<String>> {
    e.drafts
        .with_untracked(|drafts| drafts.get(&id).map(|draft| draft.edited.clone()))
}

/// What another device wrote during our write.
fn catch_up(e: Editor) {
    if e.behind.get_value() {
        e.behind.set_value(false);
        reload(e);
    }
}

/// Save the next changed item, then the one after.
fn flush(e: Editor) {
    if e.busy.get_value() {
        return;
    }
    let Some(item) = e.dirty.with_value(|dirty| dirty.first().copied()) else {
        e.save.set(SaveState::Saved);
        catch_up(e);
        return;
    };
    let Some(text) = drafted_text(e, item) else {
        e.dirty.update_value(|dirty| {
            dirty.remove(&item);
        });
        flush(e);
        return;
    };
    // The Bible's text this one was made on: a reload may replace it during the PUT.
    let sent_on = e.item(item).map(|held| (held.translation, held.source));
    e.busy.set_value(true);
    e.save.set(SaveState::Saving);
    leptos::task::spawn_local(async move {
        let written = ItemText {
            expected_revision: e.revision(),
            text: text.clone(),
        };
        let answer = match send(WriteItem, (e.id, item), written).await {
            Err(err) if err.is_conflict() => {
                resend_after_conflict(e, item, text.clone(), sent_on).await
            }
            other => other.map(Some),
        };
        e.busy.set_value(false);
        match answer {
            Ok(detail) => {
                // Typed during the request: it goes out next.
                if drafted_text(e, item).as_ref() == Some(&text) {
                    e.dirty.update_value(|dirty| {
                        dirty.remove(&item);
                    });
                }
                if let Some(detail) = detail {
                    e.apply(detail);
                }
                flush(e);
            }
            // The item or the sermon is gone: no retry can store this.
            Err(err) if err.is_not_found() => {
                e.dirty.update_value(|dirty| {
                    dirty.remove(&item);
                });
                refuse(e, CHANGED_ELSEWHERE);
                reload(e);
                flush(e);
            }
            // Retrying would only block every other write behind it.
            Err(err) if err.is_refused_write() => {
                e.dirty.update_value(|dirty| {
                    dirty.remove(&item);
                });
                refuse(e, REFUSED_EDIT);
                reload(e);
                flush(e);
            }
            Err(err) => {
                e.save.set(SaveState::Error);
                e.s.tell(sermon_error(&err));
                catch_up(e);
            }
        }
    });
}

/// 409 on an edit: another device moved the sermon. The same item with the same
/// text gets this edit once on the new revision (per-item last writer wins).
async fn resend_after_conflict(
    e: Editor,
    item: Uuid,
    text: Option<String>,
    sent_on: Option<(String, Vec<SourceVerse>)>,
) -> Result<Option<Sermon>, ApiError> {
    let fresh = call(ReadSermon, e.id, ()).await?;
    let same = fresh
        .items
        .iter()
        .find(|held| held.id == item)
        .is_some_and(|held| {
            sent_on.as_ref() == Some(&(held.translation.clone(), held.source.clone()))
        });
    if same {
        let written = ItemText {
            expected_revision: fresh.revision,
            text,
        };
        let answer = send(WriteItem, (e.id, item), written).await?;
        e.s.tell("Zmeny z iného zariadenia načítané · tvoja úprava je uložená".to_string());
        Ok(Some(answer))
    } else {
        e.dirty.update_value(|dirty| {
            dirty.remove(&item);
        });
        e.apply(fresh);
        refuse(e, CHANGED_ELSEWHERE);
        Ok(None)
    }
}

/// Every edit out, nothing on its way: a structural write may start. `false`
/// when a save failed; the write waits for the preacher.
async fn settle_saves(e: Editor) -> bool {
    loop {
        if e.save.get_untracked() == SaveState::Error {
            return false;
        }
        if !e.busy.get_value() && e.dirty.with_value(BTreeSet::is_empty) {
            return true;
        }
        save_now(e);
        TimeoutFuture::new(WAIT_STEP_MS).await;
    }
}

/// This write's turn in the queue. Pair with [`end_turn`].
pub(super) async fn take_turn(e: Editor) -> bool {
    if !settle_saves(e).await {
        return false;
    }
    e.busy.set_value(true);
    true
}

/// The queue moves on: a text typed during the write has only this to wake it.
pub(super) fn end_turn(e: Editor) {
    e.busy.set_value(false);
    flush(e);
}

pub(super) const SAVE_FIRST: &str = "Najprv sa musí uložiť úprava";

/// A refused write changes nothing, but a control the preacher moved (the
/// translation select) must read what is held again.
fn show_held(e: Editor) {
    e.detail.update(|_| {});
}

/// A write that is not an edit: never replayed after a 409 (spec §7.6).
pub(super) async fn run_write<F, Fut>(e: Editor, refused: &'static str, op: F) -> WriteEnd
where
    F: FnOnce(BiblePresentationId, i64) -> Fut + 'static,
    Fut: std::future::Future<Output = Result<Sermon, ApiError>> + 'static,
{
    if !take_turn(e).await {
        e.s.tell(SAVE_FIRST.to_string());
        show_held(e);
        return WriteEnd::Failed;
    }
    let answer = op(e.id, e.revision()).await;
    let end = match answer {
        Ok(detail) => {
            e.apply(detail);
            WriteEnd::Landed
        }
        Err(err) if err.is_conflict() || err.is_not_found() => {
            refuse(e, refused);
            reload(e);
            WriteEnd::Refused
        }
        Err(err) => {
            e.s.tell(sermon_error(&err));
            show_held(e);
            WriteEnd::Failed
        }
    };
    end_turn(e);
    end
}

pub(super) fn write<F, Fut>(e: Editor, refused: &'static str, op: F)
where
    F: FnOnce(BiblePresentationId, i64) -> Fut + 'static,
    Fut: std::future::Future<Output = Result<Sermon, ApiError>> + 'static,
{
    leptos::task::spawn_local(async move {
        run_write(e, refused, op).await;
    });
}

pub(super) fn reload(e: Editor) {
    leptos::task::spawn_local(async move {
        match call(ReadSermon, e.id, ()).await {
            Ok(detail) => {
                e.apply(detail);
                e.loaded.set(Loaded::Ready);
            }
            Err(err) if err.is_not_found() => {
                e.timer.set_value(None);
                e.dirty.update_value(BTreeSet::clear);
                e.detail.set(None);
                e.drafts.update(HashMap::clear);
                e.save.set(SaveState::Saved);
                e.loaded.set(Loaded::Missing);
            }
            // A sermon on screen stays: only a first load has nothing to show.
            Err(err) => {
                if e.detail.with_untracked(Option::is_none) {
                    e.loaded.set(Loaded::Failed(sermon_error(&err)));
                }
            }
        }
    });
}

pub(super) fn delete_item(e: Editor, item: SermonItem) {
    let Some(position) = e.detail.with_untracked(|detail| {
        detail
            .as_ref()?
            .items
            .iter()
            .position(|held| held.id == item.id)
    }) else {
        return;
    };
    // Read now: a text still waiting for its save is part of what Späť restores.
    let item = SermonItem {
        edited: drafted_text(e, item.id).flatten(),
        ..item
    };
    let id = item.id;
    let first = e
        .removing
        .try_update_value(|removing| removing.insert(id))
        .unwrap_or(false);
    if !first {
        return;
    }
    leptos::task::spawn_local(async move {
        let end = run_write(
            e,
            "Položka sa medzitým zmenila — skús znova",
            move |sermon, expected_revision| {
                call(DeleteItem, (sermon, id), Seen { expected_revision })
            },
        )
        .await;
        if end == WriteEnd::Landed {
            e.s.tell_undo(
                "Odstránené".to_string(),
                Undo::Removed {
                    sermon: e.id,
                    item: Box::new(item),
                    position,
                },
            );
        }
        e.removing.update_value(|removing| {
            removing.remove(&id);
        });
    });
}

/// Ends a waiting Späť of "Pôvodný": the item's verses or translation change
/// now, and the text it would bring back belongs to the ones before.
pub(super) fn end_text_undo(e: Editor, id: Uuid) {
    let stale = e
        .s
        .undo
        .with_untracked(|undo| matches!(undo, Some(Undo::SermonText { item, .. }) if *item == id));
    if stale {
        end_undo_toast(e.s);
    }
}

/// "+ verš N": the texts typed before it go first, then the server adds the
/// verse to the text it holds.
pub(super) fn extend_item(e: Editor, id: Uuid, side: Side, busy: RwSignal<bool>) {
    end_text_undo(e, id);
    busy.set(true);
    leptos::task::spawn_local(async move {
        run_write(
            e,
            "Položka sa medzitým zmenila — skús znova",
            move |sermon, expected_revision| {
                let verse = OneMoreVerse {
                    expected_revision,
                    side,
                };
                call(ExtendItem, (sermon, id), verse)
            },
        )
        .await;
        busy.try_set(false);
    });
}

/// ✕: everything is stored, or this says what is not and stays. Back to
/// the list, unless the preacher went elsewhere meanwhile.
fn finish(e: Editor) {
    send_order(e);
    leptos::task::spawn_local(async move {
        if !settle_saves(e).await {
            e.s.tell(SAVE_FIRST.to_string());
            return;
        }
        while e.order_sending.get_value() {
            TimeoutFuture::new(WAIT_STEP_MS).await;
        }
        if e.order_failed.get_untracked() {
            e.s.tell("Poradie sa neuložilo — skús znova".to_string());
            return;
        }
        if let Some(message) = e.refused.try_update_value(Option::take).flatten() {
            e.s.tell(message);
            return;
        }
        if open_editor(e.s).is_none_or(|open| open.id != e.id) {
            return;
        }
        let translation = e.s.route.with_untracked(|route| route.translation.clone());
        e.editing.set(false);
        nav::go(e.s, StudyRoute::sermons(translation), ScrollPlan::Top);
        e.s.tell(
            "Kázeň je uložená · u operátora v „Pripravené kazateľom“ v deň bohoslužby a na tablete"
                .to_string(),
        );
    });
}

#[component]
pub(super) fn SermonEditor(s: Study, id: BiblePresentationId) -> impl IntoView {
    let e = editor_for(s, id);
    listen_live(s);
    if e.detail.with_untracked(Option::is_none) {
        e.loaded.set(Loaded::Waiting);
    }
    Effect::new(move |_| {
        s.retry.track();
        reload(e);
    });
    let default_translation = Memo::new(move |_| {
        e.detail
            .with(|detail| detail.as_ref().map(|held| held.default_translation.clone()))
    });
    Effect::new(move |_| {
        if let Some(code) = default_translation.get() {
            ensure_structure(s, code);
        }
    });

    let date = move || {
        e.detail.with(|detail| {
            detail
                .as_ref()
                .map(|held| short_date(held.service_date))
                .unwrap_or_default()
        })
    };
    let title = move || {
        e.detail.with(|detail| {
            detail
                .as_ref()
                .map(|held| held.title.clone())
                .unwrap_or_default()
        })
    };
    let item_ids = move || {
        e.detail.with(|detail| {
            detail
                .as_ref()
                .map(|held| held.items.iter().map(|item| item.id).collect())
                .unwrap_or_else(Vec::new)
        })
    };
    let footer = move || {
        e.detail.with(|detail| {
            detail.as_ref().map(|held| {
                let slides = held.items.iter().map(|item| item.slide_ids.len()).sum();
                count_text(held.items.len(), slides)
            })
        })
    };
    let here = Memo::new(move |_| e.detail.with(Option::is_some));
    let any = Memo::new(move |_| {
        e.detail
            .with(|detail| detail.as_ref().is_some_and(|held| !held.items.is_empty()))
    });
    let state = move || {
        e.loaded.with(|loaded| match loaded {
            Loaded::Waiting => "loading",
            Loaded::Ready => "ready",
            Loaded::Missing => "missing",
            Loaded::Failed(_) => "error",
        })
    };
    let to_list = move |_| {
        let translation = s.route.with_untracked(|route| route.translation.clone());
        nav::go(s, StudyRoute::sermons(translation), ScrollPlan::Top);
    };

    view! {
        <main class="study-scroll study-scroll--results">
            <section
                class="sermon-editor"
                data-role="sermon-editor"
                data-state=state
                data-live=move || s.live.get().is_some_and(|connects| connects > 0).then_some("true")
            >
                <div class="sermon-editor__head">
                    <div class="sermon-editor__name">
                        <h2 class="sermon-editor__title" data-role="sermon-title">{title}</h2>
                        <p class="sermon-editor__state">
                            <span data-role="sermon-date">{date}</span>
                            " \u{b7} "
                            <span
                                class="sermon-save"
                                data-role="sermon-save"
                                data-save-state=move || e.save.get().key()
                            >
                                {move || match e.save.get() {
                                    SaveState::Saved => "Uložené",
                                    SaveState::Saving => "Ukladá sa…",
                                    SaveState::Error => "Neuložené",
                                }}
                            </span>
                        </p>
                    </div>
                    <Show when=move || here.get()>
                    <button
                        type="button"
                        class="study-bookmarks__act"
                        data-role="sermon-edit"
                        aria-pressed=move || e.editing.get().to_string()
                        hidden=move || !any.get() && !e.editing.get()
                        on:click=move |_| {
                            save_now(e);
                            e.editing.update(|on| *on = !*on);
                        }
                    >
                        {move || if e.editing.get() { "Hotovo" } else { "Upraviť" }}
                    </button>
                    <button
                        type="button"
                        class="study-bookmarks__act"
                        data-role="sermon-preview-open"
                        on:click=move |_| {
                            save_now(e);
                            nav::open_sheet(s, nav::sheet_route(s, StudySheet::Preview));
                        }
                    >
                        "Slajdy"
                    </button>
                    <button
                        type="button"
                        class="study-icon"
                        data-role="sermon-done"
                        aria-label="Zavrieť kázeň"
                        on:click=move |_| finish(e)
                    >
                        "\u{2715}"
                    </button>
                    </Show>
                </div>
                <Show when=move || e.editing.get()>
                    <EditHint role="sermon-edit-hint" />
                </Show>
                <div hidden=move || e.editing.get()>
                    <Show when=move || e.detail.with(Option::is_some)>
                        <SecondaryChoice e=e />
                    </Show>
                </div>
                {move || {
                    (e.save.get() == SaveState::Error)
                        .then(|| {
                            view! {
                                <button
                                    type="button"
                                    class="study-button"
                                    data-role="sermon-save-retry"
                                    on:click=move |_| flush(e)
                                >
                                    "Neuložené — skúsiť znova"
                                </button>
                            }
                        })
                }}
                {move || match e.loaded.get() {
                    Loaded::Missing => {
                        view! {
                            <div class="study-error" data-role="sermon-missing" role="alert">
                                <p>"Nenašlo sa"</p>
                                <button type="button" class="study-button" on:click=to_list>
                                    "Späť na zoznam"
                                </button>
                            </div>
                        }
                            .into_any()
                    }
                    Loaded::Failed(message) => {
                        view! {
                            <div class="study-error" data-role="sermon-error" role="alert">
                                <p>{message}</p>
                                <button
                                    type="button"
                                    class="study-button"
                                    data-role="study-retry"
                                    on:click=move |_| reload(e)
                                >
                                    "Skúsiť znova"
                                </button>
                            </div>
                        }
                            .into_any()
                    }
                    _ => ().into_any(),
                }}
                <div
                    class="sermon-items"
                    data-role="sermon-items"
                    data-editing=move || e.editing.get().then_some("true")
                >
                    <For
                        each=item_ids
                        key=|id: &Uuid| *id
                        children=move |id| view! { <SermonItemCard e=e id=id /> }
                    />
                </div>
                {move || {
                    e.detail
                        .with(|detail| detail.as_ref().is_some_and(|held| held.items.is_empty()))
                        .then(|| {
                            view! {
                                <p class="study-empty" data-role="sermon-empty">
                                    "Zatiaľ žiadne položky"
                                </p>
                            }
                        })
                }}
                <div hidden=move || e.editing.get()>
                    <AddVerse e=e />
                </div>
                <p class="sermon-editor__footer" data-role="sermon-counts">{footer}</p>
                {move || {
                    e.order_failed
                        .get()
                        .then(|| {
                            view! {
                                <button
                                    type="button"
                                    class="study-button"
                                    data-role="sermon-order-retry"
                                    on:click=move |_| send_order(e)
                                >
                                    "Poradie sa neuložilo — skúsiť znova"
                                </button>
                            }
                        })
                }}
                <div class="sermon-bar" hidden=move || !here.get()>
                    <button
                        type="button"
                        class="study-button"
                        data-role="sermon-reorder-open"
                        on:click=move |_| {
                            nav::open_sheet(s, nav::sheet_route(s, StudySheet::Reorder));
                        }
                    >
                        "Poradie"
                    </button>
                </div>
            </section>
        </main>
    }
}
