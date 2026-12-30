//! A key that takes files from the device. The browser's own field lies over it
//! unseen, so a finger and the keyboard press that one.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{File, HtmlInputElement};

use crate::components::icon::{icon, PLUS};
use crate::utils::file_drop::all_of;

#[component]
pub fn FileKey(
    label: &'static str,
    #[prop(into)] role: String,
    accept: &'static str,
    #[prop(optional)] multiple: bool,
    #[prop(default = Signal::stored(false), into)] disabled: Signal<bool>,
    /// At least one file.
    take: Callback<Vec<File>>,
) -> impl IntoView {
    let on_change = move |ev: leptos::ev::Event| {
        let input = ev
            .target()
            .and_then(|on| on.dyn_into::<HtmlInputElement>().ok());
        let Some(input) = input else {
            return;
        };
        let files = input.files().map_or(Vec::new(), |files| all_of(&files));
        // Emptied, so the same file can be chosen again after a refusal.
        input.set_value("");
        if !files.is_empty() {
            take.run(files);
        }
    };
    view! {
        <label class="ws-button file-key" aria-disabled=move || disabled.get().then_some("true")>
            {icon(PLUS)}
            <span>{label}</span>
            <input
                type="file"
                data-role=role
                accept=accept
                multiple=multiple
                aria-label=label
                prop:disabled=disabled
                on:change=on_change
            />
        </label>
    }
}
