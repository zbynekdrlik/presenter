//! When AbleSet was asked about its active song, and what it said (#1010).
//!
//! An OSC note and AbleSet's active song reach Presenter on two independent
//! paths, so a song start can only be decided from WHEN a read was asked. One
//! reader (the tracker) makes every read, so an older answer can never replace
//! a newer one; a song start asks it for a fresh read and watches the result.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use presenter_core::AbleSetSongSnapshot;
use tokio::sync::{watch, Notify};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::log_budget::LogBudget;

/// Spacing of the reads while a song start is undecided (normally 250 ms).
pub(super) const FAST_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// The last finished read of AbleSet's active song.
#[derive(Debug, Clone, Default)]
pub(crate) struct SongObservation {
    /// The AbleSet integration is on.
    pub(crate) enabled: bool,
    /// The last finished read succeeded. The song below stays the last KNOWN
    /// one when it failed.
    pub(crate) ok: bool,
    /// When the last finished read was asked. `None` = nothing read yet.
    pub(crate) requested_at: Option<Instant>,
    /// AbleSet's id of the active song; `None` = AbleSet has no active song.
    pub(crate) song_id: Option<String>,
    /// The active song, `None` also for one whose name has no number.
    pub(crate) song: Option<AbleSetSongSnapshot>,
    /// When the active song was first seen after ANOTHER one. `None` for the
    /// first song ever seen: how long it has been active is unknown.
    pub(crate) song_since: Option<Instant>,
    /// The last id AbleSet named: "no active song" for a moment and the same
    /// song again is no change.
    pub(crate) last_named: Option<String>,
}

impl SongObservation {
    pub(crate) fn prefix(&self) -> &str {
        self.song.as_ref().map_or("-", |song| song.prefix.as_str())
    }

    /// A successful read asked at or after `at`.
    pub(crate) fn read_since(&self, at: Instant) -> bool {
        self.ok && self.requested_at.is_some_and(|asked| asked >= at)
    }
}

pub(super) struct SongWatch {
    tx: watch::Sender<SongObservation>,
    /// Wakes the tracker for a fresh read; one that is already running is
    /// restarted (it may describe the moment before the note).
    wake: Notify,
    fast_until: Mutex<Option<Instant>>,
    change_log: Mutex<LogBudget>,
}

impl SongWatch {
    pub(super) fn new() -> Self {
        Self {
            tx: watch::channel(SongObservation::default()).0,
            wake: Notify::new(),
            fast_until: Mutex::new(None),
            change_log: Mutex::new(LogBudget::default()),
        }
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<SongObservation> {
        self.tx.subscribe()
    }

    pub(super) fn latest(&self) -> SongObservation {
        self.tx.borrow().clone()
    }

    /// Forget everything: the settings changed (another host, or off).
    pub(super) fn reset(&self, enabled: bool) {
        self.tx.send_replace(SongObservation {
            enabled,
            ..SongObservation::default()
        });
    }

    /// Read now, and every [`FAST_POLL_INTERVAL`] for `duration`.
    pub(super) fn request_reads(&self, duration: Duration) {
        *self
            .fast_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now() + duration);
        self.wake.notify_one();
    }

    pub(super) async fn read_requested(&self) {
        self.wake.notified().await;
    }

    pub(super) fn is_fast(&self) -> bool {
        self.fast_until
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|until| Instant::now() < until)
    }

    /// Record a successful read that was asked at `requested_at`.
    pub(super) fn succeeded(
        &self,
        requested_at: Instant,
        song_id: Option<String>,
        song: Option<AbleSetSongSnapshot>,
    ) {
        let now = Instant::now();
        let previous = self.latest();
        let changed = previous.song_id != song_id;
        let read_before = previous.requested_at.is_some();
        let song_since = match &song_id {
            Some(_) if read_before && previous.last_named != song_id => Some(now),
            _ => previous.song_since,
        };
        let last_named = song_id.clone().or_else(|| previous.last_named.clone());
        let next = SongObservation {
            enabled: true,
            ok: true,
            requested_at: Some(requested_at),
            song_id,
            song,
            song_since,
            last_named,
        };
        if changed {
            self.log_change(&previous, &next, now);
        }
        self.tx.send_replace(next);
    }

    /// Record a failed read: the last known song stays.
    pub(super) fn failed(&self, requested_at: Instant) {
        self.tx.send_modify(|observation| {
            observation.ok = false;
            observation.requested_at = Some(requested_at);
        });
    }

    fn log_change(&self, previous: &SongObservation, next: &SongObservation, now: Instant) {
        let read_ms = next
            .requested_at
            .map_or(0, |asked| (now - asked).as_millis() as u64);
        let allowed = self
            .change_log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .allow(now);
        let (from, to) = (previous.prefix(), next.prefix());
        match allowed {
            Some(suppressed) => info!(
                target: "presenter::song_start",
                from = %from,
                to = %to,
                read_ms,
                suppressed,
                "AbleSet song change seen"
            ),
            None => debug!(
                target: "presenter::song_start",
                from = %from, to = %to, read_ms, "AbleSet song change seen"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(prefix: &str) -> Option<AbleSetSongSnapshot> {
        let name = format!("{prefix} Song");
        Some(AbleSetSongSnapshot::new(
            name,
            prefix.to_string(),
            None,
            None,
        ))
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_change_after_a_known_song_has_a_time() {
        let watch = SongWatch::new();
        let asked = Instant::now();
        watch.succeeded(asked, Some("a".into()), song("001"));
        assert_eq!(watch.latest().song_since, None);

        tokio::time::advance(Duration::from_secs(5)).await;
        let changed = Instant::now();
        watch.succeeded(changed, Some("b".into()), song("002"));
        assert_eq!(watch.latest().song_since, Some(changed));

        tokio::time::advance(Duration::from_secs(5)).await;
        watch.succeeded(Instant::now(), Some("b".into()), song("002"));
        assert_eq!(watch.latest().song_since, Some(changed));

        // No active song for a moment, then the same one: no change.
        watch.succeeded(Instant::now(), None, None);
        watch.succeeded(Instant::now(), Some("b".into()), song("002"));
        assert_eq!(watch.latest().song_since, Some(changed));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_read_keeps_the_song_but_is_no_successful_read() {
        let watch = SongWatch::new();
        let first = Instant::now();
        watch.succeeded(first, Some("a".into()), song("001"));
        assert!(watch.latest().read_since(first));

        tokio::time::advance(Duration::from_secs(1)).await;
        watch.failed(Instant::now());
        let observation = watch.latest();
        assert!(!observation.read_since(first));
        assert_eq!(observation.song_id.as_deref(), Some("a"));
        assert_eq!(observation.prefix(), "001");
    }

    #[tokio::test(start_paused = true)]
    async fn fast_reads_end_by_themselves() {
        let watch = SongWatch::new();
        assert!(!watch.is_fast());
        watch.request_reads(Duration::from_secs(2));
        assert!(watch.is_fast());
        watch.read_requested().await;
        tokio::time::advance(Duration::from_millis(2001)).await;
        assert!(!watch.is_fast());
    }
}
