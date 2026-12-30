//! The Drive mirror behind the stream PLAYBACK element (#843).
//!
//! Every Drive folder referenced by a `playback` element (across all outputs)
//! is mirrored into `<stream-assets>/playback/<folder_id>/` by ONE background
//! task ([`worker`]), one folder at a time. A pass runs every [`SYNC_INTERVAL`],
//! after a change of the scenes (a new or edited element) and when the operator
//! presses „Obnoviť" (`POST /stream/api/playback/refresh`).
//!
//! - [`sync::sync_folder`] mirrors one folder (list → HEAD → download changed →
//!   manifest → prune).
//! - [`manifest`] is the on-disk playlist + its pure helpers.
//! - [`plain`] makes the copy of an `mp4` or `m4a` for a browser without the
//!   licensed codecs (#1188); [`copies`] says of which file.
//! - [`PlaybackSync`] is the shared, `Arc`-backed state: the Drive client, the
//!   "refresh" nudge, which folders are queued/syncing (the API's `syncing`),
//!   folders asked for by a refresh before any element names them, and the
//!   per-folder failure streaks of the #484 log gate.
//!
//! Files that somebody uploads for the element (#1202) lie beside the mirrored
//! folders, in one of their own ([`uploads`]).
//!
//! The mirror is not the uploaded pictures (`assets.rs`): those the operator
//! manages; these files belong to the sync, which prunes them.

mod copies;
mod manifest;
mod plain;
#[cfg(any(test, feature = "test-helpers"))]
pub mod stand_in;
mod sync;
#[cfg(test)]
mod tests;
mod uploads;
#[cfg(test)]
mod uploads_tests;
mod worker;
#[cfg(test)]
mod worker_tests;

use presenter_kit::retry_pause;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use presenter_core::DriveFolder;
use presenter_persistence::Repository;

use self::manifest::{Manifest, COPY_EXT, SMALL_EXT};
use self::plain::Converter;
use self::uploads::Uploads;
use crate::drive::{DriveClient, DriveConfig};
use presenter_kit::Env;

/// How often every referenced folder is re-listed.
const SYNC_INTERVAL: Duration = Duration::from_secs(300);
/// A burst of config changes / refreshes within this window runs one pass.
const TRIGGER_DEBOUNCE: Duration = Duration::from_secs(2);
/// A config-change pass skips a folder synced less than this long ago (an
/// element drag must not re-HEAD every file of every folder); a new folder,
/// a periodic pass and a refresh always sync.
const CONFIG_RESYNC_MIN_AGE_SECS: i64 = 60;
/// A cached folder no element references any more is deleted once its last
/// sync is this old, so an element removed for a moment (or a folder synced by
/// a refresh before its element was saved) does not lose its mirror at once.
const UNREFERENCED_GRACE_SECS: i64 = 24 * 3600;

/// Why a sync pass runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SyncTrigger {
    /// The [`SYNC_INTERVAL`] ticker (and the startup pass).
    Periodic,
    /// An element was created or edited.
    ConfigChanged,
    /// The operator's „Obnoviť".
    Forced,
}

impl SyncTrigger {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Periodic => "periodic",
            Self::ConfigChanged => "config-changed",
            Self::Forced => "refresh",
        }
    }
}

/// `true` when a pass for `trigger` should sync a folder whose current
/// manifest is `manifest`.
fn should_sync(trigger: SyncTrigger, manifest: Option<&Manifest>, now: DateTime<Utc>) -> bool {
    match trigger {
        SyncTrigger::Periodic | SyncTrigger::Forced => true,
        SyncTrigger::ConfigChanged => match manifest.and_then(|m| m.synced_at) {
            None => true,
            Some(synced_at) => (now - synced_at).num_seconds() >= CONFIG_RESYNC_MIN_AGE_SECS,
        },
    }
}

/// `true` when an UNREFERENCED folder's cache may be deleted: its last activity
/// (`synced_at`, else `error_at`) is older than the grace period. A folder
/// with no manifest at all is a crash leftover and goes at once.
fn should_prune_unreferenced(manifest: Option<&Manifest>, now: DateTime<Utc>) -> bool {
    let last_activity = manifest.and_then(|m| m.synced_at.or(m.error_at));
    match last_activity {
        None => true,
        Some(at) => (now - at).num_seconds() >= UNREFERENCED_GRACE_SECS,
    }
}

