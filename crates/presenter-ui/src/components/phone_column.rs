//! Piesne and Pripravené on a phone are one column that scrolls: the lists
//! first, what a tap opened under them (#941, #1144). A tap would change
//! nothing on the screen, so it also brings what it opened to the top.

use std::cell::Cell;

use leptos::prelude::*;
use presenter_core::{Presentation, PresentationId};
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::JsCast;

const LISTS: &str = ".operator__worship [data-role=\"catalog\"]";
const SONGS: &str = ".operator__worship [data-role=\"catalog-bottom\"]";
const SLIDES: &str = ".operator__worship .operator__slides-column";

/// The slides are at the top of the column when they are this near to it, in px.
const AT_TOP: f64 = 8.0;

thread_local! {
    /// The operator is at the slides, not in the lists above them.
    static AT_SLIDES: Cell<bool> = const { Cell::new(false) };
}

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
pub fn song_picked(
    phone: RwSignal<bool>,
    open: RwSignal<Option<Presentation>>,
    song: PresentationId,
) {
    if open.with_untracked(|open| open.as_ref().is_some_and(|p| p.id == song)) {
        show_slides(phone);
    }
}

/// In the next frame, when the tap is drawn. A desktop shows it all at once.
fn show(phone: RwSignal<bool>, selector: &'static str) {
    if !phone.get_untracked() {
        return;
    }
    request_animation_frame(move || {
        AT_SLIDES.set(selector == SLIDES);
        bring_part_to_top(selector);
    });
}

fn bring_part_to_top(selector: &str) {
    if let Ok(Some(part)) = crate::utils::window::document().query_selector(selector) {
        bring_to_top(&part);
    }
}

/// The column scrolled: did the finger leave the slides, or come to them?
pub fn column_scrolled(phone: RwSignal<bool>) {
    if !phone.get_untracked() {
        return;
    }
    let Ok(Some(slides)) = crate::utils::window::document().query_selector(SLIDES) else {
        return;
    };
    let rect = slides.get_bounding_client_rect();
    if rect.height() <= 0.0 {
        return;
    }
    if let Some(scroller) = scroller_of(&slides) {
        let offset = rect.top() - scroller.get_bounding_client_rect().top();
        AT_SLIDES.set(offset.abs() <= AT_TOP);
    }
}

/// The lists above the slides grow and shrink without a tap: the songs of a
/// picked song's library arrive after its slides, the stage's next song is from
/// another library, somebody edits a playlist. An operator at the slides stays
/// at them. Chrome does this itself (scroll anchoring), Safari does not.
pub fn keep_slides_in_place(phone: RwSignal<bool>) {
    let Ok(Some(lists)) = crate::utils::window::document().query_selector(LISTS) else {
        return;
    };
    let resized = Closure::<dyn Fn()>::new(move || {
        if phone.get_untracked() && AT_SLIDES.get() {
            bring_part_to_top(SLIDES);
        }
    });
    // A browser without ResizeObserver keeps its own behaviour.
    if let Ok(observer) = web_sys::ResizeObserver::new(resized.as_ref().unchecked_ref()) {
        observer.observe(&lists);
    }
    // The page lives as long as the tab.
    resized.forget();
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
