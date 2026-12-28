//! A choice that the server confirms. The page shows it the moment the user
//! makes it; from then on what the server tells is on, and a refusal brings the
//! one before back.

use leptos::prelude::*;

pub struct Choice<T: 'static> {
    /// What the server told last.
    told: ReadSignal<T>,
    /// Chosen here, not told yet.
    mine: RwSignal<Option<T>>,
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
        Self { told, mine }
    }

    pub fn get(self) -> T {
        self.mine.get().unwrap_or_else(|| self.told.get())
    }

    pub fn get_untracked(self) -> T {
        self.mine
            .get_untracked()
            .unwrap_or_else(|| self.told.get_untracked())
    }

    pub fn make(self, choice: T) {
        self.mine.set(Some(choice));
    }

    pub fn refused(self) {
        let _ = self.mine.try_set(None);
    }
}
