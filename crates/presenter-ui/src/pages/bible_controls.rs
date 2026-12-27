use std::collections::HashSet;

use leptos::prelude::*;
use presenter_api::bible::prepared::{
    AddPrepared, AppendSlides, ListAsk, ListPrepared, Name, NewSlide, NewSlides, SlideText,
};
use presenter_api::bible::wall::{ClearWall, TapAsk};

use crate::api::call::call;
use crate::state::bible::BibleState;
use crate::state::AppContext;

// ---------------------------------------------------------------------------
// Clear broadcast button
// ---------------------------------------------------------------------------

#[component]
pub fn ClearBroadcastButton() -> impl IntoView {
    let ctx = use_ctx!(AppContext);

    let on_clear = move |_| {
        let toast_message = ctx.toast_message;
        let toast_variant = ctx.toast_variant;
        let active_broadcast = ctx.active_bible_broadcast;
        leptos::task::spawn_local(async move {
            match call(ClearWall, (), TapAsk::default()).await {
                Ok(_) => {
                    active_broadcast.set(None);
                    toast_variant.set("success".to_string());
                    toast_message.set(Some("Verš zo steny zmazaný".to_string()));
                }
                Err(e) => {
                    toast_variant.set("error".to_string());
                    toast_message.set(Some(format!("Vymazanie zlyhalo: {e}")));
                }
            }
        });
    };

    view! {
        <button
            type="button"
            class="operator__list-action"
            data-role="clear-broadcast"
            on:click=on_clear
            style="margin-top: 4px;"
        >"Vymazať verš zo steny"</button>
    }
}

// ---------------------------------------------------------------------------
// Selection controls & add-to-presentation
// ---------------------------------------------------------------------------

#[component]
pub fn SelectionControls() -> impl IntoView {
    let bs = use_ctx!(BibleState);

    let selected_count = move || bs.selected_slide_ids.get().len();

    let on_select_all = move |_| {
        let all: HashSet<_> = bs.slides.get().iter().map(|slide| slide.id).collect();
        bs.selected_slide_ids.set(all);
    };

    view! {
        <span data-role="selection-count" class="operator__slides-count">
            {move || format!("Vybrané: {}", selected_count())}
        </span>
        <button
            type="button"
            class="operator__list-action"
            data-role="select-all-slides"
            on:click=on_select_all
        >"Vybrať všetko"</button>
        <AddToPresentationButtons />
    }
}

fn collect_selected_inputs(bs: &BibleState) -> Option<Vec<NewSlide>> {
    let selected_ids = bs.selected_slide_ids.get_untracked();
    if selected_ids.is_empty() {
        return None;
    }
    let slides = bs.slides.get_untracked();
    let inputs: Vec<NewSlide> = slides
        .iter()
        .filter(|s| selected_ids.contains(&s.id))
        .map(|s| NewSlide {
            text: SlideText {
                bible_main: s.bible_main.clone(),
                bible_translation: s.bible_translation.clone(),
                bible_main_reference: s.bible_main_reference.clone(),
                bible_translation_reference: s.bible_translation_reference.clone(),
            },
            metadata: s.metadata.clone(),
        })
        .collect();
    if inputs.is_empty() {
        None
    } else {
        Some(inputs)
    }
}

#[component]
fn AddToPresentationButtons() -> impl IntoView {
    let bs = use_ctx!(BibleState);
    let ctx = use_ctx!(AppContext);
    let presentations = bs.presentations;

    let on_add_new = {
        move |_| {
            let Some(inputs) = collect_selected_inputs(&bs) else {
                ctx.show_toast("Nie je vybraná žiadna snímka", "error");
                return;
            };
            // Prompt user for presentation name
            let window = crate::utils::window::window();
            let name = match window.prompt_with_message("Názov prezentácie:") {
                Ok(Some(n)) if !n.trim().is_empty() => n.trim().to_string(),
                _ => return, // User cancelled or entered empty name
            };
            let bs_pres = bs.presentations;
            let active_pres = bs.active_presentation_id;
            let selected_ids = bs.selected_slide_ids;
            let toast_message = ctx.toast_message;
            let toast_variant = ctx.toast_variant;
            leptos::task::spawn_local(async move {
                let detail = match call(AddPrepared, (), Name { name }).await {
                    Ok(d) => d,
                    Err(e) => {
                        toast_variant.set("error".to_string());
                        toast_message.set(Some(format!("Vytvorenie zlyhalo: {e}")));
                        return;
                    }
                };
                let pres_id = detail.id;
                let count = inputs.len();
                match call(
                    AppendSlides,
                    pres_id,
                    NewSlides {
                        slides: inputs,
                        after: None,
                    },
                )
                .await
                {
                    Ok(_) => {
                        toast_variant.set("success".to_string());
                        toast_message.set(Some(format!(
                            "Pridané snímky do novej prezentácie: {count}"
                        )));
                        selected_ids.set(HashSet::new());
                        if let Ok(pres) = call(ListPrepared, (), ListAsk::default()).await {
                            bs_pres.set(pres);
                        }
                        active_pres.set(Some(pres_id));
                    }
                    Err(e) => {
                        toast_variant.set("error".to_string());
                        toast_message.set(Some(e.user_text("Pridanie snímok")));
                    }
                }
            });
        }
    };

    view! {
        <button
            type="button"
            class="operator__list-action operator__list-action--primary"
            data-role="presentation-add"
            on:click=on_add_new
        >"+ Nová prezentácia"</button>
        <div class="bible__add-pres-list">
            {move || {
                let pres_list = presentations.get();
                if pres_list.is_empty() {
                    None
                } else {
                    Some(pres_list.into_iter().map(|p| {
                        let pres_id = p.id;
                        let label = format!("{} ({})", p.name, p.slide_count);
                        let on_click = move |_| {
                            let Some(inputs) = collect_selected_inputs(&bs) else {
                                ctx.show_toast("Nie je vybraná žiadna snímka", "error");
                                return;
                            };
                            let bs_pres = bs.presentations;
                            let selected_ids = bs.selected_slide_ids;
                            let toast_message = ctx.toast_message;
                            let toast_variant = ctx.toast_variant;
                            leptos::task::spawn_local(async move {
                                let count = inputs.len();
                                match call(AppendSlides, pres_id, NewSlides { slides: inputs, after: None }).await {
                                    Ok(_) => {
                                        toast_variant.set("success".to_string());
                                        toast_message.set(Some(format!("Pridané snímky: {count}")));
                                        selected_ids.set(HashSet::new());
                                        if let Ok(pres) = call(ListPrepared, (), ListAsk::default()).await {
                                            bs_pres.set(pres);
                                        }
                                    }
                                    Err(e) => {
                                        toast_variant.set("error".to_string());
                                        toast_message.set(Some(e.user_text("Pridanie snímok")));
                                    }
                                }
                            });
                        };
                        view! {
                            <button
                                type="button"
                                class="operator__list-action"
                                data-role="presentation-add-existing"
                                on:click=on_click
                            >{label}</button>
                        }
                    }).collect_view())
                }
            }}
        </div>
    }
}
