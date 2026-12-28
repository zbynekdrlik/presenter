//! A row's two texts and how they reach its plate's saves (#871).
//!
//! The row owns only its input DRAFTS. It COMMITS them to the store (on
//! leaving a field, the window or the page, on Zobraziť, when an editor
//! output switch takes the row away) and drops a draft once the store
//! settles that text. Everything else about a save is the store's
//! (`saving.rs`) and every text's (`state/saves.rs`).

use leptos::prelude::*;
use web_sys::Element;

use super::focus::{field_blur, rows_moving, Blur};
use super::save_rules::{Settle, Texts, DELETED_UNSAVED};
use super::{NameplateStore, PlateSave};
use crate::state::saves::run;

/// One editable text of a row (name or role) with its draft.
///
/// #871 review: the field shows the DRAFT while the operator has typed and not
/// saved yet, else the saved text. A list refresh (an own save of the other
/// field, its `StreamNameplatesChanged` echo, another operator, Companion, a
/// reconnect) can never overwrite half-typed text: `saved` is a `Memo` (it
/// notifies only when THIS plate's text changes), and while a draft exists the
/// shown value stays the draft even when the saved text does change. A draft
/// ends when the store settles its text, or on a commit of the saved texts.
///
/// #871 review: with no draft the field stands on its BASE text: the plate's
/// newest committed text while a save of it is pending (the store's
/// `desired`), else the saved text. The list can be OLDER than a commit
/// still waiting (a row rebuilt by an editor output switch there and back
/// while a save was on its way): standing on it, a role typed in the
/// rebuilt row sent the older name back with it.
#[derive(Clone, Copy)]
pub(super) struct PlateText {
    /// The text the plate list has (kept once the plate leaves it): what
    /// the server has as far as the page knows.
    pub(super) saved: Memo<String>,
    /// What the field shows with no draft and what a commit sends for it.
    base: Memo<String>,
    pub(super) draft: RwSignal<Option<String>>,
    pub(super) shown: Memo<String>,
}

impl PlateText {
    /// `pending` = this field's text of the plate's newest committed texts
    /// while the plate is busy (`NameplateStore::pending_texts`).
    pub(super) fn new(saved: Memo<String>, pending: Memo<Option<String>>) -> Self {
        let draft = RwSignal::new(None::<String>);
        let base = Memo::new(move |_| base_text(pending.get(), saved.get()));
        let shown = Memo::new(move |_| draft.get().unwrap_or_else(|| base.get()));
        Self {
            saved,
            base,
            draft,
            shown,
        }
    }

    /// The text a commit sends: the draft, else the base text, trimmed.
    pub(super) fn value(self) -> String {
        self.draft
            .get_untracked()
            .unwrap_or_else(|| self.base.get_untracked())
            .trim()
            .to_string()
    }

    /// Drop the draft when it is `text` (the store settled that text; a
    /// draft typed on since stays).
    fn settle(self, text: &str) {
        self.draft.maybe_update(|draft| {
            let done = draft.as_deref().is_some_and(|d| d.trim() == text);
            if done {
                *draft = None;
            }
            done
        });
    }
}

/// The text a field with no draft stands on ([`PlateText`]'s base): the
/// plate's newest committed text while a save of it is pending (`pending`,
/// even an empty one), else the text the plate list has (`saved`), which
/// can be OLDER than a commit still waiting.
fn base_text(pending: Option<String>, saved: String) -> String {
    pending.unwrap_or(saved)
}

/// Why a row commits its drafts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    /// The operator left the field inside the page (Tab, a click elsewhere,
    /// Enter, Zobraziť): an empty name is refused with a toast.
    FieldLeft,
    /// The focus went away without the operator leaving the field (the
    /// window lost it: alt-tab, OBS, Companion, another tab): an empty name is
    /// kept as typed.
    FocusAway,
    /// An editor output switch takes the row away: as `FocusAway`, and the
    /// texts go at once. The list of the other output does not have the plate,
    /// so the page can not look at it any more.
    RowTaken,
    /// The page is being hidden or closed: as `FocusAway`, and the store sends
    /// the texts at once (`state/saves/page.rs`).
    PageHidden,
}

