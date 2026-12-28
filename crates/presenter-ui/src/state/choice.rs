//! A choice that the server confirms. The page shows it the moment the user
//! makes it; from then on what the server tells is on, and a refusal brings the
//! one before back.
//!
//! The server tells only the newest picture. When somebody else took the choice
//! back before this page was told of it, nothing changed for the page and it is
//! told nothing. So a choice that was taken counts for a few seconds more, and
//! then what the page was told.

use gloo_timers::callback::Timeout;
use leptos::prelude::*;

/// Longer than a message takes that is on its way.
const TOLD_WITHIN_MS: u32 = 3_000;

pub struct Choice<T: 'static> {
    /// What the server told last.
    told: ReadSignal<T>,
    /// Chosen here, not told yet.
    mine: RwSignal<Option<T>>,
    /// The newest choice made here.
    made: StoredValue<u32>,
}

impl<T> Clone for Choice<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Choice<T> {}

impl<T: Clone + Send + Sync + 'static> Choice<T> {
    pub fn of(told: ReadSignal<T>) -> Self {
        let mine = RwSignal::new(None);
        Effect::new(move |_| {
            told.track();
            mine.set(None);
        });
        Self {
            told,
            mine,
            made: StoredValue::new(0),
        }
    }

    pub fn get(self) -> T {
        self.mine.get().unwrap_or_else(|| self.told.get())
    }

    pub fn get_untracked(self) -> T {
        self.mine
            .get_untracked()
            .unwrap_or_else(|| self.told.get_untracked())
    }

    /// `choice` is on its way to the server. The answer belongs to
    /// [`Self::taken`] with the number, or to [`Self::refused`].
    pub fn make(self, choice: T) -> u32 {
        self.mine.set(Some(choice));
        self.made.update_value(|made| *made += 1);
        self.made.get_value()
    }

    /// The server took the choice with this number.
    pub fn taken(self, choice: u32) {
        let forget = move || {
            if self.made.try_get_value() == Some(choice) {
                let _ = self.mine.try_set(None);
            }
        };
        Timeout::new(TOLD_WITHIN_MS, forget).forget();
    }

    pub fn refused(self) {
        let _ = self.mine.try_set(None);
    }
}
