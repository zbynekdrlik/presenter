//! The names of the keys, and what the keyboard acts on.

use wasm_bindgen::prelude::Closure;
use wasm_bindgen::JsCast;

pub const KEY_ESCAPE: &str = "Escape";
pub const KEY_ENTER: &str = "Enter";
pub const KEY_ARROW_UP: &str = "ArrowUp";
pub const KEY_ARROW_DOWN: &str = "ArrowDown";
pub const KEY_ARROW_LEFT: &str = "ArrowLeft";
pub const KEY_ARROW_RIGHT: &str = "ArrowRight";

/// A button, link or `role="button"` has the focus: Space / `/` / Enter
/// belong to it (spec section 7.3: Space presses a focused Zobraziť). Shared by
/// the operator's window keys and the study player's (#1051).
pub fn focus_kind() -> crate::state::global_keys::KeyFocus {
    use crate::state::global_keys::KeyFocus;
    let Some(active) = crate::utils::window::document().active_element() else {
        return KeyFocus::Page;
    };
    let tag = active.tag_name();
    if tag == "BUTTON" || tag == "A" || active.get_attribute("role").as_deref() == Some("button") {
        KeyFocus::Button
    } else {
        KeyFocus::Page
    }
}

/// A button that was pressed with a pointer gives up the focus, before something
/// opens over the page: that would give the focus back to it as it closes, and
/// Space would press it again instead of going to the page's field
/// (`state::global_keys`). Pressed with a key it keeps it, and the browser knows
/// which it was. A button of a dialog keeps it too: the dialog is still there.
pub fn let_go_of_the_pressed_button() {
    let active = crate::utils::window::document().active_element();
    let Some(active) = active.and_then(|on| on.dyn_into::<web_sys::HtmlElement>().ok()) else {
        return;
    };
    let is_marked = active.matches(":focus-visible").unwrap_or(false);
    let is_in_dialog = matches!(active.closest(".ws-dialog"), Ok(Some(_)));
    if active.tag_name() == "BUTTON" && !is_marked && !is_in_dialog {
        let _ = active.blur();
    }
}

/// Enter that is held presses nothing a second time: the key that opened a
/// dialog would press the dialog's own at once, and then open it again. In a
/// text it goes on making lines.
pub fn press_once_with_a_held_enter() {
    let hear = Closure::<dyn Fn(web_sys::Event)>::new(|ev: web_sys::Event| {
        // A browser that fills in a form sends events with this name that are of no key.
        let Some(key) = ev.dyn_ref::<web_sys::KeyboardEvent>() else {
            return;
        };
        let on = ev
            .target()
            .and_then(|on| on.dyn_into::<web_sys::HtmlElement>().ok());
        let writes = on.is_some_and(|on| on.tag_name() == "TEXTAREA" || on.is_content_editable());
        if key.repeat() && key.key() == KEY_ENTER && !writes {
            ev.prevent_default();
        }
    });
    // Before any other listener, and none of them can stop it.
    let _ = crate::utils::window::window().add_event_listener_with_callback_and_bool(
        "keydown",
        hear.as_ref().unchecked_ref(),
        true,
    );
    hear.forget();
}
