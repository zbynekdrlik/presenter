//! The stage side of a song start (#1010): what the displays show while it is
//! undecided which song a first-slide note belongs to, what a song change does
//! to the stage, and why a late answer never overwrites the operator. WHEN a
//! note is decided is `osc::song_start`.
//!
//! The stage belongs to whoever showed the slide. A song change clears only
//! what AbleSet's notes showed, never the operator's.
//!
//! Everything here that changes the stage runs under `stage_trigger_lock`, so
//! a note, a click, a song change and a broadcast never interleave.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Context;
use presenter_core::{PresentationId, SlideId, StageDisplaySlide, StageState};
use tokio::sync::watch;
use tokio::time::Instant;
use tracing::Instrument;

use super::stage::StageResolution;
use super::AppState;
use crate::ableset::{AbleSetBridge, ReadPace, SongObservation, STEADY};

/// A song change this soon after a note may be the late report of a song that
/// had already started.
pub(crate) const LATE_CHANGE_WINDOW: Duration = Duration::from_secs(4);

/// `app_settings` key of the stage's owner, so it survives a restart.
const STAGE_DRIVER_KEY: &str = "feature.stage.driver";

/// Who put the current slide on the stage. The broom does not change it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum StageDriver {
    /// No owner was ever saved (the first start with this version).
    #[default]
    Unknown,
    /// An AbleSet note, or the clear of an AbleSet song change.
    AbleSet,
    /// The operator, the tablet, Companion or an AI tool.
    Manual,
}

impl StageDriver {
    const ABLESET: &'static str = "ableset";
    const MANUAL: &'static str = "manual";

    fn parse(value: &str) -> Self {
        match value {
            Self::ABLESET => Self::AbleSet,
            Self::MANUAL => Self::Manual,
            _ => Self::Unknown,
        }
    }

    /// What is saved; `Unknown` never is.
    fn saved(self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::AbleSet => Some(Self::ABLESET),
            Self::Manual => Some(Self::MANUAL),
        }
    }
}

/// AbleSet's song the stage was last settled for.
#[derive(Debug, Clone)]
struct SettledSong {
    id: String,
    presentation: Option<PresentationId>,
}

/// The two slides a stage state shows. Equal = neither was edited, deleted or
/// moved.
#[derive(Debug, Clone, PartialEq)]
struct ShownSlides {
    current: (Option<SlideId>, Option<StageDisplaySlide>),
    next: (Option<SlideId>, Option<StageDisplaySlide>),
}

impl ShownSlides {
    fn of(resolution: StageResolution) -> Self {
        Self {
            current: (resolution.current_slide_id, resolution.current),
            next: (resolution.next_slide_id, resolution.next),
        }
    }
}

/// What a song change cleared. AbleSet can name another song for a moment in
/// the middle of one (A → B → A); then this comes back.
#[derive(Debug, Clone)]
struct ClearedSlide {
    /// AbleSet's id of the song the slide belongs to.
    song_id: String,
    at: Instant,
    state: StageState,
    shown: ShownSlides,
    /// What the stage was cleared to. Anything else there now = not restored.
    cleared_to: StageState,
}

impl ClearedSlide {
    /// AbleSet names the slide's song again, soon enough for the song between
    /// to have been no real one, and nothing else changed the stage. A song
    /// named for [`STEADY`] is real, and coming back from it a new start.
    fn is_back(&self, song_id: &str, stage: Option<&StageState>, now: Instant) -> bool {
        self.song_id == song_id
            && now.saturating_duration_since(self.at) < STEADY
            && stage == Some(&self.cleared_to)
    }
}

#[derive(Debug, Default)]
struct Gate {
    /// A song start waits for AbleSet: the stage shows no song.
    undecided: bool,
    /// What the operator did so far; a note remembers it (see [`NoteStamp`]).
    manual: NoteStamp,
    driver: StageDriver,
    /// The owner in the database.
    saved_driver: StageDriver,
    /// Not moved on while a song start is undecided: what was left before the
    /// wait decides what the stage may show after it.
    settled: Option<SettledSong>,
    cleared: Option<ClearedSlide>,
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

