//! What is opened and chosen in the editor, and the one question before unsaved
//! values are lost (#787).
//!
//! Every choice counts up. What wants to choose something when its answer comes
//! (a new element, a new scene) takes a ticket before it asks and chooses only
//! while no other choice was made: a late answer never wins over a newer choice,
//! nor over a question or a dialog that is open by then (#1142).

use leptos::prelude::*;

use super::StreamEditorCtx;
use crate::state::page_history::Page;

/// The counter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionIntent {
    seq: u64,
}

impl SelectionIntent {
    /// Record a new local selection intent; returns its ticket.
    pub fn bump(&mut self) -> u64 {
        self.seq = self.seq.wrapping_add(1);
        self.seq
    }

    /// True when no newer intent was recorded since `ticket` was issued.
    pub fn is_current(&self, ticket: u64) -> bool {
        self.seq == ticket
    }
}

impl StreamEditorCtx {
    /// `then` at once, or after the question when it would lose values that
    /// nobody saved. Every way that drops the draft goes through here.
    pub(super) fn without_draft(self, then: impl Fn() + Send + Sync + 'static) {
        if !untrack(|| self.draft_has_work()) {
            return then();
        }
        let more = match self.sending.get_untracked() {
            0 => "",
            _ => "Nahrávanie súborov sa zastaví.",
        };
        let words = "Zahodiť neuložené zmeny prvku?";
        self.talk.ask_with(words, more, "Zahodiť", then);
    }

    /// Whether an answer that comes now may open something by itself: a question
    /// of its own would take the place of one that is open.
    pub(super) fn may_open(self) -> bool {
        untrack(|| self.boxes()) == 0
    }

    /// Open a scene, with its first element chosen so that its values are seen.
    pub fn select_scene(self, scene_id: i64) {
        self.watches.set(false);
        if self.selected_scene.get_untracked() == Some(scene_id) {
            return;
        }
        self.without_draft(move || {
            self.let_go_of_element();
            self.selected_scene.set(Some(scene_id));
            let first = untrack(|| {
                self.scene(scene_id, |scene| {
                    let is_ours = scene.shared_from.is_none();
                    scene.elements.first().filter(|_| is_ours).map(|one| one.id)
                })
            });
            if let Some(first) = first.flatten() {
                self.take_element(first);
            }
        });
    }

    /// No scene is open any more. Nothing is asked: whoever calls it has asked,
    /// or the scene is gone.
    pub fn close_scene(self) {
        self.let_go_of_element();
        self.selected_scene.set(None);
    }

    /// Back to the lists of a phone.
    pub fn leave_scene(self) {
        self.watches.set(false);
        self.without_draft(move || self.close_scene());
    }

    /// Choose an element. False when the question about the one before it is
    /// open; the element is chosen with the answer then.
    pub fn select_element(self, element_id: i64) -> bool {
        if self.selected_element.get_untracked() == Some(element_id) {
            return true;
        }
        if untrack(|| self.draft_has_work()) {
            self.without_draft(move || self.take_element(element_id));
            return false;
        }
        self.take_element(element_id);
        true
    }

    /// Its stored values become the draft in the same step, so a finger that goes
    /// on moving on the picture moves this element and not the one before.
    pub(super) fn take_element(self, element_id: i64) {
        if let Some(stored) = untrack(|| self.stored_props(element_id)) {
            self.bump_selection();
            self.draft.set(stored);
            self.selected_element.set(Some(element_id));
            self.prop_error.set(None);
        }
    }

    /// No element is chosen any more (Escape and a press beside them all); the
    /// scene stays open.
    pub fn deselect_element(self) {
        if self.selected_element.get_untracked().is_some() {
            self.without_draft(move || {
                self.let_go_of_element();
                leptos::logging::log!("stream editor: no element is selected");
            });
        }
    }

    /// The raw reset, and the ticket of this choice.
    pub(super) fn let_go_of_element(self) -> u64 {
        let ticket = self.bump_selection();
        self.selected_element.set(None);
        self.prop_error.set(None);
        ticket
    }

    /// Record a new choice; returns its ticket.
    pub(super) fn bump_selection(self) -> u64 {
        self.selection.try_update_value(|s| s.bump()).unwrap_or(0)
    }

    /// No choice was made since `ticket` was given.
    pub(super) fn selection_is_current(self, ticket: u64) -> bool {
        self.selection
            .try_with_value(|s| s.is_current(ticket))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_ticket_is_current() {
        let mut s = SelectionIntent::default();
        let t = s.bump();
        assert!(s.is_current(t));
    }

    #[test]
    fn a_newer_intent_invalidates_an_older_ticket() {
        let mut s = SelectionIntent::default();
        let add = s.bump();
        let pick = s.bump();
        assert!(!s.is_current(add), "late add response must not select");
        assert!(s.is_current(pick));
    }

    #[test]
    fn tickets_are_strictly_increasing() {
        let mut s = SelectionIntent::default();
        let a = s.bump();
        let b = s.bump();
        assert!(b > a);
    }

    #[test]
    fn default_state_is_not_current_for_a_future_ticket() {
        let s = SelectionIntent::default();
        assert!(!s.is_current(1));
        assert!(s.is_current(0));
    }
}
