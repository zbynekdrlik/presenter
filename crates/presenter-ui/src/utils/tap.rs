//! What a tap on a card was meant for.

use wasm_bindgen::JsCast;

/// The second click of a double one. The first may have moved the cards, so it
/// would hit another verse.
pub fn is_repeated(ev: &web_sys::MouseEvent) -> bool {
    ev.detail() > 1
}

/// Enter or Space on a button, which has no double one: every press is meant.
pub fn is_from_keyboard(ev: &web_sys::MouseEvent) -> bool {
    ev.detail() == 0
}

/// The press or click is on a button or a field of the card, not on the slide.
pub fn is_on_control(ev: &web_sys::MouseEvent) -> bool {
    is_within(ev, "button, input, textarea, select, [data-action]")
}

/// The press is on something a person writes or chooses in.
pub fn is_on_field(ev: &web_sys::MouseEvent) -> bool {
    is_within(ev, "input, textarea, select")
}

fn is_within(ev: &web_sys::MouseEvent, what: &str) -> bool {
    let target = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    target.is_some_and(|target| target.closest(what).ok().flatten().is_some())
}