    /// The operator chose a stage layout, also the one that is already on.
    /// Call it with the layout write lock held.
    pub(super) fn layout_chosen(&self) {
        self.lock().manual.layouts += 1;
    }

    /// The operator chose a layout after `seen` ([`NoteStamp::layouts`]). Call
    /// it with the layout write lock held.
    pub(super) fn layout_newer_than(&self, seen: u64) -> bool {
        self.lock().manual.layouts != seen
    }
}

/// How often the operator had acted when a note arrived. A counter that moved
/// since means the operator's choice is newer than the note.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NoteStamp {
    /// Slides chosen, and the broom: an older note shows nothing.
    actions: u64,
    /// Layouts chosen: an older note shows its slide, but the slide's layout
    /// marker is not applied.
    layouts: u64,
}

impl NoteStamp {
    pub(super) fn layouts(&self) -> u64 {
        self.layouts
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
    pub(crate) stamp: NoteStamp,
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
    /// It could not be shown (logged on its own).
    Failed,
}

impl AppState {
    pub(crate) fn song_observation(&self) -> SongObservation {
        self.ableset_bridge.song_observation()
    }

    pub(crate) fn subscribe_song_observations(&self) -> watch::Receiver<SongObservation> {
        self.ableset_bridge.subscribe_song_observations()
    }

    /// Read AbleSet's song now; a read that is already running is restarted.
    pub(crate) fn read_ableset_now(&self) {
        self.ableset_bridge.read_now();
    }

    pub(crate) fn set_ableset_read_pace(&self, pace: ReadPace) {
        self.ableset_bridge.set_read_pace(pace);
    }

    /// A slide note arrived: what it remembers of the operator. From here on
    /// the stage is the note's matter, so nothing cleared before comes back.
    pub(crate) fn ableset_note_arrived(&self) -> NoteStamp {
        let mut gate = self.song_start.lock();
        gate.cleared = None;
        gate.manual
    }

