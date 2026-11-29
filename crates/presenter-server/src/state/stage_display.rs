//! Stage display methods for `AppState`.

use super::stage::{build_stage_snapshot, StageContext};
use super::AppState;
use crate::live::LiveEvent;
use presenter_core::{
    is_api_stage_layout, StageDisplayLayout, StageDisplaySnapshot, DEFAULT_STAGE_LAYOUT_CODE,
};
use thiserror::Error;

/// A `POST /stage/layout` request refused a `code` that is not a valid,
/// operator-selectable layout. The router (`router/stage.rs`) downcasts on
/// this TYPED error to answer 404 — never a blanket `.to_string()`-based
/// mapping, which used to hide a genuine internal failure (e.g. a corrupted
/// `timers` row surfaced while rebuilding the stage context) as a benign
/// "layout not found" (#588). Any OTHER error from `set_stage_layout_code`
/// falls through to the router's default 500 mapping.
///
/// `Display` text is kept byte-identical to the pre-#588 messages —
/// `set_stage_layout_code_rejects_camera_crew` (`state/tests.rs`) asserts on
/// the exact `CameraCrew` wording.
#[derive(Debug, Error)]
pub(crate) enum StageLayoutRefusal {
    #[error("'{0}' is not an operator-selectable layout; it is served only at /ui/camera")]
    CameraCrew(String),
    #[error("unknown stage layout: {0}")]
    UnknownCode(String),
}

/// Who changes the stage layout (#1010).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LayoutChange {
    /// Chosen by hand: operator, API, Companion. Publishes the snapshot.
    Manual,
    /// A slide's layout marker (#515), skipped when a layout was chosen by
    /// hand since `layouts_seen`. The trigger publishes the snapshot itself.
    Marker { layouts_seen: Option<u64> },
}

/// `app_settings` key under which the operator-selected stage layout code is
/// persisted so it survives a server restart/deploy (issue #384). Stored via
/// the same generic k/v mechanism as the Companion feature flags
/// (`feature.companion.*`), which intentionally bypass `settings_audit` — only
/// the typed singleton settings tables (osc/ableset/resolume/video_source) are
/// audited. Reading this key on startup is a pure read; on an unchanged DB it
/// writes nothing, preserving the second-startup-no-audit invariant.
pub(crate) const STAGE_LAYOUT_KEY: &str = "feature.stage.layout";

impl AppState {
    /// Load the persisted stage layout code from the database, falling back to
    /// [`DEFAULT_STAGE_LAYOUT_CODE`] when none is stored or the stored value no
    /// longer matches a built-in layout. Pure read — never writes.
    pub(crate) async fn load_persisted_stage_layout(&self) -> String {
        match self.repository().get_app_setting(STAGE_LAYOUT_KEY).await {
            Ok(Some(code)) => {
                // Guard against a stored code that no longer exists (e.g. a
                // layout removed in a later release) — fall back to default
                // rather than serve an unknown layout.
                let known = is_api_stage_layout(&code)
                    || StageDisplayLayout::built_in()
                        .into_iter()
                        .any(|layout| layout.code == code);
                if known {
                    code
                } else {
                    tracing::warn!(
                        stored = %code,
                        "persisted stage layout no longer recognized — falling back to default"
                    );
                    DEFAULT_STAGE_LAYOUT_CODE.to_string()
                }
            }
            Ok(None) => DEFAULT_STAGE_LAYOUT_CODE.to_string(),
            Err(err) => {
                tracing::warn!(
                    ?err,
                    "failed to load persisted stage layout — falling back to default"
                );
                DEFAULT_STAGE_LAYOUT_CODE.to_string()
            }
        }
    }

