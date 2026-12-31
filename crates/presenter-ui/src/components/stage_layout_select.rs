//! The Stage Output select (#850 spec §6.3). On a desktop a change applies at
//! once, as before; from a phone (`confirm`) it first asks "Prepnúť stage na
//! …?", so a slip of the thumb never switches every stage display. Only
//! "Prepnúť" posts `/stage/layout`.

use leptos::prelude::*;
use presenter_api::stage::{Code, SelectLayout};
use wasm_bindgen::JsCast;

use crate::api::call::call;
use crate::components::icon::{icon, CARET};
use crate::state::app_context::AppContext;
use crate::state::choice::Choice;

#[component]
pub fn StageLayoutSelect(#[prop(optional)] confirm: bool) -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let layouts = ctx.stage_layouts;
    let current = Choice::of(*ctx.on_now.layout);
    let pending = RwSignal::new(None::<String>);

    let apply = move |code: String| {
        let choice = current.make(code.clone());
        leptos::task::spawn_local(async move {
            match call(SelectLayout, (), Code { code }).await {
                Ok(_) => current.taken(choice),
                Err(err) => {
                    // The displays still show the one before.
                    current.refused();
                    ctx.talk.failed("Rozloženie sa neprepnulo", &err);
                }
            }
        });
    };
    let on_change = move |ev: web_sys::Event| {
        let select = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok());
        let Some(select) = select else {
            return;
        };
        let code = select.value();
        if !confirm {
            apply(code);
            return;
        }
        // The select keeps showing the layout on air until "Prepnúť".
        select.set_value(&current.get_untracked());
        if code != current.get_untracked() {
            pending.set(Some(code));
        }
    };
    let pending_name = move || {
        let code = pending.get()?;
        layouts.with(|all| {
            all.iter()
                .find(|layout| layout.code == code)
                .map(|layout| layout.name.clone())
        })
    };

    let shown_name = move || {
        let code = current.get();
        let name = layouts.with(|all| {
            let shown = all.iter().find(|layout| layout.code == code);
            shown.map(|layout| layout.name.clone())
        });
        name.unwrap_or(code)
    };

    view! {
        // What is seen is the text; the browser's own list lies over it.
        <div class="ws-button ws-quiet pick">
            <span><span class="what">"Pódium: "</span><b data-role="stage-layout-name">{shown_name}</b></span>
            {icon(CARET)}
            <select
                data-role="stage-layout-select"
                aria-label="Rozloženie na pódiových obrazovkách"
                title="Rozloženie na pódiových obrazovkách"
                on:change=on_change
            >
                {move || {
                    layouts
                        .get()
                        .into_iter()
                        .map(|layout| {
                            let selected = current.get() == layout.code;
                            view! {
                                <option value=layout.code prop:selected=selected>
                                    {layout.name}
                                </option>
                            }
                        })
                        .collect_view()
                }}
            </select>
        </div>
        <Show when=move || pending.with(Option::is_some)>
            <div class="stage-confirm" data-role="stage-layout-confirm" role="alertdialog">
                <p>{move || format!("Prepnúť stage na {}?", pending_name().unwrap_or_default())}</p>
                <button
                    type="button"
                    class="ws-button"
                    data-role="stage-layout-confirm-yes"
                    on:click=move |_| {
                        if let Some(code) = pending.get_untracked() {
                            pending.set(None);
                            apply(code);
                        }
                    }
                >
                    "Prepnúť"
                </button>
                <button
                    type="button"
                    class="ws-button ws-quiet"
                    data-role="stage-layout-confirm-no"
                    on:click=move |_| pending.set(None)
                >
                    "Zrušiť"
                </button>
            </div>
        </Show>
    }
}
