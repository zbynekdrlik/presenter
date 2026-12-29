//! Menovky, the nameplates of the edited output (#779). The list is the one that
//! the operator's page has too (`components/nameplates`, #871). Here it has a
//! picture beside it, in which a plate can be played without the stream seeing
//! it, and a key that makes the scene with a nameplate when the output has none.

use leptos::prelude::*;
use presenter_api::stream::outputs::{Overlay, ShowOverlay};
use presenter_api::stream::scenes::{AddElement, AddScene, DeleteScene, NewScene};
use presenter_core::{
    ActiveNameplate, SceneKind, StreamElementProps, StreamOutputDef, StreamSceneDef,
};
use wasm_bindgen::JsCast;

use super::areas::Area;
use super::output_page::{post_to_frame, preview_base, OutputPage};
use super::props_access::default_element_props;
use super::StreamEditorCtx;
use crate::api::call::call;
use crate::components::icon::{icon, PLUS};
use crate::components::nameplates::plate_list::{
    LooseNameplate, NameplateAddForm, NameplateRows, NameplateSongRow, RowOptions, ToPreview,
};
use crate::components::stream::nameplate_preview::serialize_message;

/// Only this output has keys on the Stream Deck (#870).
const ON_STREAM_DECK: &str = "stream";

impl StreamEditorCtx {
    /// Make a scene „Menovky“ with a nameplate and put it on the stream.
    /// `is_making` until the page has it: a second press would make another.
    fn create_nameplate_layer(self, is_making: RwSignal<bool>) {
        is_making.set(true);
        leptos::task::spawn_local(async move {
            let made = self.make_nameplate_layer().await;
            self.reload_def().await;
            match made {
                Ok(()) => self.talk.good("Scéna s menovkou je vytvorená a naživo."),
                Err(what) => self.talk.bad(what),
            }
            is_making.try_set(false);
        });
    }

    async fn make_nameplate_layer(self) -> Result<(), String> {
        let slug = self.output_slug.get_untracked();
        let scene = NewScene {
            name: "Menovky".to_string(),
            kind: SceneKind::Overlay,
            // #1022: it goes on air at once, so into the preset on air.
            preset_id: None,
        };
        let scene = call(AddScene, slug.clone(), scene).await;
        let scene = scene.map_err(|e| format!("Vytvorenie scény zlyhalo: {e}"))?;
        let plate = default_element_props("lower_third");
        if let Err(e) = call(AddElement, scene.id, plate).await {
            // An empty scene would stand in the way of the next try.
            let _ = call(DeleteScene, scene.id, ()).await;
            return Err(format!("Pridanie prvku zlyhalo: {e}"));
        }
        let shown = call(ShowOverlay, (slug, scene.id), Overlay { active: true }).await;
        shown.map_err(|e| format!("Scéna je vytvorená, ale nie je naživo: {e}"))?;
        Ok(())
    }

    /// A scene of the output has a nameplate.
    pub fn has_lower_third(self) -> bool {
        self.def.with(|d| {
            d.as_ref()
                .is_some_and(crate::components::nameplates::def_has_lower_third)
        })
    }
}

/// The page of the picture (#829): the output with every scene that has a
/// nameplate forced on, the overlay ones through `overlays=` and the first such
/// base scene through `scene=`, whichever scene is open elsewhere.
pub(super) fn nameplate_preview_src(slug: &str, def: Option<&StreamOutputDef>) -> String {
    let mut src = preview_base(slug);
    let Some(def) = def else {
        return src;
    };
    let has_plate = |s: &&StreamSceneDef| {
        s.elements
            .iter()
            .any(|e| matches!(e.props, StreamElementProps::LowerThird { .. }))
    };
    if let Some(base) = def
        .scenes
        .iter()
        .filter(has_plate)
        .find(|s| s.kind == SceneKind::Base)
    {
        src.push_str(&format!("&scene={}", base.id));
    }
    let overlays: Vec<String> = def
        .scenes
        .iter()
        .filter(has_plate)
        .filter(|s| s.kind == SceneKind::Overlay)
        .map(|s| s.id.to_string())
        .collect();
    if !overlays.is_empty() {
        src.push_str(&format!("&overlays={}", overlays.join(",")));
    }
    src
}

/// Takes a plate and plays it in the picture; `None` takes it away. The picture
/// hears nothing of the stream, so nobody else does that. A plate that is played
/// while the page of the picture is still loading is not played later.
fn play(picture: NodeRef<leptos::html::Iframe>, plate: Option<ToPreview>) {
    let active = plate.map(
        |(source, nameplate_id, primary, secondary)| ActiveNameplate {
            source,
            nameplate_id,
            primary,
            secondary,
            // Another number each time, so it comes in anew.
            seq: js_sys::Date::now() as u64,
        },
    );
    post_to_frame(picture, &serialize_message(active));
}

