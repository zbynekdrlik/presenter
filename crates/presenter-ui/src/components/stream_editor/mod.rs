//! Stream-graphics operator editor (`/ui/stream`) — component tree + shared
//! state (epic #718, ADR 0009; PR-6 #713).
//!
//! v1 skeleton per the epic architecture: base scenes as clickable COLUMNS
//! (exclusive activation), an OVERLAY row (independent on/off toggles), plus
//! add / remove / rename / reorder. Element CRUD + property panel is #714;
//! preview iframe + assets are #715 — NOT here.
//!
//! Talks to the `/stream/api/*` REST surface (#707) via the generic
//! `crate::api::*_json` helpers and reflects live state through the generic
//! `/live/ws` client (`crate::ws::passive`, wired in the page). The
//! request DTOs below are the write-side payloads (camelCase, matching the
//! server's `router/stream.rs`); the response types come from `presenter-core`.

pub mod canvas_overlay;
pub mod def_sync;
pub mod editor_assets;
pub mod editor_fonts;
pub mod editor_nameplates;
pub mod editor_panel;
pub mod editor_preview;
pub mod editor_scenes;
pub mod editor_tabs;
pub mod element_form;
pub mod font_faces;
pub mod frame_math;
pub mod gesture;
pub mod number_field;
pub mod output_manage;
pub mod output_paths;
mod output_switch;
pub mod percent_input;
pub mod playback_fields;
pub mod playback_status;
pub mod preset_bar;
pub mod prop_error;
pub mod props_access;
pub mod selection_intent;
pub mod text_style_form;
pub mod transition_choice;

use leptos::prelude::*;
use presenter_core::{
    Frame, SceneKind, StreamElementDef, StreamElementProps, StreamFont, StreamOutputDef,
    StreamOutputSummary, StreamPresetSummary, StreamSceneDef, StreamShowState,
};
use serde::Serialize;

use self::editor_tabs::EditorTab;
use self::output_paths::{
    active_scene_path, output_path, overlay_path, scenes_order_path, scenes_path,
};
use self::prop_error::PropError;
use self::props_access::with_frame_mut;
use self::selection_intent::SelectionIntent;
use crate::components::nameplates::NameplateStore;

/// The default output slug — the editor opens this one unless a `?output=` param
/// / `localStorage` value selects another (#785). Before #785 the editor was
/// hard-wired to it; now it is only the DEFAULT, and every output-scoped path
/// builder takes `StreamEditorCtx.output_slug` instead.
pub const DEFAULT_OUTPUT_SLUG: &str = "stream";

/// Toast auto-hide delay, matching the settings page's 4200 ms.
pub const TOAST_HIDE_MS: u32 = 4_200;

