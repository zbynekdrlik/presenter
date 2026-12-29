//! The note of a save, on the slide it is of.

use std::hash::Hash;

use leptos::prelude::*;

use crate::state::save_note::{Notes, SaveStatus};

pub fn save_note<K>(notes: Notes<K>, slide: K) -> impl IntoView
where
    K: Copy + Eq + Hash + Send + Sync + 'static,
{
    let status =
        Memo::new(move |_| notes.with(|notes| notes.get(&slide).map(|(status, _)| *status)));
    move || {
        let (name, words) = match status.get()? {
            SaveStatus::Saving => ("saving", "Ukladám…"),
            SaveStatus::Saved => ("saved", "Uložené ✓"),
            SaveStatus::Failed => ("failed", "Uloženie zlyhalo"),
        };
        Some(view! {
            <span class="slide-saved" data-role="slide-save-indicator" data-status=name>{words}</span>
        })
    }
}
