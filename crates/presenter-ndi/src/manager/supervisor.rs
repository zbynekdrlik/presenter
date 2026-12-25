//! Per-source pipeline supervisor: rebuild loop, rate-limiting / cool-off
//! state machine, and the `NdiManager` recovery methods that spawn and feed
//! it. Split out of the manager god-file (#357).
//!
//! `SupervisorState` is pure data (no async, no I/O) so the backoff/cool-off
//! logic is unit-testable on every CI host — the tests live in the module
//! root (`manager::start_pipeline_state_check_tests`).

use anyhow::{anyhow, Result};

use crate::pipeline::NdiPipeline;

use super::activation::{finalize_reservation, wait_for_streaming, Finalize, WaitOutcome};
use super::drift_guard::{log_drift_action, DriftAction, DriftGuard, ObservedPipeline};
use super::{check_active_entry, NdiManager, StateCheckOutcome};

/// #388 periodic RTCP-liveness sweep cadence: how often each source's
/// supervisor reaps zombie sessions. ~30s matches the issue spec — frequent
/// enough that a vanished consumer's slot is freed within half a minute,
/// infrequent enough that the per-session get-stats reads cost nothing
/// measurable.
const PERIODIC_REAP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

/// #388 periodic stale window: a session whose webrtcbin transport has received
/// no new bytes for longer than this is reaped by the periodic sweep. 60s — the
/// same window the join-path gate uses (`NdiPipeline::JOIN_STALE_AFTER`) — is
/// well above any healthy-link RTCP gap, so a live consumer is never reaped.
const PERIODIC_STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// How often a source's supervisor asks who stands at the dialled address
/// (#1126): the step in which the finder publishes its list.
const ADDRESS_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Per-source supervisor bookkeeping: when the last rebuild was attempted,
/// and how many consecutive failures we've seen.
///
/// Pure data — no async, no I/O — so unit-testable on every CI host.
#[derive(Debug)]
pub(in crate::manager) struct SupervisorState {
    last_rebuild_at: std::time::Instant,
    /// 0 while the pipeline is healthy. Incremented by `mark_rebuild_failed`,
    /// reset to 0 by `mark_rebuild_succeeded`.
    consecutive_failures: u32,
}

/// Outcome of `SupervisorState::should_rebuild_now` — drives the supervisor's
/// next sleep duration.
#[derive(Debug)]
pub(in crate::manager) enum RebuildDecision {
    /// Wait this long, then attempt a rebuild. Zero duration means rebuild now.
    ProceedAfter(std::time::Duration),
}

/// What the supervisor loop should do after handling one dead-state transition.
/// Returned by `handle_dead_state` so the loop body stays a trivial dispatch.
enum SupervisorStep {
    /// Keep looping (wait for the next transition or reap tick).
    Continue,
    /// Exit the supervisor task (source deactivated).
    Exit,
}

impl SupervisorState {
    pub(in crate::manager) fn new() -> Self {
        Self {
            // Start with last_rebuild far enough in the past that the FIRST
            // rebuild attempt has zero wait.
            last_rebuild_at: std::time::Instant::now() - std::time::Duration::from_secs(3600),
            consecutive_failures: 0,
        }
    }

    pub(in crate::manager) fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// #337: after `COOL_OFF_THRESHOLD` consecutive failures the supervisor
    /// is "cooling off" — it sleeps `COOL_OFF_WINDOW` before each rebuild
    /// attempt instead of the prior 30s exp-backoff cap. Manual reactivation
    /// via the operator UI calls `start_pipeline`, which removes the dead
    /// active-map entry, builds a fresh pipeline, and spawns a NEW
    /// supervisor with a zero counter — so the old supervisor's cool-off
    /// is implicitly cleared. mark_rebuild_succeeded also clears it (a
    /// rebuild that succeeded inside the cool-off window means the fault
    /// self-resolved).
    pub(in crate::manager) fn is_cooling_off(&self) -> bool {
        self.consecutive_failures >= Self::COOL_OFF_THRESHOLD
    }

    /// #337: number of consecutive failures before entering cool-off. Picked
    /// from the issue body — small enough that an unrecoverable fault
    /// stops thrashing within seconds, large enough that a flaky NDI
    /// source (5-second LAN dropout) doesn't immediately cool off.
    const COOL_OFF_THRESHOLD: u32 = 5;

