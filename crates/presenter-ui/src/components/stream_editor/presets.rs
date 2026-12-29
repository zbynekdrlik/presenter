//! The presets of the stream (#1022): each says which scenes all outputs have.
//!
//! One preset is edited, and choosing it puts nothing on the stream: only
//! „Prepnúť všetky výstupy“ does. A new preset is made from the edited one and
//! shows the same scenes. Such a shared scene is changed only in the preset that
//! has it, until „Upraviť samostatne“ makes a copy; „Znova zdieľať“ drops it.

use leptos::prelude::*;
use presenter_api::stream::presets::{
    AddPreset, DeletePreset, ForkScene, ListPresets, NewPreset, PresetName, RenamePreset,
    ReshareScene, SwitchPreset, UnlinkScene,
};
use presenter_core::{StreamPresetSummary, STREAM_SCENE_NAME_MAX};

use super::StreamEditorCtx;
use crate::api::call::call;

/// The server caps their names like the names of scenes.
const PRESET_NAME_MAX: usize = STREAM_SCENE_NAME_MAX;

/// The preset to edit once the list is known: the current choice while it
/// still exists, else the active preset, else the first one.
pub fn preset_to_edit(current: Option<i64>, presets: &[StreamPresetSummary]) -> Option<i64> {
    if let Some(id) = current {
        if presets.iter().any(|p| p.id == id) {
            return Some(id);
        }
    }
    presets
        .iter()
        .find(|p| p.is_active)
        .or_else(|| presets.first())
        .map(|p| p.id)
}

/// Whether a def read for `fetched` shows the preset `now` (both `None` = the
/// active preset, so `None` and the active preset's id are the same def).
pub fn same_preset_def(
    fetched: Option<i64>,
    now: Option<i64>,
    presets: &[StreamPresetSummary],
) -> bool {
    let active = presets.iter().find(|p| p.is_active).map(|p| p.id);
    fetched.or(active) == now.or(active)
}

impl StreamEditorCtx {
    /// Whether the edited preset is the one on air (tracked).
    pub fn editing_live(self) -> bool {
        let edited = self.preset.get();
        self.presets
            .with(|list| list.iter().any(|p| p.is_active && Some(p.id) == edited))
    }

    /// [`Self::editing_live`] for event handlers (untracked).
    pub fn editing_live_untracked(self) -> bool {
        let edited = self.preset.get_untracked();
        self.presets
            .with_untracked(|list| list.iter().any(|p| p.is_active && Some(p.id) == edited))
    }

    /// The name of the preset that is on the stream, while another one is edited
    /// (tracked).
    pub fn other_live_preset(self) -> Option<String> {
        if self.editing_live() {
            return None;
        }
        self.presets.with(|list| {
            let live = list.iter().find(|p| p.is_active);
            live.map(|p| p.name.clone())
        })
    }

    /// The name of the edited preset (tracked); empty until the list came.
    pub fn preset_name(self) -> String {
        let edited = self.preset.get();
        self.presets.with(|list| {
            let edited = list.iter().find(|p| Some(p.id) == edited);
            edited.map_or(String::new(), |p| p.name.clone())
        })
    }

    fn edited_preset(self) -> Option<StreamPresetSummary> {
        let edited = self.preset.get_untracked()?;
        self.presets
            .with_untracked(|list| list.iter().find(|p| p.id == edited).cloned())
    }

    /// Reload the preset list; keep the edited preset while it exists (a
    /// deleted one falls back to the active preset and reloads the def).
    pub fn reload_presets(self) {
        leptos::task::spawn_local(async move {
            match call(ListPresets, (), ()).await {
                Ok(list) => {
                    let current = self.preset.get_untracked();
                    let next = preset_to_edit(current, &list);
                    self.presets.set(list);
                    if next != current {
                        self.preset.set(next);
                        // The first list names the active preset the editor
                        // already shows (`None`): that def stays, nothing is
                        // read again — also not for an output that is gone.
                        if !same_preset_def(current, next, &self.presets.get_untracked()) {
                            if current.is_some() {
                                self.def.set(None);
                            }
                            self.refresh();
                        }
                    }
                }
                Err(e) => self.talk.bad(format!("Načítanie predvolieb zlyhalo: {e}")),
            }
        });
    }

