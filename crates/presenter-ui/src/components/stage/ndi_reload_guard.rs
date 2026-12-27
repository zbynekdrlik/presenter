//! #410 server-liveness gate for the #401 last-resort stage-page reload.
//!
//! The #401 watchdog (`ndi_watchdog.rs`) reloads the whole stage page as a
//! last resort when no frame has decoded across reconnect attempts for the
//! no-frames horizon. That assumed reloading could recover ANY stuck stream.
//! But when the active NDI source is legitimately offline (Resolume silent),
//! the server has NO streaming pipeline (`/healthz` `ndi_pipelines` empty) and
//! no consumer can ever decode a frame — so the page reloaded every ~60s
//! forever (benign but wasteful).
//!
//! This module decides, given the server's pipeline state, whether the reload
//! can even help. The decision is split into small pure functions
//! (`should_reload_given_pipeline_state`, `server_plays`)
//! so the gate is unit-testable on host without a browser or a running server;
//! `server_plays_now` is the browser-only wiring. Split
//! into its own file to keep `ndi_watchdog.rs` under the size cap.

use presenter_api::pages::{Health, Pipeline, PipelineState, ReadHealth};

use crate::api::call::call;

/// LAST-RESORT reload gate (#410): given whether the SERVER currently has an
/// actively-streaming NDI pipeline, should the stuck stage page reload?
///
/// - `true` (server is streaming, but this consumer decoded nothing) → reload:
///   the page/consumer is stuck and a fresh WHEP negotiation + DOM can recover
///   it (the #401 case).
/// - `false` (no streaming pipeline) → DON'T reload: the source itself is down
///   (Resolume silent / `ndi_pipelines` empty), so reloading cannot produce
///   frames — it would just loop every ~60s. Keep waiting instead.
///
/// Pure + side-effect-free so the gate is unit-testable on host without a
/// browser or a running server. The fetch-failure case is handled by the
/// caller (it defaults to reloading), NOT here.
pub(crate) fn should_reload_given_pipeline_state(server_has_streaming_pipeline: bool) -> bool {
    server_has_streaming_pipeline
}

/// Does the server play a camera, or start one? If it could not look
/// (`ndi_pipelines_busy`), the empty list says nothing about the source and must
/// not veto the reload: the same "unknown, so reload" as without an answer.
pub(crate) fn server_plays(health: &Health) -> bool {
    let alive = |pipeline: &Pipeline| {
        matches!(
            pipeline.state,
            PipelineState::Streaming | PipelineState::Starting
        )
    };
    health.ndi_pipelines_busy || health.ndi_pipelines.iter().any(alive)
}

/// [`server_plays`], asked now. `true` when there is no readable answer, so an
/// outage of `/healthz` never SUPPRESSES a genuinely needed last-resort reload
/// (#410: an additive guard, it must not break the #401 recovery).
pub(crate) async fn server_plays_now() -> bool {
    let health = call(ReadHealth, (), ()).await;
    health.map_or(true, |health| server_plays(&health))
}

/// LAST-RESORT escalation decision (#401): should the stage page perform a full
/// `window.location.reload()` because video has been dead for too long despite
/// the reconnect loop continuously retrying? `ms_since_last_decoded_frame` is
/// measured across the WHOLE page session, so the only way it grows past
/// `reload_threshold_ms` is a genuinely stuck stream reconnect alone has NOT
/// recovered. Pure + side-effect-free so it is unit-testable without a browser.
pub(crate) fn should_escalate_reload(
    ms_since_last_decoded_frame: f64,
    reload_threshold_ms: f64,
) -> bool {
    // Strictly greater-than so a tick landing exactly AT the threshold waits one
    // more tick (no off-by-one reload on the boundary).
    ms_since_last_decoded_frame > reload_threshold_ms
}

/// How long a stage page waits without a frame before its last-resort reload,
/// after `fruitless_reloads` reloads in a row that brought none (#850 §14).
pub(crate) fn backed_off_reload_ms(base_ms: f64, fruitless_reloads: u32) -> f64 {
    const LONGEST_WAIT_MS: f64 = 15.0 * 60_000.0;
    let doubled = base_ms * 2f64.powi(fruitless_reloads.min(16) as i32);
    doubled.min(LONGEST_WAIT_MS.max(base_ms))
}