    // Stage display methods
    pub async fn stage_display_snapshot(
        &self,
        layout_code: &str,
    ) -> anyhow::Result<Option<StageDisplaySnapshot>> {
        // #799: both API layouts (`api`, `api-ambient`) serve the api snapshot.
        if is_api_stage_layout(layout_code) {
            return Ok(Some(self.api_stage_snapshot_for(layout_code).await));
        }
        let layout = StageDisplayLayout::built_in()
            .into_iter()
            .find(|layout| layout.code == layout_code);
        // An UNKNOWN explicitly-requested layout stays a genuine 404 — do NOT
        // mask real "not found" errors. Only the empty-DB / no-presentation
        // case below is downgraded to a 200 empty snapshot (issue #383).
        let Some(layout) = layout else {
            return Ok(None);
        };
        // When the DB has no presentations / no default stage (or the active
        // presentation was deleted), `build_stage_context` returns `None`. The
        // layout itself is valid, so serve a 200 with an EMPTY snapshot (cleared
        // resolution + live timers) instead of a 404 the browser logs as a
        // console error (issue #383). Both branches are then enriched uniformly
        // so AbleSet-sourced song names + group colors still surface even when
        // the DB has no presentations (AbleSet is independent of the DB).
        let context = match self.build_stage_context().await? {
            Some(context) => context,
            None => self.empty_stage_context().await?,
        };
        let context = self.enrich_stage_context(&context).await;
        Ok(Some(build_stage_snapshot(layout, &context)))
    }

    pub async fn selected_stage_display_snapshot(
        &self,
    ) -> anyhow::Result<Option<StageDisplaySnapshot>> {
        let code = {
            let guard = self.stage_layout.read().await;
            guard.clone()
        };
        self.stage_display_snapshot(&code).await
    }

    pub async fn stage_layout_code(&self) -> String {
        self.stage_layout.read().await.clone()
    }

    /// Validate a layout code against the operator-selectable set (#515:
    /// shared by `POST /stage/layout` AND per-slide marker assignment, so the
    /// two paths can never drift apart).
    pub(super) fn validate_operator_selectable(code: &str) -> anyhow::Result<StageDisplayLayout> {
        if code == "camera-crew" {
            return Err(StageLayoutRefusal::CameraCrew(code.to_string()).into());
        }
        StageDisplayLayout::find_operator_selectable(code)
            .ok_or_else(|| StageLayoutRefusal::UnknownCode(code.to_string()).into())
    }

    /// Every way to choose a layout by hand comes through here (operator and
    /// API over HTTP, Companion). Also choosing the current one is a choice:
    /// an older first-slide note must not undo it (#1010).
    pub async fn set_stage_layout_code(&self, code: &str) -> anyhow::Result<StageDisplayLayout> {
        self.switch_stage_layout(code, LayoutChange::Manual).await
    }