// ---- Client write DTOs (camelCase, mirroring router/stream.rs) -------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetActiveSceneReq {
    scene_id: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetOverlayReq {
    active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateSceneReq {
    name: String,
    kind: SceneKind,
    /// #1022: the preset being edited owns the new scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    preset_id: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameSceneReq {
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReorderReq {
    ids: Vec<i64>,
    /// #1022: the order is the edited preset's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    preset_id: Option<i64>,
}

#[derive(Serialize)]
struct ElementOrderReq {
    ids: Vec<i64>,
}

/// LAYER-level (kind-level) transition PATCH body (#752). Exactly one field is
/// `Some` per call — the other is skipped so the server leaves it unchanged.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KindTransitionReq {
    #[serde(skip_serializing_if = "Option::is_none")]
    base_transition_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overlay_transition_ms: Option<u32>,
}

/// Derive the show-state (active base + active overlays + revision) implied by
/// a freshly-fetched def — used to seed the local `active` signal on load /
/// refetch. Activation events update `active` directly afterwards.
pub fn show_state_from_def(def: &StreamOutputDef) -> StreamShowState {
    StreamShowState {
        active_scene_id: def.active_scene_id,
        active_overlay_ids: def
            .scenes
            .iter()
            .filter(|s| s.kind == SceneKind::Overlay && s.is_active)
            .map(|s| s.id)
            .collect(),
        config_revision: def.config_revision,
    }
}

/// The show-state of an output whose def has not loaded yet (nothing active).
pub fn empty_show_state() -> StreamShowState {
    StreamShowState {
        active_scene_id: None,
        active_overlay_ids: Vec::new(),
        config_revision: 0,
    }
}

/// Shared editor state, threaded (by value — every field is a `Copy` signal)
/// into each sub-component. `def` is the full configuration; `active` is the
/// live show-state (base + overlays). The toast triple mirrors the settings
/// page's `ToastHandle`.
#[derive(Clone, Copy)]
pub struct StreamEditorCtx {
    /// The output currently being edited (#785). Every output-scoped path builder
    /// reads this instead of the `DEFAULT_OUTPUT_SLUG` constant; the header
    /// switcher changes it via [`Self::switch_output`].
    pub output_slug: RwSignal<String>,
    /// The list of outputs for the header switcher (`GET /stream/api/outputs`).
    pub outputs: RwSignal<Vec<StreamOutputSummary>>,
    /// The visible editor area — Scény / Menovky / Písma (#829). Every panel
    /// stays mounted; switching only changes which one is shown.
    pub tab: RwSignal<EditorTab>,
    pub def: RwSignal<Option<StreamOutputDef>>,
    pub active: RwSignal<StreamShowState>,
    pub toast_msg: RwSignal<String>,
    pub toast_visible: RwSignal<bool>,
    pub toast_state: RwSignal<String>,
    /// The scene currently opened for element authoring (#714). `None` = the
    /// element panel is closed.
    pub selected_scene: RwSignal<Option<i64>>,
    /// The element currently opened in the property form (#714). `None` = no
    /// element selected (list only).
    pub selected_element: RwSignal<Option<i64>>,
    /// Inline validation error for the property form — the server's 422 message
    /// (#714), tagged with the element whose save failed (#787 reopen), so a late
    /// error never shows under another element. `None` = no error.
    pub prop_error: RwSignal<Option<PropError>>,
    /// The SINGLE working copy of the selected element's props (#777). Both the
    /// property form and the canvas overlay read/write it, and the preview push
    /// mirrors it into the output iframe so the preview equals the real output.
    /// Kept as a bare props signal (not `Option`) so the property sub-forms'
    /// `RwSignal<StreamElementProps>` prop type stays unchanged.
    pub draft: RwSignal<StreamElementProps>,
    /// Which element `draft` currently holds. `None` ⇒ no element selected: the
    /// canvas draws no handles and the preview override is cleared.
    pub draft_element_id: RwSignal<Option<i64>>,
    /// Uploaded web-font faces (#778): the picker's extra families + the upload
    /// panel's list. Loaded on mount and after each upload/delete.
    pub fonts: RwSignal<Vec<StreamFont>>,
    /// #779: the selected output's plate list, the plate on air and the live
    /// song (the Menovky panel). The store is shared with the operator's
    /// Menovky view (#871, `components/nameplates`); it reads `output_slug`, so
    /// an output switch reloads it for the new output.
    pub plates: NameplateStore,
    /// #787 reopen: monotonic local selection-intent counter. Every selection
    /// change bumps it; an async action that selects on completion
    /// (`add_element`) applies its selection only if its ticket is still current.
    pub selection: StoredValue<SelectionIntent>,
    /// #1022: every composition preset (`GET /stream/api/presets`).
    pub presets: RwSignal<Vec<StreamPresetSummary>>,
    /// #1022: the preset whose scenes the editor shows and edits (`None`
    /// until the list loaded = the active one). Never what is on air: only
    /// „Prepnúť“ switches the outputs (`preset_bar.rs`).
    pub preset: RwSignal<Option<i64>>,
}

impl StreamEditorCtx {
    /// Show a transient toast, hidden by the page after `TOAST_HIDE_MS`.
    pub fn show_toast(self, msg: &str, variant: &str) {
        show_editor_toast(
            self.toast_msg,
            self.toast_visible,
            self.toast_state,
            msg,
            variant,
        );
    }

    /// Re-fetch the full def and reseed `active` from it. Called on mount, after
    /// every config write, and on a `StreamConfigChanged` with a newer revision.
    pub fn refresh(self) {
        leptos::task::spawn_local(async move {
            self.reload_def().await;
        });
    }

    /// Awaitable core of [`Self::refresh`] — refetch the def + reseed `active`.
    /// Used where a follow-up action must SEQUENCE after the def is present
    /// (e.g. `add_element` selecting the freshly-created element). Returns
    /// whether a def was installed (false on a fetch error or when the operator
    /// switched output meanwhile — the follow-up must then not run).
    async fn reload_def(self) -> bool {
        let slug = self.output_slug.get_untracked();
        let preset = self.preset.get_untracked();
        let result =
            crate::api::get_json::<StreamOutputDef>(&preset_bar::def_path_for(&slug, preset)).await;
        // #787: the operator may have switched output while this fetch was in
        // flight — never install (or complain about) another output's def.
        // #1022: the same for a switch of the edited preset.
        let current = self.output_slug.get_untracked();
        let same_preset = self.presets.with_untracked(|list| {
            preset_bar::same_preset_def(preset, self.preset.get_untracked(), list)
        });
        if current != slug || !same_preset {
            leptos::logging::log!(
                "stream editor: dropping def response for {slug:?} (now editing {current:?})"
            );
            return false;
        }
        match result {
            Ok(def) => {
                // #787 reopen: a refetch started before a newer write must not
                // roll the def back; a def at least this new is already there.
                // #1022: a preset that is not on air keeps its revision on a
                // write, so the revision orders nothing there.
                if self.editing_live_untracked()
                    && !self
                        .def
                        .with_untracked(|cur| def_sync::should_install(cur.as_ref(), &def))
                {
                    leptos::logging::log!(
                        "stream editor: dropping stale def revision {} for {slug:?}",
                        def.config_revision
                    );
                    return true;
                }
                self.active.set(show_state_from_def(&def));
                self.def.set(Some(def));
                true
            }
            Err(e) => {
                self.show_toast(&format!("Načítanie zlyhalo: {e}"), "error");
                false
            }
        }
    }

    /// The currently-selected output slug (untracked — for use in handlers).
    pub fn slug(self) -> String {
        self.output_slug.get_untracked()
    }

    /// Exclusive base activation; `None` clears the base (transparent). The
    /// returned show-state is applied directly (activation does not bump
    /// `config_revision`, so no def refetch is needed).
    pub fn activate_base(self, scene_id: Option<i64>) {
        let slug = self.slug();
        leptos::task::spawn_local(async move {
            let req = SetActiveSceneReq { scene_id };
            let path = active_scene_path(&slug);
            match crate::api::put_json::<_, StreamShowState>(&path, &req).await {
                Ok(state) => self.apply_active_for(&slug, state),
                Err(e) => self.show_toast(&format!("Aktivácia zlyhala: {e}"), "error"),
            }
        });
    }

    /// Toggle one overlay on/off (independent of the base + other overlays).
    pub fn toggle_overlay(self, scene_id: i64, active: bool) {
        let slug = self.slug();
        leptos::task::spawn_local(async move {
            let req = SetOverlayReq { active };
            let path = overlay_path(&slug, scene_id);
            match crate::api::put_json::<_, StreamShowState>(&path, &req).await {
                Ok(state) => self.apply_active_for(&slug, state),
                Err(e) => self.show_toast(&format!("Overlay zlyhal: {e}"), "error"),
            }
        });
    }

    /// Apply an activation response only while `slug` is still the output being
    /// edited (#787) — a late response must not paint another output's show-state.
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

    /// Create a base/overlay scene, then refetch the def.
    pub fn add_scene(self, name: String, kind: SceneKind) {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            self.show_toast("Názov scény nesmie byť prázdny.", "error");
            return;
        }
        leptos::task::spawn_local(async move {
            let req = CreateSceneReq {
                name: trimmed,
                kind,
                preset_id: self.preset.get_untracked(),
            };
            let path = scenes_path(&self.output_slug.get_untracked());
            match crate::api::post_json::<_, StreamSceneDef>(&path, &req).await {
                Ok(_) => {
                    self.refresh();
                    self.show_toast("Scéna pridaná.", "success");
                }
                Err(e) => self.show_toast(&format!("Pridanie zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Delete a scene (native confirm dialog first), then refetch the def.
    pub fn delete_scene(self, id: i64) {
        // #1022: a scene other presets link disappears there too — say where.
        let shared_with = self
            .def
            .get_untracked()
            .and_then(|d| {
                d.scenes
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.shared_with.clone())
            })
            .unwrap_or_default();
        let question = preset_bar::delete_scene_question(&shared_with);
        let confirmed = crate::utils::window::window()
            .confirm_with_message(&question)
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        leptos::task::spawn_local(async move {
            match crate::api::delete(&scene_path(id)).await {
                Ok(()) => {
                    if self.selected_scene.get_untracked() == Some(id) {
                        self.close_panel();
                    }
                    self.refresh();
                    self.show_toast("Scéna zmazaná.", "success");
                }
                Err(e) => self.show_toast(&format!("Zmazanie zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Rename a scene, then refetch the def.
    pub fn rename_scene(self, id: i64, name: String) {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            self.show_toast("Názov scény nesmie byť prázdny.", "error");
            return;
        }
        leptos::task::spawn_local(async move {
            let req = RenameSceneReq { name: trimmed };
            match crate::api::patch_json::<_, StreamSceneDef>(&scene_path(id), &req).await {
                Ok(_) => {
                    self.refresh();
                    self.show_toast("Premenované.", "success");
                }
                Err(e) => self.show_toast(&format!("Premenovanie zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Move a scene one step within its own kind (base or overlay). The server
    /// reorder endpoint wants the FULL id set for the output and re-assigns
    /// positions per-kind by list order, so we send base ids ++ overlay ids
    /// with the one swap applied.
    pub fn move_scene(self, id: i64, up: bool) {
        let Some(def) = self.def.get_untracked() else {
            return;
        };
        let mut base: Vec<i64> = kind_ids(&def, SceneKind::Base);
        let mut overlay: Vec<i64> = kind_ids(&def, SceneKind::Overlay);
        let list = if base.contains(&id) {
            &mut base
        } else {
            &mut overlay
        };
        let Some(pos) = list.iter().position(|x| *x == id) else {
            return;
        };
        let target = if up {
            match pos.checked_sub(1) {
                Some(t) => t,
                None => return,
            }
        } else if pos + 1 < list.len() {
            pos + 1
        } else {
            return;
        };
        list.swap(pos, target);
        let mut ids = base;
        ids.extend(overlay);
        leptos::task::spawn_local(async move {
            let req = ReorderReq {
                ids,
                preset_id: self.preset.get_untracked(),
            };
            let path = scenes_order_path(&self.output_slug.get_untracked());
            match crate::api::put_no_content(&path, &req).await {
                Ok(()) => self.refresh(),
                Err(e) => self.show_toast(&format!("Zmena poradia zlyhala: {e}"), "error"),
            }
        });
    }

    /// Set the LAYER-level (kind-level) scene transition for a whole layer
    /// (#752): `ms` is the crossfade in milliseconds, `0` = cut. Applies to ALL
    /// base scene switches (`SceneKind::Base`) or ALL overlay on/off toggles
    /// (`SceneKind::Overlay`). A config write, so it refetches the def.
    pub fn set_kind_transition(self, kind: SceneKind, ms: u32) {
        let req = match kind {
            SceneKind::Base => KindTransitionReq {
                base_transition_ms: Some(ms),
                overlay_transition_ms: None,
            },
            SceneKind::Overlay => KindTransitionReq {
                base_transition_ms: None,
                overlay_transition_ms: Some(ms),
            },
        };
        leptos::task::spawn_local(async move {
            let path = output_path(&self.output_slug.get_untracked());
            match crate::api::patch_json::<_, StreamOutputSummary>(&path, &req).await {
                Ok(_) => {
                    self.refresh();
                    self.show_toast("Prechod uložený.", "success");
                }
                Err(e) => self.show_toast(&format!("Uloženie prechodu zlyhalo: {e}"), "error"),
            }
        });
    }

    // ---- Element authoring (#714) -----------------------------------------
    // Selection changes (`select_scene`, `close_panel`, `select_element`,
    // `deselect_element`, …) live in `selection_intent.rs`.

    /// Seed the shared draft from an element's stored props (called by the form's
    /// selection Effect). Sets both the working copy and its element id.
    pub fn seed_draft(self, element_id: i64, props: StreamElementProps) {
        self.draft.set(props);
        self.draft_element_id.set(Some(element_id));
    }

    /// Overwrite the draft's `Frame` (used by the canvas overlay + numeric fields).
    pub fn set_draft_frame(self, frame: Frame) {
        self.draft.update(|p| with_frame_mut(p, |fr| *fr = frame));
    }

    /// True when the draft differs from the stored props of its element — the
    /// unsaved-changes signal (switch guard). UNTRACKED (called from handlers).
    pub fn draft_is_dirty(self) -> bool {
        self.draft_dirty_impl(false)
    }

    /// Reactive sibling of [`Self::draft_is_dirty`] for the Save button's
    /// unsaved indicator (TRACKS `draft` / `draft_element_id` / `def`).
    pub fn draft_is_dirty_reactive(self) -> bool {
        self.draft_dirty_impl(true)
    }

    fn draft_dirty_impl(self, tracked: bool) -> bool {
        let id = if tracked {
            self.draft_element_id.get()
        } else {
            self.draft_element_id.get_untracked()
        };
        let Some(id) = id else {
            return false;
        };
        let def = if tracked {
            self.def.get()
        } else {
            self.def.get_untracked()
        };
        let Some(def) = def else {
            return false;
        };
        let stored = def
            .scenes
            .iter()
            .flat_map(|s| &s.elements)
            .find(|e| e.id == id)
            .map(|e| e.props.clone());
        let draft = if tracked {
            self.draft.get()
        } else {
            self.draft.get_untracked()
        };
        match stored {
            Some(s) => s != draft,
            None => false,
        }
    }

    /// Create an element on a scene with the given default props, then refetch
    /// the def INLINE (so the new element is present) and select it.
    ///
    /// #787 reopen: the current element is released FIRST (through the dirty
    /// guard — declining keeps it and creates nothing), so no stale form stays
    /// editable while the create is in flight, and the late response selects
    /// the new element only if the operator made no other selection meanwhile.
    pub fn add_element(self, scene_id: i64, props: StreamElementProps) {
        if !self.confirm_discard_draft() {
            return;
        }
        let ticket = self.bump_selection();
        self.selected_element.set(None);
        self.draft_element_id.set(None);
        self.prop_error.set(None);
        leptos::task::spawn_local(async move {
            match crate::api::post_json_detail::<StreamElementProps, StreamElementDef>(
                &elements_path(scene_id),
                &props,
            )
            .await
            {
                Ok(created) => {
                    // Select it only if its def was installed (not after an
                    // output switch mid-flight, #787) and no newer local
                    // selection happened while the create was in flight.
                    let installed = self.reload_def().await;
                    if installed && self.selection_is_current(ticket) {
                        self.prop_error.set(None);
                        self.selected_element.set(Some(created.id));
                    } else if installed {
                        leptos::logging::log!(
                            "stream editor: not selecting created element {} (selection changed meanwhile)",
                            created.id
                        );
                    }
                    self.show_toast("Prvok pridaný.", "success");
                }
                Err(e) => self.show_toast(&format!("Pridanie prvku zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Delete an element (native confirm first), then refetch the def.
    pub fn delete_element(self, element_id: i64) {
        let confirmed = crate::utils::window::window()
            .confirm_with_message("Zmazať tento prvok?")
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        leptos::task::spawn_local(async move {
            match crate::api::delete(&element_path(element_id)).await {
                Ok(()) => {
                    if self.selected_element.get_untracked() == Some(element_id) {
                        self.bump_selection();
                        self.selected_element.set(None);
                        self.draft_element_id.set(None);
                    }
                    self.reload_def().await;
                    self.show_toast("Prvok zmazaný.", "success");
                }
                Err(e) => self.show_toast(&format!("Zmazanie prvku zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Move an element one step in z-order within its scene. The server reorder
    /// endpoint wants the FULL element-id set for the scene, so read the def,
    /// list the scene's elements in order, swap the one pair, send them all.
    pub fn move_element(self, element_id: i64, up: bool) {
        let Some(def) = self.def.get_untracked() else {
            return;
        };
        let Some(scene) = def
            .scenes
            .iter()
            .find(|s| s.elements.iter().any(|e| e.id == element_id))
        else {
            return;
        };
        let scene_id = scene.id;
        let mut ids: Vec<i64> = scene.elements.iter().map(|e| e.id).collect();
        let Some(pos) = ids.iter().position(|x| *x == element_id) else {
            return;
        };
        let target = if up {
            match pos.checked_sub(1) {
                Some(t) => t,
                None => return,
            }
        } else if pos + 1 < ids.len() {
            pos + 1
        } else {
            return;
        };
        ids.swap(pos, target);
        leptos::task::spawn_local(async move {
            let req = ElementOrderReq { ids };
            match crate::api::put_no_content(&elements_order_path(scene_id), &req).await {
                Ok(()) => self.refresh(),
                Err(e) => self.show_toast(&format!("Zmena poradia prvku zlyhala: {e}"), "error"),
            }
        });
    }

    /// PATCH the selected element's props (explicit Save). On a 422 the server
    /// message is rendered inline (`prop_error`) and the def is left unchanged;
    /// on success the def is refetched.
    pub fn save_props(self, element_id: i64, props: StreamElementProps) {
        leptos::task::spawn_local(async move {
            match crate::api::patch_json_detail::<StreamElementProps, StreamElementDef>(
                &element_path(element_id),
                &props,
            )
            .await
            {
                Ok(saved) => {
                    // #787 reopen: apply the saved element locally at once, so
                    // the draft is clean the moment the save succeeded (not only
                    // after the refetch below lands).
                    self.def.try_update(|d| {
                        if let Some(d) = d.as_mut() {
                            def_sync::apply_saved_element(d, &saved);
                        }
                    });
                    self.clear_prop_error_of(element_id);
                    self.refresh();
                    self.show_toast("Uložené.", "success");
                }
                Err(e) => self.set_prop_error(element_id, &e),
            }
        });
    }

    // ---- Uploaded web fonts (#778) ----------------------------------------

    /// Re-fetch the uploaded font faces into `fonts` (mount + after upload/delete).
    pub fn reload_fonts(self) {
        leptos::task::spawn_local(async move {
            match crate::api::get_json::<Vec<StreamFont>>("/stream/api/fonts").await {
                Ok(list) => self.fonts.set(list),
                Err(e) => self.show_toast(&format!("Načítanie fontov zlyhalo: {e}"), "error"),
            }
        });
    }

    /// Delete one font face (native confirm first), then reload the list. A
    /// server 409 (the last face of an in-use family) surfaces as a toast.
    pub fn delete_font(self, id: i64) {
        let confirmed = crate::utils::window::window()
            .confirm_with_message("Zmazať tento font?")
            .unwrap_or(false);
        if !confirmed {
            return;
        }
        leptos::task::spawn_local(async move {
            match crate::api::delete_detail(&format!("/stream/fonts/{id}")).await {
                Ok(()) => {
                    self.reload_fonts();
                    self.show_toast("Font zmazaný.", "success");
                }
                Err(e) => self.show_toast(&format!("Zmazanie fontu zlyhalo: {e}"), "error"),
            }
        });
    }

    /// The DISTINCT uploaded font families (sorted) — the picker's extra options
    /// beyond the built-in whitelist.
    pub fn font_families(self) -> Vec<String> {
        let mut fams: Vec<String> = self
            .fonts
            .get()
            .into_iter()
            .map(|f| f.family)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        fams.sort();
        fams
    }

    /// The uploaded weights available for `family` (sorted ascending) — used to
    /// turn the weight control into a `<select>` for an uploaded family.
    pub fn weights_for_family(self, family: &str) -> Vec<u16> {
        let mut ws: Vec<u16> = self
            .fonts
            .get()
            .into_iter()
            .filter(|f| f.family == family)
            .map(|f| f.weight)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        ws.sort_unstable();
        ws
    }
}

/// The editor toast from its three signals: [`StreamEditorCtx::show_toast`],
/// and the plate store's toast callback, which is built before the ctx exists
/// (#871).
pub fn show_editor_toast(
    text: RwSignal<String>,
    visible: RwSignal<bool>,
    state: RwSignal<String>,
    msg: &str,
    variant: &str,
) {
    state.set(variant.to_string());
    text.set(msg.to_string());
    visible.set(true);
}

/// Scene ids of one kind, in current (def) order.
fn kind_ids(def: &StreamOutputDef, kind: SceneKind) -> Vec<i64> {
    def.scenes
        .iter()
        .filter(|s| s.kind == kind)
        .map(|s| s.id)
        .collect()
}

fn scene_path(id: i64) -> String {
    format!("/stream/api/scenes/{id}")
}

fn elements_path(scene_id: i64) -> String {
    format!("/stream/api/scenes/{scene_id}/elements")
}

fn elements_order_path(scene_id: i64) -> String {
    format!("/stream/api/scenes/{scene_id}/elements/order")
}

fn element_path(id: i64) -> String {
    format!("/stream/api/elements/{id}")
}
