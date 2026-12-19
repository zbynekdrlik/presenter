use anyhow::Context;
use chrono::{DateTime, Utc};
use presenter_core::{extract_song_prefix, AbleSetSettings, AbleSetSongSnapshot};
use std::{future::Future, pin::Pin, sync::Arc};
use tokio::{
    sync::{oneshot, Mutex, RwLock},
    task::JoinHandle,
};
use tracing::debug;

mod fetch;
mod song_watch;
mod tracker;

use fetch::SetlistClient;
use song_watch::SongWatch;
pub(crate) use song_watch::{ReadPace, SongObservation, SONG_PLAYS, STEADY};
use tracker::Tracker;

#[derive(Clone)]
pub struct AbleSetBridge {
    inner: Arc<AbleSetInner>,
}

#[allow(dead_code)] // Trait abstraction for test mocking
type AbleSetFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[allow(dead_code)] // Trait abstraction for test mocking
pub trait AbleSetClient: Send + Sync {
    fn apply_settings(&self, settings: AbleSetSettings) -> AbleSetFuture<'_, anyhow::Result<()>>;
    fn status_snapshot(&self) -> AbleSetFuture<'_, AbleSetStatusSnapshot>;
    fn set_follow_enabled(&self, enabled: bool) -> AbleSetFuture<'_, AbleSetStatusSnapshot>;
    fn song_snapshot(&self) -> AbleSetFuture<'_, Option<AbleSetSongSnapshot>>;
}

#[allow(dead_code)] // Trait abstraction for test mocking
pub type DynAbleSetClient = Arc<dyn AbleSetClient>;

struct AbleSetInner {
    status: RwLock<AbleSetStatusInner>,
    tracker: Mutex<Option<TrackerGuard>>,
    song_changed_tx: tokio::sync::broadcast::Sender<()>,
    /// Fires whenever the tracked SETLIST (song list/order/skip-flags)
    /// changes, independent of whether the active song changed (#655 F1/F2)
    /// — a setlist can be loaded, reordered, or edited before the service
    /// starts, well before any song becomes active. `state::mod`'s
    /// `spawn_ableset_setlist_change_refresh` subscribes to this to keep the
    /// #601 mismatch report from freezing at boot.
    setlist_changed_tx: tokio::sync::broadcast::Sender<()>,
    /// #1010: what the last read said about the active song, and when it was
    /// asked; fresh reads on request.
    watch: SongWatch,
}

struct AbleSetStatusInner {
    enabled: bool,
    host: String,
    http_port: u16,
    osc_port: u16,
    library_name: String,
    song_prefix_length: u8,
    tracking: bool,
    last_song: Option<SongState>,
    setlist_songs: Vec<SetlistCachedSong>,
    last_error: Option<String>,
    follow_enabled: bool,
}

/// AbleSet's active song and the one after it, read in one step (#1010): two
/// reads could name the next song of another song. With what identifies the
/// song in Presenter.
pub(crate) struct StageSongNames {
    pub(crate) name: String,
    pub(crate) next_name: Option<String>,
    pub(crate) prefix: String,
    pub(crate) library_name: String,
    pub(crate) song_prefix_length: u8,
}

impl AbleSetStatusInner {
    fn song_snapshot(&self) -> Option<AbleSetSongSnapshot> {
        self.last_song.as_ref().map(|song| {
            AbleSetSongSnapshot::new(
                song.name.clone(),
                song.prefix.clone(),
                song.index,
                Some(song.last_seen_at),
            )
        })
    }

    fn next_song_name(&self) -> Option<String> {
        let last_song = self.last_song.as_ref()?;
        let active_idx = self
            .setlist_songs
            .iter()
            .position(|s| s.id == last_song.id)?;
        // Find the next entry in the active setlist (skip songs not in tonight's set)
        self.setlist_songs[active_idx + 1..]
            .iter()
            .find(|s| !s.skipped)
            .map(|s| s.name.clone())
    }
}

struct SongState {
    id: String,
    name: String,
    prefix: String,
    index: Option<u32>,
    last_seen_at: DateTime<Utc>,
}

#[derive(Clone)]
struct SetlistCachedSong {
    id: String,
    name: String,
    skipped: bool,
}

struct TrackerGuard {
    shutdown: oneshot::Sender<()>,
    handle: JoinHandle<()>,
}

