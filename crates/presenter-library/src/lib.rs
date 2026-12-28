//! The church's songs (#1142): the libraries, the songs, their slides, the
//! playlists, and what the two halls take from each other.
//!
//! [`Songbook`] is the only way in. It takes the contract's questions and gives
//! its answers; what it does not do it says as a [`presenter_kit::Refusal`] or
//! as the database's own refusal. A change of slides comes back as
//! [`Edited`], because the stage may be showing that song. It tells the open
//! pages of its changes by itself.

mod exchange;
#[cfg(test)]
mod fixture;
mod libraries;
mod names;
mod playlists;
mod slides;
mod songs;
mod turns;

use std::sync::Arc;

use presenter_core::{LiveEvent, PresentationId, Tell};
use presenter_persistence::{Repository, PRUNE_HORIZON};

pub use exchange::{Exchange, Pulled, SyncStatus};
pub use libraries::Libraries;
pub use playlists::Playlists;
pub use slides::{Edit, Edited, Slides};
pub use songs::Songs;

use names::Names;
use turns::Turns;

/// The page with this song reads it again.
fn slides_changed(song: PresentationId) -> LiveEvent {
    LiveEvent::BibleSlidesChanged {
        presentation_id: song.to_string(),
    }
}

#[derive(Clone)]
pub struct Songbook {
    pub libraries: Libraries,
    pub songs: Songs,
    pub slides: Slides,
    pub playlists: Playlists,
    pub exchange: Exchange,
    names: Names,
    repository: Repository,
}

impl Songbook {
    #[must_use]
    pub fn new(repository: Repository, tell: Tell) -> Self {
        let (names, turns) = (Names::default(), Turns::default());
        Self {
            libraries: Libraries::new(repository.clone(), names.clone()),
            songs: Songs::new(repository.clone(), names.clone(), Arc::clone(&tell)),
            slides: Slides::new(repository.clone(), turns.clone(), tell),
            playlists: Playlists::new(repository.clone()),
            exchange: Exchange::new(repository.clone(), turns, names.clone()),
            names,
            repository,
        }
    }

    /// Another number than before: a song or a library came, went, moved or got
    /// another name. Who keeps something made of the names asks for it BEFORE
    /// reading them, and reads them again when it is another one.
    #[must_use]
    pub fn names_version(&self) -> u64 {
        self.names.version()
    }

    /// What lies in the bin longer than a month goes for good, the songs (#555)
    /// before the libraries (#578): those would take their songs along.
    pub async fn empty_the_bin(self) {
        let days = PRUNE_HORIZON.num_days();
        let songs = self.repository.prune_deleted_presentations(PRUNE_HORIZON);
        match songs.await {
            Ok(0) => {}
            Ok(songs) => tracing::info!(songs, days, "old songs left the bin"),
            Err(err) => tracing::warn!(?err, "the old songs in the bin stay"),
        }
        let libraries = self.repository.prune_deleted_libraries(PRUNE_HORIZON);
        match libraries.await {
            Ok(0) => {}
            Ok(libraries) => tracing::info!(libraries, days, "old libraries left the bin"),
            Err(err) => tracing::warn!(?err, "the old libraries in the bin stay"),
        }
    }
}
