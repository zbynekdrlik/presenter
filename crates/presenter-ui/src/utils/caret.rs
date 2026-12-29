//! A keyed list that gains or loses items may take one out and put it back in
//! its new place. A field in it loses the focus by that, and what somebody
//! writes on goes elsewhere.

use wasm_bindgen::JsCast;

use super::window::{document, focus_is_free};

/// To be called as such a list is about to change: the field that is written in
/// has the caret again before the next key comes.
pub fn keep() {
    let is_written_in = |field: &web_sys::Element| {
        field.has_type::<web_sys::HtmlTextAreaElement>()
            || field.has_type::<web_sys::HtmlInputElement>()
    };
    let field = document()
        .active_element()
        .filter(is_written_in)
        .and_then(|field| field.dyn_into::<web_sys::HtmlElement>().ok());
    let Some(field) = field else {
        return;
    };
    // The list changes right after this call; a task waits until it did.
    leptos::task::spawn_local(async move {
        if field.is_connected() && focus_is_free() {
            let where_it_is = web_sys::FocusOptions::new();
            where_it_is.set_prevent_scroll(true);
            let _ = field.focus_with_options(&where_it_is);
        }
    });
}