pub use presenter_core::AbleSetStatusSnapshot;

impl AbleSetBridge {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(AbleSetInner {
                status: RwLock::new(AbleSetStatusInner {
                    enabled: false,
                    host: "fohabl.lan".to_string(),
                    http_port: 80,
                    osc_port: 39051,
                    library_name: "NEW LEVEL".to_string(),
                    song_prefix_length: 3,
                    tracking: false,
                    last_song: None,
                    setlist_songs: Vec::new(),
                    last_error: None,
                    follow_enabled: false,
                }),
                tracker: Mutex::new(None),
                song_changed_tx: tokio::sync::broadcast::channel(16).0,
                setlist_changed_tx: tokio::sync::broadcast::channel(16).0,
                watch: SongWatch::new(),
            }),
        }
    }

    /// Returns a receiver that fires whenever the active song changes.
    pub fn subscribe_song_changes(&self) -> tokio::sync::broadcast::Receiver<()> {
        self.inner.song_changed_tx.subscribe()
    }

    /// Returns a receiver that fires whenever the tracked SETLIST changes
    /// (#655 F1/F2) — song list membership, order, or skip flags, independent
    /// of whether the active song changed. Used to keep the #601 mismatch
    /// report from freezing at the last active-song change.
    pub fn subscribe_setlist_changes(&self) -> tokio::sync::broadcast::Receiver<()> {
        self.inner.setlist_changed_tx.subscribe()
    }

    pub async fn apply_settings(&self, mut settings: AbleSetSettings) -> anyhow::Result<()> {
        settings.host = settings.host.trim().to_string();
        settings.library_name = settings.library_name.trim().to_string();
        {
            let mut status = self.inner.status.write().await;
            status.enabled = settings.enabled;
            status.host = settings.host.clone();
            status.http_port = settings.http_port;
            status.osc_port = settings.osc_port;
            status.library_name = settings.library_name.clone();
            status.song_prefix_length = settings.song_prefix_length;
            status.last_error = None;
            if !settings.enabled {
                status.tracking = false;
                status.follow_enabled = false;
            }
        }

        self.stop_tracker().await;
        // The old tracker is gone: its song may be another host's.
        self.inner.status.write().await.last_song = None;
        self.inner.watch.reset(settings.enabled);

        if !settings.enabled {
            return Ok(());
        }

        match self.start_tracker(settings.clone()).await {
            Ok(()) => Ok(()),
            Err(err) => {
                let mut status = self.inner.status.write().await;
                status.tracking = false;
                status.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub async fn song_snapshot(&self) -> Option<AbleSetSongSnapshot> {
        self.inner.status.read().await.song_snapshot()
    }

    /// The names of the active song and the next one, `None` without an
    /// active song that has a number.
    pub(crate) async fn stage_song_names(&self) -> Option<StageSongNames> {
        let status = self.inner.status.read().await;
        let song = status.last_song.as_ref()?;
        Some(StageSongNames {
            name: song.name.clone(),
            next_name: status.next_song_name(),
            prefix: song.prefix.clone(),
            library_name: status.library_name.clone(),
            song_prefix_length: status.song_prefix_length,
        })
    }

    pub(crate) fn song_observation(&self) -> SongObservation {
        self.inner.watch.latest()
    }

    pub(crate) fn subscribe_song_observations(
        &self,
    ) -> tokio::sync::watch::Receiver<SongObservation> {
        self.inner.watch.subscribe()
    }

    /// Read the active song now (#1010); a running read is restarted.
    pub(crate) fn read_now(&self) {
        self.inner.watch.read_now();
    }

    pub(crate) fn set_read_pace(&self, pace: ReadPace) {
        self.inner.watch.set_pace(pace);
    }

    /// A slide note arrived (#1095): while they come, AbleSet is read at least
    /// once a second, however long it has been away.
    pub(crate) fn note_arrived(&self) {
        self.inner.watch.note_arrived();
    }

    /// Full tracked AbleSet setlist as `(prefix, name)` pairs, valid-prefix
    /// songs only (#601). Unlike `song_snapshot` (the one song currently
    /// ACTIVE), this returns every song AbleSet is tracking right now — the
    /// basis for the number<->title mismatch report against the Presenter
    /// library. Skipped songs are excluded: a skipped song will not play
    /// tonight, so a stale/missing title for it is not actionable.
    pub async fn setlist_song_titles(&self) -> Vec<(String, String)> {
        let status = self.inner.status.read().await;
        status
            .setlist_songs
            .iter()
            .filter(|song| !song.skipped)
            .filter_map(|song| {
                extract_song_prefix(&song.name, status.song_prefix_length)
                    .map(|prefix| (prefix, song.name.clone()))
            })
            .collect()
    }

    #[cfg(test)]
    pub async fn next_song_name(&self) -> Option<String> {
        self.inner.status.read().await.next_song_name()
    }

    pub async fn status_snapshot(&self) -> AbleSetStatusSnapshot {
        let status = self.inner.status.read().await;
        let watch = &self.inner.watch;
        let age = watch.confirmation_age().as_millis();
        let followed = status.enabled && status.tracking;
        AbleSetStatusSnapshot {
            enabled: status.enabled,
            tracking: status.tracking,
            confirmation_age_ms: followed.then_some(u64::try_from(age).unwrap_or(u64::MAX)),
            song_unconfirmed: followed && watch.song_unconfirmed(),
            follow_enabled: status.follow_enabled,
            host: status.host.clone(),
            http_port: status.http_port,
            osc_port: status.osc_port,
            library_name: status.library_name.clone(),
            song_prefix_length: status.song_prefix_length,
            last_song: status.song_snapshot(),
            last_error: status.last_error.clone(),
            // Cache enrichment is the router-level status handler's job (#600).
            // The bridge does not own the library cache, so it leaves these
            // fields at their None/empty defaults.
            cache_size: None,
            cache_last_updated: None,
            cache_last_error: None,
            recent_attempts: Vec::new(),
            mismatches: Vec::new(),
            mismatch_count: 0,
        }
    }

    pub async fn set_follow_enabled(&self, enabled: bool) -> AbleSetStatusSnapshot {
        {
            let mut status = self.inner.status.write().await;
            status.follow_enabled = enabled;
        }
        self.status_snapshot().await
    }

    async fn start_tracker(&self, settings: AbleSetSettings) -> anyhow::Result<()> {
        let host = settings.host.trim().to_string();
        let client = SetlistClient::new(&host, settings.http_port)
            .context("failed to build AbleSet client")?;
        let tracker = Tracker::new(
            self.inner.clone(),
            client,
            host,
            settings.song_prefix_length,
        );
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let handle = tokio::spawn(tracker.run(shutdown_rx));
        {
            let mut guard = self.inner.tracker.lock().await;
            *guard = Some(TrackerGuard {
                shutdown: shutdown_tx,
                handle,
            });
        }
        let mut status = self.inner.status.write().await;
        status.tracking = true;
        status.last_error = None;
        Ok(())
    }

    async fn stop_tracker(&self) {
        let mut guard = self.inner.tracker.lock().await;
        if let Some(tracker) = guard.take() {
            let _ = tracker.shutdown.send(());
            if let Err(err) = tracker.handle.await {
                debug!(?err, "ableset tracker join error");
            }
        }
        let mut status = self.inner.status.write().await;
        status.tracking = false;
    }
}

impl AbleSetClient for AbleSetBridge {
    fn apply_settings(&self, settings: AbleSetSettings) -> AbleSetFuture<'_, anyhow::Result<()>> {
        let bridge = self.clone();
        Box::pin(async move { AbleSetBridge::apply_settings(&bridge, settings).await })
    }

    fn status_snapshot(&self) -> AbleSetFuture<'_, AbleSetStatusSnapshot> {
        let bridge = self.clone();
        Box::pin(async move { AbleSetBridge::status_snapshot(&bridge).await })
    }

    fn set_follow_enabled(&self, enabled: bool) -> AbleSetFuture<'_, AbleSetStatusSnapshot> {
        let bridge = self.clone();
        Box::pin(async move { AbleSetBridge::set_follow_enabled(&bridge, enabled).await })
    }

    fn song_snapshot(&self) -> AbleSetFuture<'_, Option<AbleSetSongSnapshot>> {
        let bridge = self.clone();
        Box::pin(async move { AbleSetBridge::song_snapshot(&bridge).await })
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[derive(Clone, Default)]
pub struct MockAbleSetClient {
    inner: Arc<Mutex<MockAbleSetState>>,
}