/// POST-AWAIT last-resort reload decision (#417): after the detached `/healthz`
/// check resolves, should the task perform the `window.location().reload()`?
/// All four gates must hold:
/// - `page_active` — the PAGE session is still alive. The check is spawned by
///   `maybe_reload` and holds only an `Rc<ReloadEscalation>`; the page can be
///   torn down (`on_cleanup` → `ReloadEscalation::cancel()`) while the check is
///   in flight. A detached task must NOT reload a page that is already
///   unmounting — this is the exact post-teardown window #417 closes.
/// - `!already_reloaded` — the one-shot guard: no other tick/session has
///   already fired the reload.
/// - `horizon_crossed` — the no-frames horizon is STILL crossed. A frame may
///   have decoded while the check was in flight; a recovered stream must never
///   be reloaded out from under itself.
/// - `server_has_streaming_pipeline` — the #410 gate: reloading a
///   genuinely-down source can't conjure frames, so don't.
///
/// Pure + side-effect-free so the #417 post-teardown guard is unit-testable on
/// host without a browser (the real reload, and `ReloadEscalation` itself, need
/// `web_sys::window()`). The owning method on `ReloadEscalation` gathers the
/// cell values + the `now_ms()`-based horizon and delegates here.
pub(crate) fn should_perform_post_await_reload(
    page_active: bool,
    already_reloaded: bool,
    horizon_crossed: bool,
    server_has_streaming_pipeline: bool,
) -> bool {
    page_active
        && !already_reloaded
        && horizon_crossed
        && should_reload_given_pipeline_state(server_has_streaming_pipeline)
}

