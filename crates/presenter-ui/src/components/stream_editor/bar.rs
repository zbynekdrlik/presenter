//! The bar of the editor: the areas, which preset and which output are edited,
//! and what there is to do with the two (#785, #1022).

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use super::areas::AreaKeys;
use super::choice::Choice;
use super::outputs::address_for_obs;
use super::StreamEditorCtx;
use crate::components::icon::{icon, BACK};
use crate::utils::clipboard::copy_to_clipboard;

#[component]
pub fn EditorBar(ctx: StreamEditorCtx, version: RwSignal<String>) -> impl IntoView {
    let other = Memo::new(move |_| ctx.other_live_preset());
    view! {
        <header class="bar" data-role="stream-editor-header">
            <a
                class="ws-button ws-icon ws-quiet"
                data-role="stream-editor-back"
                href="/ui/operator"
                title="Späť na operátora"
                aria-label="Späť na operátora"
            >
                {icon(BACK)}
            </a>
            <Show when=move || ctx.phone.get() fallback=move || view! { <AreaKeys ctx=ctx /> }>
                <div class="bar-title">
                    <h1>{move || ctx.area.get().label()}</h1>
                </div>
            </Show>
            <Show when=move || other.with(Option::is_some)>
                <div class="other-live">
                    <span data-role="stream-preset-state">
                        {move || {
                            let live = other.get().unwrap_or_default();
                            format!("Upravuješ „{}“, naživo je „{live}“", ctx.preset_name())
                        }}
                    </span>
                    <button
                        type="button"
                        class="ws-button"
                        data-role="stream-preset-switch"
                        title="Všetky výstupy začnú ukazovať scény tejto predvoľby"
                        on:click=move |_| ctx.switch_to_edited()
                    >
                        "Prepnúť všetky výstupy"
                    </button>
                </div>
            </Show>
            <div class="bar-menus">
                <PresetMenu ctx=ctx />
                <OutputMenu ctx=ctx version=version />
            </div>
        </header>
    }
}

/// Choosing a preset edits it; it puts nothing on the stream.
#[component]
fn PresetMenu(ctx: StreamEditorCtx) -> impl IntoView {
    let label = move || {
        view! {
            <Show when=move || ctx.editing_live()>
                <span class="live-dot" title="Je naživo"></span>
            </Show>
            <span class="what">"Predvoľba"</span>
            <b data-role="stream-preset-name">{move || ctx.preset_name()}</b>
        }
    };
    let rows = move || {
        let presets = ctx.presets.get();
        let row = |preset: presenter_core::StreamPresetSummary| {
            let id = preset.id;
            let is_edited = move || ctx.preset.get() == Some(id);
            view! {
                <button
                    type="button"
                    class="ws-row"
                    data-role="stream-preset-option"
                    data-preset-id=id.to_string()
                    data-live=preset.is_active.to_string()
                    aria-current=move || is_edited().then_some("true")
                    on:click=move |_| ctx.select_preset(id)
                >
                    <span>{preset.name}</span>
                    {preset.is_active.then(|| view! { <i class="live-word">"naživo"</i> })}
                </button>
            }
        };
        presets.into_iter().map(row).collect_view()
    };
    let stays = move || {
        ctx.editing_live()
            .then_some("Predvoľbu, ktorá je naživo, nemožno zmazať")
    };
    view! {
        <Choice ctx=ctx id="preset" name="Predvoľba" label=label>
            {rows}
            <hr />
            <button type="button" class="ws-row" data-role="stream-preset-new" on:click=move |_| ctx.new_preset()>
                <span>"Nová z tejto…"</span>
            </button>
            <button type="button" class="ws-row" data-role="stream-preset-rename" on:click=move |_| ctx.rename_preset()>
                <span>"Premenovať…"</span>
            </button>
            <button
                type="button"
                class="ws-row is-bad"
                data-role="stream-preset-delete"
                title=stays
                prop:disabled=move || stays().is_some()
                on:click=move |_| ctx.delete_preset()
            >
                <span>"Zmazať…"</span>
            </button>
        </Choice>
    }
}