#[cfg(test)]
#[allow(dead_code)]
#[derive(Default, Clone)]
struct MockAbleSetState {
    settings: Option<AbleSetSettings>,
    follow_enabled: bool,
    last_song: Option<AbleSetSongSnapshot>,
}

#[cfg(test)]
#[allow(dead_code)]
fn mock_status_from_state(state: &MockAbleSetState) -> AbleSetStatusSnapshot {
    if let Some(settings) = &state.settings {
        AbleSetStatusSnapshot {
            enabled: settings.enabled,
            tracking: settings.enabled,
            confirmation_age_ms: None,
            song_unconfirmed: false,
            follow_enabled: state.follow_enabled,
            host: settings.host.clone(),
            http_port: settings.http_port,
            osc_port: settings.osc_port,
            library_name: settings.library_name.clone(),
            song_prefix_length: settings.song_prefix_length,
            last_song: state.last_song.clone(),
            last_error: None,
            cache_size: None,
            cache_last_updated: None,
            cache_last_error: None,
            recent_attempts: Vec::new(),
            mismatches: Vec::new(),
            mismatch_count: 0,
        }
    } else {
        AbleSetStatusSnapshot {
            enabled: false,
            tracking: false,
            confirmation_age_ms: None,
            song_unconfirmed: false,
            follow_enabled: state.follow_enabled,
            host: "mock.local".into(),
            http_port: 80,
            osc_port: 39051,
            library_name: "Mock".into(),
            song_prefix_length: 3,
            last_song: state.last_song.clone(),
            last_error: None,
            cache_size: None,
            cache_last_updated: None,
            cache_last_error: None,
            recent_attempts: Vec::new(),
            mismatches: Vec::new(),
            mismatch_count: 0,
        }
    }
}