/// One row's drafts and their way into the store.
#[derive(Clone, Copy)]
pub(super) struct RowSave {
    store: NameplateStore,
    id: i64,
    pub(super) name: PlateText,
    pub(super) role: PlateText,
    /// What the store says about the plate's saves.
    state: Memo<PlateSave>,
    /// The output the row was listed for (the editor can switch outputs).
    slug: StoredValue<String>,
}

impl RowSave {
    pub(super) fn new(store: NameplateStore, id: i64, name: PlateText, role: PlateText) -> Self {
        let save = Self {
            store,
            id,
            name,
            role,
            state: Memo::new(move |_| store.save_state(id)),
            slug: StoredValue::new(store.output_slug.get_untracked()),
        };
        save.follow_settles();
        save
    }

    /// A save of the plate failed and its newest texts are not saved yet.
    pub(super) fn unsaved(self) -> bool {
        self.state.with(|state| state.unsaved)
    }

    /// Drop each draft whose text the store settled, once per settle.
    fn follow_settles(self) {
        let state = self.state;
        Effect::new(move |seen: Option<u64>| {
            let Some((number, settle)) = state.with(|s| s.settled.clone()) else {
                return seen.unwrap_or(0);
            };
            if seen != Some(number) {
                match settle {
                    Settle::Gone => {
                        self.name.draft.set(None);
                        self.role.draft.set(None);
                    }
                    Settle::Fields { name, role } => {
                        if let Some(name) = name {
                            self.name.settle(&name);
                        }
                        if let Some(role) = role {
                            self.role.settle(&role);
                        }
                    }
                }
            }
            number
        });
    }

    /// A key was pressed in a field of the row.
    pub(super) fn touched(self) {
        run::touched(self.store, self.id);
    }

    fn has_drafts(self) -> bool {
        self.name.draft.with_untracked(Option::is_some)
            || self.role.draft.with_untracked(Option::is_some)
    }

    /// The texts the plate list has for the row (what the server has as far
    /// as the page knows; an idle plate's commit compares with them).
    fn saved(self) -> Texts {
        (
            self.name.saved.get_untracked(),
            self.role.saved.get_untracked(),
        )
    }

    /// Commit the row's drafts. A row with none still lets the texts go again
    /// that its plate could not save: one rebuilt by an editor output switch
    /// there and back stands on the texts an EARLIER row left in the store.
    pub(super) fn commit(self, why: Why) {
        let (store, id, saved) = (self.store, self.id, Some(self.saved()));
        match (self.typed(why), why) {
            (texts, Why::RowTaken) => run::field_gone(store, id, texts, saved),
            (Some(texts), Why::PageHidden) => run::hand_over(store, id, texts, saved),
            (Some(texts), _) => run::commit(store, id, texts, saved),
            (None, Why::PageHidden) => {}
            (None, _) => run::left(store, id),
        }
    }

    /// What a commit sends: one save carries both texts, so committing the role
    /// never sends a stale name. `None` = there is nothing to commit.
    ///
    /// An empty name is never sent. Leaving the field refuses it (a toast, the
    /// old name stays); otherwise the operator is retyping it, so it stays as
    /// typed and a role typed in the row goes with the newest name.
    fn typed(self, why: Why) -> Option<Texts> {
        if !self.has_drafts() {
            return None;
        }
        let (name, role) = (self.name.value(), self.role.value());
        if !name.is_empty() {
            return Some((name, role));
        }
        let id = self.id;
        let pending = self.store.desired(id).map(|(name, _)| name);
        let newest = pending.clone().unwrap_or_else(|| self.saved().0);
        if why == Why::FieldLeft {
            leptos::logging::log!("nameplate {id}: the name is empty; the old one stays");
            self.store
                .notify("Meno nesmie byť prázdne.".to_string(), "error");
            self.name.draft.set(pending);
        } else {
            leptos::logging::log!("nameplate {id}: the name is empty; kept as typed");
            if self.role.draft.with_untracked(Option::is_none) {
                return None;
            }
        }
        Some((newest, role))
    }

