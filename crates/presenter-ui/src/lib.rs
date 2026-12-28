//! Presenter's pages. Each program in `src/bin` shows the pages of one kind of
//! device and carries nothing of the others; `programs.json` lists them with
//! their style sheets, and the server knows which address belongs to which
//! (`router/wasm_ui.rs`).

#[macro_use]
mod context_macros;
pub mod api;
pub mod components;
pub mod live;
pub mod pages;
pub mod state;
pub mod utils;

use leptos::prelude::*;

use state::ui_usage::{self, PageName};

/// Shows `page`; a program calls it once. `name` is what the usage log calls
/// the page; a page without a name counts nothing.
pub fn start<V: IntoView + 'static>(name: Option<PageName>, page: fn() -> V) {
    console_error_panic_hook::set_once();
    mount_to_body(move || {
        // The boot guard (#990) and the browser tests wait for this.
        if let Some(body) = utils::window::document_body() {
            let _ = body.set_attribute("data-wasm-ready", "true");
        }
        if let Some(name) = name {
            ui_usage::install(name);
        }
        page()
    });
}

/// For an address the server gives to a program by mistake.
pub fn not_found() -> AnyView {
    view! {
        <div data-role="not-found">
            <h1>"Page not found"</h1>
            <p>"The requested page does not exist."</p>
        </div>
    }
    .into_any()
}
