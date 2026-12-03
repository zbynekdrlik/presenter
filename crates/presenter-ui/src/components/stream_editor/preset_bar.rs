//! Composition presets in the editor (#1022): the preset bar at the top of the
//! Scény tab and the scene-reference actions.
//!
//! The editor EDITS one preset (`ctx.preset`) and never puts anything on air by
//! choosing it: only „Prepnúť všetky výstupy“ switches the outputs. A new
//! preset is made from the edited one and LINKS all its scenes; a linked scene
//! is read-only here („zdieľaná z …“) until „Upraviť samostatne“ makes an own
//! copy, which „Znova zdieľať“ drops again.

use leptos::prelude::*;
use presenter_core::{StreamPresetSummary, StreamSceneDef};
use serde::Serialize;

use super::output_paths::def_path;
use super::StreamEditorCtx;

const PRESETS_PATH: &str = "/stream/api/presets";

/// The def of `slug` as `preset` shows it (`None` = the active preset).
pub(super) fn def_path_for(slug: &str, preset: Option<i64>) -> String {
    match preset {
        Some(id) => format!("{}?preset={id}", def_path(slug)),
        None => def_path(slug),
    }
}

fn preset_path(id: i64) -> String {
    format!("{PRESETS_PATH}/{id}")
}

fn scene_ref_path(preset: i64, scene: i64) -> String {
    format!("{PRESETS_PATH}/{preset}/scenes/{scene}")
}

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

/// The option text of a preset: its name, marked when it is on air.
pub fn preset_label(preset: &StreamPresetSummary) -> String {
    if preset.is_active {
        format!("{} (naživo)", preset.name)
    } else {
        preset.name.clone()
    }
}

