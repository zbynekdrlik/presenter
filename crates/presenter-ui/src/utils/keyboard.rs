/// Keyboard shortcut key codes for common operations.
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
