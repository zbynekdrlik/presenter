//! The store's side of the plate saves (#871). They go as every other text of
//! the pages (`state/saves.rs`); here is where they are kept, and what a plate
//! has besides: the [`PlateSave`] each row reads (its „neuložené" marker, the
//! texts it may stop holding as drafts, the newest texts it stands on while
//! busy), and a Zobraziť that waits for the save.

use std::future::Future;

use leptos::prelude::*;
use presenter_api::stream::nameplates::{EditNameplate, ListNameplates, PlateText};
use presenter_core::Nameplate;

use super::save_rules::{toast, Settle, Texts};
use super::NameplateStore;
use crate::api::call::{call_within, send};
use crate::api::ApiError;
use crate::state::saves::run::{self, Kept, Looked, SavesOf, LOOK_WITHIN_MS};
use crate::state::saves::{End, SaveOutcome, Sending, Step};

/// What a row reads about its plate's saves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlateSave {
    /// A save failed and the newest texts are not saved yet: „neuložené".
    pub unsaved: bool,
    /// The newest settle, numbered so a row applies each one once.
    pub settled: Option<(u64, Settle)>,
    /// The plate's newest committed texts while it is busy, `None` when idle:
    /// what a field with no draft shows and commits. The plate list can be
    /// OLDER while a save is pending (a row rebuilt by an editor output switch
    /// there and back).
    pub desired: Option<Texts>,
}

impl Kept for NameplateStore {
    type Key = i64;
    type Text = Texts;
    type Answer = Nameplate;

    const WHAT: &'static str = "nameplate";
    const MAY_GO_BESIDE: bool = true;

    fn saves(self) -> SavesOf<Self> {
        self.saves
    }

    fn send(
        self,
        id: i64,
        (primary_text, secondary_text): Texts,
    ) -> impl Future<Output = Result<Nameplate, ApiError>> + 'static {
        let text = PlateText {
            primary_text,
            secondary_text,
        };
        send(EditNameplate, id, text)
    }

    fn look(self, id: i64) -> Option<impl Future<Output = Looked<Texts>> + 'static> {
        // Only a listed plate looks: a failed save of another one gives up.
        let slug = self.output_slug.get_untracked();
        Some(async move {
            let plates = call_within(ListNameplates, slug, (), LOOK_WITHIN_MS).await?;
            let plate = plates.into_iter().find(|plate| plate.id == id);
            Ok(plate.map(|plate| (plate.primary_text, plate.secondary_text)))
        })
    }

    /// Whether plate `id` is in the list the page shows (the current
    /// output's): a row holds its typed text.
    fn is_held(self, id: i64) -> bool {
        self.plates
            .try_with_untracked(|list| list.iter().any(|p| p.id == id))
            .unwrap_or(false)
    }

    /// The saved plate goes into the local list at once, before the list is
    /// read again. The answer of a forgotten save changes nothing: a new list
    /// generation for it would drop the reading its plate's end started (a 404).
    fn taken(self, id: i64, sent: Sending<Texts>, saved: Nameplate) -> Option<Step<Texts>> {
        let step = self
            .saves
            .try_update_value(|saves| saves.finish(id, sent.token, SaveOutcome::Saved, true))
            .flatten()?;
        self.next_gen();
        self.plates.update(|list| {
            if let Some(plate) = list.iter_mut().find(|p| p.id == saved.id) {
                *plate = saved;
            }
        });
        Some(step)
    }

    fn changed(self, id: i64, step: &Step<Texts>, error: Option<&ApiError>) {
        let has_failed =
            step.waits_after_failure || matches!(step.end, Some(End::Gone | End::Lost));
        let is_over = has_failed || step.end.is_some();
        let was_waiting = is_over && self.waiting_show.try_get_value().flatten() == Some(id);
        if was_waiting {
            self.drop_waiting_show();
        }
        if let Some(message) = toast(step, error, has_failed && was_waiting) {
            self.notify(message, "error");
        }
        let settle = self
            .saves
            .try_with_value(|saves| Settle::of(saves, id, step.end.as_ref()));
        self.update_view(id, settle.flatten());
        if was_waiting && !has_failed {
            leptos::logging::log!("nameplate {id}: saved; shown now");
            self.show_person(id);
        }
        if step.end.is_some() {
            self.reload_list();
        }
    }
}

impl NameplateStore {
    /// What row `id` reads about its plate's saves (tracked).
    pub fn save_state(self, id: i64) -> PlateSave {
        self.save_views
            .try_with(|views| views.get(&id).cloned())
            .flatten()
            .unwrap_or_default()
    }

    /// The newest texts committed for plate `id` while it is busy, as its
    /// row reads them (tracked); `None` when idle.
    pub fn pending_texts(self, id: i64) -> Option<Texts> {
        self.save_views
            .try_with(|views| views.get(&id).and_then(|view| view.desired.clone()))
            .flatten()
    }

    /// The newest texts committed for plate `id`, while it is busy.
    pub fn desired(self, id: i64) -> Option<Texts> {
        self.saves
            .try_with_value(|saves| saves.newest(id).cloned())
            .flatten()
    }

    /// Zobraziť on plate `id`: on air now when nothing of the plate is busy,
    /// else once its newest texts are saved. The row commits first
    /// (`RowSave::show`).
    pub fn show_saved(self, id: i64) {
        if self.desired(id).is_none() {
            self.show_person(id);
            return;
        }
        leptos::logging::log!("nameplate {id}: goes on air once its save is through");
        self.waiting_show.set_value(Some(id));
        run::go(self, id);
    }

    /// Forget plate `id`'s saves: its row left a list that no longer has
    /// it (deleted elsewhere). A later answer is dropped silently.
    pub fn drop_saves(self, id: i64) {
        self.saves.update_value(|saves| saves.forget(id));
        if self.waiting_show.get_value() == Some(id) {
            self.drop_waiting_show();
        }
        self.update_view(id, None);
    }

    /// Bring row `id`'s [`PlateSave`] up to date (notifies only on a change).
    fn update_view(self, id: i64, settle: Option<Settle>) {
        let (unsaved, desired) = self
            .saves
            .try_with_value(|saves| (saves.failures(id) > 0, saves.newest(id).cloned()))
            .unwrap_or_default();
        self.save_views.maybe_update(|views| {
            let view = views.entry(id).or_default();
            let before = view.clone();
            view.unsaved = unsaved;
            view.desired = desired;
            if let Some(settle) = settle {
                let last = view.settled.as_ref().map_or(0, |(number, _)| *number);
                view.settled = Some((last + 1, settle));
            }
            *view != before
        });
    }
}
