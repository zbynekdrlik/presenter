//! The songs of the two halls (#555). Each hall reads the other's list and takes
//! what is newer there: a song, a name, a deletion. Nothing is ever sent, so
//! both sides are the same code. A song keeps the time of its last change, which
//! is why it does not travel back.
//!
//! Playlists, favourites and the stage layouts of slides are each hall's own.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Context;
use chrono::{DateTime, Utc};
use presenter_core::{LibraryMark, SongCopy, SongMark};
use presenter_kit::{every, NoAnswer, Peer};
use presenter_persistence::{sync_should_apply, Repository, SyncApplyOutcome};
use serde::{Deserialize, Serialize};

use crate::changes::{Changed, Changes};
use crate::turns::Turns;

#[cfg(test)]
mod tests;

const PERIOD: Duration = Duration::from_secs(30);
const ANSWER_WITHIN: Duration = Duration::from_secs(15);
/// So many songs in a row that the other hall does not even answer for: it is
/// gone, and the rest would only wait.
const GIVE_UP_AFTER: u32 = 3;

/// What one round took from the other hall.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pulled {
    /// Newer there.
    pub pulled: usize,
    /// Stored here.
    pub applied: usize,
    pub errors: usize,
}

/// How the exchange is doing (`GET /integrations/sync/status`).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub enabled: bool,
    pub peer_url: Option<String>,
    pub peer_version: Option<String>,
    pub peer_healthy: bool,
    pub last_run: Option<DateTime<Utc>>,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub pulled_last_cycle: usize,
    pub applied_last_cycle: usize,
    /// One song that fails does not stop the others.
    pub last_cycle_errors: usize,
}

#[derive(Clone)]
pub struct Exchange {
    repository: Repository,
    turns: Turns,
    changes: Changes,
    status: Arc<Mutex<SyncStatus>>,
}

impl Exchange {
    pub(crate) fn new(repository: Repository, turns: Turns, changes: Changes) -> Self {
        Self {
            repository,
            turns,
            changes,
            status: Arc::default(),
        }
    }

    /// Every song here, also those in the bin: what the other hall compares.
    ///
    /// # Errors
    /// The database.
    pub async fn songs(&self) -> anyhow::Result<Vec<SongMark>> {
        self.repository.list_sync_manifest().await
    }

    /// Every library here, also those in the bin.
    ///
    /// # Errors
    /// The database.
    pub async fn libraries(&self) -> anyhow::Result<Vec<LibraryMark>> {
        self.repository.list_library_sync_manifest().await
    }

    /// One whole song for the other hall.
    ///
    /// # Errors
    /// The database.
    pub async fn song(&self, sync_id: &str) -> anyhow::Result<Option<SongCopy>> {
        self.repository.fetch_sync_presentation(sync_id).await
    }

    #[must_use]
    pub fn status(&self) -> SyncStatus {
        self.status_now().clone()
    }

    fn status_now(&self) -> MutexGuard<'_, SyncStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Take what is newer in the `other` hall, now and every 30 seconds, as long
    /// as the server runs. Once, at the start of the server.
    pub fn start(&self, other: Peer) {
        self.start_every(other, PERIOD);
    }

    fn start_every(&self, other: Peer, period: Duration) {
        tracing::info!(peer_url = other.base(), "song sync enabled");
        {
            let mut status = self.status_now();
            status.enabled = true;
            status.peer_url = Some(other.base().to_string());
        }
        every(&(self.clone(), other), period, |(here, other)| async move {
            here.round(&other).await;
        });
    }

    async fn round(&self, other: &Peer) {
        let started = Utc::now();
        let version = version_of(other).await;
        let pulled = self.pull(other).await;
        let mut status = self.status_now();
        status.last_run = Some(started);
        status.peer_healthy = version.is_some() && pulled.is_ok();
        status.peer_version = version;
        let failure = match pulled {
            Ok(Pulled {
                pulled,
                applied,
                errors,
            }) => {
                status.pulled_last_cycle = pulled;
                status.applied_last_cycle = applied;
                status.last_cycle_errors = errors;
                // Each failure alone is no failure of the round; all of them are.
                let all = pulled > 0 && errors == pulled;
                all.then(|| format!("{errors}/{pulled} song fetches failed"))
            }
            Err(err) => {
                tracing::warn!(?err, "sync cycle failed");
                Some(err.to_string())
            }
        };
        if failure.is_none() {
            status.last_success = Some(Utc::now());
        }
        status.last_error = failure;
    }

