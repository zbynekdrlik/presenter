//! Something that is so for a moment: taps fall on nothing, cards settle.

use gloo_timers::callback::Timeout;
use leptos::prelude::*;

#[derive(Clone, Copy)]
pub struct Moment {
    is_on: RwSignal<bool>,
    /// The number of the last start: only its own end counts.
    started: StoredValue<u64>,
}

impl Moment {
    pub fn new() -> Self {
        Self {
            is_on: RwSignal::new(false),
            started: StoredValue::new(0),
        }
    }

    /// From now on, for `ms` milliseconds. Started again, it lasts from then.
    pub fn start(self, ms: u32) {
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
