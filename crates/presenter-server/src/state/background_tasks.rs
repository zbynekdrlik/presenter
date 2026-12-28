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
        every(self, Duration::from_secs(1), |state| async move {
            if let Err(err) = state.tick_timers().await {
                warn!(?err, "timer tick failed");
            }
        });
        every(self, Duration::from_secs(300), |state| async move {
            if let Err(err) = state.repository.wal_checkpoint().await {
                warn!(?err, "periodic WAL checkpoint failed");
            }
        });
        let quarter_of_a_day = Duration::from_secs(6 * 3600);
        every(&self.songbook, quarter_of_a_day, Songbook::empty_the_bin);

        // #940: sermons more than a month past go to the archive (startup + daily).
        tokio::spawn(self.preparation.sermons.clone().keep_archive());

        // #843: the playback element's Drive mirror (startup pass, every 5 min,
        // on stream config changes and on refresh).
        self.spawn_playback_sync_task();

        // #852: šepkár tips — midnight / 4 h boundary event + 30-day retention.
        self.spawn_interpreter_tips_task();

        // #852: the microphones (Presenter's Dante device) and their readers.
        self.spawn_listen_task();

        // #1062: stage displays announce themselves; their Android rows follow.
        self.spawn_stage_announce_task();

        // NDI auto-reconnect: if a source is marked active in DB but no stream
        // is running, retry activation every 30 seconds. Handles the case where
        // the NDI source comes online after server startup.
        //
        // The readiness is asked on every tick (a cheap look-up, #443), so a host
        // whose plugin registry heals itself reconnects without a restart.
        if self.ndi_manager().is_some() {
            every(self, Duration::from_secs(30), |state| async move {
                if state.ndi_ready_to_restore() {
                    state.ndi_reconnect_once().await;
                }
            });
        }
    }

    /// One NDI auto-reconnect attempt: the 30 s ticker's body (#747, #858).
    ///
    /// #747: the read (active source) + activate is done atomically under
    /// `activation_lock` inside `reconnect_active_video_source`, so an operator
    /// deactivate cannot land in a read→activate gap and get its source revived
    /// by this ticker.
    ///
    /// #858: the repair is reported (at DEBUG) only when it produced a STREAMING
    /// pipeline (`Some`). The recovery is already marked by the manager's ONE INFO
    /// `NDI pipeline streaming` line (with `silent_attempts_before`), so this line
    /// adds nothing at INFO. A silent broadcaster (#448) is repaired every tick for
    /// hours; that is not a reconnect and its own "not yet producing" line is
    /// already power-of-two gated.
    pub(super) async fn ndi_reconnect_once(&self) {
        match self
            .reconnect_active_video_source(
                presenter_persistence::SettingsAuditSource::StartupDefault,
                "system",
            )
            .await
        {
            Ok(Some(source)) => {
                tracing::debug!(
                    ndi_name = %source.ndi_name,
                    "NDI auto-reconnect: re-activated the source's pipeline"
                );
            }
            Ok(None) => {}
            Err(err) => {
                tracing::debug!(
                    ?err,
                    "NDI auto-reconnect: source not yet available or DB query failed"
                );
            }
        }
    }
}