#[component]
pub fn NameplatePanel(ctx: StreamEditorCtx) -> impl IntoView {
    let picture = NodeRef::<leptos::html::Iframe>::new();
    // On a phone the picture is there only while something plays in it.
    let is_playing = RwSignal::new(false);
    let is_making = RwSignal::new(false);
    let show = Callback::new(move |plate: Option<ToPreview>| {
        is_playing.set(plate.is_some());
        play(picture, plate);
    });
    let options = RowOptions {
        preview: Some(Callback::new(move |plate| show.run(Some(plate)))),
        after_hide: Some(Callback::new(move |()| show.run(None))),
        numbered: Signal::derive(move || ctx.output_slug.with(|slug| slug == ON_STREAM_DECK)),
    };
    let write_a_name = move |_| {
        let field = crate::utils::window::document()
            .query_selector("[data-role='stream-nameplate-new-name']")
            .ok()
            .flatten();
        if let Some(field) = field.and_then(|on| on.dyn_into::<web_sys::HtmlElement>().ok()) {
            field.scroll_into_view_with_bool(false);
            let _ = field.focus();
        }
    };
    // The page of an output is a whole live client: this one is there only while
    // it is seen.
    let has_picture =
        Memo::new(move |_| ctx.area.get() == Area::Nameplates && ctx.has_lower_third());
    view! {
        <div class="plates-of-output" data-role="stream-nameplates" data-playing=move || is_playing.get().to_string()>
            <div class="plates-list">
                <div class="scenes-head">
                    <h2>"Ľudia"</h2>
                    <button
                        type="button"
                        class="ws-button ws-quiet"
                        data-role="stream-nameplate-new"
                        on:click=write_a_name
                    >
                        {icon(PLUS)}
                        <span>"Pridať menovku"</span>
                    </button>
                </div>
                <Show when=move || ctx.def.with(Option::is_some) && !ctx.has_lower_third()>
                    <div class="make-layer">
                        <p>"Na tomto výstupe zatiaľ nie je scéna s menovkou, takže ju na streame nebude vidno."</p>
                        <button
                            type="button"
                            class="ws-button ws-main"
                            data-role="stream-nameplate-create-layer"
                            prop:disabled=move || is_making.get()
                            on:click=move |_| ctx.create_nameplate_layer(is_making)
                        >
                            "Vytvoriť scénu s menovkou"
                        </button>
                    </div>
                </Show>
                <NameplateSongRow store=ctx.plates options=options />
                <LooseNameplate store=ctx.plates options=options />
                <NameplateRows store=ctx.plates options=options />
                <NameplateAddForm store=ctx.plates />
            </div>
            <Show when=move || has_picture.get()>
                <Picture ctx=ctx picture=picture show=show />
            </Show>
        </div>
    }
}

/// Where „Prehrať“ plays (#829).
#[component]
fn Picture(
    ctx: StreamEditorCtx,
    picture: NodeRef<leptos::html::Iframe>,
    show: Callback<Option<ToPreview>>,
) -> impl IntoView {
    // A memo: reading the same def again must not load the page again in the
    // middle of a plate.
    let src = Memo::new(move |_| {
        let slug = ctx.output_slug.get();
        ctx.def
            .with(|def| nameplate_preview_src(&slug, def.as_ref()))
    });
    view! {
        <div class="plate-picture" data-role="stream-nameplate-preview-box">
            <div class="film">
                <OutputPage
                    role="stream-nameplate-preview-frame"
                    title="Ukážka menovky"
                    src=src
                    frame=picture
                />
            </div>
            <p class="hint">
                "Ukážka menovky. Naživo pôjde až cez Zobraziť."
                <button
                    type="button"
                    class="ws-button ws-quiet"
                    data-role="stream-nameplate-preview-clear"
                    on:click=move |_| show.run(None)
                >
                    "Vyčistiť ukážku"
                </button>
            </p>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::StreamElementDef;

    fn scene(id: i64, kind: SceneKind, kinds: &[&str]) -> StreamSceneDef {
        StreamSceneDef {
            id,
            name: format!("scene-{id}"),
            kind,
            position: 0,
            is_active: false,
            transition_ms: None,
            elements: kinds
                .iter()
                .enumerate()
                .map(|(i, k)| StreamElementDef {
                    id: id * 10 + i as i64,
                    z_order: i as i32,
                    props: default_element_props(k),
                })
                .collect(),
            shared_from: None,
            forked_from_scene_id: None,
            shared_with: Vec::new(),
        }
    }

    fn def(scenes: Vec<StreamSceneDef>) -> StreamOutputDef {
        StreamOutputDef {
            id: 1,
            slug: "stream".to_string(),
            name: "Stream".to_string(),
            default_transition_ms: 300,
            base_transition_ms: None,
            overlay_transition_ms: None,
            active_scene_id: None,
            config_revision: 1,
            scenes,
            preset_id: None,
        }
    }

    #[test]
    fn overlay_lower_thirds_are_forced_on() {
        let d = def(vec![
            scene(1, SceneKind::Base, &["color"]),
            scene(2, SceneKind::Overlay, &["lower_third"]),
            scene(3, SceneKind::Overlay, &["image"]),
            scene(4, SceneKind::Overlay, &["color", "lower_third"]),
        ]);
        assert_eq!(
            nameplate_preview_src("stream", Some(&d)),
            "/stream/stream?preview=1&overlays=2,4"
        );
    }

    #[test]
    fn a_base_lower_third_is_forced_as_the_scene() {
        let d = def(vec![
            scene(5, SceneKind::Base, &["verse"]),
            scene(6, SceneKind::Base, &["lower_third"]),
            scene(7, SceneKind::Base, &["lower_third"]),
        ]);
        assert_eq!(
            nameplate_preview_src("timer", Some(&d)),
            "/stream/timer?preview=1&scene=6"
        );
    }

    #[test]
    fn without_a_lower_third_or_a_def_it_is_the_plain_preview() {
        let d = def(vec![scene(1, SceneKind::Base, &["color"])]);
        assert_eq!(
            nameplate_preview_src("stream", Some(&d)),
            "/stream/stream?preview=1"
        );
        assert_eq!(
            nameplate_preview_src("stream", None),
            "/stream/stream?preview=1"
        );
    }
}
