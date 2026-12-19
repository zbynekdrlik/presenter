//! The one reader of AbleSet: when it asks, and what an answer changes.
//!
//! While a song plays, its number is confirmed every 250 ms (#1095): a slide
//! note carries no song, so a song that is not confirmed runs under the last
//! known number. Only an AbleSet that does not answer at all is asked less
//! often (#735), and never less than once a second while notes come.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use presenter_core::extract_song_prefix;
use tokio::sync::oneshot;
use tokio::time::Instant;
use tracing::{debug, info, warn};

use super::fetch::{Answer, ReadError, SetlistClient, SetlistResponse, SetlistSong};
use super::song_watch::SongWatch;
use super::{AbleSetInner, AbleSetStatusInner, SetlistCachedSong, SongState};

pub(super) const POLL_INTERVAL_MS: u64 = 250;

/// Backoff cap when the AbleSet host is unreachable — a down host is re-polled
/// at most this often (#735), mirroring the resolume driver's `BACKOFF_CAP` (#484).
pub(super) const ABLESET_BACKOFF_CAP: Duration = Duration::from_secs(60);

/// A note this recent means that a song plays …
const NOTES_COMING: Duration = Duration::from_secs(60);

/// … and then the longest pause between two reads.
const PAUSE_WITH_NOTES: Duration = Duration::from_secs(1);

/// The first WARN of an outage comes at most this often, or an AbleSet that
/// fails every other read would fill the journal with first failures.
const WARN_SPACING: Duration = Duration::from_secs(60);

/// What a good read brought.
enum Setlist {
    New(Arc<SetlistResponse>),
    Unchanged(Arc<SetlistResponse>),
    /// AbleSet has none loaded.
    None,
}

pub(super) struct Tracker {
    inner: Arc<AbleSetInner>,
    client: SetlistClient,
    host: String,
    song_prefix_length: u8,
    active_id: Option<String>,
    fingerprint: Option<u64>,
    failures: Failures,
}

impl Tracker {
    pub(super) fn new(
        inner: Arc<AbleSetInner>,
        client: SetlistClient,
        host: String,
        song_prefix_length: u8,
    ) -> Self {
        Self {
            inner,
            client,
            host,
            song_prefix_length,
            active_id: None,
            fingerprint: None,
            failures: Failures::default(),
        }
    }

    pub(super) async fn run(mut self, mut shutdown: oneshot::Receiver<()>) {
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                () = wait_for_next_read(&self.inner.watch, self.failures.unanswered) => {}
            }
            let (requested_at, result) = tokio::select! {
                _ = &mut shutdown => break,
                read = read_setlist(&self.inner.watch, &mut self.client) => read,
            };
            match result {
                Ok(setlist) => {
                    if let Some(failed) = self.failures.ended() {
                        info!(
                            host = %self.host,
                            consecutive_failures = failed,
                            "AbleSet reachable again — resuming normal poll cadence (#735)"
                        );
                    }
                    match setlist {
                        Setlist::New(setlist) => self.take(requested_at, &setlist, true).await,
                        Setlist::Unchanged(setlist) => {
                            self.take(requested_at, &setlist, false).await;
                        }
                        Setlist::None => self.take_no_setlist(requested_at).await,
                    }
                }
                Err(err) => self.take_failure(requested_at, &err).await,
            }
        }
        self.inner.status.write().await.tracking = false;
    }

    /// `new` = its songs may differ from the ones cached; an unchanged setlist
    /// only confirms the active song.
    async fn take(&mut self, requested_at: Instant, setlist: &SetlistResponse, new: bool) {
        let active_id = setlist.active_song_id.clone();
        let mut status = self.inner.status.write().await;
        // #655 F1/F17: fingerprint-compares the setlist LIST itself
        // (independent of the active song) and rebuilds status.setlist_songs
        // on a real change — see refresh_setlist_songs for the full "why".
        let mut list_changed = false;
        if new {
            let (changed, fingerprint) =
                refresh_setlist_songs(&mut status, setlist, self.fingerprint);
            list_changed = changed;
            self.fingerprint = Some(fingerprint);
        }
        update_active_song_status(&mut status, setlist, self.song_prefix_length);
        let song = status.song_snapshot();
        drop(status);
        // Before the change signal: whoever hears it reads this.
        self.inner
            .watch
            .succeeded(requested_at, active_id.clone(), song);
        if list_changed {
            let _ = self.inner.setlist_changed_tx.send(());
        }
        if active_id != self.active_id {
            self.active_id = active_id;
            let _ = self.inner.song_changed_tx.send(());
        }
    }

    async fn take_no_setlist(&mut self, requested_at: Instant) {
        let mut status = self.inner.status.write().await;
        status.last_song = None;
        status.setlist_songs.clear();
        status.last_error = None;
        drop(status);
        self.inner.watch.succeeded(requested_at, None, None);
        if self.fingerprint.take().is_some() {
            let _ = self.inner.setlist_changed_tx.send(());
        }
    }

    async fn take_failure(&mut self, requested_at: Instant, err: &ReadError) {
        self.inner.status.write().await.last_error = Some(err.to_string());
        self.inner.watch.failed(requested_at);
        let no_answer = err.is_no_answer();
        // The quick reads of a song start must not push the back-off of the
        // normal cadence to its cap.
        let quick = self.inner.watch.paced_interval().is_some();
        if self.failures.add(no_answer, quick, Instant::now()) {
            warn!(
                ?err,
                host = %self.host,
                consecutive_failures = self.failures.streak,
                backing_off = no_answer,
                "AbleSet setlist poll failing (#735)"
            );
        } else {
            debug!(?err, "ableset fetch failed");
        }
    }
}