    /// Edit another preset; nothing goes on the stream.
    pub fn select_preset(self, id: i64) {
        if self.preset.get_untracked() == Some(id) {
            return;
        }
        self.without_draft(move || {
            self.close_scene();
            self.preset.set(Some(id));
            self.def.set(None);
            self.refresh();
        });
    }

    /// „Prepnúť všetky výstupy“: every output shows the edited preset.
    pub fn switch_to_edited(self) {
        let Some(preset) = self.edited_preset() else {
            return;
        };
        let question = format!("Prepnúť všetky výstupy na predvoľbu „{}“?", preset.name);
        let effect = "Zmena pôjde hneď naživo.";
        self.talk.ask_with(question, effect, "Prepnúť", move || {
            self.switch_to(preset.clone())
        });
    }

    fn switch_to(self, preset: StreamPresetSummary) {
        leptos::task::spawn_local(async move {
            match call(SwitchPreset, preset.id, ()).await {
                Ok(_) => {
                    self.reload_presets();
                    self.refresh();
                    self.talk
                        .good(format!("Všetky výstupy ukazujú „{}“.", preset.name));
                }
                Err(e) => self.talk.bad(format!("Prepnutie zlyhalo: {e}")),
            }
        });
    }

    /// A new preset from the edited one, with the same scenes; then edit it.
    pub fn new_preset(self) {
        self.talk
            .ask_name_within(PRESET_NAME_MAX, "Nová predvoľba", "", move |name| {
                self.create_preset(name);
            });
    }

    fn create_preset(self, name: String) {
        let preset = NewPreset {
            name,
            from_preset_id: self.preset.get_untracked(),
        };
        leptos::task::spawn_local(async move {
            match call(AddPreset, (), preset).await {
                Ok(created) => {
                    self.presets.update(|list| list.push(created.clone()));
                    let opens = self.may_open();
                    if opens {
                        self.select_preset(created.id);
                    }
                    self.reload_presets();
                    self.talk.good(match opens {
                        true => "Predvoľba vytvorená. Naživo pôjde, až keď na ňu prepneš výstupy.",
                        false => "Predvoľba vytvorená, otvoríš ju v zozname predvolieb.",
                    });
                }
                Err(e) => self.talk.bad(format!("Vytvorenie zlyhalo: {e}")),
            }
        });
    }

    pub fn rename_preset(self) {
        let Some(preset) = self.edited_preset() else {
            return;
        };
        self.talk.ask_name_within(
            PRESET_NAME_MAX,
            "Premenovať predvoľbu",
            &preset.name,
            move |name| self.send_preset_name(preset.id, name),
        );
    }

    fn send_preset_name(self, id: i64, name: String) {
        leptos::task::spawn_local(async move {
            match call(RenamePreset, id, PresetName { name }).await {
                Ok(_) => {
                    self.reload_presets();
                    self.talk.good("Predvoľba premenovaná.");
                }
                Err(e) => self.talk.bad(format!("Premenovanie zlyhalo: {e}")),
            }
        });
    }

    pub fn delete_preset(self) {
        let Some(preset) = self.edited_preset() else {
            return;
        };
        let question = format!(
            "Zmazať predvoľbu „{}“ aj s jej vlastnými scénami?",
            preset.name
        );
        let effect = "Toto sa nedá vrátiť.";
        self.talk.ask_with(question, effect, "Zmazať", move || {
            self.send_preset_delete(preset.id);
        });
    }

    fn send_preset_delete(self, id: i64) {
        leptos::task::spawn_local(async move {
            match call(DeletePreset, id, ()).await {
                Ok(()) => {
                    // Its scenes are gone with it, the open one too, unless
                    // another preset is edited by now.
                    if self.preset.get_untracked() == Some(id) {
                        self.close_scene();
                    }
                    self.reload_presets();
                    self.talk.good("Predvoľba zmazaná.");
                }
                Err(e) => self.talk.bad(format!("Zmazanie zlyhalo: {e}")),
            }
        });
    }

