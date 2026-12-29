//! Something that is so for a moment: taps fall on nothing, cards settle.

use gloo_timers::callback::Timeout;
use leptos::prelude::*;

use super::window::now_ms;

#[derive(Clone, Copy)]
pub struct Moment {
    is_on: RwSignal<bool>,
    /// The number of the last start: only its own end counts.
    started: StoredValue<u64>,
    /// When it is over, by the page's clock.
    ends_at: StoredValue<f64>,
}

impl Moment {
    pub fn new() -> Self {
        Self {
            is_on: RwSignal::new(false),
            started: StoredValue::new(0),
            ends_at: StoredValue::new(0.0),
        }
    }

    /// From now on, for `ms` milliseconds. Started again, it lasts from then;
    /// a shorter one does not cut a longer one.
    pub fn start(self, ms: u32) {
        let ends_at = now_ms() + f64::from(ms);
        if self.is_on.get_untracked() && self.ends_at.get_value() > ends_at {
            return;
        }
        self.ends_at.set_value(ends_at);
        let number = self.started.try_update_value(|last| {
            *last += 1;
            *last
        });
        self.is_on.set(true);
        let end = move || {
            if self.started.try_get_value() == number {
                self.is_on.try_set(false);
            }
        };
        Timeout::new(ms, end).forget();
    }

    pub fn get(self) -> bool {
        self.is_on.get()
    }

    pub fn get_untracked(self) -> bool {
        self.is_on.get_untracked()
    }
}

impl Default for Moment {
    fn default() -> Self {
        Self::new()
    }
}