/// TEST-ONLY (#422): whether the page URL carries `?ndiReloadSkipHealthz=1`,
/// which makes the last-resort reload bypass the #410 `/healthz` streaming gate.
/// The E2E uses it to exercise the real `window.location.reload()` path
/// deterministically — a pipeline-kill cannot create the gate's
/// "server-streaming-but-this-consumer-stuck" precondition. Production stage
/// pages never set it, so prod always takes the full gated path. Read ONCE.
pub(crate) fn reload_skip_healthz_from_url() -> bool {
    leptos::web_sys::window()
        .and_then(|w| w.location().search().ok())
        .and_then(|search| {
            leptos::web_sys::UrlSearchParams::new_with_str(&search)
                .ok()
                .and_then(|p| p.get("ndiReloadSkipHealthz"))
        })
        .as_deref()
        == Some("1")
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_fruitless_reload_doubles_the_wait_up_to_a_quarter_of_an_hour() {
        // A tunnel page that can never decode reloaded every 61 s for 1.5 h on
        // 2026-10-12, a new NDI video session each time.
        let waits: Vec<f64> = (0..7)
            .map(|n| super::backed_off_reload_ms(60_000.0, n))
            .collect();
        assert_eq!(
            waits,
            [60_000.0, 120_000.0, 240_000.0, 480_000.0, 900_000.0, 900_000.0, 900_000.0]
        );
        assert_eq!(super::backed_off_reload_ms(60_000.0, u32::MAX), 900_000.0);
    }

    #[test]
    fn a_short_test_horizon_backs_off_the_same_way() {
        assert_eq!(super::backed_off_reload_ms(3_000.0, 0), 3_000.0);
        assert_eq!(super::backed_off_reload_ms(3_000.0, 1), 6_000.0);
    }

    use super::{
        server_plays, should_perform_post_await_reload, should_reload_given_pipeline_state, Health,
        Pipeline, PipelineState,
    };

    // ─────────────────────────────────────────────────────────────────────
    // #410 server-liveness reload gate.
    //
    // The #401 last-resort reload assumed reloading could recover any stuck
    // stream. But when the SOURCE itself is legitimately offline (Resolume
    // silent → the server has NO streaming pipeline, /healthz ndi_pipelines is
    // empty), no consumer can ever decode a frame, so the page reloaded every
    // ~60s forever — benign but wasteful. The gate distinguishes
    // "source legitimately down" (don't reload, keep waiting) from
    // "my page/consumer is stuck while the server IS streaming" (reload, the
    // #401 recovery). A failed /healthz fetch must NOT suppress a needed
    // reload, so the caller defaults to reloading on fetch error.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn reload_when_server_has_a_streaming_pipeline_but_consumer_is_stuck() {
        // Server is streaming, but THIS page decoded nothing for the whole
        // window → the consumer/page is stuck → reload (the #401 recovery).
        assert!(should_reload_given_pipeline_state(true));
    }

    #[test]
    fn suppress_reload_when_server_has_no_streaming_pipeline() {
        // No streaming pipeline → the source itself is down → reloading cannot
        // help → DON'T reload, keep waiting.
        assert!(!should_reload_given_pipeline_state(false));
    }

    fn health(states: &[PipelineState], busy: bool) -> Health {
        let pipeline = |state: &PipelineState| Pipeline {
            source_id: "abc".to_string(),
            state: *state,
        };
        Health {
            version: "0.4.138".to_string(),
            channel: "dev".to_string(),
            ndi_pipelines: states.iter().map(pipeline).collect(),
            ndi_pipelines_busy: busy,
        }
    }

    #[test]
    fn a_camera_that_plays_or_is_about_to_means_the_page_is_stuck() {
        assert!(server_plays(&health(&[PipelineState::Streaming], false)));
        assert!(server_plays(&health(&[PipelineState::Starting], false)));
    }

    #[test]
    fn no_camera_or_only_a_broken_one_means_the_source_is_down() {
        // The exact #410 symptom: source offline → empty ndi_pipelines.
        assert!(!server_plays(&health(&[], false)));
        let broken = [PipelineState::Errored, PipelineState::Stopped];
        assert!(!server_plays(&health(&broken, false)));
    }

    #[test]
    fn a_server_that_could_not_look_does_not_suppress_the_reload() {
        // A source switch tearing the old pipeline down: an EMPTY list then
        // says nothing about the source, so it must not veto the reload.
        assert!(server_plays(&health(&[], true)));
    }

    // ─────────────────────────────────────────────────────────────────────
    // #417 post-teardown async reload window.
    //
    // `maybe_reload` spawns a detached `/healthz` check holding only an
    // `Rc<ReloadEscalation>`. After the `.await`, the original code re-checked
    // ONLY `reloaded` + the frame horizon + the pipeline state — never whether
    // the PAGE was torn down. So a check spawned just before `on_cleanup` could
    // `window.location().reload()` after the stage was already unmounting.
    //
    // `should_perform_post_await_reload` is the pure post-await decision (the
    // owning `ReloadEscalation::should_reload_after_check` gathers the cells +
    // the now_ms()-based horizon and delegates here). The #417 fix adds the
    // `page_active` gate — fed from a page-session `active` flag flipped to
    // false ONLY by PAGE teardown (`cancel()` from on_cleanup), NEVER by
    // `Watchdog::stop()`/Drop (which fire on every reconnect and would
    // permanently suppress the #401 reload).
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn post_await_reloads_when_active_horizon_crossed_and_streaming() {
        // The #401 recovery path is intact: live page, horizon crossed, server
        // IS streaming → reload.
        assert!(should_perform_post_await_reload(true, false, true, true));
    }

    #[test]
    fn post_await_suppressed_after_page_teardown() {
        // #417 REGRESSION: the page was torn down (on_cleanup → cancel() →
        // page_active=false) while the /healthz check was in flight. Even though
        // the frame horizon is crossed AND the server reports a streaming
        // pipeline, the detached task must NOT reload a page that is already
        // unmounting. FAILS against the RED function that drops the
        // `page_active` gate; PASSES once the gate is restored.
        assert!(!should_perform_post_await_reload(false, false, true, true));
    }

    #[test]
    fn post_await_suppressed_when_source_down() {
        // #410 still holds: no streaming pipeline → reloading can't help → no
        // reload, even on a live page with the horizon crossed.
        assert!(!should_perform_post_await_reload(true, false, true, false));
    }

    #[test]
    fn post_await_suppressed_once_already_reloaded() {
        // One-shot guard: a second resolving check must not double-fire.
        assert!(!should_perform_post_await_reload(true, true, true, true));
    }

    #[test]
    fn post_await_suppressed_when_horizon_recovered_mid_check() {
        // A frame decoded while the check was in flight (horizon no longer
        // crossed) → never reload a recovered stream.
        assert!(!should_perform_post_await_reload(true, false, false, true));
    }
}