#[cfg(test)]
impl AbleSetClient for MockAbleSetClient {
    fn apply_settings(&self, settings: AbleSetSettings) -> AbleSetFuture<'_, anyhow::Result<()>> {
        let state = self.inner.clone();
        Box::pin(async move {
            let mut guard = state.lock().await;
            guard.follow_enabled = settings.enabled && guard.follow_enabled;
            guard.settings = Some(settings);
            Ok(())
        })
    }

    fn status_snapshot(&self) -> AbleSetFuture<'_, AbleSetStatusSnapshot> {
        let state = self.inner.clone();
        Box::pin(async move {
            let guard = state.lock().await;
            mock_status_from_state(&guard)
        })
    }

    fn set_follow_enabled(&self, enabled: bool) -> AbleSetFuture<'_, AbleSetStatusSnapshot> {
        let state = self.inner.clone();
        Box::pin(async move {
            let mut guard = state.lock().await;
            guard.follow_enabled = enabled;
            mock_status_from_state(&guard)
        })
    }

    fn song_snapshot(&self) -> AbleSetFuture<'_, Option<AbleSetSongSnapshot>> {
        let state = self.inner.clone();
        Box::pin(async move { state.lock().await.last_song.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::tracker::{
        ableset_backoff_interval, poll_pause, should_log_ableset_failure, ABLESET_BACKOFF_CAP,
        POLL_INTERVAL_MS,
    };
    use super::*;
    use std::time::Duration;

    #[test]
    fn ableset_backoff_grows_exponentially_and_caps() {
        // #735: 0 failures = the normal poll cadence; each subsequent failure
        // doubles from 500 ms, capped at 60 s — so an unreachable AbleSet host
        // is not re-requested every 250 ms. Without the fix there is no backoff
        // (the loop polled at a fixed 250 ms regardless of failures).
        assert_eq!(
            ableset_backoff_interval(0),
            Duration::from_millis(POLL_INTERVAL_MS)
        );
        assert_eq!(ableset_backoff_interval(1), Duration::from_millis(500));
        assert_eq!(ableset_backoff_interval(2), Duration::from_secs(1));
        assert_eq!(ableset_backoff_interval(3), Duration::from_secs(2));
        assert_eq!(ableset_backoff_interval(7), Duration::from_secs(32));
        // 500 ms * 2^7 = 64 s → capped at the 60 s BACKOFF_CAP.
        assert_eq!(ableset_backoff_interval(8), ABLESET_BACKOFF_CAP);
        assert_eq!(ableset_backoff_interval(100), ABLESET_BACKOFF_CAP);
    }

    /// #1095: while notes come, the song they belong to must not stay unknown
    /// for longer than a second because AbleSet was away.
    #[test]
    fn no_pause_is_longer_than_a_second_while_notes_come() {
        let (second, long) = (Duration::from_secs(1), Duration::from_secs(60));
        for failures in 0..100 {
            let backoff = ableset_backoff_interval(failures);
            for age in [Duration::ZERO, second, Duration::from_millis(59_999)] {
                let pause = poll_pause(None, failures, Some(age));
                assert_eq!(pause, backoff.min(second), "{failures} failures, {age:?}");
            }
            // No note for a minute, or none ever: the #735 back-off.
            for quiet in [None, Some(long), Some(long * 60)] {
                assert_eq!(poll_pause(None, failures, quiet), backoff);
            }
            // A waiting song start has its own pace.
            let pace = Duration::from_millis(100);
            assert_eq!(poll_pause(Some(pace), failures, Some(second)), pace);
        }
        assert_eq!(poll_pause(None, 100, None), ABLESET_BACKOFF_CAP);
    }

    #[test]
    fn ableset_failure_log_is_power_of_two_gated() {
        // #735: the 244,039-line flood came from logging EVERY failed tick.
        // Now only the 1st failure + power-of-two milestones emit a WARN, so a
        // host down for N ticks produces ~log2(N)+1 lines instead of N.
        assert!(
            !should_log_ableset_failure(0),
            "a never-failed poll must not log"
        );
        assert!(should_log_ableset_failure(1));
        assert!(should_log_ableset_failure(2));
        assert!(!should_log_ableset_failure(3));
        assert!(should_log_ableset_failure(4));
        assert!(!should_log_ableset_failure(5));
        assert!(!should_log_ableset_failure(6));
        assert!(!should_log_ableset_failure(7));
        assert!(should_log_ableset_failure(8));
        assert!(!should_log_ableset_failure(9));
    }

    #[tokio::test]
    async fn next_song_name_returns_next_non_skipped_song() {
        let bridge = AbleSetBridge::new();
        {
            let mut status = bridge.inner.status.write().await;
            status.setlist_songs = vec![
                SetlistCachedSong {
                    id: "s1".into(),
                    name: "001 First Song".into(),
                    skipped: false,
                },
                SetlistCachedSong {
                    id: "s2".into(),
                    name: "002 Second Song".into(),
                    skipped: false,
                },
                SetlistCachedSong {
                    id: "s3".into(),
                    name: "003 Third Song".into(),
                    skipped: false,
                },
            ];
            status.last_song = Some(SongState {
                id: "s1".into(),
                name: "001 First Song".into(),
                prefix: "001".into(),
                index: Some(0),
                last_seen_at: Utc::now(),
            });
        }
        let next = bridge.next_song_name().await;
        assert_eq!(next, Some("002 Second Song".to_string()));
    }

    #[tokio::test]
    async fn next_song_name_skips_songs_not_in_setlist() {
        // Simulates real AbleSet: Arriba is active, next two songs are
        // skipped (not in tonight's setlist), Ja v Teba verim is next
        let bridge = AbleSetBridge::new();
        {
            let mut status = bridge.inner.status.write().await;
            status.setlist_songs = vec![
                SetlistCachedSong {
                    id: "s1".into(),
                    name: "076 Arriba".into(),
                    skipped: false,
                },
                SetlistCachedSong {
                    id: "s2".into(),
                    name: "140 Pane zosli".into(),
                    skipped: true,
                },
                SetlistCachedSong {
                    id: "s3".into(),
                    name: "134 Tancujem".into(),
                    skipped: true,
                },
                SetlistCachedSong {
                    id: "s4".into(),
                    name: "138 Ja v Teba verim".into(),
                    skipped: false,
                },
            ];
            status.last_song = Some(SongState {
                id: "s1".into(),
                name: "076 Arriba".into(),
                prefix: "076".into(),
                index: Some(0),
                last_seen_at: Utc::now(),
            });
        }
        let next = bridge.next_song_name().await;
        assert_eq!(next, Some("138 Ja v Teba verim".to_string()));
    }

    #[tokio::test]
    async fn next_song_name_returns_none_when_last_in_setlist() {
        // Active song is the last non-skipped song — no next
        let bridge = AbleSetBridge::new();
        {
            let mut status = bridge.inner.status.write().await;
            status.setlist_songs = vec![
                SetlistCachedSong {
                    id: "s1".into(),
                    name: "001 First Song".into(),
                    skipped: false,
                },
                SetlistCachedSong {
                    id: "s2".into(),
                    name: "002 Last Song".into(),
                    skipped: false,
                },
                SetlistCachedSong {
                    id: "s3".into(),
                    name: "003 Not In Set".into(),
                    skipped: true,
                },
            ];
            status.last_song = Some(SongState {
                id: "s2".into(),
                name: "002 Last Song".into(),
                prefix: "002".into(),
                index: Some(1),
                last_seen_at: Utc::now(),
            });
        }
        let next = bridge.next_song_name().await;
        assert_eq!(next, None);
    }

    #[tokio::test]
    async fn next_song_name_returns_none_when_no_active_song() {
        let bridge = AbleSetBridge::new();
        {
            let mut status = bridge.inner.status.write().await;
            status.setlist_songs = vec![SetlistCachedSong {
                id: "s1".into(),
                name: "001 First Song".into(),
                skipped: false,
            }];
        }
        let next = bridge.next_song_name().await;
        assert_eq!(next, None);
    }

    /// #655 F1 — RED (this commit): a setlist loaded before the service
    /// starts (nothing playing yet, `activeSongId: null`) must populate
    /// `setlist_song_titles()` immediately — this is #601's primary
    /// pre-service-checklist use case. Before the fix, `run_tracker` only
    /// rebuilds `setlist_songs` inside `if song_changed`, and
    /// `prev_active_id` starts `None`; with no active song ever reported,
    /// `new_active_id (None) != prev_active_id (None)` is always `false`, so
    /// the rebuild never runs and the mismatch report stays "all gaps"
    /// indefinitely, until the first song is played (too late).
    #[tokio::test]
    async fn setlist_populates_before_any_active_song_is_played() {
        let mock_server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/api/setlist"))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "activeSongId": null,
                    "songs": [
                        { "id": "s1", "meta": { "name": "017 Viem, ze Ty Pan" } },
                        { "id": "s2", "meta": { "name": "018 Another Song" } }
                    ]
                })),
            )
            .mount(&mock_server)
            .await;

        let bridge = AbleSetBridge::new();
        let addr = mock_server.address();
        let settings = AbleSetSettings::new(
            true,
            addr.ip().to_string(),
            39051,
            addr.port(),
            "Hymnal".to_string(),
            3,
            Utc::now(),
            Utc::now(),
        );
        bridge.apply_settings(settings).await.unwrap();

        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            if !bridge.setlist_song_titles().await.is_empty() {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "setlist_song_titles() must populate from a loaded setlist even with \
                 no active song (activeSongId: null) — #655 F1"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let titles = bridge.setlist_song_titles().await;
        assert_eq!(
            titles.len(),
            2,
            "both setlist songs must be present pre-service: {titles:?}"
        );
    }

    #[tokio::test]
    async fn setlist_song_titles_excludes_skipped_and_no_prefix_songs() {
        // #601: the mismatch report is built from this list, so it must
        // exclude songs that cannot ever be a resolvable AbleSet number.
        let bridge = AbleSetBridge::new();
        {
            let mut status = bridge.inner.status.write().await;
            status.song_prefix_length = 3;
            status.setlist_songs = vec![
                SetlistCachedSong {
                    id: "s1".into(),
                    name: "017 Viem, ze Ty Pan".into(),
                    skipped: false,
                },
                SetlistCachedSong {
                    id: "s2".into(),
                    name: "140 Pane zosli".into(),
                    skipped: true,
                },
                SetlistCachedSong {
                    id: "s3".into(),
                    name: "No Number Intro".into(),
                    skipped: false,
                },
            ];
        }
        let titles = bridge.setlist_song_titles().await;
        assert_eq!(
            titles,
            vec![("017".to_string(), "017 Viem, ze Ty Pan".to_string())],
            "skipped songs and songs without a valid numeric prefix must be excluded"
        );
    }
}