/// One read, with the time it was asked. A request for a fresh read restarts a
/// read that is already running: its answer may be older than the request.
async fn read_setlist(
    watch: &SongWatch,
    client: &mut SetlistClient,
) -> (Instant, Result<Setlist, ReadError>) {
    loop {
        let requested_at = Instant::now();
        tokio::select! {
            () = watch.read_requested() => watch.set_arriving(false),
            result = fetch(watch, client) => return (requested_at, result),
        }
    }
}

async fn fetch(watch: &SongWatch, client: &mut SetlistClient) -> Result<Setlist, ReadError> {
    Ok(match client.ask().await? {
        Answer::Unchanged(setlist) => Setlist::Unchanged(setlist),
        Answer::NoSetlist => Setlist::None,
        Answer::Arriving(response) => {
            watch.set_arriving(true);
            Setlist::New(client.receive(response).await?)
        }
    })
}

/// The pause between two reads. A note during it can only shorten it, so it is
/// worked out again when one arrives.
async fn wait_for_next_read(watch: &SongWatch, unanswered: u32) {
    let from = Instant::now();
    loop {
        let pause = poll_pause(watch.paced_interval(), unanswered, watch.since_note());
        tokio::select! {
            () = watch.read_requested() => return,
            () = watch.note_came() => {}
            () = tokio::time::sleep_until(from + pause) => return,
        }
    }
}

/// The pause before the next read: the pace of a waiting song start, else the
/// normal cadence or the back-off of an AbleSet that does not answer, which
/// stays short while notes come. `since_note` = how long ago the last slide
/// note arrived.
pub(super) fn poll_pause(
    paced: Option<Duration>,
    unanswered: u32,
    since_note: Option<Duration>,
) -> Duration {
    if let Some(pace) = paced {
        return pace;
    }
    let backoff = ableset_backoff_interval(unanswered);
    if since_note.is_some_and(|age| age < NOTES_COMING) {
        backoff.min(PAUSE_WITH_NOTES)
    } else {
        backoff
    }
}

/// Minimum spacing before the next AbleSet poll given `consecutive_failures`
/// consecutive unanswered reads (1-based). `0` → the normal [`POLL_INTERVAL_MS`]
/// cadence; otherwise exponential (0.5 s, 1 s, 2 s, …) capped at
/// [`ABLESET_BACKOFF_CAP`], so a down host stops being hammered every 250 ms
/// (#735). Mirrors the resolume driver's `backoff_interval` (#484). Pure +
/// deterministic → unit-tested without sleeping.
pub(super) fn ableset_backoff_interval(consecutive_failures: u32) -> Duration {
    if consecutive_failures == 0 {
        return Duration::from_millis(POLL_INTERVAL_MS);
    }
    // 500 ms * 2^(n-1), saturating, then capped. Shift clamped well under 64.
    let shift = consecutive_failures.saturating_sub(1).min(32);
    let ms = 500u64.saturating_mul(1u64 << shift);
    Duration::from_millis(ms).min(ABLESET_BACKOFF_CAP)
}

/// Whether to emit the WARN log line for the AbleSet poll failure with this
/// 1-based `consecutive_failures` count. Logs the first failure and then only at
/// power-of-two milestones, so a host down for N ticks produces ~log2(N)+1 WARN
/// lines instead of N — the resolume `should_log_error` idiom (#484), fixing the
/// 244,039-line flood of #735.
pub(super) fn should_log_ableset_failure(consecutive_failures: u32) -> bool {
    consecutive_failures > 0 && consecutive_failures.is_power_of_two()
}

