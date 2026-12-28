//! `NdiManager` lifecycle + control surface: construction, source discovery,
//! starting and stopping pipelines, and active-map membership queries. Split
//! out of the manager god-file (#357).

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::anyhow;
use tokio::sync::Mutex;

use crate::discovery::{self, FinderShutdown, SourceList};
use crate::link;
use crate::ndi_sdk::NdiLib;
use crate::pipeline::NdiPipeline;

use super::activation::{finalize_reservation, wait_for_streaming, Finalize, WaitOutcome};
use super::silent_streak::{
    log_pipeline_streaming, SilentStreaks, SILENT_BUT_ADVERTISED_WARN_ATTEMPT,
};
use super::{check_active_entry, ActiveSource, NdiManager, StateCheckOutcome};

/// Outcome classification for [`NdiManager::start_pipeline`] failures.
///
/// Lets the caller distinguish an EXPECTED "the source is configured but its
/// broadcaster is silent / not producing" condition from a GENUINE pipeline
/// failure, so the stage view can show a calm "waiting for source" placeholder
/// for the former and a red error overlay only for the latter (#448). Before
/// this, both collapsed into one `anyhow::Error` and a configured-but-OFF source
/// was painted as a red "NDI pipeline failed: … broadcaster is silent" error.
#[derive(Debug)]
pub enum PipelineStartError {
    /// The pipeline built and started, but the NDI source did not begin
    /// streaming within the budget — the broadcaster is silent / not producing
    /// (e.g. Resolume output is off). An expected, non-error state.
    ///
    /// `attempt` (1-based) is the source's consecutive silent-start streak (#858,
    /// `manager/silent_streak.rs`): it restarts at 1 after the source streams or
    /// is stopped, and the caller gates its log line on it (INFO on 1,2,4,8,...).
    ///
    /// `listed` (#925): the source is on the network all the same, and whether our
    /// library reaches it. `None`: it is not listed, or this was the first attempt,
    /// after which nobody asks (the caller WARNs once, on the second).
    SourceSilent {
        ndi_name: String,
        attempt: u32,
        listed: Option<Listed>,
    },
    /// A genuine failure to build/start/run the pipeline (encoder build failure,
    /// GStreamer element error, etc.).
    Failed(anyhow::Error),
    /// The in-flight `Starting` reservation was SUPERSEDED mid-wait (#741): a
    /// concurrent `stop`/deactivate removed it, or an activate-switch replaced it
    /// with a different pipeline. Not a failure — the caller must return `Ok`
    /// WITHOUT publishing a stage status (the concurrent op owns the outcome).
    Superseded,
}

/// A source that is on the network and gave no picture (#925).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The first of its addresses that the finder gives.
    pub address: String,
    /// Our library got a connection to it, so it is there and sends no picture.
    pub connected: bool,
}

impl std::fmt::Display for PipelineStartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PipelineStartError::SourceSilent { ndi_name, .. } => write!(
                f,
                "NDI source '{ndi_name}' is not producing — broadcaster silent or off"
            ),
            PipelineStartError::Failed(e) => write!(f, "{e}"),
            PipelineStartError::Superseded => write!(
                f,
                "pipeline start superseded by a concurrent activation change"
            ),
        }
    }
}

impl std::error::Error for PipelineStartError {}

impl From<anyhow::Error> for PipelineStartError {
    fn from(e: anyhow::Error) -> Self {
        PipelineStartError::Failed(e)
    }
}

impl NdiManager {
    pub fn try_new() -> anyhow::Result<Self> {
        let sdk = Arc::new(NdiLib::load()?);
        let (source_list, finder_shutdown) = discovery::spawn_persistent_finder(Arc::clone(&sdk));
        Ok(Self::with(sdk, source_list, finder_shutdown))
    }