    /// Switch the stage layout. A marker skips the
    /// full-context snapshot broadcast because the trigger broadcasts
    /// a fresh resolution right after it (#515) — otherwise every marker-driven switch
    /// would fan the full snapshot to every /live/ws client twice. The
    /// `LiveEvent::StageLayout` publish and the api-layout snapshot publish
    /// always happen (the resolution broadcast skips the api layout).
    pub(super) async fn switch_stage_layout(
        &self,
        code: &str,
        change: LayoutChange,
    ) -> anyhow::Result<StageDisplayLayout> {
        let layout = Self::validate_operator_selectable(code)?;
        let publish_snapshots = change == LayoutChange::Manual;

        // Fast path: skip the DB read below entirely when the layout is
        // already selected (the common "click the same layout again" case).
        // The authoritative no-op check is under the write lock; a manual
        // choice still has to be counted there (#1010).
        let already_selected = self.stage_layout_code().await == layout.code;
        if already_selected && !publish_snapshots {
            return Ok(layout);
        }

        // #631: build the stage snapshot context — the ONE fallible step in
        // this whole switch — BEFORE any side effect. If it fails, the
        // caller gets a genuine error and NOTHING has changed: no RwLock
        // write, no persist, no broadcast. Previously this build happened
        // AFTER the switch had already been applied, persisted, and
        // broadcast (LiveEvent::StageLayout), so a failure here (e.g. a
        // corrupted timers row) misreported an already-successful layout
        // switch as a 500 to the caller.
        //
        // #652 F1: this build is now a VALIDATION PROBE ONLY — its result is
        // discarded (`.is_some()`), never threaded through to the publish
        // below. Reusing the pre-built context for the publish widened the
        // stale-broadcast window: a stage trigger landing between this probe
        // and the persist/broadcast below could publish its own fresh
        // snapshot, only for THIS switch to then overwrite it with the
        // stale, pre-built one. `persist_and_broadcast_switch` re-derives a
        // FRESH context via `broadcast_stage_snapshots()` instead.
        //
        // When the layout is already selected there is normally nothing to
        // broadcast; if a marker switches it away before the write lock, the
        // switch back broadcasts without a probe.
        let needs_snapshot_broadcast = already_selected
            || self
                .context_for_pending_switch(&layout, publish_snapshots)
                .await?
                .is_some();

        let previous = {
            let mut guard = self.stage_layout.write().await;
            // Counted and compared under the write lock, so a choice and a
            // marker can never pass each other.
            match change {
                LayoutChange::Manual => self.song_start.layout_chosen(),
                LayoutChange::Marker {
                    layouts_seen: Some(seen),
                } if self.song_start.layout_newer_than(seen) => return Ok(layout),
                LayoutChange::Marker { .. } => {}
            }
            if *guard == layout.code {
                return Ok(layout);
            }
            let previous = std::mem::replace(&mut *guard, layout.code.clone());
            // #793: publish `StageLayout` UNDER the write lock (publish is sync)
            // so two quick switches can never broadcast their layouts in reverse
            // order, and every snapshot published under the read lock
            // (`publish_stage_context`) is ordered relative to it.
            self.live_hub.publish(LiveEvent::StageLayout {
                code: layout.code.clone(),
            });
            previous
        };
        // #793: layout switches were invisible in the log, so a display seen
        // on the wrong layout could not be matched against the switch time.
        tracing::info!(
            target: "presenter::stage::layout",
            from = %previous,
            to = %layout.code,
            marker = !publish_snapshots,
            "stage layout switched"
        );
        self.persist_and_broadcast_switch(&layout, needs_snapshot_broadcast)
            .await;
        Ok(layout)
    }

    /// The one fallible step of a layout switch (`#631`) — a DB read that
    /// depends only on the CURRENT stage state, never on the layout being
    /// switched TO, so it is safe to compute before any side effect. `None`
    /// when no snapshot broadcast is needed at all (the api layout drives
    /// its own snapshot separately; `publish_snapshots = false` callers
    /// broadcast their own resolution right after, #515).
    ///
    /// #652 F1: the caller only inspects `.is_some()` — the built
    /// `StageContext` itself is a validation PROBE and is never published
    /// (see `switch_stage_layout`).
    async fn context_for_pending_switch(
        &self,
        layout: &StageDisplayLayout,
        publish_snapshots: bool,
    ) -> anyhow::Result<Option<StageContext>> {
        if is_api_stage_layout(&layout.code) || !publish_snapshots {
            return Ok(None);
        }
        self.build_stage_context().await
    }