    /// One round: take what is newer in the `other` hall.
    ///
    /// # Errors
    /// It gave no list of its songs, or stopped answering in the middle.
    pub async fn pull(&self, other: &Peer) -> anyhow::Result<Pulled> {
        // The libraries first: a song goes to the library with the name it has
        // there now.
        self.pull_libraries(other).await;

        let ours = self.repository.list_sync_manifest().await?;
        let ours: HashMap<String, DateTime<Utc>> = ours
            .into_iter()
            .map(|song| (song.sync_id, song.updated_at))
            .collect();
        let theirs = other.read::<Vec<SongMark>>("/sync/manifest", ANSWER_WITHIN);
        let theirs = theirs
            .await?
            .context("the other hall has no songs to read")?;
        // A song of ours is taken for theirs by its name only when they do not
        // have ours beside it (#558).
        let known: HashSet<String> = theirs.iter().map(|song| song.sync_id.clone()).collect();

        let mut round = Pulled::default();
        let mut silent = 0;
        for song in &theirs {
            let held = ours.get(&song.sync_id).copied();
            if !sync_should_apply(song.updated_at, song.deleted_at.is_some(), held) {
                continue;
            }
            round.pulled += 1;
            match self.pull_song(other, song, &known).await {
                Ok(stored) => {
                    silent = 0;
                    round.applied += usize::from(stored);
                }
                Err(err) => {
                    round.errors += 1;
                    let (sync_id, name) = (&song.sync_id, &song.name);
                    tracing::warn!(?err, %sync_id, %name, "sync: one song failed, the others go on");
                    // An answer that is no song still says that somebody is there.
                    let left = err.downcast_ref::<NoAnswer>();
                    let left = left.is_some_and(|answer| answer.unreachable);
                    silent = if left { silent + 1 } else { 0 };
                    anyhow::ensure!(
                        silent < GIVE_UP_AFTER,
                        "the other hall stopped answering: {} stored, {} failed before that",
                        round.applied,
                        round.errors
                    );
                }
            }
        }
        Ok(round)
    }

    /// Names and deletions of libraries (#578). Whatever fails here does not
    /// stop the songs: they carry their own deletions.
    async fn pull_libraries(&self, other: &Peer) {
        let theirs = other.read::<Vec<LibraryMark>>("/sync/libraries/manifest", ANSWER_WITHIN);
        let theirs = match theirs.await {
            Ok(Some(theirs)) => theirs,
            Ok(None) => {
                tracing::info!("sync: the other hall has no list of libraries (older version?)");
                return;
            }
            Err(error) => {
                tracing::warn!(%error, "sync: no list of libraries, only songs are compared");
                return;
            }
        };
        for library in &theirs {
            match self.repository.apply_sync_library(library).await {
                Ok(outcome) if outcome.wrote() => self.changes.tell(Changed::Names),
                Ok(_) => {}
                Err(err) => {
                    let name = &library.name;
                    tracing::warn!(?err, %name, "sync: one library failed, the others go on");
                }
            }
        }
    }

    /// `true`: it was stored here.
    async fn pull_song(
        &self,
        other: &Peer,
        mark: &SongMark,
        known: &HashSet<String>,
    ) -> anyhow::Result<bool> {
        let address = format!("/sync/presentations/{}", mark.sync_id);
        let song = other.read::<SongCopy>(&address, ANSWER_WITHIN).await?;
        let song = song.context("the other hall does not have it any more")?;

        // The turn only now: an edit here must not wait for the network (#558).
        let repository = &self.repository;
        let target = repository.resolve_sync_apply_target(&song, known).await?;
        let _turn = match target {
            Some(id) => Some(self.turns.of(id).await),
            None => None,
        };
        let (outcome, stored) = repository.apply_sync_presentation(&song, known).await?;
        if !outcome.wrote() {
            return Ok(false);
        }
        self.changes.tell(if outcome.changed_names() {
            Changed::Names
        } else {
            Changed::Content
        });
        let (sync_id, name) = (&mark.sync_id, &mark.name);
        if outcome != SyncApplyOutcome::Created && stored != target {
            // The song that would match changed between the two questions. It is
            // stored right either way; only its turn was another one's.
            tracing::warn!(%sync_id, %name, ?target, ?stored, "sync: stored in another song than locked");
        }
        tracing::info!(%sync_id, %name, ?outcome, "sync applied");
        Ok(true)
    }
}

async fn version_of(other: &Peer) -> Option<String> {
    #[derive(Deserialize)]
    struct Health {
        version: String,
    }
    let health = other.read::<Health>("/healthz", ANSWER_WITHIN).await;
    health.ok().flatten().map(|health| health.version)
}