#[component]
fn OutputMenu(ctx: StreamEditorCtx, version: RwSignal<String>) -> impl IntoView {
    // The slug stands there until the list came, and for an output that the list
    // does not have.
    let edited = move || {
        let slug = ctx.output_slug.get();
        ctx.outputs.with(|outputs| {
            let edited = outputs.iter().find(|output| output.slug == slug);
            edited.map(|output| output.name.clone()).unwrap_or(slug)
        })
    };
    let label = move || {
        view! {
            <span class="what">"Výstup"</span>
            <b data-role="stream-output-now">{edited}</b>
        }
    };
    let rows = move || {
        let outputs = ctx.outputs.get();
        let row = |output: presenter_core::StreamOutputSummary| {
            let slug = StoredValue::new(output.slug);
            let is_edited = move || {
                ctx.output_slug
                    .with(|now| slug.with_value(|slug| now == slug))
            };
            view! {
                <button
                    type="button"
                    class="ws-row"
                    data-role="stream-output-option"
                    data-slug=slug.get_value()
                    aria-current=move || is_edited().then_some("true")
                    on:click=move |_| ctx.switch_output(slug.get_value())
                >
                    <span>{output.name}</span>
                </button>
            }
        };
        outputs.into_iter().map(row).collect_view()
    };
    let stays = move || ctx.output_stays();
    view! {
        <Choice ctx=ctx id="output" name="Výstup" label=label>
            {rows}
            <hr />
            <ObsAddress ctx=ctx />
            <hr />
            <button type="button" class="ws-row" data-role="stream-output-new" on:click=move |_| ctx.name_new_output()>
                <span>"Nový výstup…"</span>
            </button>
            <button type="button" class="ws-row" data-role="stream-output-rename" on:click=move |_| ctx.rename_output()>
                <span>"Premenovať…"</span>
            </button>
            <button
                type="button"
                class="ws-row is-bad"
                data-role="stream-output-delete"
                title=stays
                prop:disabled=move || stays().is_some()
                on:click=move |_| ctx.delete_output()
            >
                <span>"Zmazať výstup…"</span>
            </button>
            <span class="menu-version" data-testid="version">{move || version.get()}</span>
        </Choice>
    }
}

/// #842: what is pasted in OBS as the address of a browser source.
#[component]
fn ObsAddress(ctx: StreamEditorCtx) -> impl IntoView {
    let address = Memo::new(move |_| ctx.output_slug.with(|slug| address_for_obs(slug)));
    let select_all = |ev: &web_sys::Event| {
        let field = ev
            .target()
            .and_then(|on| on.dyn_into::<HtmlInputElement>().ok());
        if let Some(field) = field {
            field.select();
        }
    };
    let copy = move |_| {
        if copy_to_clipboard(&address.get_untracked()) {
            ctx.talk.good("Adresa pre OBS je skopírovaná.");
        } else {
            ctx.talk
                .bad("Adresa sa neskopírovala. Označ ju a skopíruj ručne.");
        }
    };
    view! {
        <div class="ws-named">
            <span>"Adresa pre OBS"</span>
            <div class="obs-address">
                <input
                    type="text"
                    readonly
                    class="ws-field"
                    aria-label="Adresa výstupu pre OBS"
                    data-role="stream-output-url"
                    prop:value=move || address.get()
                    on:focus=move |ev| select_all(&ev)
                    // The browser would take the choice back as the button is let go.
                    on:mouseup=move |ev| {
                        ev.prevent_default();
                        select_all(&ev);
                    }
                />
                <button type="button" class="ws-button" data-role="stream-output-copy" on:click=copy>
                    "Kopírovať"
                </button>
            </div>
        </div>
    }
}