    fn with(sdk: Arc<NdiLib>, source_list: SourceList, finder_shutdown: FinderShutdown) -> Self {
        Self {
            sdk,
            source_list,
            _finder_shutdown: finder_shutdown,
            active: Mutex::new(HashMap::new()),
            snapshot_contention_streak: std::sync::atomic::AtomicU32::new(0),
            drift_guards: std::sync::Mutex::new(HashMap::new()),
            silent_streaks: SilentStreaks::default(),
            park_book: super::park::ParkBook::default(),
        }
    }

    /// What the finder has actually SEEN — `None` when it has never completed a scan
    /// (it failed to start, or has not finished its first ~5 s pass since startup).
    ///
    /// An empty list from a finder that never looked is blindness, and reporting it as
    /// an empty network makes the server accuse every sending machine at the site of
    /// being switched off (#546).
    pub fn discovery_snapshot(&self) -> Option<Vec<discovery::NdiSourceInfo>> {
        self.source_list.snapshot()
    }

    /// The source's current silent-start streak (#858; `attempts == 0` = none) and
    /// the address its last silent start could not reach (#925). It ends when the
    /// source streams or is stopped. The status join reads it to show a source the
    /// finder sees but this server cannot connect to.
    pub fn silent_streak(&self, source_id: &str) -> super::SilentStreak {
        self.silent_streaks.streak(source_id)
    }

    /// Start a pipeline for the given source.
    ///
    /// `source_id` = UUID from the `video_sources` DB row (used as the WHEP URL key).
    /// `ndi_name` = NDI broadcaster name (e.g. "STREAM-SNV (stream)").
    ///
    /// Returns only AFTER the pipeline has transitioned to `Streaming` — i.e.
    /// the GStreamer bus has emitted `StateChanged → Playing` for the pipeline
    /// element. For the shared-encoder topology (#336), this means ndisrc is
    /// alive and ndisrcdemux has begun delivering frames; the encoder + tee
    /// will start producing H264 buffers shortly after. Downstream webrtcbin
    /// consumers attach lazily via `add_consumer`; they do not require encoder
    /// caps at attach time (SDP exchange happens independently).
    ///
    /// An 8-second timeout caps the wait — long enough for ndisrc to find the
    /// source on a healthy LAN, short enough that a missing/dead broadcaster
    /// reports back quickly to the operator. From the second silent start on, a
    /// source that is on the network and does not answer takes 5 s more (`silent`).
    ///
    /// #979: a start makes this the one active source, so every park ends —
    /// once the start is decided, never before: a source being woken stays
    /// parked until then, so a second stage's POST in the meantime waits for
    /// that wake (its turn in `presenter-cameras`) instead of finding neither a park nor a
    /// pipeline. A failed switch never leaves the old source listed as parked.
    pub async fn start_pipeline(
        self: &std::sync::Arc<Self>,
        source_id: &str,
        ndi_name: &str,
    ) -> std::result::Result<(), PipelineStartError> {
        let outcome = self.start_pipeline_unparked(source_id, ndi_name).await;
        self.park_book.clear();
        outcome
    }

