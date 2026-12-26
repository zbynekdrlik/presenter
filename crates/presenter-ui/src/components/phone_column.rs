//! Piesne and Pripravené on a phone are one column that scrolls: the lists
//! first, what a tap opened under them (#941, #1144). A tap would change
//! nothing on the screen, so it also brings what it opened to the top.

use leptos::prelude::*;
use presenter_core::Presentation;
use wasm_bindgen::JsCast;

const SONGS: &str = ".operator__worship [data-role=\"catalog-bottom\"]";
const SLIDES: &str = ".operator__worship .operator__slides-column";

/// The songs of the library or playlist just tapped, once they are loaded: a
/// column that is still short cannot scroll that far.
pub fn show_songs(phone: RwSignal<bool>) {
    show(phone, SONGS);
}

/// The slides of the song that is open.
pub fn show_slides(phone: RwSignal<bool>) {
    show(phone, SLIDES);
}

/// `song` was picked. Another song brings its slides on the screen when they
/// arrive (`setup_scroll_on_song_shown`); the one that is open is there now.
pub fn song_picked(phone: RwSignal<bool>, open: RwSignal<Option<Presentation>>, song: &str) {
    if open.with_untracked(|open| open.as_ref().is_some_and(|p| p.id.to_string() == song)) {
        show_slides(phone);
    }
}

/// In the next frame, when the tap is drawn. A desktop shows it all at once.
fn show(phone: RwSignal<bool>, selector: &'static str) {
    if !phone.get_untracked() {
        return;
    }
    request_animation_frame(move || {
        if let Ok(Some(part)) = crate::utils::window::document().query_selector(selector) {
            bring_to_top(&part);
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