/// The failed reads since the last good one.
#[derive(Debug, Default)]
struct Failures {
    /// All of them, for the log.
    streak: u32,
    /// The latest ones, as long as AbleSet did not answer at all: these, and
    /// only these, make the pauses longer.
    unanswered: u32,
    /// This streak was logged, so its end is too.
    logged: bool,
    last_warn: Option<Instant>,
}

impl Failures {
    /// Count one; `true` = log it.
    fn add(&mut self, no_answer: bool, quick: bool, now: Instant) -> bool {
        self.streak = self.streak.saturating_add(1);
        if !no_answer {
            self.unanswered = 0;
        } else if self.unanswered == 0 || !quick {
            self.unanswered = self.unanswered.saturating_add(1);
        }
        let may_begin = self
            .last_warn
            .is_none_or(|at| now.duration_since(at) >= WARN_SPACING);
        let log = should_log_ableset_failure(self.streak) && (self.logged || may_begin);
        if log {
            self.logged = true;
            self.last_warn = Some(now);
        }
        log
    }

    /// A read succeeded. The length of the streak that ended, if it was logged.
    fn ended(&mut self) -> Option<u32> {
        let ended = Self {
            last_warn: self.last_warn,
            ..Self::default()
        };
        let before = std::mem::replace(self, ended);
        before.logged.then_some(before.streak)
    }
}

/// Cheap per-tick fingerprint of the raw AbleSet setlist (#655 F1) — hashes
/// id/name/skipped-flag for every song WITHOUT cloning any strings, so it can
/// run on every 250ms poll tick regardless of whether anything changed. Only
/// a fingerprint CHANGE triggers the allocation-heavy `setlist_songs` rebuild
/// below (preserves the original allocation guard); comparing this instead of
/// only the active-song id is what lets a setlist loaded/reordered/edited
/// BEFORE the service starts (no active song yet) still be detected.
fn setlist_fingerprint(songs: &[SetlistSong]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for song in songs {
        song.id.hash(&mut hasher);
        let name: Option<&str> = song
            .meta
            .as_ref()
            .and_then(|m| m.name.as_deref().or(m.raw.as_deref()))
            .or_else(|| song.cue.as_ref().and_then(|c| c.name.as_deref()));
        name.hash(&mut hasher);
        let skipped = song.internal_meta.as_ref().is_some_and(|m| m.skipped);
        skipped.hash(&mut hasher);
    }
    hasher.finish()
}

/// #655 F1: the setlist LIST can change (loaded, reordered, songs
/// skipped/unskipped) independent of the active song -- a setlist loaded
/// before the service starts never has an active song at all, so gating the
/// rebuild on the active-song id alone left it permanently empty
/// pre-service. Fingerprint-compares the current tick's setlist against the
/// last tick's and rebuilds the cached `status.setlist_songs` only when it
/// actually changed, to avoid unnecessary allocations every 250ms.
///
/// Returns `(list_changed, new_fingerprint)`: the caller keeps the fingerprint
/// and fires `setlist_changed_tx` AFTER releasing the status write lock.
fn refresh_setlist_songs(
    status: &mut AbleSetStatusInner,
    setlist: &SetlistResponse,
    prev_setlist_fingerprint: Option<u64>,
) -> (bool, u64) {
    let new_fingerprint = setlist_fingerprint(&setlist.songs);
    let list_changed = prev_setlist_fingerprint != Some(new_fingerprint);

    if list_changed {
        // Rebuild cached song list only when the list actually changed to
        // avoid unnecessary allocations every 250ms.
        status.setlist_songs = setlist
            .songs
            .iter()
            .map(|s| {
                let name = s
                    .meta
                    .as_ref()
                    .and_then(|m| m.name.as_ref().cloned().or_else(|| m.raw.clone()))
                    .or_else(|| s.cue.as_ref().and_then(|c| c.name.clone()))
                    .unwrap_or_default();
                let skipped = s.internal_meta.as_ref().map_or(false, |m| m.skipped);
                SetlistCachedSong {
                    id: s.id.clone().unwrap_or_default(),
                    name,
                    skipped,
                }
            })
            .collect();
    }

    (list_changed, new_fingerprint)
}