    /// [`Self::start_pipeline`] without the park bookkeeping.
    async fn start_pipeline_unparked(
        self: &std::sync::Arc<Self>,
        source_id: &str,
        ndi_name: &str,
    ) -> std::result::Result<(), PipelineStartError> {
        // Phase 1 — RESERVE under the lock (fast: check + build + start + insert a
        // `Starting` entry). The lock is RELEASED before the ~8 s streaming-ready
        // wait (#741), so status polls / stop / reap / WHEP no longer stall behind
        // an activation. An early `return` inside this block leaves the guard
        // scope, so the guard never spans the wait.
        let reserved: std::sync::Arc<NdiPipeline> = {
            let mut active = self.active.lock().await;

            // A TOTAL match, not an `if let StateCheckOutcome::Idempotent` — a
            // non-exhaustive `if let` compiles unchanged under the 3-way outcome
            // and would SILENTLY DROP the carried supervisor handle, making the
            // #745(c) fix inert (no compiler backstop on this Tier-0 crate).
            match check_active_entry(&mut active, source_id).await {
                StateCheckOutcome::Idempotent => {
                    // Healthy entry. If it is still STARTING, it is an in-flight
                    // reservation from a CONCURRENT start for this source (#741) —
                    // observer-join it rather than build a second pipeline;
                    // otherwise it is Streaming → a true idempotent no-op.
                    if let Some(entry) = active.get(source_id) {
                        if matches!(
                            entry.pipeline.state(),
                            crate::pipeline::PipelineState::Starting
                        ) {
                            let in_flight = std::sync::Arc::clone(&entry.pipeline);
                            drop(active);
                            return self.observe_in_flight(source_id, in_flight, ndi_name).await;
                        }
                    }
                    return Ok(());
                }
                // Reactivating a dead source: `check_active_entry` removed the dead
                // entry and handed back its (now-stale) supervisor. Abort it so it
                // doesn't keep watching / double-watch the pipeline we build now
                // (#745 item c — replaces the old pre-snapshot `prior_supervisor`
                // hack, which missed a rebuilt entry's `supervisor: None`).
                StateCheckOutcome::RebuildDead(prior_supervisor) => {
                    if let Some(handle) = prior_supervisor {
                        handle.abort();
                    }
                }
                // No existing entry — nothing to abort; build fresh.
                StateCheckOutcome::Vacant => {}
            }

            let whep_url = format!("/ndi/whep/{}", source_id);
            let pipeline = NdiPipeline::build(ndi_name, whep_url)?;
            pipeline.start().await?;
            let arc = std::sync::Arc::new(pipeline);
            // Insert the reservation in `Starting`. It (a) blocks a concurrent
            // start(A) from double-building (that start observer-joins this Arc)
            // and (b) makes the status reader show `Starting` (→ Connecting,
            // #546-safe) during the unlocked wait below.
            active.insert(
                source_id.to_string(),
                ActiveSource {
                    pipeline: std::sync::Arc::clone(&arc),
                    supervisor: None,
                },
            );
            arc
            // `active` guard dropped here — the wait below runs UNLOCKED.
        };

        // Phases 2+3 run in a DETACHED task (#741 review 🟡): a cancelled caller —
        // an axum activate-handler future dropped on client disconnect, a shutdown,
        // a `select!` — must NOT be able to orphan the `Starting` reservation. The
        // spawned task finalizes it regardless; awaiting the handle preserves the
        // "returns only after Streaming" contract, and if the caller IS dropped the
        // task keeps running and cleans up on its own.
        let manager = std::sync::Arc::clone(self);
        let sid = source_id.to_string();
        let name = ndi_name.to_string();
        match tokio::spawn(async move { manager.finalize_start(sid, name, reserved).await }).await {
            Ok(result) => result,
            Err(join_err) => Err(PipelineStartError::Failed(anyhow!(
                "start_pipeline finalize task panicked: {join_err}"
            ))),
        }
    }

