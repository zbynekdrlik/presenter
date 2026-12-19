//! When AbleSet was asked about its active song, and what it said (#1010).
//!
//! An OSC note and AbleSet's active song reach Presenter on two independent
//! paths, so a song start can only be decided from WHEN a read was asked. One
//! reader (the tracker) makes every read, so an older answer can never replace
//! a newer one; a song start asks it for a fresh read and watches the result.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use presenter_core::AbleSetSongSnapshot;
use tokio::sync::{watch, Notify};
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::log_budget::LogBudget;

/// The log of song starts and of the song's confirmations.
const LOG: &str = "presenter::song_start";

/// Spacing of the reads while a song start is undecided. A read is 1.6 MB in
/// production whenever the setlist changed, so only then.
const WAITING_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// A song not confirmed for longer than this while notes come is logged: its
/// notes run under a number that may be wrong (#1095).
const GAP_LIMIT: Duration = Duration::from_secs(5);

/// A slide note this recent means that a song plays. At SNV 952 of 959 pauses
/// between two slides of a song were shorter, 99 % under 30 s (16.–19.12).
pub(crate) const SONG_PLAYS: Duration = Duration::from_secs(60);

/// A song AbleSet names for at least this long is the one that plays. Named
/// for less, it may be a moment's wrong song in the middle of another.
pub(crate) const STEADY: Duration = Duration::from_millis(1500);

/// How often the tracker reads AbleSet. A pace ends by itself at its time,
/// whatever becomes of whoever set it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ReadPace {
    /// Every 250 ms, with the #735 back-off when AbleSet does not answer; it
    /// stays under a second while notes come.
    #[default]
    Normal,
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
    /// The body of a new setlist is on its way, so the song may have changed.
    pub(crate) arriving: bool,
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
        self.ok && self.asked_since(at)
    }

    /// A failed read asked at or after `at`.
    pub(crate) fn failed_since(&self, at: Instant) -> bool {
        !self.ok && self.asked_since(at)
    }

    fn asked_since(&self, at: Instant) -> bool {
        self.requested_at.is_some_and(|asked| asked >= at)
    }
}

/// How long AbleSet's song has gone without a confirmation, and whether notes
/// came meanwhile.
#[derive(Debug)]
struct Confirmation {
    /// When the last good read was asked; before the first one, when the
    /// integration was switched on.
    at: Instant,
    /// When the last slide note arrived.
    note: Option<Instant>,
    /// This gap was logged, so its end is too.
    logged: bool,
}

impl Confirmation {
    /// Slides came under a song that nobody has confirmed for too long.
    fn is_missing(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) > GAP_LIMIT
            && self.note.is_some_and(|note| note >= self.at)
    }
}

pub(super) struct SongWatch {
    tx: watch::Sender<SongObservation>,
    /// Wakes the tracker for a fresh read; one that is already running is
    /// restarted (it may describe the moment before the note).
    wake: Notify,
    /// A slide note came: the tracker's pause may be shorter now.
    note_wake: Notify,
    pace: Mutex<ReadPace>,
    change_log: Mutex<LogBudget>,
    confirmation: Mutex<Confirmation>,
}

impl SongWatch {
    pub(super) fn new() -> Self {
        Self {
            tx: watch::channel(SongObservation::default()).0,
            wake: Notify::new(),
            note_wake: Notify::new(),
            pace: Mutex::new(ReadPace::Normal),
            change_log: Mutex::new(LogBudget::default()),
            confirmation: Mutex::new(Confirmation {
                at: Instant::now(),
                note: None,
                logged: false,
            }),
        }
    }