/// First retry delay of a file that failed; doubles per consecutive failure.
const FILE_RETRY_BASE: Duration = Duration::from_secs(300);
/// Longest wait before a failing file is tried again.
const FILE_RETRY_MAX: Duration = Duration::from_secs(6 * 3600);

/// How long a file that failed `streak` syncs in a row waits before the next
/// try: 5 min, 10, 20, … capped at 6 h. ("Obnoviť" retries at once.)
fn retry_backoff(streak: u32) -> Duration {
    retry_pause(FILE_RETRY_BASE, streak, FILE_RETRY_MAX)
}

/// Default byte budget of the whole mirror (all folders and the uploads
/// together), in GiB.
const DEFAULT_BUDGET_GIB: u64 = 20;
const GIB: u64 = 1024 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct PlaybackConfig {
    /// `PRESENTER_PLAYBACK_MAX_GB`: whole GiB, more than none.
    budget_gib: u64,
    drive: DriveConfig,
}

impl PlaybackConfig {
    pub(crate) fn read(env: &Env) -> Self {
        let gib = env.parsed("PRESENTER_PLAYBACK_MAX_GB");
        Self {
            budget_gib: gib.map_or(DEFAULT_BUDGET_GIB, NonZeroU64::get),
            drive: DriveConfig::read(env),
        }
    }
}

/// The mirror-wide byte budget: the mirror shares the disk with
/// `presenter.db`, so a huge folder (or refreshes of many folders) must stop
/// at a limit instead of filling the disk. `used` is the cached bytes of every
/// folder; a download that would pass `limit` is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Budget {
    pub(super) limit: u64,
    pub(super) used: u64,
}

impl Budget {
    pub(super) fn remaining(self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    /// A copy (#1188) may only use the first half: it must never be the reason
    /// why an original is refused. (Not one without which nothing plays the film.)
    pub(super) fn has_room_for_a_copy(self, size: u64) -> bool {
        self.used.saturating_add(size) <= self.limit / 2
    }
}

/// The films, pictures and songs that the elements name: of folders of Drive, and
/// uploaded ones.
#[derive(Clone)]
pub struct Playback {
    repository: Repository,
    /// One folder in it per folder of Drive, and the one of the uploads.
    root: PathBuf,
    sync: PlaybackSync,
    uploads: Uploads,
}

/// Which of the files that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    Itself,
    /// For a browser without the licensed codecs (#1188).
    Copy,
    /// For a list of many (#1202).
    Small,
}

impl Version {
    fn of(ext: &str) -> Self {
        match ext {
            COPY_EXT => Self::Copy,
            SMALL_EXT => Self::Small,
            _ => Self::Itself,
        }
    }
}

/// A mirrored file, to be sent.
pub struct Mirrored {
    pub path: PathBuf,
    pub mime: String,
}

impl Playback {
    pub(crate) fn new(repository: Repository, root: PathBuf, config: &PlaybackConfig) -> Self {
        Self {
            repository,
            uploads: Uploads::new(&root),
            root,
            sync: PlaybackSync::new(config),
        }
    }
}

/// Shared sync state, cheap to clone (one `Arc`).
#[derive(Clone)]
struct PlaybackSync {
    inner: Arc<Inner>,
}

struct Inner {
    /// Built (and logged) on the first sync, so a validate-mode boot or a unit
    /// test that never syncs never builds one.
    client: OnceLock<DriveClient>,
    drive: DriveConfig,
    /// The mirror-wide byte budget (`PRESENTER_PLAYBACK_MAX_GB`).
    budget_limit: u64,
    /// Wakes the worker for a refresh pass (a stored permit if it is busy).
    nudge: tokio::sync::Notify,
    /// Folders queued or being synced right now (the API's `syncing`).
    pending: Mutex<HashSet<String>>,
    /// Folders a refresh asked for that no element may name yet.
    extra: Mutex<HashMap<String, DriveFolder>>,
    /// Consecutive failed syncs per folder (#484 log gate).
    failures: Mutex<HashMap<String, u32>>,
    /// One pass at a time (the worker and a test can never overlap).
    pass_lock: tokio::sync::Mutex<()>,
    /// Told after every pass: the files may be others now.
    passes: tokio::sync::Notify,
    /// Makes the copies (#1188), one at a time.
    converter: OnceLock<Converter>,
    copies_lock: tokio::sync::Mutex<()>,
}

