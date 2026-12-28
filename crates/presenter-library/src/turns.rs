//! One change of a song at a time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use presenter_core::PresentationId;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

/// Held from reading the song until its change is stored, by an edit and by a
/// song that comes from the other hall (#558): a song stored in between would be
/// overwritten with what was read before it, and the loss would then travel to
/// the other hall as the newer song.
pub(crate) type Turn = OwnedMutexGuard<()>;

/// One lock for each song that was ever changed; a few thousand songs are not
/// worth forgetting any.
#[derive(Debug, Clone, Default)]
pub(crate) struct Turns(Arc<Mutex<HashMap<PresentationId, Arc<AsyncMutex<()>>>>>);

impl Turns {
    pub(crate) async fn of(&self, song: PresentationId) -> Turn {
        self.lock_of(song).lock_owned().await
    }

    fn lock_of(&self, song: PresentationId) -> Arc<AsyncMutex<()>> {
        let mut locks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(locks.entry(song).or_default())
    }

    #[cfg(test)]
    pub(crate) fn is_free(&self, song: PresentationId) -> bool {
        self.lock_of(song).try_lock().is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_song_has_one_turn_and_another_song_its_own() {
        let turns = Turns::default();
        let (song, other) = (PresentationId::new(), PresentationId::new());
        let first = turns.of(song).await;
        assert!(!turns.is_free(song));
        assert!(turns.is_free(other));

        let mut second = Box::pin(turns.of(song));
        tokio::select! {
            biased;
            _ = &mut second => panic!("two turns at once"),
            () = std::future::ready(()) => {}
        }
        drop(first);
        let _second = second.await;
        assert!(!turns.is_free(song));
    }
}
