//! What is done with an element of the opened scene: a new one, its place over
//! the others, its end, and its values stored (#714).

use leptos::prelude::*;
use presenter_api::stream::scenes::{AddElement, DeleteElement, EditElement, OrderElements};
use presenter_api::stream::Order;
use presenter_core::{StreamElementProps, StreamOutputDef};

use super::{def_sync, one_step, StreamEditorCtx};
use crate::api::call::call;

fn revision_of(def: &StreamOutputDef) -> u64 {
    def.config_revision
}

impl StreamEditorCtx {
    /// A new element on a scene; it is chosen when it is there.
    ///
    /// #787: what is chosen now is let go first, so no form is written in while
    /// the new element is on its way; and when something else was chosen
    /// meanwhile, that stays.
    pub fn add_element(self, scene_id: i64, props: StreamElementProps) {
        self.without_draft(move || {
            let props = props.clone();
            let ticket = self.let_go_of_element();
            leptos::task::spawn_local(async move {
                match call(AddElement, scene_id, props).await {
                    Ok(created) => {
                        let is_here = self.reload_def().await;
                        if is_here && self.selection_is_current(ticket) {
                            self.take_element(created.id);
                        } else if is_here {
                            leptos::logging::log!(
                                "stream editor: not selecting created element {} (selection changed meanwhile)",
                                created.id
                            );
                        }
                        self.talk.good("Prvok pridaný.");
                    }
                    Err(e) => self.talk.bad(format!("Pridanie prvku zlyhalo: {e}")),
                }
            });
        });
    }

    pub fn delete_element(self, element_id: i64) {
        self.talk.ask("Zmazať tento prvok?", "Zmazať", move || {
            leptos::task::spawn_local(async move {
                match call(DeleteElement, element_id, ()).await {
                    Ok(()) => {
                        if self.selected_element.get_untracked() == Some(element_id) {
                            self.let_go_of_element();
                        }
                        self.reload_def().await;
                        self.talk.good("Prvok zmazaný.");
                    }
                    Err(e) => self.talk.bad(format!("Zmazanie prvku zlyhalo: {e}")),
                }
            });
        });
    }

    /// One place in the list of its scene; a later one lies over the earlier.
    /// The server wants the ids of all elements of the scene.
    pub fn move_element(self, element_id: i64, earlier: bool) {
        let moved = self.def.with_untracked(|def| {
            let scene = def.as_ref()?.scenes.iter().find(|scene| {
                let mut elements = scene.elements.iter();
                elements.any(|element| element.id == element_id)
            })?;
            let ids = scene.elements.iter().map(|element| element.id).collect();
            Some((scene.id, one_step(ids, element_id, earlier)?))
        });
        let Some((scene_id, ids)) = moved else {
            return;
        };
        leptos::task::spawn_local(async move {
            match call(OrderElements, scene_id, Order { ids }).await {
                Ok(()) => self.refresh(),
                Err(e) => self.talk.bad(format!("Zmena poradia prvku zlyhala: {e}")),
            }
        });
    }

    /// „Uložiť“. What the server refuses is said at the form and nothing is
    /// changed.
    pub fn save_draft(self) {
        let Some(element_id) = self.selected_element.get_untracked() else {
            return;
        };
        let props = self.draft.get_untracked();
        let revision = |def: &Option<_>| def.as_ref().map(revision_of);
        let sent_at = self.def.with_untracked(revision).unwrap_or_default();
        leptos::task::spawn_local(async move {
            match call(EditElement, element_id, props).await {
                Ok(saved) => {
                    // #787: here at once, so the draft is clean from the moment
                    // it is stored and not only when the def comes.
                    self.def.try_update(|def| {
                        if let Some(def) = def.as_mut() {
                            def_sync::apply_saved_element(def, &saved, sent_at);
                        }
                    });
                    self.clear_prop_error_of(element_id);
                    self.refresh();
                    self.talk.good("Uložené.");
                }
                Err(e) => self.set_prop_error(element_id, &e),
            }
        });
    }
}
