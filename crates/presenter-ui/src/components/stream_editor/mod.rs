//! The editor of the stream's graphics (`/ui/stream`, ADR 0009): what it edits
//! and what it asks the server for. The page is `pages/stream_editor.rs`.
//!
//! One output is edited at a time and, in it, the scenes of one preset. What is
//! on the stream comes over `/live/ws`; everything else is read anew after each
//! change. The chosen element has one working copy, the draft: the form, the
//! picture and the frames in it all show that one.

pub mod areas;
pub mod bar;
pub mod canvas_overlay;
pub mod choice;
pub mod def_sync;
mod drive_folder;
pub mod element_form;
pub mod element_list;
pub mod elements;
pub mod fields;
pub mod file_key;
pub mod font_faces;
pub mod fonts;
pub mod frame_math;
pub mod gesture;
pub mod image_picker;
pub mod lies_over;
pub mod on_air;
pub mod output_dialog;
mod output_page;
pub mod outputs;
pub mod plates;
pub mod playback_fields;
pub mod playback_status;
pub mod presets;
pub mod prop_error;
pub mod props_access;
mod remembered;
pub mod scene_list;
pub mod scene_view;
pub mod scenes;
pub mod selection_intent;
pub mod text_style_form;
pub mod transition_choice;
mod uploaded;
mod uploaded_files;
mod uploaded_list;
mod uploads;

use leptos::prelude::*;
use presenter_api::stream::outputs::{InPreset, ReadOutput};
use presenter_core::{
    Frame, SceneKind, StreamElementProps, StreamFont, StreamOutputDef, StreamOutputSummary,
    StreamPresetSummary, StreamSceneDef, StreamShowState,
};

use self::areas::{initial_area, Area};
use self::outputs::{initial_output_slug, OutputForm};
use self::prop_error::PropError;
use self::props_access::{default_element_props, with_frame_mut};
use self::selection_intent::SelectionIntent;
use crate::api::call::call;
use crate::components::nameplates::NameplateStore;
use crate::components::talk::Talk;
use crate::state::on_now::OnNow;
use crate::state::read::NOT_READ;

/// The output that is opened when neither the address nor this browser names one.
pub const DEFAULT_OUTPUT_SLUG: &str = "stream";

/// What is on the output as its fresh def says it. Later events change the
/// signal `active` directly.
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

/// An output whose def has not come yet: nothing is on it.
pub fn empty_show_state() -> StreamShowState {
    StreamShowState {
        active_scene_id: None,
        active_overlay_ids: Vec::new(),
        config_revision: 0,
    }
}

/// What every part of the editor shares; each field is a `Copy` signal.
#[derive(Clone, Copy)]
pub struct StreamEditorCtx {
    /// What the page says and asks.
    pub talk: Talk,
    /// It is a phone: the lists, and over them the scene that was opened.
    pub phone: RwSignal<bool>,
    /// The menu that a phone shows as a sheet (`choice.rs`).
    pub sheet: RwSignal<Option<&'static str>>,
    /// The dialog in which an output gets its name.
    pub output_form: OutputForm,
    /// The dialog in which a picture is chosen (`image_picker.rs`).
    pub picks_image: RwSignal<bool>,
    /// Scény, Menovky or Písma. All three stay in the page.
    pub area: RwSignal<Area>,

    /// The edited output (#785). Every request of an output names it.
    pub output_slug: RwSignal<String>,
    pub outputs: RwSignal<Vec<StreamOutputSummary>>,
    /// #1022: every preset, and the one whose scenes are edited (`None` until
    /// the list came = the one on the stream). Choosing one puts nothing on the
    /// stream: only „Prepnúť všetky výstupy“ does.
    pub presets: RwSignal<Vec<StreamPresetSummary>>,
    pub preset: RwSignal<Option<i64>>,

    pub def: RwSignal<Option<StreamOutputDef>>,
    /// Why the def could not be read, while there is none.
    pub def_failed: RwSignal<Option<String>>,
    pub active: RwSignal<StreamShowState>,
    /// The large picture shows what is on the stream instead of the scene.
    pub watches: RwSignal<bool>,

    pub selected_scene: RwSignal<Option<i64>>,
    /// The chosen element; `draft` holds its values.
    pub selected_element: RwSignal<Option<i64>>,
    /// What the server refused of the element it names (#714, #787).
    pub prop_error: RwSignal<Option<PropError>>,
    /// The working copy of the chosen element (#777); without one it means
    /// nothing.
    pub draft: RwSignal<StreamElementProps>,
    /// How many times „Vrátiť“ took the draft back: what goes on with it ends too.
    pub restored: RwSignal<u32>,
    /// So many lists of the draft wait for files that are being sent (#1202).
    pub sending: RwSignal<usize>,
    /// #787: every choice counts, so an answer that comes late chooses nothing
    /// over a newer one.
    pub selection: StoredValue<SelectionIntent>,

