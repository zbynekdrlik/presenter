//! On a phone the lists of Piesne are one column that scrolls, and so is
//! Pripravené in Biblia. What a tap opened may lie under the edge of the
//! screen, so the tap also brings it to the top (#941, #1144).

use leptos::prelude::*;
use wasm_bindgen::JsCast;

const SONGS: &str = "[data-view-panel=\"worship\"] [data-role=\"catalog-bottom\"]";

/// The songs of the library or playlist just tapped, once they are loaded: a
/// column that is still short cannot scroll that far.
pub fn show_songs(phone: RwSignal<bool>) {
    if !phone.get_untracked() {
        return;
    }
    request_animation_frame(|| {
        if let Ok(Some(songs)) = crate::utils::window::document().query_selector(SONGS) {
            bring_to_top(&songs);
        }
    });
}

/// Scroll the box `part` scrolls in until `part` is at its top. Nothing moves
/// while `part` is not shown (another section is open) or nothing scrolls.
pub fn bring_to_top(part: &web_sys::Element) {
    let rect = part.get_bounding_client_rect();
    if rect.height() <= 0.0 {
        return;
    }
    if let Some(scroller) = scroller_of(part) {
        let offset = rect.top() - scroller.get_bounding_client_rect().top();
        scroller.set_scroll_top(scroller.scroll_top() + offset.round() as i32);
    }
}

/// The nearest box around `part` that scrolls by a finger. Not
/// `scrollIntoView`: that also moves the boxes that only hide what is too long.
fn scroller_of(part: &web_sys::Element) -> Option<web_sys::Element> {
    let window = crate::utils::window::window();
    let mut around = part.parent_element();
    while let Some(element) = around {
        let scrolls = window
            .get_computed_style(element.unchecked_ref())
            .ok()
            .flatten()
            .and_then(|style| style.get_property_value("overflow-y").ok())
            .is_some_and(|overflow| overflow == "auto" || overflow == "scroll");
        if scrolls {
            return Some(element);
        }
        around = element.parent_element();
    }
    None
}
