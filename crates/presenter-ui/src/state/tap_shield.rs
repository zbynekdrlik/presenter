//! What came or went under a finger with its first tap must not take the second
//! tap of a double tap: a slide would go to the wall, or a question would be
//! answered before anybody has read it.

use crate::utils::moment::Moment;

/// The second tap of a double tap lands within this.
pub const DOUBLE_TAP_MS: u32 = 350;

/// While it is up, a tap falls on nothing. `components/talk.rs` draws it over
/// everything the page has.
#[derive(Clone, Copy, Default)]
pub struct TapShield(Moment);

impl TapShield {
    /// Up from now on, for a moment.
    pub fn raise(self) {
        self.0.start(DOUBLE_TAP_MS);
    }

    pub fn is_up(self) -> bool {
        self.0.get()
    }
}
