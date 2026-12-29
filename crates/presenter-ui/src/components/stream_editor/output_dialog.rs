//! The dialog in which an output gets its name (#842). A new one shows the
//! address that comes from the name, because that one never changes again.

use leptos::prelude::*;
use presenter_core::slug_from_name;
use wstack_look::page::Dialog;

use super::outputs::{Naming, OUTPUT_NAME_MAX};
use super::StreamEditorCtx;
use crate::components::talk::role_of;

#[component]
pub fn OutputDialog(ctx: StreamEditorCtx) -> impl IntoView {
    let form = ctx.output_form;
    let is_new = move || form.naming.with(|naming| *naming == Some(Naming::New));
    let title = Signal::derive(move || {
        let title = if is_new() {
            "Nový výstup"
        } else {
            "Premenovať výstup"
        };
        title.to_string()
    });
    let address = move || {
        let slug = form.name.with(|name| slug_from_name(name.trim()));
        if slug.is_empty() {
            "Adresa: –".to_string()
        } else {
            format!("Adresa: /stream/{slug}")
        }
    };
    view! {
        <Dialog
            name=title
            open=Signal::derive(move || form.naming.with(Option::is_some))
            close=move || form.close()
            closes="Zavrieť"
            cross=vec![role_of("stream-output-close")]
            attr:data-role="stream-output-dialog"
        >
            <form
                data-role="stream-output-form"
                data-mode=move || if is_new() { "create" } else { "rename" }
                on:submit=move |ev| {
                    ev.prevent_default();
                    ctx.send_output_name();
                }
            >
                <label class="ws-named">
                    <span>"Názov"</span>
                    <input
                        type="text"
                        class="ws-field"
                        data-role="stream-output-name"
                        data-ws-first=""
                        autocomplete="off"
                        maxlength=OUTPUT_NAME_MAX.to_string()
                        prop:value=move || form.name.get()
                        aria-invalid=move || form.error.with(Option::is_some).to_string()
                        on:input=move |ev| {
                            form.error.set(None);
                            form.name.set(event_target_value(&ev));
                        }
                    />
                </label>
                <Show when=is_new>
                    <p class="hint" data-role="stream-output-slug">{address}</p>
                </Show>
                <Show when=move || form.error.with(Option::is_some)>
                    <p class="refused" role="alert" data-role="stream-output-error">
                        {move || form.error.get()}
                    </p>
                </Show>
                <div class="ws-foot">
                    <button
                        type="button"
                        class="ws-button"
                        data-role="stream-output-cancel"
                        on:click=move |_| form.close()
                    >
                        "Zrušiť"
                    </button>
                    <button
                        type="submit"
                        class="ws-button ws-main"
                        data-role="stream-output-save"
                        prop:disabled=move || form.busy.get()
                    >
                        {move || if is_new() { "Vytvoriť" } else { "Uložiť názov" }}
                    </button>
                </div>
            </form>
        </Dialog>
    }
}