    /// #337: how long the supervisor waits between rebuild attempts once
    /// the threshold is crossed. 5 minutes is the operator-comfortable
    /// retry interval — long enough to stop log spam + CPU churn for
    /// unrecoverable faults; short enough that a self-healing transient
    /// fault (intermittent NDI broadcaster, GPU contention from another
    /// process) recovers without operator intervention.
    /// Also the minimum spacing between two #854 drift self-heal rebuilds
    /// (`drift_guard.rs`).
    pub(in crate::manager) const COOL_OFF_WINDOW: std::time::Duration =
        std::time::Duration::from_secs(5 * 60);

    /// Rate-limit window: minimum 2 seconds between rebuild attempts.
    pub(in crate::manager) fn should_rebuild_now(
        &self,
        now: std::time::Instant,
    ) -> RebuildDecision {
        const RATE_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);
        let since_last = now.duration_since(self.last_rebuild_at);
        if since_last >= RATE_LIMIT {
            RebuildDecision::ProceedAfter(std::time::Duration::ZERO)
        } else {
            RebuildDecision::ProceedAfter(RATE_LIMIT - since_last)
        }
    }

    /// #337: once `COOL_OFF_THRESHOLD` consecutive failures hit, the
    /// supervisor sleeps `COOL_OFF_WINDOW` (5 min) between attempts
    /// instead of the prior 30s exp-backoff cap. This stops log-spam +
    /// CPU churn for unrecoverable faults (encoder vanished, NDI source
    /// removed). Manual reactivation via `start_pipeline` spawns a fresh
    /// supervisor with a zero counter, which is the operator escape hatch.
    pub(in crate::manager) fn backoff_for_failure_count(&self) -> std::time::Duration {
        if self.consecutive_failures < Self::COOL_OFF_THRESHOLD {
            return std::time::Duration::ZERO;
        }
        Self::COOL_OFF_WINDOW
    }

    pub(in crate::manager) fn mark_rebuild_started(&mut self) {
        self.last_rebuild_at = std::time::Instant::now();
    }

    pub(in crate::manager) fn mark_rebuild_succeeded(&mut self) {
        self.consecutive_failures = 0;
    }

    pub(in crate::manager) fn mark_rebuild_failed(&mut self) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
    }
}