    /// „Upraviť samostatne“: the linked scene becomes this preset's own copy.
    pub fn fork_scene(self, scene_id: i64) {
        let Some(preset) = self.preset.get_untracked() else {
            return;
        };
        leptos::task::spawn_local(async move {
            match call(ForkScene, (preset, scene_id), ()).await {
                Ok(copy) => {
                    let was_open = self.selected_scene.get_untracked() == Some(scene_id);
                    let is_here = self.reload_def().await;
                    let open = self.selected_scene.get_untracked();
                    // Another scene may have been opened meanwhile.
                    let is_still = open.is_none_or(|open| open == scene_id);
                    if is_here && was_open && is_still && self.may_open() {
                        self.select_scene(copy.id);
                    }
                    self.talk
                        .good("Scéna je teraz vlastná kópia tejto predvoľby.");
                }
                Err(e) => self.talk.bad(format!("Kópia zlyhala: {e}")),
            }
        });
    }

    /// „Znova zdieľať“: drop the own copy, link the original again.
    pub fn reshare_scene(self, scene_id: i64) {
        let Some(preset) = self.preset.get_untracked() else {
            return;
        };
        let question = "Zahodiť vlastnú kópiu a znova použiť zdieľanú scénu?";
        self.talk.ask(question, "Zahodiť", move || {
            self.send_reshare(preset, scene_id);
        });
    }

    fn send_reshare(self, preset: i64, scene_id: i64) {
        if self.selected_scene.get_untracked() == Some(scene_id) {
            self.close_scene();
        }
        leptos::task::spawn_local(async move {
            match call(ReshareScene, (preset, scene_id), ()).await {
                Ok(()) => {
                    self.refresh();
                    self.talk.good("Scéna je znova zdieľaná.");
                }
                Err(e) => self.talk.bad(format!("Zdieľanie zlyhalo: {e}")),
            }
        });
    }

    /// „Odobrať z predvoľby“: drop a linked scene from the edited preset.
    pub fn unlink_scene(self, scene_id: i64) {
        let Some(preset) = self.preset.get_untracked() else {
            return;
        };
        let question = "Odobrať zdieľanú scénu z tejto predvoľby?";
        let effect = "Pôvodná scéna ostane.";
        self.talk.ask_with(question, effect, "Odobrať", move || {
            self.send_unlink(preset, scene_id);
        });
    }

    fn send_unlink(self, preset: i64, scene_id: i64) {
        if self.selected_scene.get_untracked() == Some(scene_id) {
            self.close_scene();
        }
        leptos::task::spawn_local(async move {
            match call(UnlinkScene, (preset, scene_id), ()).await {
                Ok(()) => {
                    self.refresh();
                    self.talk.good("Scéna odobratá z predvoľby.");
                }
                Err(e) => self.talk.bad(format!("Odobratie zlyhalo: {e}")),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: i64, name: &str, active: bool) -> StreamPresetSummary {
        StreamPresetSummary {
            id,
            name: name.to_string(),
            is_active: active,
            position: id as i32,
        }
    }

    #[test]
    fn the_active_preset_and_none_are_the_same_def() {
        let list = [preset(1, "SNV", true), preset(2, "PP", false)];
        assert!(same_preset_def(None, Some(1), &list));
        assert!(same_preset_def(Some(1), None, &list));
        assert!(same_preset_def(Some(2), Some(2), &list));
        assert!(!same_preset_def(None, Some(2), &list));
        assert!(!same_preset_def(Some(1), Some(2), &list));
        // No list yet: only the same id is the same def.
        assert!(same_preset_def(None, None, &[]));
        assert!(!same_preset_def(None, Some(1), &[]));
    }

    #[test]
    fn the_edited_preset_survives_until_it_is_gone() {
        let list = vec![preset(1, "SNV", true), preset(2, "PP", false)];
        assert_eq!(preset_to_edit(None, &list), Some(1));
        assert_eq!(preset_to_edit(Some(2), &list), Some(2));
        assert_eq!(preset_to_edit(Some(9), &list), Some(1));
        assert_eq!(preset_to_edit(Some(9), &[preset(4, "X", false)]), Some(4));
        assert_eq!(preset_to_edit(Some(9), &[]), None);
    }
}
