//! What is on the stream now: the names of its scenes and a small picture. It is
//! there whatever is being edited, because the edited scene need not be on.

use leptos::prelude::*;
use presenter_core::{StreamOutputDef, StreamShowState};

use super::scene_view::preview_base;
use super::StreamEditorCtx;

#[component]
pub fn OnAir(ctx: StreamEditorCtx) -> impl IntoView {
    let names = Memo::new(move |_| {
        ctx.def.with(|def| {
            let def = def.as_ref()?;
            ctx.active.with(|active| names_on_air(def, active))
        })
    });
    // Another preset is on: the scenes of this one are not.
    let other = Memo::new(move |_| ctx.other_live_preset());
    let words = move || match (other.get(), names.get()) {
        (Some(other), _) => format!("Naživo je predvoľba „{other}“"),
        (None, Some(names)) => names,
        (None, None) => "Nič nie je naživo".to_string(),
    };
    let is_on = move || other.with(Option::is_some) || names.with(Option::is_some);
    let src = Memo::new(move |_| ctx.output_slug.with(|slug| preview_base(slug)));
    view! {
        <div class="now" data-role="stream-on-air">
            <p class="now-names">
                <Show when=is_on>
                    <span class="live-dot"></span>
                </Show>
                <span data-role="stream-on-air-names">{words}</span>
            </p>
            <div class="film is-small">
                <iframe
                    data-role="stream-on-air-frame"
                    src=move || src.get()
                    title="Obraz naživo"
                    tabindex="-1"
                ></iframe>
                <button
                    type="button"
                    data-role="stream-preview-live-toggle"
                    aria-pressed=move || ctx.watches.get().to_string()
                    title="Ukázať vo veľkom, čo je naživo"
                    aria-label="Ukázať vo veľkom, čo je naživo"
                    on:click=move |_| ctx.watches.update(|watches| *watches = !*watches)
                ></button>
            </div>
        </div>
    }
}

/// The base scene first, then what lies over it; `None` when nothing is on.
fn names_on_air(def: &StreamOutputDef, active: &StreamShowState) -> Option<String> {
    let base = active.active_scene_id.iter();
    let names: Vec<&str> = base
        .chain(&active.active_overlay_ids)
        .filter_map(|id| def.scenes.iter().find(|scene| scene.id == *id))
        .map(|scene| scene.name.as_str())
        .collect();
    (!names.is_empty()).then(|| names.join(" + "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::{SceneKind, StreamSceneDef};

    fn scene(id: i64, name: &str, kind: SceneKind) -> StreamSceneDef {
        StreamSceneDef {
            id,
            name: name.to_string(),
            kind,
            position: 0,
            is_active: false,
            transition_ms: None,
            elements: Vec::new(),
            shared_from: None,
            forked_from_scene_id: None,
            shared_with: Vec::new(),
        }
    }

    #[test]
    fn the_base_scene_is_named_first_and_then_what_lies_over_it() {
        let def = StreamOutputDef {
            id: 1,
            slug: "stream".to_string(),
            name: "Strih".to_string(),
            default_transition_ms: 300,
            base_transition_ms: None,
            overlay_transition_ms: None,
            active_scene_id: None,
            config_revision: 1,
            scenes: vec![
                scene(1, "Logo", SceneKind::Overlay),
                scene(2, "Kamera", SceneKind::Base),
                scene(3, "Verš", SceneKind::Overlay),
            ],
            preset_id: None,
        };
        let on = |base: Option<i64>, over: &[i64]| {
            names_on_air(
                &def,
                &StreamShowState {
                    active_scene_id: base,
                    active_overlay_ids: over.to_vec(),
                    config_revision: 1,
                },
            )
        };
        assert_eq!(
            on(Some(2), &[1, 3]).as_deref(),
            Some("Kamera + Logo + Verš")
        );
        assert_eq!(on(None, &[3]).as_deref(), Some("Verš"));
        // One that was deleted meanwhile has no name.
        assert_eq!(on(Some(9), &[]), None);
        assert_eq!(on(None, &[]), None);
    }
}