    fn confirmation(&self) -> MutexGuard<'_, Confirmation> {
        self.confirmation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
        let mut confirmation = self.confirmation();
        confirmation.at = Instant::now();
        confirmation.logged = false;
    }

    /// A slide note arrived: while they come, AbleSet is asked at least once a
    /// second, also in the middle of a long pause.
    pub(super) fn note_arrived(&self) {
        self.confirmation().note = Some(Instant::now());
        self.note_wake.notify_one();
    }

    pub(super) async fn note_came(&self) {
        self.note_wake.notified().await;
    }

    /// How long ago the last slide note arrived.
    pub(super) fn since_note(&self) -> Option<Duration> {
        self.confirmation().note.map(|note| note.elapsed())
    }

    /// How old the last confirmation of the song is; before the first one, how
    /// long the integration has been on.
    pub(super) fn confirmation_age(&self) -> Duration {
        self.confirmation().at.elapsed()
    }

    /// A song plays and its slides run under a number nobody confirms: what
    /// the operator is warned about. An AbleSet that is switched off while
    /// nobody plays is no warning.
    pub(super) fn song_unconfirmed(&self) -> bool {
        let plays = self.since_note().is_some_and(|age| age < SONG_PLAYS);
        plays && self.confirmation().is_missing(Instant::now())
    }

    /// The body of a new setlist began to arrive, or that read was dropped.
    pub(super) fn set_arriving(&self, arriving: bool) {
        self.tx.send_if_modified(|observation| {
            std::mem::replace(&mut observation.arriving, arriving) != arriving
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
            arriving: false,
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
        self.log_gap(now, Some(requested_at));
    }

    /// Record a failed read: the last known song stays.
    pub(super) fn failed(&self, requested_at: Instant) {
        self.tx.send_modify(|observation| {
            observation.ok = false;
            observation.requested_at = Some(requested_at);
            observation.arriving = false;
        });
        self.log_gap(Instant::now(), None);
    }

    /// A read ended. WARN once per gap without a confirmation while notes
    /// come, INFO with its length when a read `confirmed` the song again.
    fn log_gap(&self, now: Instant, confirmed: Option<Instant>) {
        let mut confirmation = self.confirmation();
        let gap_ms = now.saturating_duration_since(confirmation.at).as_millis() as u64;
        if confirmation.is_missing(now) && !confirmation.logged {
            confirmation.logged = true;
            warn!(
                target: LOG,
                gap_ms,
                "AbleSet's song is not confirmed while notes come — using the last known song"
            );
        }
        let Some(asked) = confirmed else { return };
        if confirmation.logged {
            info!(target: LOG, gap_ms, "AbleSet's song is confirmed again");
        }
        confirmation.at = asked;
        confirmation.logged = false;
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
                target: LOG,
                from = %from,
                to = %to,
                read_ms,
                suppressed,
                "AbleSet song change seen"
            ),
            None => debug!(
                target: LOG,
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
        watch.set_pace(ReadPace::Waiting(until));
        assert_eq!(watch.paced_interval(), Some(Duration::from_millis(100)));
        watch.set_pace(ReadPace::Normal);
        assert_eq!(watch.paced_interval(), None);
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

    #[tokio::test(start_paused = true)]
    async fn a_body_on_its_way_is_seen_until_its_read_ends() {
        let watch = SongWatch::new();
        let mut seen = watch.subscribe();
        watch.set_arriving(true);
        assert!(seen.has_changed().unwrap() && seen.borrow_and_update().arriving);
        watch.set_arriving(true);
        assert!(!seen.has_changed().unwrap(), "nothing changed");
        watch.failed(Instant::now());
        assert!(!watch.latest().arriving);
        watch.set_arriving(true);
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        assert!(!watch.latest().arriving);
    }

    #[tokio::test(start_paused = true)]
    async fn the_age_counts_from_the_question_that_was_answered_or_the_switch_on() {
        let watch = SongWatch::new();
        pass(60_000).await;
        watch.reset(true);
        pass(700).await;
        watch.failed(Instant::now());
        assert_eq!(watch.confirmation_age(), Duration::from_millis(700));
        let asked = Instant::now();
        pass(2500).await;
        watch.succeeded(asked, Some("a".into()), song("001"));
        assert_eq!(watch.confirmation_age(), Duration::from_millis(2500));
    }

    /// The operator is warned once slides run 5 s without a confirmation, and
    /// for a minute after the last one. Nobody playing is no warning.
    #[tokio::test(start_paused = true)]
    async fn the_warning_needs_slides_and_ends_a_minute_after_the_last_one() {
        let watch = SongWatch::new();
        watch.note_arrived();
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        pass(1).await;
        // (ms later, a slide comes then) → warned
        let silent = [(3_600_000, false, false), (0, true, true)];
        let plays = [(59_999, false, true), (1, false, false), (0, true, true)];
        for (later, slide, warned) in silent.into_iter().chain(plays) {
            pass(later).await;
            if slide {
                watch.note_arrived();
            }
            assert_eq!(watch.song_unconfirmed(), warned, "{later} ms, {slide}");
        }
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        assert!(!watch.song_unconfirmed());
        for (later, warned) in [(1, false), (4_999, false), (1, true)] {
            pass(later).await;
            watch.note_arrived();
            assert_eq!(watch.song_unconfirmed(), warned);
        }
    }

    /// The lines of a gap: `(level, gap_ms)`.
    fn gap_lines(capture: &crate::tracing_capture::Capture) -> Vec<(tracing::Level, String)> {
        let lines = capture.events(LOG).into_iter();
        lines
            .filter_map(|line| Some((line.level, line.field("gap_ms")?.to_string())))
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn a_gap_is_logged_once_with_its_length_and_only_while_notes_come() {
        let capture = crate::tracing_capture::Capture::install();
        let watch = SongWatch::new();
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        // The night: nobody plays, so nobody needs the song.
        pass(3_600_000).await;
        watch.failed(Instant::now());
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        assert_eq!(gap_lines(&capture), []);

        watch.note_arrived();
        for _ in 0..4 {
            pass(2500).await;
            watch.failed(Instant::now());
        }
        pass(1000).await;
        watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        let lines = [
            (tracing::Level::WARN, "7500"),
            (tracing::Level::INFO, "11000"),
        ];
        let lines = lines.map(|(level, ms)| (level, ms.to_string()));
        assert_eq!(gap_lines(&capture), lines);

        // Every read that only confirms is silent.
        for _ in 0..20 {
            pass(250).await;
            watch.note_arrived();
            watch.succeeded(Instant::now(), Some("a".into()), song("001"));
        }
        assert_eq!(gap_lines(&capture).len(), 2);
    }
}