    /// Zobraziť. A phone may not blur the field on a button tap (iOS
    /// Safari), so the row commits its drafts first; the store then puts
    /// the plate on air at once, or once its newest texts are saved.
    pub(super) fn show(self) {
        self.commit(Why::FieldLeft);
        self.store.show_saved(self.id);
    }

    /// A row field lost the focus: commit the row, unless the field was only
    /// MOVED.
    ///
    /// #871 review: a reorder (another operator, Companion, this page's ↑ / ↓
    /// or drag) moves the row with `insertBefore`, which drops the focus of
    /// the field being typed in, and the browser fires `blur` on the way.
    /// Whether rows are moving is read NOW, in the blur handler
    /// ([`rows_moving`]); the decision waits for the focus restore of
    /// `focus::keep_focus` (this task is queued after it). A blur during a
    /// move whose field holds the focus again was only a move and commits
    /// nothing (the text stays a draft). Any other blur commits: a field still
    /// active outside a move lost the WINDOW's focus (alt-tab, OBS, another
    /// tab), whatever the browser's `hasFocus()` says at that moment; a field
    /// that is no longer active was left (Tab, a click elsewhere, Enter). A
    /// field whose row is gone commits nothing ([`Self::leave`] did).
    pub(super) fn commit_on_leave(self, field: Element) {
        let id = self.id;
        let moving = rows_moving();
        leptos::task::spawn_local(async move {
            if !field.is_connected() || self.name.draft.is_disposed() {
                leptos::logging::log!("nameplate {id}: its row is gone; nothing to save");
                return;
            }
            match field_blur(moving, &field) {
                Blur::Moved => {
                    leptos::logging::log!("nameplate {id}: the field was moved, not left")
                }
                Blur::Away => self.commit(Why::FocusAway),
                Blur::Left => self.commit(Why::FieldLeft),
            }
        });
    }

    /// The row leaves the list (runs in `on_cleanup`, before the row's
    /// signals are disposed). An editor output switch (the store's slug is
    /// not the row's any more): the plate still exists and the PATCH is
    /// id-scoped, so the drafts are committed and the store carries on
    /// without the row. Otherwise the plate was deleted
    /// elsewhere: typed text the server does not have is reported, and the
    /// plate's saves are forgotten (they could only be answered 404).
    pub(super) fn leave(self) {
        let id = self.id;
        if self.store.output_slug.get_untracked() != self.slug.get_value() {
            self.commit(Why::RowTaken);
            return;
        }
        if self.has_drafts() && (self.name.value(), self.role.value()) != self.saved() {
            leptos::logging::log!("nameplate {id}: deleted with an unsaved text");
            self.store.notify(DELETED_UNSAVED.to_string(), "error");
        }
        self.store.drop_saves(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_with_no_draft_stands_on_the_pending_text_not_the_older_listed_one() {
        // A row rebuilt while a save of its plate waits: the list still has
        // the server's older name, the controller the newest committed one.
        assert_eq!(
            base_text(Some("Nová".to_string()), "Starý".to_string()),
            "Nová"
        );
    }

    #[test]
    fn a_pending_empty_text_wins_over_the_listed_one() {
        // A role cleared and committed, its save still pending: the field
        // shows it empty, so a later commit of the row does not put the
        // listed role back.
        assert_eq!(base_text(Some(String::new()), "pastor".to_string()), "");
    }

    #[test]
    fn a_field_with_no_draft_stands_on_the_listed_text_when_nothing_is_pending() {
        assert_eq!(base_text(None, "Starý".to_string()), "Starý");
    }
}