    /// Phases 2+3 of `start_pipeline` (#741), run in a DETACHED task for
    /// cancellation-safety: wait (unlocked) for Streaming, then finalize under the
    /// lock. On `Promote` the supervisor is spawned AND attached inside the SAME
    /// critical section as the `Arc::ptr_eq` ownership re-check (#741 review 🟡) — so
    /// a `stop`/switch that lands in the gap cannot leave an unsupervised pipeline:
    /// the supervisor is attached atomically with the confirmation the slot is still
    /// ours (`spawn_supervisor` is a non-blocking `tokio::spawn`, so holding the lock
    /// across it costs nothing).
    async fn finalize_start(
        self: std::sync::Arc<Self>,
        source_id: String,
        ndi_name: String,
        reserved: std::sync::Arc<NdiPipeline>,
    ) -> std::result::Result<(), PipelineStartError> {
        let outcome =
            wait_for_streaming(reserved.state_watcher(), std::time::Duration::from_secs(8)).await;
        match finalize_reservation(&self.active, &source_id, &reserved, outcome).await {
            Finalize::Promote => {
                let mut active = self.active.lock().await;
                match active.get_mut(&source_id) {
                    Some(slot) if std::sync::Arc::ptr_eq(&slot.pipeline, &reserved) => {
                        let supervisor = self.spawn_supervisor(
                            source_id.clone(),
                            ndi_name.clone(),
                            reserved.state_watcher(),
                        );
                        slot.supervisor = Some(supervisor);
                        // The slot is ours and supervised — release `active` BEFORE
                        // the log line (ndi-manager-locking.md: hold it only for the
                        // map work).
                        drop(active);
                        self.note_streaming(&source_id, &ndi_name, &reserved);
                        Ok(())
                    }
                    _ => {
                        // Slot vanished/replaced (a concurrent stop/switch) between
                        // finalize and here — stop our now-orphaned pipeline; publish
                        // nothing.
                        drop(active);
                        reserved.stop().await;
                        Err(PipelineStartError::Superseded)
                    }
                }
            }
            Finalize::Removed(WaitOutcome::Errored(e)) => {
                Err(PipelineStartError::Failed(anyhow!("pipeline errored: {e}")))
            }
            // Stopped/TimedOut → broadcaster silent / not producing (#448): a
            // neutral "waiting for source" placeholder, not a red error.
            Finalize::Removed(_) => Err(self.silent(&source_id, &ndi_name).await),
            Finalize::Superseded => Err(PipelineStartError::Superseded),
        }
    }

    /// A pipeline of `source_id` was just promoted to Streaming (`start_pipeline`
    /// or a supervisor rebuild): end the source's silent streak and log the ONE
    /// INFO line per real pipeline (#858). Called WITHOUT the `active` lock — it
    /// only reads the pipeline's already-built timing state and logs.
    pub(in crate::manager) fn note_streaming(
        &self,
        source_id: &str,
        ndi_name: &str,
        pipeline: &NdiPipeline,
    ) {
        let timing = pipeline.encoder_timing().snapshot();
        log_pipeline_streaming(
            &self.silent_streaks,
            source_id,
            ndi_name,
            &timing.encoder_factory,
            timing.installed,
        );
    }

    /// A start got no picture: counts it, and from the second one on asks our
    /// library whether it reaches a source that is on the network (#925). Not after
    /// the first: whoever switched to a dead source and goes on to another one
    /// would wait for an answer that nobody reads. Never holds `active`.
    ///
    /// The count comes first: a source that is stopped while it is asked stays
    /// without one.
    async fn silent(&self, source_id: &str, ndi_name: &str) -> PipelineStartError {
        let attempt = self.silent_streaks.bump(source_id);
        let mut listed = None;
        if attempt >= SILENT_BUT_ADVERTISED_WARN_ATTEMPT {
            if let Some(address) = self.source_list.advertised_address(ndi_name) {
                let connected = link::reaches(&self.sdk, ndi_name).await;
                listed = Some(Listed { address, connected });
            }
            let unreached = listed.as_ref().filter(|source| !source.connected);
            self.silent_streaks
                .unreached(source_id, unreached.map(|source| source.address.clone()));
        }
        PipelineStartError::SourceSilent {
            ndi_name: ndi_name.to_string(),
            attempt,
            listed,
        }
    }