impl NdiManager {
    /// Spawn the supervisor task for one source. Returns the JoinHandle so
    /// callers can store it in `ActiveSource.supervisor` and abort on stop.
    ///
    /// The supervisor:
    /// - Subscribes to the pipeline's state watcher
    /// - On Errored/Stopped, requests a rebuild via `rebuild_pipeline`
    /// - Rate-limits to 1 rebuild / 2s; enters a 5-minute cool-off after
    ///   `COOL_OFF_THRESHOLD` (5) consecutive failures (#337). During
    ///   cool-off the supervisor sleeps between rebuild attempts but does
    ///   not exit — manual reactivation via `start_pipeline` aborts this
    ///   supervisor and spawns a fresh one with a zero counter.
    /// - Re-subscribes to the FRESH state watcher after each successful
    ///   rebuild (the old watcher's pipeline was dropped)
    /// - Exits when the watcher closes (pipeline dropped), when a rebuild FAILS
    ///   or finds the source gone (the slot is gone-or-foreign → the 30 s
    ///   reconnect ticker owns recovery, #745c), OR when the task is externally
    ///   aborted via `stop_pipeline` / `stop_all` / operator reactivate
    pub(in crate::manager) fn spawn_supervisor(
        self: &std::sync::Arc<Self>,
        source_id: String,
        ndi_name: String,
        mut watcher: tokio::sync::watch::Receiver<crate::pipeline::PipelineState>,
    ) -> tokio::task::JoinHandle<()> {
        let manager = std::sync::Arc::clone(self);
        tokio::spawn(async move {
            let mut state = SupervisorState::new();
            // #388 periodic RTCP-liveness sweep: gst webrtcbin never flips
            // connection-state for a vanished peer, so without a periodic reap
            // a zombie blocks a consumer slot until the NEXT join triggers the
            // join-path reap. A 30s tick reaping sessions stale for >60s keeps
            // the slot count honest (and #387's controller + /ndi/snapshot
            // observability see the truth) even when no new display joins.
            let mut reap_tick = tokio::time::interval(PERIODIC_REAP_INTERVAL);
            reap_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut address_tick = tokio::time::interval(ADDRESS_CHECK_INTERVAL);
            address_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                // Wait for the next state change OR one of the periodic ticks.
                tokio::select! {
                    changed = watcher.changed() => {
                        if changed.is_err() {
                            // Pipeline dropped — exit cleanly.
                            tracing::debug!(
                                source_id = %source_id,
                                "supervisor: watcher closed, exiting"
                            );
                            return;
                        }
                    }
                    _ = reap_tick.tick() => {
                        manager.periodic_reap(&source_id).await;
                        // #854: the drift self-heal backstop rides the same
                        // 30 s tick (no new thread, #768 D3).
                        manager.drift_check(&source_id).await;
                        continue;
                    }
                    _ = address_tick.tick() => {
                        manager.address_check(&source_id, &ndi_name).await;
                        continue;
                    }
                }
                let current = watcher.borrow_and_update().clone();
                use crate::pipeline::PipelineState::*;
                match current {
                    Streaming | Starting => {
                        // Healthy transition: reset the consecutive-failure
                        // counter so prior errors don't carry over into the
                        // next backoff cycle if a future fault occurs. The
                        // spec pseudocode shows Starting as a no-op; we treat
                        // it as success here because reaching Starting means
                        // recovery is underway and any prior failure streak
                        // is irrelevant once the new pipeline begins running.
                        state.mark_rebuild_succeeded();
                    }
                    Errored(_) | Stopped => {
                        if let SupervisorStep::Exit = manager
                            .handle_dead_state(&source_id, &ndi_name, &mut state, &mut watcher)
                            .await
                        {
                            return;
                        }
                    }
                }
            }
        })
    }

    /// Handle one `Errored`/`Stopped` transition: rate-limit + backoff, attempt
    /// a rebuild, and (on success) re-subscribe `watcher` to the fresh
    /// pipeline's state channel. Returns whether the supervisor loop should
    /// continue or exit. Extracted from `spawn_supervisor` to keep both bodies
    /// under the 120-line cap.
    async fn handle_dead_state(
        &self,
        source_id: &str,
        ndi_name: &str,
        state: &mut SupervisorState,
        watcher: &mut tokio::sync::watch::Receiver<crate::pipeline::PipelineState>,
    ) -> SupervisorStep {
        // Apply rate-limit + backoff.
        let RebuildDecision::ProceedAfter(wait) =
            state.should_rebuild_now(std::time::Instant::now());
        let backoff = state.backoff_for_failure_count();
        let total = wait.max(backoff);
        if !total.is_zero() {
            tracing::warn!(
                source_id = %source_id,
                wait_ms = total.as_millis() as u64,
                consecutive_failures = state.consecutive_failures(),
                "supervisor: backing off before rebuild"
            );
            tokio::time::sleep(total).await;
        }
        state.mark_rebuild_started();
        match self.rebuild_pipeline(source_id, ndi_name).await {
            // `rebuild_pipeline` logs its own outcome (real rebuild vs already-
            // healthy vs source-gone). `resubscribe_after_rebuild` swaps to the
            // live watcher, or Exits when the source is gone (the Vacant path).
            Ok(()) => {
                self.resubscribe_after_rebuild(source_id, state, watcher)
                    .await
            }
            // A failed rebuild means the slot is gone-or-foreign: build/start
            // errored after `check_active_entry` removed the dead entry, or the
            // reservation was Removed/Superseded mid-wait. Do NOT loop — retrying
            // off the old watcher's unseen `Stopped` echo could re-attach this
            // now-orphaned supervisor to a pipeline a concurrent activation just
            // promoted, re-opening the #745(c) double-watch. Exit; the 30 s
            // reconnect ticker owns recovery per the DB — the same delegation the
            // Vacant arm makes. (The per-supervisor cool-off never engaged on this
            // path anyway — the closed old watcher already forced an exit within
            // 1-2 iterations; this just makes it immediate and race-free.)
            Err(e) => {
                self.note_rebuild_failure(source_id, state, &e.to_string());
                SupervisorStep::Exit
            }
        }
    }

    /// After a successful `rebuild_pipeline`, swap `watcher` to the FRESH
    /// pipeline's state channel and peek it: if the new pipeline already died,
    /// record a failure and continue; if it's alive, reset the failure streak.
    /// Returns `Exit` only when the source is no longer active.
    ///
    /// NOTE: do NOT `mark_rebuild_succeeded()` before the peek confirms the new
    /// pipeline is alive — resetting early makes the already-dead branch
    /// oscillate 0 → 1 → 0 → 1 forever, never crossing the cool-off threshold
    /// (deep-review 🟡 #1, 2026-05-24 PR #340).
    async fn resubscribe_after_rebuild(
        &self,
        source_id: &str,
        state: &mut SupervisorState,
        watcher: &mut tokio::sync::watch::Receiver<crate::pipeline::PipelineState>,
    ) -> SupervisorStep {
        use crate::pipeline::PipelineState::*;
        let Some(w) = self.state_watcher_for(source_id).await else {
            // Source no longer active (operator deactivated between rebuild
            // start and now). Exit.
            tracing::debug!(
                source_id = %source_id,
                "supervisor: source no longer active after rebuild, exiting"
            );
            return SupervisorStep::Exit;
        };
        *watcher = w;
        // After re-subscribing, the new watcher's "seen" mark is the current
        // value. If the fresh pipeline ALREADY errored in the window between
        // active.insert and the state_watcher_for clone, changed() would block
        // waiting for a transition that never comes. Peek now: if it's already
        // dead, mark the rebuild as a failure and continue — the 30s DB-ticker
        // backstop removes the entry and spawns a fresh supervisor (worst-case
        // ~30s recovery, the intended backstop behavior).
        let already_dead = matches!(*watcher.borrow_and_update(), Errored(_) | Stopped);
        if already_dead {
            self.note_rebuild_failure(
                source_id,
                state,
                "pipeline collapsed immediately after rebuild",
            );
            return SupervisorStep::Continue;
        }
        // Pipeline confirmed alive on the new watcher → reset the failure
        // streak now (deferred from above per deep-review 🟡 #1).
        state.mark_rebuild_succeeded();
        SupervisorStep::Continue
    }

    /// Record a rebuild failure for backoff bookkeeping and log it, emitting the
    /// one-shot cool-off warning when the failure count first crosses the
    /// threshold (#337). Shared by the `Err` and already-dead paths.
    fn note_rebuild_failure(&self, source_id: &str, state: &mut SupervisorState, reason: &str) {
        let was_cooling_off = state.is_cooling_off();
        state.mark_rebuild_failed();
        tracing::warn!(
            source_id = %source_id,
            error = %reason,
            consecutive_failures = state.consecutive_failures(),
            "supervisor: rebuild failed"
        );
        if !was_cooling_off && state.is_cooling_off() {
            tracing::warn!(
                source_id = %source_id,
                consecutive_failures = state.consecutive_failures(),
                cool_off_minutes = 5,
                "supervisor: NDI source entered cool-off — pausing retries (#337); \
                 manual reactivate via operator UI resumes immediately"
            );
        }
    }

    /// #388 periodic RTCP-liveness sweep for ONE source. Clones the pipeline
    /// Arc out of the active map (cheap refcount bump, lock released
    /// immediately — never held across the reap's blocking get-stats reads),
    /// then reaps sessions whose transport bytes have been flat for longer than
    /// `PERIODIC_STALE_AFTER`. A no-op when the source is not active.
    async fn periodic_reap(&self, source_id: &str) {
        let pipeline = {
            let active = self.active.lock().await;
            match active.get(source_id) {
                Some(src) => std::sync::Arc::clone(&src.pipeline),
                None => return,
            }
        };
        let reaped = pipeline.reap_stale_sessions(PERIODIC_STALE_AFTER).await;
        if reaped > 0 {
            tracing::info!(
                source_id = %source_id,
                reaped,
                "supervisor: periodic sweep reaped RTCP-stale WHEP sessions (#388)"
            );
        }
    }

    /// #1126: end the receiver of ONE source when the finder lists another
    /// source at the address it dialled. The pictures of that other source look
    /// healthy, so nothing else would notice. The rebuild asks `route_for` for
    /// our own source again; without it on the network there is no picture.
    async fn address_check(&self, source_id: &str, ndi_name: &str) {
        let pipeline = {
            let active = self.active.lock().await;
            match active.get(source_id) {
                Some(src) => std::sync::Arc::clone(&src.pipeline),
                None => return,
            }
        };
        let sources = self.source_list.read();
        let Some(address) = pipeline.route().address_to_check(&sources) else {
            return;
        };
        let Some(other) = crate::connect_route::taken_by(ndi_name, address, &sources) else {
            return;
        };
        let reason = format!("{address} belongs to '{other}' now (#1126)");
        if pipeline.request_self_heal_rebuild(&reason) {
            tracing::warn!(
                source_id = %source_id,
                %ndi_name,
                %address,
                taken_by = %other,
                "another NDI source stands at the dialled address — looking for our own again (#1126)"
            );
        }
    }

    /// #854 drift self-heal backstop for ONE source, on the supervisor's 30 s
    /// tick. Reads the shared encoder's trailing-30s lead — a PIPELINE-level
    /// signal, never consumer drop ratios (join drops and reconnect churn
    /// would loop rebuilds, the #263 lesson) — and feeds the source's
    /// `DriftGuard` (memory in the manager). When a rebuild is due it marks the
    /// pipeline Errored; the next loop turn then rebuilds through the normal
    /// `handle_dead_state` → `rebuild_pipeline` path (#741 reservation, #745c
    /// carried supervisor, 2 s rate limit). Only a CONFIRMED request (the
    /// pipeline was still Streaming) is recorded in the guard: a refused one
    /// spends no spacing, no budget and no `driftRebuilds`. The `active` lock
    /// is held only to clone the pipeline Arc.
    async fn drift_check(&self, source_id: &str) {
        let pipeline = {
            let active = self.active.lock().await;
            match active.get(source_id) {
                Some(src) => std::sync::Arc::clone(&src.pipeline),
                None => return,
            }
        };
        if pipeline.state() != crate::pipeline::PipelineState::Streaming {
            return;
        }
        let timing = pipeline.encoder_timing();
        let lead = timing.lead_window_ms(crate::pipeline::health_window::WINDOW);
        let observed = ObservedPipeline {
            generation: timing.generation(),
            age: timing.age(),
        };
        let now = std::time::Instant::now();
        let action = self.with_drift_guard(source_id, |guard| {
            guard.on_tick(now, observed, lead.map(|(min, _)| min))
        });
        if let DriftAction::Rebuild { lead_min_ms } = action {
            let reason = format!(
                "self-heal: shared encoder timestamps lead the clock by {lead_min_ms} ms (#854)"
            );
            if !pipeline.request_self_heal_rebuild(&reason) {
                tracing::debug!(
                    source_id = %source_id,
                    "NDI self-heal: the pipeline left Streaming before the rebuild request — \
                     not rebuilt, not recorded (#854)"
                );
                return;
            }
            self.with_drift_guard(source_id, |guard| guard.record_rebuild(now));
        }
        let (fires_last_hour, total_fires) = self.with_drift_guard(source_id, |guard| {
            (guard.fires_in_last_hour(), guard.total_fires())
        });
        log_drift_action(source_id, lead, action, fires_last_hour, total_fires);
    }

    /// Run `f` on `source_id`'s drift memory (created on first use). The std
    /// mutex is held only for `f`, never across an `.await`.
    fn with_drift_guard<R>(&self, source_id: &str, f: impl FnOnce(&mut DriftGuard) -> R) -> R {
        let mut guards = self.drift_guards.lock().unwrap_or_else(|p| p.into_inner());
        f(guards.entry(source_id.to_string()).or_default())
    }

    /// #854: drift self-heal rebuilds for `source_id` since process start
    /// (`/healthz` `driftRebuilds`); 0 for a source that never drifted.
    pub(in crate::manager) fn drift_rebuilds(&self, source_id: &str) -> u32 {
        self.drift_guards
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(source_id)
            .map_or(0, DriftGuard::total_fires)
    }

    /// Fetch the live `state_watcher` for an active source. Used by the
    /// supervisor to re-subscribe after a successful rebuild (the old
    /// watcher's pipeline is dropped after rebuild).
    pub(in crate::manager) async fn state_watcher_for(
        &self,
        source_id: &str,
    ) -> Option<tokio::sync::watch::Receiver<crate::pipeline::PipelineState>> {
        let active = self.active.lock().await;
        active.get(source_id).map(|s| s.pipeline.state_watcher())
    }

    /// Rebuild the pipeline for a source whose existing entry is dead
    /// (Errored or Stopped). Reuses `check_active_entry` to clear the
    /// dead entry, then builds + starts a fresh pipeline. Does NOT
    /// spawn a new supervisor (the supervisor task that called us is
    /// still alive and will re-subscribe to the new state watcher via
    /// `state_watcher_for`).
    pub(in crate::manager) async fn rebuild_pipeline(
        &self,
        source_id: &str,
        ndi_name: &str,
    ) -> Result<()> {
        // Same reservation shape as `start_pipeline` (#741): reserve under the
        // lock (fast), RELEASE before the 8 s streaming-ready wait, then finalize.
        // Called by the source's OWN supervisor, which re-subscribes to the fresh
        // watcher via `state_watcher_for` — so we never spawn a supervisor here;
        // instead we CARRY FORWARD the removed dead entry's supervisor handle
        // (that same live caller) into the rebuilt slot, so every abort path can
        // still reach it (#745 item c — was `supervisor: None`, the double-watch).
        // #925: the connect route is decided before the lock (bounded I/O on a
        // multi-homed host), exactly like `start_pipeline`.
        let route = self.route_for(ndi_name).await;
        let reserved = {
            let mut active = self.active.lock().await;
            // A TOTAL match (not `if let Idempotent`) — a non-exhaustive `if let`
            // compiles unchanged under the 3-way outcome and would silently drop
            // the carried supervisor, making the #745(c) fix inert (no compiler
            // backstop on this Tier-0 crate).
            let carried = match check_active_entry(&mut active, source_id).await {
                // Entry became healthy on its own during backoff — nothing to
                // rebuild; `resubscribe_after_rebuild` re-picks the live watcher.
                StateCheckOutcome::Idempotent => return Ok(()),
                // Entry gone (a concurrent stop/deactivate, or our own prior
                // Removed finalize left the map vacant and we retried off the old
                // watcher's unseen `Stopped` echo). Do NOT rebuild a possibly-
                // deactivated source (#745 item c — the out-of-map window): return
                // Ok WITHOUT building → `resubscribe_after_rebuild`'s
                // `state_watcher_for` finds no entry → `SupervisorStep::Exit`; the
                // 30s reconnect ticker owns recovery per the DB. Also avoids
                // re-creating a `supervisor: None` entry (bug (c) reborn).
                StateCheckOutcome::Vacant => {
                    tracing::debug!(
                        source_id = %source_id,
                        "supervisor: source gone before rebuild — deferring recovery to the reconnect ticker"
                    );
                    return Ok(());
                }
                // Dead entry removed — carry its supervisor forward so THIS same
                // live supervisor stays reachable from the rebuilt slot (#745 c);
                // every abort path (stop_*/retain/reactivate) can then reach it.
                StateCheckOutcome::RebuildDead(carried) => carried,
            };
            let whep_url = format!("/ndi/whep/{}", source_id);
            let pipeline = NdiPipeline::build_routed(route, whep_url)?;
            pipeline.start().await?;
            let arc = std::sync::Arc::new(pipeline);
            active.insert(
                source_id.to_string(),
                super::ActiveSource {
                    pipeline: std::sync::Arc::clone(&arc),
                    supervisor: carried,
                },
            );
            arc
            // `active` guard dropped here — the wait below runs UNLOCKED.
        };

        let outcome =
            wait_for_streaming(reserved.state_watcher(), std::time::Duration::from_secs(8)).await;

        match finalize_reservation(&self.active, source_id, &reserved, outcome).await {
            // Slot left in place with the CARRIED supervisor handle (#745c — was
            // `supervisor: None`); the calling supervisor re-subscribes to the
            // fresh watcher via `state_watcher_for`.
            Finalize::Promote => {
                tracing::info!(source_id = %source_id, "supervisor: rebuild succeeded");
                // #858: the rebuilt pipeline is a real one — the same single
                // "NDI pipeline streaming" line (the build-time lines are DEBUG).
                self.note_streaming(source_id, ndi_name, &reserved);
                Ok(())
            }
            Finalize::Removed(WaitOutcome::Errored(e)) => Err(anyhow!("pipeline errored: {e}")),
            Finalize::Removed(_) => Err(anyhow!(
                "NDI source '{ndi_name}' did not reach Streaming within 8s on rebuild"
            )),
            Finalize::Superseded => Err(anyhow!(
                "rebuild superseded — source no longer holds this pipeline"
            )),
        }
    }
}
