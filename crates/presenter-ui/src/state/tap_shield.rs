//! What came or went under a finger with its first tap must not take the second
//! tap of a double tap: a slide would go to the wall, or a question would be
//! answered before anybody has read it.

use leptos::prelude::*;

use crate::utils::moment::Moment;
use crate::utils::tap::is_from_keyboard;

/// The second tap of a double tap lands within this.
pub const DOUBLE_TAP_MS: u32 = 350;

/// A page that has not gone by then can be used again.
const LEAVING_MS: u32 = 15_000;

/// While it is up, a tap falls on nothing. `components/talk.rs` draws it over
/// everything the page has.
#[derive(Clone, Copy, Default)]
pub struct TapShield(Moment);

impl TapShield {
    /// Up from now on, for a moment.
    pub fn raise(self) {
        self.0.start(DOUBLE_TAP_MS);
    }

    /// The page is about to go. On a slow network it stays for a while, and
    /// somebody taps the key again.
    pub fn stay(self) {
        self.0.start(LEAVING_MS);
    }

    pub fn is_up(self) -> bool {
        self.0.get()
    }
}

/// A key that turns into its opposite under the finger, as „Zobraziť“ turns into
/// „Naživo“: for a moment after that it takes no tap, or the second tap of a
/// double one would take back what the first one did.
#[derive(Clone, Copy)]
pub struct TurningKey(Moment);

impl TurningKey {
    /// `state`: what the key is about, and whether that is on. The key turns only
    /// while it is about the same.
    pub fn new<K: PartialEq + 'static>(state: impl Fn() -> (K, bool) + 'static) -> Self {
        let rests = Moment::new();
        Effect::new(move |before: Option<(K, bool)>| {
            let now = state();
            if before.is_some_and(|before| before.0 == now.0 && before.1 != now.1) {
                rests.start(DOUBLE_TAP_MS);
            }
            now
        });
        Self(rests)
    }

    /// For `aria-disabled` while it takes none.
    pub fn rests(self) -> Option<&'static str> {
        self.0.get().then_some("true")
    }

    pub fn takes(self, ev: &web_sys::MouseEvent) -> bool {
        is_from_keyboard(ev) || !self.0.get_untracked()
    }
}