    /// Observer-join an in-flight `Starting` reservation created by a CONCURRENT
    /// start for the same source (#741). We did NOT reserve it, so we never touch
    /// the active map — we only wait for it and report its outcome, preserving the
    /// "start_pipeline returns only after Streaming" contract for this caller too.
    ///
    /// Caveat (#741 review 🔵): when the observed reservation is a supervisor REBUILD
    /// that then dies/times out, this returns `Superseded`/`SourceSilent` and the
    /// caller (`Turn::start` of `presenter-cameras`) publishes nothing new, so a stale stage
    /// status can persist until its look every 30 s starts the source again. Accepted
    /// — the owner (the rebuild's supervisor) owns that source's real recovery.
    ///
    /// A timeout here is a silent outcome of THIS `start_pipeline` call, so it is
    /// counted into the source's silent-start streak like the owner's (#858) — a
    /// rare overlap only advances the log gate a step sooner.
    async fn observe_in_flight(
        &self,
        source_id: &str,
        in_flight: std::sync::Arc<NdiPipeline>,
        ndi_name: &str,
    ) -> std::result::Result<(), PipelineStartError> {
        match wait_for_streaming(in_flight.state_watcher(), std::time::Duration::from_secs(8)).await
        {
            WaitOutcome::Streaming => Ok(()),
            WaitOutcome::Errored(e) => {
                Err(PipelineStartError::Failed(anyhow!("pipeline errored: {e}")))
            }
            // The owner tore the reservation down (deactivate/reset) — publish nothing.
            WaitOutcome::Stopped => Err(PipelineStartError::Superseded),
            WaitOutcome::TimedOut => Err(self.silent(source_id, ndi_name).await),
        }
    }

    /// Stop one pipeline.
    pub async fn stop_pipeline(&self, source_id: &str) {
        // A stopped source's silence is over (#858) — also when it never got a
        // pipeline (a silent start leaves no active entry, only the streak).
        self.silent_streaks.reset(source_id);
        self.park_book.forget(source_id);
        let mut active = self.active.lock().await;
        if let Some(mut src) = active.remove(source_id) {
            if let Some(handle) = src.supervisor.take() {
                handle.abort();
            }
            src.pipeline.stop().await;
        }
    }

    /// Stop every active pipeline EXCEPT the one for `keep_id`.
    ///
    /// #370: called from the activate-switch path. Switching the active video
    /// source (deactivate A → activate B) used to start B's pipeline while
    /// leaving A's pipeline + its `nvh264enc` encoder streaming forever — the
    /// DB flipped A's row to `is_active=false` but the manager was never told.
    /// Two source pipelines (= two NVENC encoders) then accumulated after every
    /// switch. Reaping the orphaned siblings here keeps exactly ONE source
    /// pipeline running per the single-active-source invariant.
    pub async fn stop_other_pipelines(&self, keep_id: &str) {
        // The siblings' silent streaks end with them (#858); `keep_id`'s own
        // streak stays — this reap runs after every silent activation.
        self.silent_streaks.retain_only(keep_id);
        self.park_book.retain_only(keep_id);
        let mut active = self.active.lock().await;
        super::retain_only_active(&mut active, keep_id).await;
    }