    /// Persist + broadcast the snapshot of a switch that has ALREADY been
    /// applied to the in-memory RwLock (its `StageLayout` event was published
    /// under the write lock, #793). Both steps are best-effort: the switch itself
    /// already committed, so neither a persist failure nor a broadcast
    /// failure may turn an already-successful switch into a caller-visible
    /// error (#384 for persist, #631 for the snapshot broadcast).
    ///
    /// `needs_snapshot_broadcast` is the OUTCOME of the pre-switch
    /// validation probe (`context_for_pending_switch`), never its actual
    /// `StageContext` value (#652 F1) — when a broadcast is needed, this
    /// re-derives a FRESH context via `broadcast_stage_snapshots()` rather
    /// than publishing the (potentially now-stale) probed one, so a stage
    /// trigger that landed in the probe-to-persist window is never
    /// overwritten by this switch's stale snapshot.
    async fn persist_and_broadcast_switch(
        &self,
        layout: &StageDisplayLayout,
        needs_snapshot_broadcast: bool,
    ) {
        // Persist so the layout survives a restart/deploy (#384). The
        // in-memory RwLock is the live source of truth for broadcasts; the
        // DB write only seeds the RwLock on the next startup.
        if let Err(err) = self
            .repository()
            .set_app_setting(STAGE_LAYOUT_KEY, &layout.code)
            .await
        {
            tracing::warn!(
                ?err,
                code = %layout.code,
                "failed to persist stage layout — it will reset to default on next restart"
            );
        }
        if is_api_stage_layout(&layout.code) {
            // Issue #281: when switching TO an API layout (`api` /
            // `api-ambient`, #799), publish the stored api snapshot so the
            // display reflects the most recent PUT instead of waiting for the
            // next one. `broadcast_stage_snapshots` short-circuits on API
            // layouts (broadcasting.rs::publish_stage_context), so this
            // publish replaces it and is NOT skippable. #793: it is built
            // first, then checked + stamped + published under the layout read
            // lock (`republish_api_snapshot`), so a later switch away can never
            // be followed by this now-stale snapshot.
            self.republish_api_snapshot().await;
        } else if needs_snapshot_broadcast {
            // #652 F1: re-derive a FRESH context here rather than reusing
            // the probe's (potentially stale) result.
            if let Err(err) = self.broadcast_stage_snapshots().await {
                tracing::warn!(
                    ?err,
                    code = %layout.code,
                    "failed to publish stage snapshot after layout switch — \
                     the switch itself already committed"
                );
            }
        }
    }

    pub async fn stage_displays(&self) -> anyhow::Result<Vec<StageDisplayLayout>> {
        // camera-crew is published always but is not user-selectable from the
        // operator UI — it's accessed via /ui/camera only. Hidden from the
        // layout picker via the shared operator-selectable set.
        Ok(StageDisplayLayout::operator_selectable())
    }
}

#[cfg(test)]
mod empty_db_snapshot_tests {
    use super::*;
    use crate::state::AppState;

    /// Issue #383: on an EMPTY database (no presentations / no default stage),
    /// requesting a VALID built-in layout must return `Some(empty snapshot)` —
    /// served as a 200 by the handler — NOT `None` (which the handler turns into
    /// a 404 the browser logs as a console error).
    #[tokio::test]
    async fn valid_layout_on_empty_db_returns_empty_snapshot_not_none() {
        let state = AppState::in_memory().await.unwrap();
        // No seed_sample_library — the DB is empty.

        let result = state
            .stage_display_snapshot(DEFAULT_STAGE_LAYOUT_CODE)
            .await
            .unwrap();

        let snapshot = result.expect("empty DB must yield Some(empty snapshot), not None (#383)");
        assert_eq!(snapshot.layout.code, DEFAULT_STAGE_LAYOUT_CODE);
        // The slide area is blank on an empty DB, but the snapshot is valid.
        assert!(snapshot.current.is_none());
        assert!(snapshot.next.is_none());
        assert!(snapshot.presentation_id.is_none());
    }

    /// Issue #383 design constraint: an UNKNOWN explicitly-requested layout must
    /// STILL return `None` (→ genuine 404). The empty-snapshot downgrade applies
    /// only to the empty-DB case, never to masking a real "layout not found".
    #[tokio::test]
    async fn unknown_layout_still_returns_none_for_404() {
        let state = AppState::in_memory().await.unwrap();

        let result = state
            .stage_display_snapshot("definitely-not-a-real-layout")
            .await
            .unwrap();

        assert!(
            result.is_none(),
            "unknown layout must stay None (404), not be masked as an empty snapshot (#383)"
        );
    }

    /// The default-selected snapshot path (no explicit layout) must also serve a
    /// 200 empty snapshot on an empty DB, since the persisted/default layout code
    /// is always a valid built-in.
    #[tokio::test]
    async fn selected_snapshot_on_empty_db_returns_empty_snapshot() {
        let state = AppState::in_memory().await.unwrap();

        let result = state.selected_stage_display_snapshot().await.unwrap();

        let snapshot =
            result.expect("default selected snapshot on empty DB must be Some, not None (#383)");
        assert!(snapshot.current.is_none());
        assert!(snapshot.presentation_id.is_none());
    }
}
