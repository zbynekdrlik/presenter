//! What is done with a scene: on the stream and off it, a new one, its name, its
//! place, its end, and how the scenes of one kind change (#752).

use leptos::prelude::*;
use presenter_api::stream::outputs::{
    BaseScene, EditOutput, OutputEdit, Overlay, ShowOverlay, ShowScene,
};
use presenter_api::stream::scenes::{
    AddScene, DeleteScene, EditScene, NewScene, OrderScenes, SceneEdit, SceneOrder,
};
use presenter_core::{SceneKind, StreamShowState, STREAM_SCENE_NAME_MAX};

use super::{ids_of_kind, one_step, StreamEditorCtx};
use crate::api::call::call;

/// What is asked before a scene is deleted. The presets that show it too lose it
/// as well (#1022).
fn delete_question(name: &str) -> String {
    format!("Zmazať scénu „{name}“?")
}

fn delete_effect(shared_with: &[String]) -> String {
    if shared_with.is_empty() {
        return "Toto sa nedá vrátiť.".to_string();
    }
    format!(
        "Zmizne aj z predvolieb, ktoré ju zdieľajú: {}. Toto sa nedá vrátiť.",
        shared_with.join(", ")
    )
}

impl StreamEditorCtx {
    /// This base scene alone is on the stream; `None`: no base scene, the
    /// camera is seen through.
    pub fn activate_base(self, scene_id: Option<i64>) {
        let slug = self.slug();
        leptos::task::spawn_local(async move {
            match call(ShowScene, slug.clone(), BaseScene { scene_id }).await {
                Ok(state) => self.apply_active_for(&slug, state),
                Err(e) => self.talk.bad(format!("Zobrazenie zlyhalo: {e}")),
            }
        });
    }

    pub fn toggle_overlay(self, scene_id: i64, active: bool) {
        let slug = self.slug();
        leptos::task::spawn_local(async move {
            let at = (slug.clone(), scene_id);
            match call(ShowOverlay, at, Overlay { active }).await {
                Ok(state) => self.apply_active_for(&slug, state),
                Err(e) => self.talk.bad(format!("Zobrazenie zlyhalo: {e}")),
            }
        });
    }

    /// The mark before a scene's name, and the key beside its name: an overlay
    /// goes on and off, a base scene takes the place of the one before it.
    pub fn show_or_hide(self, id: i64, kind: SceneKind) {
        match kind {
            SceneKind::Base => self.activate_base(Some(id)),
            SceneKind::Overlay => self.toggle_overlay(id, !untrack(|| self.is_on(id))),
        }
    }

    /// The answer counts only while the output it is about is the edited one
    /// (#787).
    fn apply_active_for(self, slug: &str, state: StreamShowState) {
        let current = self.output_slug.get_untracked();
        if current == slug {
            self.active.set(state);
        } else {
            leptos::logging::log!(
                "stream editor: dropping show-state for {slug:?} (now editing {current:?})"
            );
        }
    }

    /// Ask for the name, make the scene and open it.
    pub fn new_scene(self, kind: SceneKind) {
        let title = match kind {
            SceneKind::Base => "Nová základná scéna",
            SceneKind::Overlay => "Nová prekryvná scéna",
        };
        self.talk
            .ask_name_within(STREAM_SCENE_NAME_MAX, title, "", move |name| {
                self.add_scene(name, kind)
            });
    }

    fn add_scene(self, name: String, kind: SceneKind) {
        let ticket = self.bump_selection();
        leptos::task::spawn_local(async move {
            let scene = NewScene {
                name,
                kind,
                preset_id: self.preset.get_untracked(),
            };
            match call(AddScene, self.slug(), scene).await {
                Ok(added) => {
                    let is_here = self.reload_def().await;
                    if is_here && self.selection_is_current(ticket) {
                        self.select_scene(added.id);
                    }
                    self.talk.good("Scéna pridaná.");
                }
                Err(e) => self.talk.bad(format!("Pridanie zlyhalo: {e}")),
            }
        });
    }

    pub fn rename_scene(self, id: i64) {
        let now = untrack(|| self.scene(id, |scene| scene.name.clone())).unwrap_or_default();
        self.talk.ask_name_within(
            STREAM_SCENE_NAME_MAX,
            "Premenovať scénu",
            &now,
            move |name| {
                let edit = SceneEdit {
                    name: Some(name),
                    ..SceneEdit::default()
                };
                leptos::task::spawn_local(async move {
                    match call(EditScene, id, edit).await {
                        Ok(_) => {
                            self.refresh();
                            self.talk.good("Premenované.");
                        }
                        Err(e) => self.talk.bad(format!("Premenovanie zlyhalo: {e}")),
                    }
                });
            },
        );
    }

    pub fn delete_scene(self, id: i64) {
        let Some((name, shared_with)) =
            untrack(|| self.scene(id, |scene| (scene.name.clone(), scene.shared_with.clone())))
        else {
            return;
        };
        let (question, effect) = (delete_question(&name), delete_effect(&shared_with));
        self.talk.ask_with(question, effect, "Zmazať", move || {
            leptos::task::spawn_local(async move {
                match call(DeleteScene, id, ()).await {
                    Ok(()) => {
                        if self.selected_scene.get_untracked() == Some(id) {
                            self.close_scene();
                        }
                        self.refresh();
                        self.talk.good("Scéna zmazaná.");
                    }
                    Err(e) => self.talk.bad(format!("Zmazanie zlyhalo: {e}")),
                }
            });
        });
    }

    /// One place up or down among the scenes of its kind. The server wants the
    /// ids of all scenes of the output.
    pub fn move_scene(self, id: i64, earlier: bool) {
        let ids = self.def.with_untracked(|def| {
            let def = def.as_ref()?;
            let base = ids_of_kind(def, SceneKind::Base);
            let overlay = ids_of_kind(def, SceneKind::Overlay);
            let (base, overlay) = if base.contains(&id) {
                (one_step(base, id, earlier)?, overlay)
            } else {
                (base, one_step(overlay, id, earlier)?)
            };
            Some([base, overlay].concat())
        });
        let Some(ids) = ids else {
            return;
        };
        leptos::task::spawn_local(async move {
            let order = SceneOrder {
                ids,
                preset_id: self.preset.get_untracked(),
            };
            match call(OrderScenes, self.slug(), order).await {
                Ok(()) => self.refresh(),
                Err(e) => self.talk.bad(format!("Zmena poradia zlyhala: {e}")),
            }
        });
    }

    /// How long the scenes of one kind change into each other (#752); 0 = a cut.
    pub fn set_kind_transition(self, kind: SceneKind, ms: u32) {
        let mut edit = OutputEdit::default();
        match kind {
            SceneKind::Base => edit.base_transition_ms = Some(Some(ms)),
            SceneKind::Overlay => edit.overlay_transition_ms = Some(Some(ms)),
        }
        leptos::task::spawn_local(async move {
            match call(EditOutput, self.slug(), edit).await {
                Ok(_) => {
                    self.refresh();
                    self.talk.good("Prechod uložený.");
                }
                Err(e) => self.talk.bad(format!("Uloženie prechodu zlyhalo: {e}")),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_scene_names_it_and_the_presets_that_lose_it() {
        assert_eq!(delete_question("Verš"), "Zmazať scénu „Verš“?");
        assert_eq!(delete_effect(&[]), "Toto sa nedá vrátiť.");
        assert_eq!(
            delete_effect(&["PP".to_string(), "Koncert".to_string()]),
            "Zmizne aj z predvolieb, ktoré ju zdieľajú: PP, Koncert. Toto sa nedá vrátiť."
        );
    }
}
