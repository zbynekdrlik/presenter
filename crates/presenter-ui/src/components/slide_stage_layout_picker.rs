//! Per-slide stage-layout marker control for the operator slide grid (#515).
//!
//! Edit mode: a compact selector in the slide-card header assigning/clearing
//! the marker. Live mode: a small badge on slides that carry one, so the
//! operator sees which slide will flip the stage layout when triggered.

use std::collections::HashMap;

use leptos::prelude::*;
use presenter_api::library::slides::{ReadSlideLayouts, SetSlideLayout, SlideLayout};
use presenter_core::{PresentationId, SlideId};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::state::app_context::AppContext;

/// Badge / option label for a layout code: the layout's display name when the
/// picker list knows it, otherwise the uppercased code (stale marker whose
/// layout disappeared — still shown honestly rather than hidden).
pub fn marker_label(code: &str, layouts: &[presenter_core::StageDisplayLayout]) -> String {
    layouts
        .iter()
        .find(|layout| layout.code == code)
        .map(|layout| layout.name.clone())
        .unwrap_or_else(|| code.to_uppercase())
}

/// Fetch + maintain the stage-layout marker map (`slide_id → layout_code`)
/// of the currently selected presentation.
///
/// The map is cleared IMMEDIATELY on every presentation switch so the
/// previous presentation's badges never show on the new one, and a resolved
/// fetch is applied only when its presentation is STILL the selected one —
/// otherwise a slow response for presentation A could clobber the map after
/// the operator already switched to presentation B (out-of-order responses).
/// A failed fetch leaves the map empty — the honest pessimistic state.
pub fn use_slide_stage_markers(ctx: AppContext) -> RwSignal<HashMap<SlideId, String>> {
    let markers = RwSignal::new(HashMap::new());
    let selected_presentation_id = ctx.selected_presentation_id;
    Effect::new(move |_| {
        let Some(pres_id) = selected_presentation_id.get() else {
            markers.set(HashMap::new());
            return;
        };
        markers.set(HashMap::new());
        leptos::task::spawn_local(async move {
            let result = call(ReadSlideLayouts, pres_id, ()).await;
            // Stale-response guard: only the still-open presentation may
            // populate the map.
            if selected_presentation_id.get_untracked() != Some(pres_id) {
                return;
            }
            if let Ok(map) = result {
                markers.set(map);
            }
        });
    });
    markers
}

#[component]
pub fn SlideStageLayoutControl(
    pres_id: PresentationId,
    slide_id: SlideId,
    is_edit: bool,
    markers: RwSignal<HashMap<SlideId, String>>,
) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let layouts = ctx.stage_layouts;

    let current_code = Memo::new(move |_| markers.with(|codes| codes.get(&slide_id).cloned()));

    if is_edit {
        // Options carry per-<option> prop:selected (the header layout picker's
        // pattern) instead of prop:value on the <select>: a select's value can
        // only stick when a matching <option> already exists, and this
        // component's options (from /stage-displays) and marker value (per-
        // presentation fetch) arrive from independent async fetches in either
        // order. prop:selected re-renders WITH the options themselves, so the
        // marked layout is selected no matter which response lands first.
        let options = move || {
            let selected = current_code.get().unwrap_or_default();
            let layout_options = layouts
                .get()
                .into_iter()
                .map(|layout| {
                    let code = layout.code.clone();
                    let is_selected = code == selected;
                    view! {
                        <option value=code prop:selected=is_selected>
                            {format!("Pódium: {}", layout.name)}
                        </option>
                    }
                })
                .collect_view();
            view! {
                <option value="" prop:selected=selected.is_empty()>"Pódium: —"</option>
                {layout_options}
            }
        };
        let on_change = move |ev: leptos::ev::Event| {
            let value = event_target_value(&ev);
            let code = if value.is_empty() { None } else { Some(value) };
            let select = ev
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok());
            let ask = SlideLayout {
                layout_code: code.clone(),
            };
            leptos::task::spawn_local(async move {
                match call(SetSlideLayout, (pres_id, slide_id), ask).await {
                    Ok(()) => {
                        markers.update(|map| match code {
                            Some(code) => {
                                map.insert(slide_id, code);
                            }
                            None => {
                                map.remove(&slide_id);
                            }
                        });
                    }
                    Err(err) => {
                        // The browser already applied the pick to the DOM
                        // select — snap it back to the server truth so a
                        // failed save can't silently look saved (the marker
                        // map did not change, so no re-render fixes it).
                        let server_code = markers
                            .get_untracked()
                            .get(&slide_id)
                            .cloned()
                            .unwrap_or_default();
                        if let Some(select) = select {
                            select.set_value(&server_code);
                        }
                        leptos::logging::warn!(
                            "stage-layout marker save failed for slide {slide_id}: {err:?}"
                        );
                    }
                }
            });
        };
        view! {
            <select
                class="slide-layout"
                data-role="slide-stage-layout-select"
                aria-label="Rozloženie pódia pre tento slajd"
                title="Rozloženie pódia pre tento slajd (prepne sa, keď sa slajd zobrazí)"
                on:change=on_change
            >
                {options}
            </select>
        }
        .into_any()
    } else {
        view! {
            <Show when=move || current_code.get().is_some()>
                <span
                    class="slide-layout"
                    data-role="slide-stage-layout-badge"
                    title="Zobrazenie tohto slajdu prepne rozloženie pódia"
                >
                    {move || {
                        current_code
                            .get()
                            .map(|code| format!("⤢ {}", marker_label(&code, &layouts.get())))
                            .unwrap_or_default()
                    }}
                </span>
            </Show>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use super::marker_label;
    use presenter_core::StageDisplayLayout;

    #[test]
    fn marker_label_uses_layout_name_when_known() {
        let layouts = StageDisplayLayout::built_in();
        assert_eq!(marker_label("fulltext", &layouts), "FULL TEXT");
        assert_eq!(marker_label("timer", &layouts), "TIMER");
    }

    #[test]
    fn marker_label_falls_back_to_uppercased_code() {
        let layouts = StageDisplayLayout::built_in();
        assert_eq!(marker_label("removed-layout", &layouts), "REMOVED-LAYOUT");
    }
}
