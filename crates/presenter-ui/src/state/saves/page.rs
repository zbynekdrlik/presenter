//! The moments of the page that texts on their way must not wait for: it is
//! hidden or closed, it is seen again, the network is back.

use leptos::ev;
use leptos::prelude::*;
use web_sys::VisibilityState;

use super::run::{again, leave, Kept};
use super::Saves;
use crate::utils::window::document;

/// Look after the texts of `s` until the owner goes. `hand_over` hands over
/// what stands in a field nobody left (`run::hand_over`). While the server is
/// not known to have everything, the browser asks before it closes the page.
pub fn look_after<S: Kept>(s: S, hand_over: impl Fn() + Copy + 'static) {
    let gone = move || {
        hand_over();
        leave(s);
    };
    let online = window_event_listener(ev::online, move |_| again(s, "the network is back"));
    let closed = window_event_listener(ev::pagehide, move |_| gone());
    let turned = window_event_listener_untyped("visibilitychange", move |_| {
        if document().visibility_state() == VisibilityState::Hidden {
            gone();
        } else {
            again(s, "the page is seen again");
        }
    });
    let asked = window_event_listener(ev::beforeunload, move |event| {
        if s.saves().try_with_value(Saves::is_empty) == Some(false) {
            event.prevent_default();
        }
    });
    on_cleanup(move || {
        online.remove();
        closed.remove();
        turned.remove();
        asked.remove();
    });
}
