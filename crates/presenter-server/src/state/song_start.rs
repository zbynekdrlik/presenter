//! The stage side of a song start (#1010): what the displays show while it is
//! undecided which song a first-slide note belongs to, what a song change does
//! to the stage, and why a late answer never overwrites the operator. WHEN a
//! note is decided is `osc::song_start`.
//!
//! Everything here that changes the stage runs under `stage_trigger_lock`, so
//! a note, a click, a song change and a broadcast never interleave.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use presenter_core::{PresentationId, SlideId, StageState};
use tokio::sync::watch;
use tokio::time::Instant;

use super::AppState;
use crate::ableset::{AbleSetBridge, SongObservation};

/// A song change this soon after a note (or a manual selection) may be the
/// late report of a song that had already started.
pub(crate) const LATE_CHANGE_WINDOW: Duration = Duration::from_secs(4);

/// Who put the current slide on the stage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum StageDriver {
    /// A server start: the stage state comes from the database.
    #[default]
    Unknown,
    /// An AbleSet note, or the clear of an AbleSet song change.
    AbleSet,
    /// The operator, the tablet, Companion, an AI tool or the broom.
    Manual(Instant),
}

/// AbleSet's song the stage was last settled for.
#[derive(Debug, Clone)]
struct SettledSong {
    id: String,
    presentation: Option<PresentationId>,
}

#[derive(Debug, Default)]
struct Gate {
    /// A song start waits for AbleSet: the stage shows no song.
    undecided: bool,
    /// Manual stage actions so far. A note remembers the number it arrived
    /// at; it is older than the operator's choice once the number moved.
    manual_actions: u64,
    driver: StageDriver,
    settled: Option<SettledSong>,
}

/// Shared by every clone of the [`AppState`]; never held across an await.
#[derive(Clone, Default)]
pub(super) struct SongStartGate(Arc<Mutex<Gate>>);

impl SongStartGate {
    fn lock(&self) -> MutexGuard<'_, Gate> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn undecided(&self) -> bool {
        self.lock().undecided
    }
}

/// Where a stage trigger comes from.
pub(super) enum StageTrigger {
    Manual,
    AbleSet(NoteOrigin),
}

/// What an AbleSet note was resolved from.
#[derive(Debug, Clone)]
pub(crate) struct NoteOrigin {
    /// [`AppState::manual_stage_actions`] when the note arrived.
    pub(crate) manual_actions: u64,
    /// AbleSet's id of the song the note was resolved to.
    pub(crate) song_id: Option<String>,
}

/// What became of an AbleSet note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoteOutcome {
    Shown,
    /// The operator chose a slide after the note arrived.
    ManualNewer,
    /// AbleSet moved to another song before the slide was shown.
    SongMoved,
    /// Presenter has no slide for AbleSet's song.
    NoSong,
}

impl AppState {
    pub(crate) fn song_observation(&self) -> SongObservation {
        self.ableset_bridge.song_observation()
    }

    pub(crate) fn subscribe_song_observations(&self) -> watch::Receiver<SongObservation> {
        self.ableset_bridge.subscribe_song_observations()
    }

    /// Read AbleSet's song now and often for `duration`.
    pub(crate) fn request_ableset_reads(&self, duration: Duration) {
        self.ableset_bridge.request_reads(duration);
    }

    pub(crate) fn manual_stage_actions(&self) -> u64 {
        self.song_start.lock().manual_actions
    }

    /// A song start waits for AbleSet: show no song until it is decided. Not
    /// when the operator chose a slide after the note, and, while AbleSet
    /// names no song, not over a slide that AbleSet did not put there.
    pub(crate) async fn hold_stage_for_song_start(
        &self,
        manual_actions: u64,
        song_known: bool,
    ) -> anyhow::Result<()> {
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        {
            let mut gate = self.song_start.lock();
            let wanted = song_known || gate.driver == StageDriver::AbleSet;
            if gate.undecided || !wanted || gate.manual_actions != manual_actions {
                return Ok(());
            }
            gate.undecided = true;
        }
        self.broadcast_stage_snapshots_locked().await
    }

    /// The wait is over and no slide was shown for it: the stage shows its
    /// stored state again, settled for the song AbleSet plays now.
    pub(crate) async fn end_song_start_wait(&self) -> anyhow::Result<()> {
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        {
            let mut gate = self.song_start.lock();
            if !gate.undecided {
                return Ok(());
            }
            gate.undecided = false;
        }
        if let Err(err) = self.settle_stage_for_song().await {
            tracing::warn!(?err, "failed to settle the stage after a song start");
        }
        self.broadcast_stage_snapshots_locked().await
    }