/// The delete question of an own scene; one that other presets link names
/// them, because it disappears there too.
pub fn delete_scene_question(shared_with: &[String]) -> String {
    if shared_with.is_empty() {
        "Zmazať túto scénu?".to_string()
    } else {
        format!(
            "Zmazať túto scénu? Zmizne aj z predvolieb, ktoré ju zdieľajú: {}.",
            shared_with.join(", ")
        )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreatePresetReq {
    name: String,
    from_preset_id: Option<i64>,
}

#[derive(Serialize)]
struct RenamePresetReq {
    name: String,
}

fn confirm(question: &str) -> bool {
    crate::utils::window::window()
        .confirm_with_message(question)
        .unwrap_or(false)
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

    fn edited_preset(self) -> Option<StreamPresetSummary> {
        let edited = self.preset.get_untracked()?;
        self.presets
            .with_untracked(|list| list.iter().find(|p| p.id == edited).cloned())
    }

    /// Reload the preset list; keep the edited preset while it exists (a
    /// deleted one falls back to the active preset and reloads the def).
    pub fn reload_presets(self) {
        leptos::task::spawn_local(async move {
            match crate::api::get_json::<Vec<StreamPresetSummary>>(PRESETS_PATH).await {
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
                Err(e) => self.show_toast(&format!("Načítanie predvolieb zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Edit another preset (nothing goes on air). Unsaved element edits ask
    /// first.
    pub fn select_preset(self, id: i64) -> bool {
        if self.preset.get_untracked() == Some(id) {
            return true;
        }
        if !self.confirm_discard_draft() {
            return false;
        }
        self.close_panel();
        self.preset.set(Some(id));
        self.def.set(None);
        self.refresh();
        true
    }

    /// „Prepnúť všetky výstupy“: every output shows the edited preset.
    pub fn switch_to_edited(self) {
        let Some(preset) = self.edited_preset() else {
            return;
        };
        if !confirm(&format!(
            "Prepnúť všetky výstupy na predvoľbu „{}“? Zmena pôjde hneď naživo.",
            preset.name
        )) {
            return;
        }
        leptos::task::spawn_local(async move {
            let path = format!("{}/switch", preset_path(preset.id));
            let body = serde_json::json!({});
            match crate::api::post_json_detail::<_, StreamPresetSummary>(&path, &body).await {
                Ok(_) => {
                    self.reload_presets();
                    self.refresh();
                    self.show_toast(
                        &format!("Všetky výstupy ukazujú „{}“.", preset.name),
                        "success",
                    );
                }
                Err(e) => self.show_toast(&format!("Prepnutie zlyhalo: {e}"), "error"),
            }
        });
    }

    /// A new preset from the edited one (all scenes linked), then edit it.
    pub fn create_preset(self, name: String) {
        let req = CreatePresetReq {
            name: name.trim().to_string(),
            from_preset_id: self.preset.get_untracked(),
        };
        leptos::task::spawn_local(async move {
            match crate::api::post_json_detail::<_, StreamPresetSummary>(PRESETS_PATH, &req).await {
                Ok(created) => {
                    self.presets.update(|list| list.push(created.clone()));
                    self.select_preset(created.id);
                    self.reload_presets();
                    self.show_toast(
                        "Predvoľba vytvorená. Nie je naživo, kým ju neprepnete.",
                        "success",
                    );
                }
                Err(e) => self.show_toast(&format!("Vytvorenie zlyhalo: {e}"), "error"),
            }
        });
    }

    pub fn rename_preset(self, name: String) {
        let Some(id) = self.preset.get_untracked() else {
            return;
        };
        let req = RenamePresetReq {
            name: name.trim().to_string(),
        };
        leptos::task::spawn_local(async move {
            match crate::api::patch_json_detail::<_, StreamPresetSummary>(&preset_path(id), &req)
                .await
            {
                Ok(_) => {
                    self.reload_presets();
                    self.show_toast("Predvoľba premenovaná.", "success");
                }
                Err(e) => self.show_toast(&format!("Premenovanie zlyhalo: {e}"), "error"),
            }
        });
    }

    pub fn delete_preset(self) {
        let Some(preset) = self.edited_preset() else {
            return;
        };
        if !confirm(&format!(
            "Zmazať predvoľbu „{}“ aj s jej vlastnými scénami?",
            preset.name
        )) {
            return;
        }
        leptos::task::spawn_local(async move {
            match crate::api::delete_detail(&preset_path(preset.id)).await {
                Ok(()) => {
                    self.reload_presets();
                    self.show_toast("Predvoľba zmazaná.", "success");
                }
                Err(e) => self.show_toast(&format!("Zmazanie zlyhalo: {e}"), "error"),
            }
        });
    }

    /// „Upraviť samostatne“: the linked scene becomes this preset's own copy.
    pub fn fork_scene(self, scene_id: i64) {
        let Some(preset) = self.preset.get_untracked() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let path = format!("{}/fork", scene_ref_path(preset, scene_id));
            let body = serde_json::json!({});
            match crate::api::post_json_detail::<_, StreamSceneDef>(&path, &body).await {
                Ok(_) => {
                    self.refresh();
                    self.show_toast("Scéna je teraz vlastná kópia tejto predvoľby.", "success");
                }
                Err(e) => self.show_toast(&format!("Kópia zlyhala: {e}"), "error"),
            }
        });
    }

    /// „Znova zdieľať“: drop the own copy, link the original again.
    pub fn reshare_scene(self, scene_id: i64) {
        let Some(preset) = self.preset.get_untracked() else {
            return;
        };
        if !confirm("Zahodiť vlastnú kópiu a znova použiť zdieľanú scénu?") {
            return;
        }
        if self.selected_scene.get_untracked() == Some(scene_id) {
            self.close_panel();
        }
        leptos::task::spawn_local(async move {
            let path = format!("{}/reshare", scene_ref_path(preset, scene_id));
            let body = serde_json::json!({});
            match crate::api::post_no_content(&path, &body).await {
                Ok(()) => {
                    self.refresh();
                    self.show_toast("Scéna je znova zdieľaná.", "success");
                }
                Err(e) => self.show_toast(&format!("Zdieľanie zlyhalo: {e}"), "error"),
            }
        });
    }

    /// „Odobrať z predvoľby“: drop a linked scene from the edited preset.
    pub fn unlink_scene(self, scene_id: i64) {
        let Some(preset) = self.preset.get_untracked() else {
            return;
        };
        if !confirm("Odobrať zdieľanú scénu z tejto predvoľby? Pôvodná scéna ostane.") {
            return;
        }
        leptos::task::spawn_local(async move {
            match crate::api::delete_detail(&scene_ref_path(preset, scene_id)).await {
                Ok(()) => {
                    self.refresh();
                    self.show_toast("Scéna odobratá z predvoľby.", "success");
                }
                Err(e) => self.show_toast(&format!("Odobratie zlyhalo: {e}"), "error"),
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum NameMode {
    Closed,
    New,
    Rename,
}

/// The preset bar (top of the Scény tab).
#[component]
pub fn PresetBar(ctx: StreamEditorCtx) -> impl IntoView {
    let mode = RwSignal::new(NameMode::Closed);
    let name = RwSignal::new(String::new());
    let live = move || ctx.editing_live();
    let options = move || {
        ctx.presets
            .get()
            .into_iter()
            .map(|p| {
                let id = p.id;
                let selected = move || ctx.preset.get() == Some(id);
                view! {
                    <option value=id.to_string() prop:selected=selected>{preset_label(&p)}</option>
                }
            })
            .collect_view()
    };
    let on_change = move |ev: leptos::ev::Event| {
        use wasm_bindgen::JsCast;
        let Some(select) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok())
        else {
            return;
        };
        let accepted = select
            .value()
            .parse::<i64>()
            .map(|id| ctx.select_preset(id))
            .unwrap_or(false);
        if !accepted {
            if let Some(id) = ctx.preset.get_untracked() {
                select.set_value(&id.to_string());
            }
        }
    };
    let open = move |m: NameMode| {
        let prefill = match m {
            NameMode::Rename => ctx.edited_preset().map(|p| p.name).unwrap_or_default(),
            _ => String::new(),
        };
        name.set(prefill);
        mode.set(m);
    };
    let on_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let value = name.get_untracked();
        if value.trim().is_empty() {
            ctx.show_toast("Názov predvoľby nesmie byť prázdny.", "error");
            return;
        }
        match mode.get_untracked() {
            NameMode::New => ctx.create_preset(value),
            NameMode::Rename => ctx.rename_preset(value),
            NameMode::Closed => {}
        }
        mode.set(NameMode::Closed);
    };
    view! {
        <section class="stream-editor__presets" data-role="stream-preset-bar">
            <label class="stream-editor__preset-select">
                <span>"Predvoľba"</span>
                <select data-role="stream-preset-select" on:change=on_change>
                    {options}
                </select>
            </label>
            <span
                class="stream-editor__preset-state"
                data-role="stream-preset-state"
                data-live=move || crate::utils::dom_attr::bool_attr(live())
            >
                {move || if live() {
                    "Naživo na všetkých výstupoch"
                } else {
                    "Nie je naživo — úpravy nič nemenia na výstupoch"
                }}
            </span>
            <button
                type="button"
                class="ui-button ui-button--primary"
                data-role="stream-preset-switch"
                prop:disabled=live
                on:click=move |_| ctx.switch_to_edited()
            >
                "Prepnúť všetky výstupy"
            </button>
            <button
                type="button"
                class="ui-button"
                data-role="stream-preset-new"
                title="Nová predvoľba, ktorá zdieľa všetky scény tejto"
                on:click=move |_| open(NameMode::New)
            >
                "Nová z tejto"
            </button>
            <button
                type="button"
                class="ui-button"
                data-role="stream-preset-rename"
                on:click=move |_| open(NameMode::Rename)
            >
                "Premenovať"
            </button>
            <button
                type="button"
                class="ui-button ui-button--danger"
                data-role="stream-preset-delete"
                prop:disabled=live
                title=move || if live() { "Predvoľbu, ktorá je naživo, nemožno zmazať" } else { "" }
                on:click=move |_| ctx.delete_preset()
            >
                "Zmazať"
            </button>
            <Show when=move || mode.get() != NameMode::Closed>
                <form
                    class="stream-editor__preset-form"
                    data-role="stream-preset-form"
                    on:submit=on_submit
                >
                    <input
                        type="text"
                        maxlength="100"
                        data-role="stream-preset-name"
                        placeholder="Názov predvoľby"
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
                    />
                    <button
                        type="submit"
                        class="ui-button ui-button--primary"
                        data-role="stream-preset-name-save"
                    >
                        {move || if mode.get() == NameMode::New { "Vytvoriť" } else { "Uložiť" }}
                    </button>
                    <button
                        type="button"
                        class="ui-button"
                        data-role="stream-preset-name-cancel"
                        on:click=move |_| mode.set(NameMode::Closed)
                    >
                        "Zrušiť"
                    </button>
                </form>
            </Show>
        </section>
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

    #[test]
    fn the_def_path_names_the_preset_and_the_live_preset_is_marked() {
        assert_eq!(def_path_for("pre", None), "/stream/api/outputs/pre/def");
        assert_eq!(
            def_path_for("pre", Some(3)),
            "/stream/api/outputs/pre/def?preset=3"
        );
        assert_eq!(preset_label(&preset(1, "SNV", true)), "SNV (naživo)");
        assert_eq!(preset_label(&preset(2, "PP", false)), "PP");
    }

    #[test]
    fn deleting_a_shared_scene_names_the_presets_that_lose_it() {
        assert_eq!(delete_scene_question(&[]), "Zmazať túto scénu?");
        assert_eq!(
            delete_scene_question(&["PP".to_string(), "Koncert".to_string()]),
            "Zmazať túto scénu? Zmizne aj z predvolieb, ktoré ju zdieľajú: PP, Koncert."
        );
    }
}
