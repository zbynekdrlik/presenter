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

use super::POLL_INTERVAL_MS;

/// Spacing of the reads while a song start is undecided. Each one is 1.6 MB
/// in production, so only then.
const WAITING_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// A song AbleSet names for at least this long is the one that plays. Named
/// for less, it may be a moment's wrong song in the middle of another.
pub(crate) const STEADY: Duration = Duration::from_millis(1500);

/// How often the tracker reads AbleSet. A pace ends by itself at its time,
/// whatever becomes of whoever set it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ReadPace {
    /// Every 250 ms, with the #735 back-off when AbleSet does not answer.
    #[default]
    Normal,
    /// Every 250 ms without the back-off: a song start can still be
    /// corrected, also when it came in the middle of an outage.
    Watching(Instant),
    /// Every 100 ms: a song start waits for the answer.
    Waiting(Instant),
}

/// A song and when it became the active one (see `song_since`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedSong {
    id: String,
    since: Option<Instant>,
}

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
    /// The song before that one. When AbleSet is back on it in less than
    /// [`STEADY`], it never left: a moment's wrong song is no change either.
    pub(crate) before: Option<NamedSong>,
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
    pace: Mutex<ReadPace>,
    change_log: Mutex<LogBudget>,
}

impl SongWatch {
    pub(super) fn new() -> Self {
        Self {
            tx: watch::channel(SongObservation::default()).0,
            wake: Notify::new(),
            pace: Mutex::new(ReadPace::Normal),
            change_log: Mutex::new(LogBudget::default()),
        }
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<SongObservation> {
        self.tx.subscribe()
    }

    pub(super) fn latest(&self) -> SongObservation {
        self.tx.borrow().clone()
    }

    /// Forget everything: the settings changed (another host, or off). Off
    /// keeps the last song for the trace of a note that comes anyway (#655).
    pub(super) fn reset(&self, enabled: bool) {
        let song = self.latest().song.filter(|_| !enabled);
        self.tx.send_replace(SongObservation {
            enabled,
            song,
            ..SongObservation::default()
        });
    }

    /// Read now; a read that is already running is restarted.
    pub(super) fn read_now(&self) {
        self.wake.notify_one();
    }

    pub(super) fn set_pace(&self, pace: ReadPace) {
        *self.pace.lock().unwrap_or_else(PoisonError::into_inner) = pace;
    }

    /// The pause before the next read while a pace is set, else `None`.
    pub(super) fn paced_interval(&self) -> Option<Duration> {
        let pace = *self.pace.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        match pace {
            ReadPace::Waiting(until) if now < until => Some(WAITING_POLL_INTERVAL),
            ReadPace::Watching(until) if now < until => {
                Some(Duration::from_millis(POLL_INTERVAL_MS))
            }
            _ => None,
        }
    }

    pub(super) async fn read_requested(&self) {
        self.wake.notified().await;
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
        let (song_since, before) = since_and_before(&previous, song_id.as_deref(), now);
        let last_named = song_id.clone().or_else(|| previous.last_named.clone());
        let next = SongObservation {
            enabled: true,
            ok: true,
            requested_at: Some(requested_at),
            song_id,
            song,
            song_since,
            last_named,
            before,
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

/// `song_since` and `before` once a read names `song_id`.
fn since_and_before(
    previous: &SongObservation,
    song_id: Option<&str>,
    now: Instant,
) -> (Option<Instant>, Option<NamedSong>) {
    let unchanged = (previous.song_since, previous.before.clone());
    let Some(id) = song_id else { return unchanged };
    if previous.requested_at.is_none() || previous.last_named.as_deref() == Some(id) {
        return unchanged;
    }
    let only_a_moment = previous
        .song_since
        .is_some_and(|since| now.saturating_duration_since(since) < STEADY);
    if let Some(before) = previous.before.as_ref().filter(|b| b.id == id) {
        if only_a_moment {
            return (before.since, None);
        }
    }
    let left = previous.last_named.clone().map(|id| NamedSong {
        id,
        since: previous.song_since,
    });
    (Some(now), left)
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

    async fn pass(ms: u64) {
        tokio::time::advance(Duration::from_millis(ms)).await;
    }

    /// A for long, B for `away` ms, A again: is A's old time kept?
    async fn back_after(away: u64) -> bool {
        let watch = SongWatch::new();
        watch.succeeded(Instant::now(), Some("x".into()), song("009"));
        pass(5000).await;
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        let started = watch.latest().song_since;
        assert!(started.is_some());
        pass(60_000).await;
        watch.succeeded(Instant::now(), Some("b".into()), song("002"));
        assert_eq!(watch.latest().song_since, Some(Instant::now()));
        pass(away).await;
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        let kept = watch.latest().song_since == started;
        assert!(kept || watch.latest().song_since == Some(Instant::now()));
        kept
    }

    #[tokio::test(start_paused = true)]
    async fn a_song_named_for_less_than_steady_is_no_change() {
        assert!(back_after(250).await);
        assert!(back_after(1499).await);
        assert!(!back_after(1500).await);
        assert!(!back_after(60_000).await);
    }

    /// The first song ever seen has no time; back on it, it has none again.
    #[tokio::test(start_paused = true)]
    async fn the_first_song_stays_without_a_time_after_a_moment_away() {
        let watch = SongWatch::new();
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        pass(300).await;
        watch.succeeded(Instant::now(), Some("b".into()), song("002"));
        pass(300).await;
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        assert_eq!(watch.latest().song_since, None);
        // Each moment is judged by itself.
        pass(300).await;
        watch.succeeded(Instant::now(), Some("b".into()), song("002"));
        assert_eq!(watch.latest().song_since, Some(Instant::now()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_pace_ends_at_its_time_and_when_it_is_taken_back() {
        let watch = SongWatch::new();
        assert_eq!(watch.paced_interval(), None);
        let until = Instant::now() + Duration::from_secs(2);
        for (pace, interval) in [
            (ReadPace::Waiting(until), 100),
            (ReadPace::Watching(until), 250),
        ] {
            watch.set_pace(pace);
            assert_eq!(
                watch.paced_interval(),
                Some(Duration::from_millis(interval))
            );
            watch.set_pace(ReadPace::Normal);
            assert_eq!(watch.paced_interval(), None);
        }
        watch.set_pace(ReadPace::Waiting(until));
        pass(1999).await;
        assert!(watch.paced_interval().is_some());
        pass(1).await;
        assert_eq!(watch.paced_interval(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn switched_off_it_keeps_only_the_last_song() {
        let watch = SongWatch::new();
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        watch.reset(false);
        let off = watch.latest();
        assert!(!off.enabled && !off.ok);
        assert_eq!((off.song_id.as_deref(), off.prefix()), (None, "001"));
        watch.reset(true);
        assert_eq!(watch.latest().prefix(), "-");
    }
}