    /// Stop ALL pipelines.
    pub async fn stop_all(&self) {
        self.silent_streaks.clear();
        self.park_book.clear();
        let mut active = self.active.lock().await;
        for (_, src) in active.drain() {
            if let Some(handle) = src.supervisor {
                handle.abort();
            }
            src.pipeline.stop().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::played::Played;

    const ADDRESS: &str = "192.0.2.7:5961";

    /// A manager on a played library whose finder gives `names` at [`ADDRESS`].
    fn manager(sdk: Arc<NdiLib>, names: &[&str]) -> NdiManager {
        let sources = SourceList::new();
        let listed = names.iter().map(|name| discovery::NdiSourceInfo {
            name: name.to_string(),
            url_address: Some(ADDRESS.to_string()),
        });
        sources.publish(listed.collect());
        NdiManager::with(sdk, sources, FinderShutdown::nothing_runs())
    }

    /// What a silent start of `name` says: its number and what is known of the source.
    async fn silent(manager: &NdiManager, name: &str) -> (u32, Option<bool>) {
        match manager.silent("id", name).await {
            PipelineStartError::SourceSilent {
                attempt, listed, ..
            } => (attempt, listed.map(|source| source.connected)),
            other => panic!("expected SourceSilent, got {other:?}"),
        }
    }

    /// #925: the row says "cannot connect" of a source that is on the network and
    /// does not answer, and of no other one. The first start asks nobody.
    #[tokio::test(start_paused = true)]
    async fn a_silent_source_is_asked_for_from_its_second_start_on() {
        for (connected_after, connected, unreached) in
            [(u32::MAX, false, Some(ADDRESS)), (0, true, None)]
        {
            let source = Played::new(connected_after);
            let manager = manager(source.library(), &[&source.name()]);
            assert_eq!(silent(&manager, &source.name()).await, (1, None));
            assert_eq!(source.asked(), 0, "nobody reads it after the first start");
            assert_eq!(silent(&manager, &source.name()).await, (2, Some(connected)));
            let streak = manager.silent_streaks.streak("id");
            assert_eq!(streak.unreached_address.as_deref(), unreached);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_source_that_is_not_on_the_network_is_not_asked_for() {
        let source = Played::new(u32::MAX);
        let manager = manager(source.library(), &["ANOTHER PC (one)"]);
        for attempt in 1..=3 {
            assert_eq!(silent(&manager, &source.name()).await, (attempt, None));
        }
        assert_eq!(source.asked(), 0);
        assert_eq!(manager.silent_streaks.streak("id").unreached_address, None);
    }

    /// The answer takes seconds. Whoever stops the source meanwhile is right.
    #[tokio::test(start_paused = true)]
    async fn a_source_stopped_while_it_is_asked_for_has_no_streak() {
        let source = Played::new(u32::MAX);
        let manager = manager(source.library(), &[&source.name()]);
        silent(&manager, &source.name()).await;
        let stop = async {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            manager.stop_pipeline("id").await;
        };
        let name = source.name();
        let (asked, ()) = tokio::join!(silent(&manager, &name), stop);
        assert_eq!(asked, (2, Some(false)));
        assert_eq!(manager.silent_streaks.streak("id").attempts, 0);
    }

    // Kills the surviving Display mutant (lifecycle.rs:38 — `fmt` replaced with
    // `Ok(Default::default())`, i.e. empty output). Both arms of
    // `PipelineStartError`'s Display must produce the documented, non-empty text:
    // the SourceSilent arm carries the human-facing "not producing / broadcaster"
    // wording plus the ndi_name; the Failed arm transparently forwards the inner
    // error's Display. A pure constructor + Display assertion — no NDI SDK needed.
    #[test]
    fn source_silent_display_names_source_and_explains_not_producing() {
        let ndi_name = "RESOLUME-SNV (cg-obs)";
        let msg = PipelineStartError::SourceSilent {
            ndi_name: ndi_name.into(),
            attempt: 1,
            listed: None,
        }
        .to_string();
        assert!(
            msg.contains("not producing"),
            "SourceSilent Display must explain the source is not producing; got {msg:?}",
        );
        assert!(
            msg.contains("broadcaster"),
            "SourceSilent Display must mention the broadcaster; got {msg:?}",
        );
        assert!(
            msg.contains(ndi_name),
            "SourceSilent Display must name the NDI source; got {msg:?}",
        );
    }

    #[test]
    fn failed_display_forwards_inner_error_text() {
        let msg = PipelineStartError::Failed(anyhow!("boom")).to_string();
        assert_eq!(
            msg, "boom",
            "Failed Display must forward the inner error's text verbatim",
        );
    }

    // #741: pin the Superseded Display so the `fmt → Ok(Default::default())`
    // (empty-output) mutant is killed on this arm too.
    #[test]
    fn superseded_display_is_non_empty_and_explains_the_race() {
        let msg = PipelineStartError::Superseded.to_string();
        assert!(
            msg.contains("superseded"),
            "Superseded Display must name the superseded condition; got {msg:?}",
        );
        assert!(!msg.is_empty(), "Superseded Display must not be empty",);
    }
}