    /// Show the slide of an AbleSet note, unless the operator acted after the
    /// note or AbleSet has moved to another song than the note's.
    pub(crate) async fn show_ableset_slide(
        &self,
        presentation_id: PresentationId,
        current_slide_id: SlideId,
        next_slide_id: Option<SlideId>,
        origin: NoteOrigin,
    ) -> anyhow::Result<NoteOutcome> {
        let trigger = StageTrigger::AbleSet(origin);
        self.trigger_stage(
            presentation_id,
            current_slide_id,
            next_slide_id,
            None,
            None,
            trigger,
        )
        .await
    }

    /// Why this trigger must not be shown. Call it with the trigger lock held.
    pub(super) fn refuse_trigger(&self, trigger: &StageTrigger) -> Option<NoteOutcome> {
        let StageTrigger::AbleSet(origin) = trigger else {
            return None;
        };
        if self.manual_stage_actions() != origin.manual_actions {
            return Some(NoteOutcome::ManualNewer);
        }
        (self.song_observation().song_id != origin.song_id).then_some(NoteOutcome::SongMoved)
    }

    /// A stage state was stored for this trigger: it ends the wait of a song
    /// start. Call it with the trigger lock held.
    pub(super) fn note_stage_driver(&self, trigger: &StageTrigger) {
        let mut gate = self.song_start.lock();
        gate.undecided = false;
        gate.driver = match trigger {
            StageTrigger::Manual => {
                gate.manual_actions += 1;
                StageDriver::Manual(Instant::now())
            }
            StageTrigger::AbleSet(_) => StageDriver::AbleSet,
        };
    }

    /// Spawn the background task that settles the stage whenever AbleSet
    /// changes the song.
    pub(super) fn spawn_ableset_rebroadcast(&self, ableset_bridge: &AbleSetBridge) {
        use tokio::sync::broadcast::error::RecvError;
        let mut rx = ableset_bridge.subscribe_song_changes();
        let app = self.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    // Lagged: changes were missed, the latest song still counts.
                    Ok(()) | Err(RecvError::Lagged(_)) => {
                        if let Err(err) = app.on_ableset_song_change().await {
                            tracing::warn!(
                                ?err,
                                "failed to update the stage after an AbleSet song change"
                            );
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    async fn on_ableset_song_change(&self) -> anyhow::Result<()> {
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        self.settle_stage_for_song().await?;
        self.broadcast_stage_snapshots_locked().await
    }

    /// Clear the previous song's slide after a song change: the stored stage
    /// state becomes "the new song, no slide yet" (no song at all when
    /// Presenter does not have it), so every reader agrees. A manual selection
    /// stays when it is another song than the one AbleSet left, or a slide too
    /// young to have known about the change. Call it with the trigger lock held.
    async fn settle_stage_for_song(&self) -> anyhow::Result<()> {
        let observation = self.song_observation();
        let Some(song_id) = observation.song_id.clone() else {
            return Ok(()); // AbleSet names no song: nothing to settle for.
        };
        let presentation = match &observation.song {
            Some(song) => self.find_ableset_presentation(&song.prefix).await?,
            None => None,
        };
        let stage_state = self.repository.get_stage_state().await?;
        let shows_slide = stage_state
            .as_ref()
            .is_some_and(|state| state.current_slide_id.is_some());
        let on_stage = stage_state.and_then(|state| state.presentation_id);

        let (undecided, driver, left) = {
            let mut gate = self.song_start.lock();
            let settled = SettledSong {
                id: song_id,
                presentation,
            };
            let previous = gate.settled.replace(settled.clone());
            let left = previous
                .filter(|previous| previous.id != settled.id)
                .and_then(|previous| previous.presentation);
            (gate.undecided, gate.driver, left)
        };
        if undecided || on_stage.is_none() || on_stage == presentation {
            return Ok(());
        }
        let showed_left_song = left.is_some() && on_stage == left;
        let clear = match driver {
            StageDriver::AbleSet => true,
            StageDriver::Unknown => showed_left_song,
            // A swept stage holds no slide to protect.
            StageDriver::Manual(at) => {
                showed_left_song && (!shows_slide || at.elapsed() >= LATE_CHANGE_WINDOW)
            }
        };
        if !clear {
            return Ok(());
        }
        let cleared = match presentation {
            Some(id) => StageState::new(Some(id), None, None, None),
            None => StageState::cleared(),
        };
        self.repository.upsert_stage_state(&cleared).await?;
        self.song_start.lock().driver = StageDriver::AbleSet;
        tracing::debug!(
            target: "presenter::song_start",
            prefix = %observation.prefix(),
            "stage cleared for the new AbleSet song"
        );
        Ok(())
    }
}
