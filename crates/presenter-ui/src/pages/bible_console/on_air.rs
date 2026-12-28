//! The on-air strip (spec §7.1 item 1): what is on the wall right now, from
//! the server — whoever put it there. Zhasnúť sits here, the whole page away
//! from ZOBRAZIŤ, so it appears under nobody's finger. The strip holds two lines
//! of text at its own height; the codes run on with the reference to stay within
//! them.

use leptos::prelude::*;
use presenter_api::bible::wall::{ClearWall, TapAsk};

use crate::api::call::call;
use crate::state::app_context::AppContext;
use crate::state::bible_console::on_air_parts;

#[component]
pub(super) fn OnAirStrip() -> impl IntoView {
    let ctx = use_ctx!(AppContext);
    let on_air = ctx.on_now.verse;
    let clearing = RwSignal::new(false);
    let on_clear = move |_| {
        if clearing.get_untracked() {
            return;
        }
        clearing.set(true);
        leptos::task::spawn_local(async move {
            if let Err(e) = call(ClearWall, (), TapAsk::default()).await {
                ctx.show_toast(&format!("Verš sa nezhasol: {e}"), "error");
            }
            clearing.set(false);
        });
    };
    let parts = move || on_air.with(|output| output.as_ref().map(on_air_parts));
    view! {
        <div
            class="console-on-air"
            data-role="console-on-air"
            data-live=move || if on_air.with(Option::is_some) { "true" } else { "false" }
            role="status"
        >
            {move || match parts() {
                Some((reference, codes)) => {
                    view! {
                        <span class="console-on-air__text">
                            "Na stene: "
                            <b data-role="console-on-air-reference">{reference}</b>
                            <span class="console-on-air__codes" data-role="console-on-air-codes">
                                {codes}
                            </span>
                        </span>
                    }
                        .into_any()
                }
                None => view! { <span>"Na stene: nič"</span> }.into_any(),
            }}
            <Show when=move || on_air.with(Option::is_some)>
                <button
                    type="button"
                    class="console-clear-live"
                    data-role="console-clear-live"
                    disabled=move || clearing.get()
                    on:pointerdown=|ev: web_sys::PointerEvent| ev.prevent_default()
                    on:mousedown=|ev: web_sys::MouseEvent| ev.prevent_default()
                    on:click=on_clear
                >
                    "Zhasnúť verš"
                </button>
            </Show>
        </div>
    }
}
