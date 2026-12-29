//! What came or went under a finger with its first tap must not take the second
//! tap of a double tap: a slide would go to the wall.

use leptos::prelude::*;

use crate::state::app_context::AppContext;

/// The second tap of a double tap lands within this.
const SHIELD_MS: u32 = 350;

/// From now on, for a moment, a tap falls on nothing (drawn by `more_sheet.rs`).
pub fn raise(ctx: AppContext) {
    let shield = ctx.tap_shield;
    shield.set(true);
    gloo_timers::callback::Timeout::new(SHIELD_MS, move || shield.set(false)).forget();
}