    /// The uploaded fonts (#778).
    pub fonts: RwSignal<Vec<StreamFont>>,
    /// The nameplates of the edited output, the same list as the operator's
    /// (#871). It reads `output_slug` itself.
    pub plates: NameplateStore,
}

impl StreamEditorCtx {
    pub fn new(on_now: OnNow, talk: Talk) -> Self {
        let output_slug = RwSignal::new(initial_output_slug());
        Self {
            talk,
            phone: RwSignal::new(false),
            sheet: RwSignal::new(None),
            output_form: OutputForm::default(),
            picks_image: RwSignal::new(false),
            area: RwSignal::new(initial_area()),
            output_slug,
            outputs: RwSignal::new(Vec::new()),
            presets: RwSignal::new(Vec::new()),
            preset: RwSignal::new(None),
            def: RwSignal::new(None),
            def_failed: RwSignal::new(None),
            active: RwSignal::new(empty_show_state()),
            watches: RwSignal::new(false),
            selected_scene: RwSignal::new(None),
            selected_element: RwSignal::new(None),
            prop_error: RwSignal::new(None),
            draft: RwSignal::new(default_element_props("image")),
            restored: RwSignal::new(0),
            sending: RwSignal::new(0),
            selection: StoredValue::new(SelectionIntent::default()),
            fonts: RwSignal::new(Vec::new()),
            plates: NameplateStore::new(output_slug, on_now, talk),
        }
    }

    /// Everything the page shows, read for the first time or after the line was
    /// lost.
    pub fn load_all(self) {
        self.refresh();
        self.reload_outputs();
        self.reload_presets();
        self.plates.reload_list();
    }

    /// Read the def again: after every change made here, and when somebody else
    /// changed it.
    pub fn refresh(self) {
        leptos::task::spawn_local(async move {
            self.reload_def().await;
        });
    }

    /// [`Self::refresh`] for what has to wait for it. False when no def was
    /// taken: it failed, or the operator went to another output meanwhile.
    async fn reload_def(self) -> bool {
        let slug = self.output_slug.get_untracked();
        let preset = self.preset.get_untracked();
        self.def_failed.set(None);
        let result = call(ReadOutput, slug.clone(), InPreset { preset }).await;
        // #787, #1022: another output or another preset is edited by now.
        let current = self.output_slug.get_untracked();
        let same_preset = self.presets.with_untracked(|list| {
            presets::same_preset_def(preset, self.preset.get_untracked(), list)
        });
        if current != slug || !same_preset {
            leptos::logging::log!(
                "stream editor: dropping def response for {slug:?} (now editing {current:?})"
            );
            return false;
        }
        match result {
            Ok(def) => {
                // #787: an answer that is older than the last change here must
                // not undo it. #1022: a preset that is not on the stream keeps
                // its revision, so there it says nothing.
                let is_newer = self
                    .def
                    .with_untracked(|now| def_sync::should_install(now.as_ref(), &def));
                if self.editing_live_untracked() && !is_newer {
                    leptos::logging::log!(
                        "stream editor: dropping stale def revision {} for {slug:?}",
                        def.config_revision
                    );
                    return true;
                }
                self.active.set(show_state_from_def(&def));
                self.install(def);
                self.leave_what_is_gone();
                true
            }
            Err(e) => {
                if self.def.with_untracked(Option::is_some) {
                    self.talk.failed("Načítanie zlyhalo", &e);
                } else {
                    self.def_failed.set(Some(e.told(NOT_READ)));
                }
                false
            }
        }
    }

    /// The new def, and with it the values of the chosen element that nobody
    /// changed here (#1142).
    fn install(self, def: StreamOutputDef) {
        let stored = || {
            let chosen = self.selected_element.get_untracked()?;
            untrack(|| self.stored_props(chosen))
        };
        let was = stored();
        self.def.set(Some(def));
        let (Some(was), Some(now)) = (was, stored()) else {
            return;
        };
        let draft = self.draft.get_untracked();
        let next = def_sync::follow(&draft, &was, &now);
        if next != draft {
            self.draft.set(next);
        }
    }