impl PlaybackSync {
    pub(super) fn new(config: &PlaybackConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                client: OnceLock::new(),
                drive: config.drive.clone(),
                budget_limit: config.budget_gib.saturating_mul(GIB),
                nudge: tokio::sync::Notify::new(),
                pending: Mutex::new(HashSet::new()),
                extra: Mutex::new(HashMap::new()),
                failures: Mutex::new(HashMap::new()),
                pass_lock: tokio::sync::Mutex::new(()),
                passes: tokio::sync::Notify::new(),
                converter: OnceLock::new(),
                copies_lock: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Convert with another program than `ffmpeg`.
    #[cfg(test)]
    pub(super) fn convert_with(&self, converter: Converter) {
        let _ = self.inner.converter.set(converter);
    }

    pub(super) fn converter(&self) -> &Converter {
        self.inner.converter.get_or_init(Converter::default)
    }

    /// Hold while making copies; `None` while somebody else makes them.
    pub(super) fn try_lock_copies(&self) -> Option<tokio::sync::MutexGuard<'_, ()>> {
        self.inner.copies_lock.try_lock().ok()
    }

    /// The Drive client, built (and logged) on first use.
    pub(super) fn client(&self) -> &DriveClient {
        let config = &self.inner.drive;
        let client = &self.inner.client;
        client.get_or_init(|| DriveClient::new(config.clone()))
    }

    pub(super) fn budget_limit(&self) -> u64 {
        self.inner.budget_limit
    }

    /// Ask the worker for a refresh pass.
    pub(super) fn nudge(&self) {
        self.inner.nudge.notify_one();
    }

    /// Resolves at the next [`Self::nudge`] (at once if one is pending).
    pub(super) async fn nudged(&self) {
        self.inner.nudge.notified().await;
    }

    /// Hold while running a pass.
    pub(super) async fn lock_pass(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.inner.pass_lock.lock().await
    }

    pub(super) fn tell_pass(&self) {
        self.inner.passes.notify_waiters();
    }

    /// Resolves after the next pass that ends from now on.
    pub(super) fn next_pass(&self) -> tokio::sync::futures::Notified<'_> {
        self.inner.passes.notified()
    }

    pub(super) fn mark_pending<I: IntoIterator<Item = String>>(&self, folder_ids: I) {
        lock(&self.inner.pending).extend(folder_ids);
    }

    pub(super) fn clear_pending(&self, folder_id: &str) {
        lock(&self.inner.pending).remove(folder_id);
    }

    /// The folders marked right now.
    pub(super) fn pending_snapshot(&self) -> HashSet<String> {
        lock(&self.inner.pending).clone()
    }

    pub(super) fn is_pending(&self, folder_id: &str) -> bool {
        lock(&self.inner.pending).contains(folder_id)
    }

    /// Remember a folder a refresh asked for (synced by the next pass even if
    /// no saved element names it yet).
    pub(super) fn add_extra(&self, folder: DriveFolder) {
        lock(&self.inner.extra).insert(folder.id.clone(), folder);
    }

    pub(super) fn take_extras(&self) -> Vec<DriveFolder> {
        lock(&self.inner.extra).drain().map(|(_, f)| f).collect()
    }

    /// Count a failed sync of `folder_id`; returns the new streak.
    pub(super) fn record_failure(&self, folder_id: &str) -> u32 {
        let mut failures = lock(&self.inner.failures);
        let streak = failures.entry(folder_id.to_string()).or_insert(0);
        *streak = streak.saturating_add(1);
        *streak
    }

    /// A successful sync ends the streak; returns the streak that ended.
    pub(super) fn record_success(&self, folder_id: &str) -> u32 {
        lock(&self.inner.failures)
            .remove(folder_id)
            .unwrap_or_default()
    }
}

/// These locks are never held across an `.await`; a poisoned lock still holds
/// a consistent set/map (every mutation is a single insert/remove).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
