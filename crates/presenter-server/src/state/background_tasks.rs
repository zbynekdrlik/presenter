//! Long-running background task spawning for [`AppState`] — heartbeats,
//! periodic trash pruning, timer ticking, WAL checkpointing, and the NDI
//! auto-reconnect loop.

use chrono::Utc;
use presenter_library::Songbook;
use std::time::Duration;
use tracing::warn;
use uuid::Uuid;

use super::AppState;
use crate::live::LiveEvent;
use presenter_kit::every;

impl AppState {
    pub(super) fn spawn_heartbeat_tasks(&self) {
        // Not the whole state: this loop also runs in every test's state, and
        // would keep each one alive.
        let parts = (
            self.live_hub.clone(),
            self.stage_connections.clone(),
            self.heartbeat_config,
        );
        let period = self.heartbeat_config.interval;
        every(&parts, period, |(hub, connections, config)| async move {
            let now = Utc::now();
            let heartbeat_id = Uuid::new_v4();
            connections.note_heartbeat_sent(heartbeat_id, now).await;
            hub.publish(LiveEvent::Heartbeat {
                id: heartbeat_id,
                timestamp: now,
            });
            let (grace, disconnect) = (config.grace_duration(), config.disconnect_duration());
            let changed = connections.apply_timeouts(now, grace, disconnect).await;
            if !changed.is_empty() {
                tracing::debug!(count = changed.len(), "stage connection statuses updated");
                for snapshot in changed {
                    hub.publish(LiveEvent::StageConnection { snapshot });
                }
            }
        });
    }

    pub(super) fn spawn_background_tasks(&self) {
        every(
            &self.program,
            Duration::from_secs(1),
            |program| async move {
                program.tick();
            },
        );
        every(self, Duration::from_secs(300), |state| async move {
            if let Err(err) = state.repository.wal_checkpoint().await {
                warn!(?err, "periodic WAL checkpoint failed");
            }
        });
        let quarter_of_a_day = Duration::from_secs(6 * 3600);
        every(&self.songbook, quarter_of_a_day, Songbook::empty_the_bin);

        // #940: sermons more than a month past go to the archive (startup + daily).
        tokio::spawn(self.preparation.sermons.clone().keep_archive());

        if let Some(spend) = self.soniox_spend() {
            spend.follow();
        }

        // #843: the playback element's Drive mirror (startup pass, every 5 min,
        // on stream config changes and on refresh).
        self.spawn_playback_sync_task();

        // #852: šepkár tips — midnight / 4 h boundary event + 30-day retention.
        self.spawn_interpreter_tips_task();

        // #852: the microphones (Presenter's Dante device) and their readers.
        self.spawn_listen_task();

        // #1062: stage displays announce themselves; their Android rows follow.
        self.spawn_stage_announce_task();

        // The video source: started again when its picture went, parked when nobody
        // watches.
        if self.cameras.has_library() {
            every(
                &self.cameras,
                Duration::from_secs(30),
                |cameras| async move {
                    cameras.look_after().await;
                },
            );
        }
    }
}