    /// Somebody else may have deleted what is open here.
    fn leave_what_is_gone(self) {
        untrack(|| {
            let has_scene = |id| self.scene(id, |_| ()).is_some();
            let has_element = |id| self.stored_props(id).is_some();
            if self.selected_scene.get().is_some_and(|id| !has_scene(id)) {
                self.close_scene();
            } else if self
                .selected_element
                .get()
                .is_some_and(|id| !has_element(id))
            {
                self.let_go_of_element();
            }
        });
    }

    /// The edited output, for the requests.
    pub fn slug(self) -> String {
        self.output_slug.get_untracked()
    }

    /// What `read` finds on the scene `id`, tracked.
    pub fn scene<T>(self, id: i64, read: impl FnOnce(&StreamSceneDef) -> T) -> Option<T> {
        self.def.with(|def| {
            let scenes = def.iter().flat_map(|def| &def.scenes);
            scenes.into_iter().find(|scene| scene.id == id).map(read)
        })
    }

    /// The scenes of one kind, in their order.
    pub fn scenes_of(self, kind: SceneKind) -> Vec<i64> {
        self.def.with(|def| {
            def.as_ref()
                .map_or(Vec::new(), |def| ids_of_kind(def, kind))
        })
    }

    /// Whether the scene is on the stream.
    pub fn is_on(self, id: i64) -> bool {
        self.active.with(|active| {
            active.active_scene_id == Some(id) || active.active_overlay_ids.contains(&id)
        })
    }

    /// #1022: a scene of another preset, edited only there. The name of that
    /// preset.
    pub fn shared_from(self, id: i64) -> Option<String> {
        self.scene(id, |scene| {
            scene.shared_from.as_ref().map(|from| from.name.clone())
        })
        .flatten()
    }

    // ---- The draft -------------------------------------------------------

    /// What is stored of an element.
    pub fn stored_props(self, id: i64) -> Option<StreamElementProps> {
        self.def.with(|def| {
            let mut elements = def
                .iter()
                .flat_map(|def| &def.scenes)
                .flat_map(|scene| &scene.elements);
            elements
                .find(|element| element.id == id)
                .map(|element| element.props.clone())
        })
    }

    pub fn set_draft_frame(self, frame: Frame) {
        self.draft.update(|p| with_frame_mut(p, |fr| *fr = frame));
    }

    /// The draft is not what is stored, tracked.
    pub fn draft_is_dirty(self) -> bool {
        self.selected_element.get().is_some_and(|id| {
            self.stored_props(id)
                .is_some_and(|stored| self.draft.with(|draft| *draft != stored))
        })
    }

    /// Something would be lost with the draft: values that nobody saved, or files
    /// that are still on their way into it. Tracked.
    pub fn draft_has_work(self) -> bool {
        self.sending.get() > 0 || self.draft_is_dirty()
    }

    /// „Vrátiť“: the draft is what is stored again.
    pub fn restore_draft(self) {
        let Some(id) = self.selected_element.get_untracked() else {
            return;
        };
        if let Some(stored) = untrack(|| self.stored_props(id)) {
            self.draft.set(stored);
            self.clear_prop_error_of(id);
            self.restored.update(|times| *times += 1);
        }
    }
}

/// The scenes of one kind, in the order of the def.
fn ids_of_kind(def: &StreamOutputDef, kind: SceneKind) -> Vec<i64> {
    let scenes = def.scenes.iter().filter(|scene| scene.kind == kind);
    scenes.map(|scene| scene.id).collect()
}

/// `ids` with `id` one place earlier or later; `None` where it cannot go on.
fn one_step(mut ids: Vec<i64>, id: i64, earlier: bool) -> Option<Vec<i64>> {
    let from = ids.iter().position(|one| *one == id)?;
    let to = if earlier {
        from.checked_sub(1)?
    } else {
        from + 1
    };
    if to >= ids.len() {
        return None;
    }
    ids.swap(from, to);
    Some(ids)
}

#[cfg(test)]
mod tests {
    use super::one_step;

    #[test]
    fn one_step_changes_places_with_the_neighbour() {
        assert_eq!(one_step(vec![1, 2, 3], 2, true), Some(vec![2, 1, 3]));
        assert_eq!(one_step(vec![1, 2, 3], 2, false), Some(vec![1, 3, 2]));
    }

    #[test]
    fn at_the_end_of_the_list_there_is_no_step() {
        assert_eq!(one_step(vec![1, 2], 1, true), None);
        assert_eq!(one_step(vec![1, 2], 2, false), None);
        assert_eq!(one_step(vec![1, 2], 9, true), None);
    }
}