    /// A song start waits for AbleSet: show no song until it is decided. Not
    /// when the operator chose a slide after the note, and not over a slide
    /// AbleSet did not put there unless Presenter has AbleSet's song `prefix`:
    /// otherwise the note may well show nothing.
    pub(crate) async fn hold_stage_for_song_start(
        &self,
        stamp: NoteStamp,
        prefix: Option<&str>,
    ) -> anyhow::Result<()> {
        // Looked up before the lock; a slide shown meanwhile is seen below.
        let presenter_has_song = match prefix {
            Some(prefix) => self.find_ableset_presentation(prefix).await?.is_some(),
            None => false,
        };
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        {
            let mut gate = self.song_start.lock();
            let wanted = presenter_has_song || gate.driver == StageDriver::AbleSet;
            if gate.undecided || !wanted || gate.manual.actions != stamp.actions {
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
        let state = StageState::new(
            Some(presentation_id),
            Some(current_slide_id),
            next_slide_id,
            None,
        );
        self.trigger_stage(presentation_id, state, StageTrigger::AbleSet(origin))
            .await
    }

    /// Run a stage change to its end even when the request that asked for it
    /// is cancelled (the client went away): stopped between the change and its
    /// broadcast, it would leave the displays on something else.
    pub(super) async fn finish_stage_change<T: Send + 'static>(
        &self,
        change: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) -> anyhow::Result<T> {
        tokio::spawn(change.in_current_span())
            .await
            .context("the stage change ended unexpectedly")?
    }

    /// Why this trigger must not be shown. Call it with the trigger lock held.
    pub(super) fn refuse_trigger(&self, trigger: &StageTrigger) -> Option<NoteOutcome> {
        let StageTrigger::AbleSet(origin) = trigger else {
            return None;
        };
        if self.song_start.lock().manual.actions != origin.stamp.actions {
            return Some(NoteOutcome::ManualNewer);
        }
        (self.song_observation().song_id != origin.song_id).then_some(NoteOutcome::SongMoved)
    }

    /// Store the stage state of a trigger and who owns it now; it ends the
    /// wait of a song start. Call it with the trigger lock held.
    ///
    /// The operator's ownership is saved BEFORE the slide and AbleSet's after
    /// it, so a server that dies in between keeps a slide rather than clear
    /// one of the operator's.
    pub(super) async fn store_trigger(
        &self,
        state: &StageState,
        trigger: &StageTrigger,
    ) -> anyhow::Result<()> {
        let driver = match trigger {
            StageTrigger::Manual => StageDriver::Manual,
            StageTrigger::AbleSet(_) => StageDriver::AbleSet,
        };
        if driver == StageDriver::Manual {
            self.save_stage_driver(driver).await;
        }
        self.repository.upsert_stage_state(state).await?;
        {
            let mut gate = self.song_start.lock();
            gate.undecided = false;
            gate.cleared = None;
            gate.driver = driver;
            match trigger {
                StageTrigger::Manual => gate.manual.actions += 1,
                // The song changes of a wait were not settled; this ends it.
                StageTrigger::AbleSet(origin) => {
                    gate.settled = origin.song_id.clone().map(|id| SettledSong {
                        id,
                        presentation: state.presentation_id,
                    });
                }
            }
        }
        self.save_stage_driver(driver).await;
        Ok(())
    }

    /// The broom: a manual action that ends the wait and is newer than every
    /// note so far, but the stage keeps its owner. Call it with the trigger
    /// lock held, after the state was stored. `true` = it ended a wait, whose
    /// song changes are still to be settled.
    pub(super) fn note_stage_swept(&self) -> bool {
        let mut gate = self.song_start.lock();
        gate.cleared = None;
        gate.manual.actions += 1;
        std::mem::take(&mut gate.undecided)
    }

    /// Save the owner when it changed. Never fails the trigger: only the first
    /// song change after a restart would go by it, and the next trigger tries
    /// again.
    async fn save_stage_driver(&self, driver: StageDriver) {
        let Some(value) = driver.saved() else { return };
        if self.song_start.lock().saved_driver == driver {
            return;
        }
        match self
            .repository
            .set_app_setting(STAGE_DRIVER_KEY, value)
            .await
        {
            Ok(()) => self.song_start.lock().saved_driver = driver,
            Err(err) => tracing::warn!(?err, "failed to save who owns the stage"),
        }
    }

    /// Who owned the stage when the server stopped. Call it at startup, before
    /// AbleSet is read. A pure read.
    pub(super) async fn load_stage_driver(&self) {
        match self.repository.get_app_setting(STAGE_DRIVER_KEY).await {
            Ok(value) => {
                let driver = value.as_deref().map(StageDriver::parse);
                let driver = driver.unwrap_or_default();
                let mut gate = self.song_start.lock();
                gate.driver = driver;
                gate.saved_driver = driver;
            }
            Err(err) => tracing::warn!(?err, "failed to read who owns the stage"),
        }
    }

    /// Spawn the background task that settles the stage whenever AbleSet
    /// changes the song.
    pub(super) fn spawn_ableset_rebroadcast(&self, ableset_bridge: &AbleSetBridge) {
        use tokio::sync::broadcast::error::RecvError;
        let mut rx = ableset_bridge.subscribe_song_changes();
        let app = self.clone();
        tokio::spawn(async move {
            // Lagged: changes were missed, the latest song still counts.
            while let Ok(()) | Err(RecvError::Lagged(_)) = rx.recv().await {
                if let Err(err) = app.on_ableset_song_change().await {
                    tracing::warn!(
                        ?err,
                        "failed to update the stage after an AbleSet song change"
                    );
                }
            }
        });
    }

    async fn on_ableset_song_change(&self) -> anyhow::Result<()> {
        let _trigger_guard = self.stage_trigger_lock.lock().await;
        self.settle_stage_for_song().await?;
        self.broadcast_stage_snapshots_locked().await
    }

    /// Bring the stage in line with AbleSet's song: clear the slide the notes
    /// showed for the previous one, or bring it back when the song between was
    /// named only for a moment. Never the operator's slide. With no saved
    /// owner, the stage counts as AbleSet's only when it shows exactly the
    /// song AbleSet left. Call it with the trigger lock held.
    ///
    /// Cleared = "the new song, no slide yet" in the stored state (no song at
    /// all when Presenter does not have it), so every reader agrees.
    pub(super) async fn settle_stage_for_song(&self) -> anyhow::Result<()> {
        let observation = self.song_observation();
        let Some(song_id) = observation.song_id.clone() else {
            return Ok(()); // AbleSet names no song: nothing to settle for.
        };
        if self.song_start.undecided() {
            return Ok(()); // The end of the wait settles it.
        }
        let presentation = match &observation.song {
            Some(song) => self.find_ableset_presentation(&song.prefix).await?,
            None => None,
        };
        let stage = self.repository.get_stage_state().await?;

        let now = Instant::now();
        let (driver, left, cleared) = {
            let mut gate = self.song_start.lock();
            let left = gate.settled.take().filter(|left| left.id != song_id);
            gate.settled = Some(SettledSong {
                id: song_id.clone(),
                presentation,
            });
            (gate.driver, left, gate.cleared.clone())
        };
        let back = cleared
            .as_ref()
            .filter(|cleared| cleared.is_back(&song_id, stage.as_ref(), now));
        if let Some(back) = back {
            return self.restore_cleared_slide(back, presentation).await;
        }

        let Some(stage) = stage else { return Ok(()) };
        if stage.presentation_id.is_none() || stage.presentation_id == presentation {
            return Ok(());
        }
        let shows_left_song = left
            .as_ref()
            .is_some_and(|left| left.presentation == stage.presentation_id);
        let is_ablesets = match driver {
            StageDriver::AbleSet => true,
            StageDriver::Manual => false,
            StageDriver::Unknown => shows_left_song,
        };
        if !is_ablesets {
            return Ok(());
        }
        let cleared_to = match presentation {
            Some(id) => StageState::new(Some(id), None, None, None),
            None => StageState::cleared(),
        };
        // Several songs in a moment (A → B → C → A): A's slide is still the
        // one to bring back, from the moment it was cleared.
        let cleared = match cleared {
            Some(first) if stage.current_slide_id.is_none() => Some(ClearedSlide {
                cleared_to: cleared_to.clone(),
                ..first
            }),
            _ => match left.filter(|_| shows_left_song) {
                Some(left) => self.shown_slides(&stage).await?.map(|shown| ClearedSlide {
                    song_id: left.id,
                    at: now,
                    state: stage,
                    shown,
                    cleared_to: cleared_to.clone(),
                }),
                None => None,
            },
        };
        self.repository.upsert_stage_state(&cleared_to).await?;
        {
            let mut gate = self.song_start.lock();
            gate.driver = StageDriver::AbleSet;
            gate.cleared = cleared;
        }
        self.save_stage_driver(StageDriver::AbleSet).await;
        tracing::debug!(
            target: "presenter::song_start",
            prefix = %observation.prefix(),
            "stage cleared for the new AbleSet song"
        );
        Ok(())
    }

    /// The slides `state` shows, `None` when it shows none.
    async fn shown_slides(&self, state: &StageState) -> anyhow::Result<Option<ShownSlides>> {
        if state.current_slide_id.is_none() {
            return Ok(None);
        }
        let resolution = self.resolve_stage_from_state(state).await?;
        Ok(resolution.map(ShownSlides::of))
    }

    /// AbleSet is back on the song of `cleared`: show its slide again, unless
    /// it or the one after it was edited or deleted meanwhile.
    async fn restore_cleared_slide(
        &self,
        cleared: &ClearedSlide,
        presentation: Option<PresentationId>,
    ) -> anyhow::Result<()> {
        let shown = self.shown_slides(&cleared.state).await?;
        // A note that arrived during that read took the slide back.
        let unchanged =
            shown.as_ref() == Some(&cleared.shown) && self.song_start.lock().cleared.is_some();
        let state = match presentation {
            _ if unchanged => cleared.state.clone(),
            // Changed, deleted or taken back: the song without a slide.
            Some(id) => StageState::new(Some(id), None, None, None),
            None => StageState::cleared(),
        };
        self.repository.upsert_stage_state(&state).await?;
        self.song_start.lock().cleared = None;
        tracing::info!(
            target: "presenter::song_start",
            restored = unchanged,
            away_ms = cleared.at.elapsed().as_millis() as u64,
            "AbleSet named another song for a moment"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleared(at: Instant) -> ClearedSlide {
        let song = PresentationId::new();
        let slide = SlideId::new();
        ClearedSlide {
            song_id: "a".to_string(),
            at,
            state: StageState::new(Some(song), Some(slide), None, None),
            shown: ShownSlides {
                current: (Some(slide), None),
                next: (None, None),
            },
            cleared_to: StageState::cleared(),
        }
    }

    #[tokio::test]
    async fn a_cleared_slide_is_back_only_before_the_other_song_is_steady() {
        let at = Instant::now();
        let cleared = cleared(at);
        let stage = cleared.cleared_to.clone();
        let ms = Duration::from_millis;
        for (after, back) in [(0, true), (1499, true), (1500, false), (60_000, false)] {
            let now = at + ms(after);
            assert_eq!(
                cleared.is_back("a", Some(&stage), now),
                back,
                "after {after} ms"
            );
        }
    }

    #[tokio::test]
    async fn a_cleared_slide_is_back_only_for_its_song_on_the_cleared_stage() {
        let at = Instant::now();
        let cleared = cleared(at);
        let stage = cleared.cleared_to.clone();
        let other = StageState::new(Some(PresentationId::new()), None, None, None);
        assert!(!cleared.is_back("b", Some(&stage), at));
        assert!(!cleared.is_back("a", Some(&other), at));
        assert!(!cleared.is_back("a", None, at));
    }

    /// The note took the slide back (`ableset_note_arrived`) while the restore
    /// was reading: the song comes back without it.
    #[tokio::test]
    async fn a_note_during_a_restore_keeps_the_old_slide_away() {
        let state = AppState::in_memory().await.unwrap();
        super::super::seed_sample_library(&state).await.unwrap();
        let libraries = state.repository.fetch_libraries().await.unwrap();
        let song = libraries
            .iter()
            .flat_map(|library| &library.presentations)
            .find(|song| song.slides.len() > 1)
            .unwrap();
        let before = StageState::new(Some(song.id), Some(song.slides[1].id), None, None);
        let cleared = ClearedSlide {
            state: before.clone(),
            shown: state.shown_slides(&before).await.unwrap().unwrap(),
            ..cleared(Instant::now())
        };
        for note_arrived in [false, true] {
            state.song_start.lock().cleared = Some(cleared.clone());
            if note_arrived {
                state.ableset_note_arrived();
            }
            state
                .restore_cleared_slide(&cleared, Some(song.id))
                .await
                .unwrap();
            let stage = state.repository.get_stage_state().await.unwrap().unwrap();
            assert_eq!(stage.presentation_id, Some(song.id));
            assert_eq!(stage.current_slide_id.is_none(), note_arrived);
        }
    }

    #[test]
    fn the_saved_owner_reads_back_and_unknown_is_never_saved() {
        for driver in [StageDriver::AbleSet, StageDriver::Manual] {
            let value = driver.saved().unwrap_or_default();
            assert_eq!(StageDriver::parse(value), driver);
        }
        assert_eq!(StageDriver::Unknown.saved(), None);
        assert_eq!(StageDriver::parse("something else"), StageDriver::Unknown);
    }
}
