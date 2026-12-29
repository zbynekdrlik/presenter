//! What became of the text just written on a slide: "Ukladám… / Uložené ✓ /
//! Uloženie zlyhalo" (#313), of a song's slide and of a prepared Bible slide.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;

/// Every save has its own number: a note fades only while it is still the note
/// of that save.
static NOTES: AtomicU64 = AtomicU64::new(0);

/// How long "Uložené ✓" stays.
const SAVED_SHOWN_MS: u32 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveStatus {
    Saving,
    Saved,
    Failed,
}

/// The notes of slides, by their ids.
pub type Notes<K> = RwSignal<HashMap<K, (SaveStatus, u64)>>;

/// The note on a slide while something of it is being saved.
#[derive(Clone, Copy)]
pub struct SaveNote<K: 'static> {
    notes: Notes<K>,
    slide: K,
    number: u64,
}

impl<K: Copy + Eq + Hash + Send + Sync + 'static> SaveNote<K> {
    pub fn new(notes: Notes<K>, slide: K, status: SaveStatus) -> Self {
        let number = NOTES.fetch_add(1, Ordering::Relaxed) + 1;
        let note = Self {
            notes,
            slide,
            number,
        };
        note.shows(status);
        note
    }

    fn shows(self, status: SaveStatus) {
        let _ = self.notes.try_update(|notes| {
            notes.insert(self.slide, (status, self.number));
        });
    }

    pub async fn saved(self) {
        self.shows(SaveStatus::Saved);
        TimeoutFuture::new(SAVED_SHOWN_MS).await;
        let _ = self.notes.try_update(|notes| {
            if notes.get(&self.slide).map(|(_, number)| *number) == Some(self.number) {
                notes.remove(&self.slide);
            }
        });
    }

    /// Stays until the next save of the slide.
    pub fn failed(self) {
        self.shows(SaveStatus::Failed);
    }
}