/// Update `status.last_song` / `status.last_error` from the setlist's active
/// song. An active song without a number (or one the setlist does not list) is
/// NO song: keeping the previous one would show its slides for this song's
/// notes (#1010).
fn update_active_song_status(
    status: &mut AbleSetStatusInner,
    setlist: &SetlistResponse,
    song_prefix_length: u8,
) {
    status.last_error = None;
    let Some(active_id) = &setlist.active_song_id else {
        status.last_song = None;
        return;
    };
    let mut found = false;
    for (idx, song) in setlist.songs.iter().enumerate() {
        if song.id.as_deref() == Some(active_id.as_str()) {
            // `status.setlist_songs` is always current here: freshly rebuilt by
            // `refresh_setlist_songs` if the list changed, or left as-is from a
            // prior tick whose fingerprint proves it is still identical.
            let Some(name) = status.setlist_songs.get(idx).map(|s| s.name.clone()) else {
                continue;
            };
            if let Some(prefix) = extract_song_prefix(&name, song_prefix_length) {
                let index = song
                    .internal_meta
                    .as_ref()
                    .and_then(|m| m.order)
                    .or(Some(idx as u32));
                status.last_song = Some(SongState {
                    id: active_id.clone(),
                    name,
                    prefix,
                    index,
                    last_seen_at: Utc::now(),
                });
                found = true;
            } else {
                status.last_error = Some(format!(
                    "unable to extract prefix of length {} from song '{name}'",
                    song_prefix_length
                ));
            }
            break;
        }
    }
    if !found {
        status.last_song = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// How long the pause after `unanswered` reads lasts when `event` happens
    /// `after` its begin.
    async fn pause_with(unanswered: u32, after: Duration, event: impl Fn(&SongWatch)) -> u128 {
        let watch = SongWatch::new();
        let begin = Instant::now();
        let happens = async {
            tokio::time::sleep(after).await;
            event(&watch);
        };
        let (ended, ()) = tokio::join!(
            async {
                wait_for_next_read(&watch, unanswered).await;
                begin.elapsed()
            },
            happens
        );
        ended.as_millis()
    }

    /// A note in the middle of a long pause: AbleSet is asked a second after
    /// the last read, or at once when that second is over.
    #[tokio::test(start_paused = true)]
    async fn a_note_shortens_a_long_pause_that_already_runs() {
        let note = SongWatch::note_arrived;
        assert_eq!(pause_with(20, SECOND * 70, |_| ()).await, 60_000);
        assert_eq!(pause_with(20, SECOND * 30, note).await, 30_000);
        assert_eq!(pause_with(20, SECOND / 5, note).await, 1000);
        // It never makes a short one longer.
        assert_eq!(pause_with(0, SECOND / 5, note).await, 250);
        assert_eq!(pause_with(1, SECOND / 5, note).await, 500);
    }

    #[tokio::test(start_paused = true)]
    async fn a_song_start_ends_a_long_pause_at_once() {
        let elapsed = pause_with(20, SECOND * 30, SongWatch::read_now).await;
        assert_eq!(elapsed, 30_000);
    }

    /// Only an AbleSet that does not answer is asked less often; a broken
    /// body is retried at the normal pace, however often it breaks.
    #[tokio::test(start_paused = true)]
    async fn only_unanswered_reads_lengthen_the_pause() {
        let now = Instant::now();
        let mut failures = Failures::default();
        for _ in 0..50 {
            failures.add(false, false, now);
        }
        assert_eq!((failures.streak, failures.unanswered), (50, 0));
        for count in 1..=3 {
            failures.add(true, false, now);
            assert_eq!(failures.unanswered, count);
        }
        // The quick reads of a waiting start count once at most.
        failures.add(true, true, now);
        assert_eq!(failures.unanswered, 3);
        // An answer, though a broken one: the host is there.
        failures.add(false, false, now);
        assert_eq!(failures.unanswered, 0);
        failures.add(true, true, now);
        failures.add(true, true, now);
        assert_eq!(failures.unanswered, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_streak_is_logged_at_powers_of_two_and_its_end_once() {
        let mut failures = Failures::default();
        let logged: Vec<u32> = (1..=100)
            .filter(|_| failures.add(true, false, Instant::now()))
            .collect();
        assert_eq!(logged, [1, 2, 4, 8, 16, 32, 64]);
        assert_eq!(failures.ended(), Some(100));
        assert_eq!(failures.ended(), None);
    }

    /// Every other read fails, for an hour: one WARN and one recovery a
    /// minute, not two lines per failure.
    #[tokio::test(start_paused = true)]
    async fn reads_that_fail_now_and_then_do_not_flood_the_log() {
        let mut failures = Failures::default();
        let (mut begun, mut ended) = (0, 0);
        for _ in 0..7200 {
            begun += u32::from(failures.add(false, false, Instant::now()));
            ended += u32::from(failures.ended().is_some());
            tokio::time::advance(SECOND / 2).await;
        }
        assert_eq!((begun, ended), (60, 60));
    }
}
