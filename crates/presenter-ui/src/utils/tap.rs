//! What a tap on a card was meant for.

use wasm_bindgen::JsCast;

/// The press or click is on a button or a field of the card, not on the slide.
pub fn is_on_control(ev: &web_sys::MouseEvent) -> bool {
    let target = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    target.is_some_and(|target| {
        let control = target.closest("button, input, textarea, select, [data-action]");
        control.ok().flatten().is_some()
    })
}
