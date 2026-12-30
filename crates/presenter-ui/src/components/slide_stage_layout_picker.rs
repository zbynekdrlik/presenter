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
use crate::state::read::Read;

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

/// The marked slides of the open song.
pub type Markers = Read<HashMap<SlideId, String>>;

fn marker_of(markers: RwSignal<Markers>, slide: SlideId) -> Option<String> {
    markers.with(|read| read.here()?.get(&slide).cloned())
}

/// Fetch + maintain the stage-layout marker map (`slide_id → layout_code`)
/// of the currently selected presentation.
///
/// The map is cleared IMMEDIATELY on every presentation switch so the
/// previous presentation's badges never show on the new one, and a resolved
/// fetch is applied only when its presentation is STILL the selected one —
/// otherwise a slow response for presentation A could clobber the map after
/// the operator already switched to presentation B (out-of-order responses).
/// Without an answer the slides say that it is not known, and it is read again
/// once the server is back.
pub fn use_slide_stage_markers(ctx: AppContext) -> RwSignal<Markers> {
    let markers = RwSignal::new(Read::Underway);
    let selected_presentation_id = ctx.selected_presentation_id;
    Effect::new(move |before: Option<Option<PresentationId>>| {
        let before = before.flatten();
        let is_connected = ctx.ws_connected.get();
        let of = selected_presentation_id.get();
        if of == before && !(is_connected && markers.with_untracked(|read| read.failed().is_some()))
        {
            return of;
        }
        markers.set(Read::Underway);
        let Some(pres_id) = of else {
            return of;
        };
        leptos::task::spawn_local(async move {
            let result = call(ReadSlideLayouts, pres_id, ()).await;
            // Stale-response guard: only the still-open presentation may
            // populate the map.
            if selected_presentation_id.get_untracked() != Some(pres_id) {
                return;
            }
            markers.set(Read::of(result));
        });
        of
    });
    markers
}

#[component]
pub fn SlideStageLayoutControl(
    pres_id: PresentationId,
    slide_id: SlideId,
    is_edit: bool,
    markers: RwSignal<Markers>,
) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let layouts = ctx.stage_layouts;

    let current_code = Memo::new(move |_| marker_of(markers, slide_id));
    let is_known = Memo::new(move |_| markers.with(|read| read.here().is_some()));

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
                <option value="" prop:selected=selected.is_empty()>
                    {if is_known.get() { "Pódium: —" } else { "Pódium: ?" }}
                </option>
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
                        markers.update(|read| {
                            let Read::Here(map) = read else { return };
                            match code {
                                Some(code) => map.insert(slide_id, code),
                                None => map.remove(&slide_id),
                            };
                        });
                    }
                    Err(err) => {
                        // The browser already applied the pick to the DOM
                        // select — snap it back to the server truth so a
                        // failed save can't silently look saved (the marker
                        // map did not change, so no re-render fixes it).
                        let server_code =
                            untrack(|| marker_of(markers, slide_id)).unwrap_or_default();
                        if let Some(select) = select {
                            select.set_value(&server_code);
                        }
                        ctx.talk.failed("Rozloženie pre slajd sa neuložilo", &err);
                    }
                }
            });
        };
        view! {
            <select
                class="slide-layout"
                data-role="slide-stage-layout-select"
                aria-label="Rozloženie pódia pre tento slajd"
                title=move || {
                    let why = markers.with(|read| read.failed().map(str::to_string));
                    why.unwrap_or_else(|| {
                        "Rozloženie pódia pre tento slajd (prepne sa, keď sa slajd zobrazí)".into()
                    })
                }
                prop:disabled=move || !is_known.get()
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
