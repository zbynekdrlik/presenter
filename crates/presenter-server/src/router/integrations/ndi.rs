use axum::{extract::State, Json};
use presenter_api::pages::{Pipeline, PipelineState};
use presenter_api::picture::{Clock, Picture, ReadClock, ReportConnection, ReportPicture};
use serde::Serialize;
use tracing::instrument;

use super::super::contract::Call;
use super::super::AppError;
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NdiSourceDto {
    name: String,
}

#[instrument(skip_all)]
pub(crate) async fn discover_ndi_sources(
    State(state): State<AppState>,
) -> Result<Json<Vec<NdiSourceDto>>, AppError> {
    let manager = state
        .ndi_manager()
        .ok_or_else(|| AppError::service_unavailable("NDI SDK not available"))?;
    let sources = manager.discover_sources(0)?;
    Ok(Json(
        sources
            .into_iter()
            .map(|s| NdiSourceDto { name: s.name })
            .collect(),
    ))
}

#[instrument(skip_all)]
pub(crate) async fn ndi_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "available": state.ndi_manager().is_some() }))
}

/// `GET /ndi/time` (#510, T3 of the NDI true-latency rework) — returns the
/// server's GStreamer **pipeline-clock** time, the EXACT clock domain the
/// RTCP Sender Reports encode (`rtpbin ntp-time-source=clock-time`, set in
/// `consumers.rs`). The browser's clock-offset estimator
/// (`presenter-ui`'s `ndi_clock_offset` module) does a periodic NTP-style
/// round trip against this route to compute
/// `offset_browser→serverPipelineClock`: since both this endpoint and the SR
/// live in the SAME clock domain, a later metric (#512, T4) can convert
/// `estimatedPlayoutTimestamp` into that domain without needing an absolute
/// wall-clock sync (dantesync) on the critical path. See
/// `docs/design/2026-06-30-ndi-true-latency-design.md` §3.
///
/// Deliberately does NOT require an active NDI source/pipeline —
/// `gst::SystemClock::obtain()` is a process-wide singleton valid as soon as
/// `gstreamer::init()` has run once (idempotent, lazily triggered here on the
/// first call if no NDI pipeline has started yet).
#[instrument(skip_all)]
pub(crate) async fn ndi_time(_: Call<ReadClock>) -> Result<Clock, AppError> {
    let server_time_ms = presenter_ndi::pipeline_clock_now_ms()
        .map_err(|e| AppError::service_unavailable(format!("pipeline clock unavailable: {e}")))?;
    Ok(Clock { server_time_ms })
}

/// `GET /ndi/ice-servers` (#502) — returns the browser-ready WebRTC ICE
/// servers (Cloudflare Realtime TURN). The browser sets these on its
/// `RTCPeerConnection` so a relay candidate exists when the direct LAN path is
/// unreachable (Tailscale subnet route / remote client). Returns `[]` when TURN
/// is unconfigured — the browser then uses LAN host candidates only, exactly as
/// before. Credentials are minted short-lived server-side; the long-lived TURN
/// key never reaches the browser.
#[instrument(skip_all)]
pub(crate) async fn ndi_ice_servers(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(state.turn().ice_servers().await)
}

/// `GET /ndi/snapshot/:source_id` — diagnostic route exposing the live
/// pipeline state for a single NDI source.
///
/// Returns JSON (camelCase) with `encoderCount`, `consumerCount`, and a
/// per-session `sessions` array. Used by the Playwright fanout E2E test
/// to assert `encoderCount=1` (one shared encoder — the single 720p H264
/// stream every consumer shares, never one per consumer) + `consumerCount=2`
/// when two browser tabs are connected to the same NDI source, and as an
/// operator/incident-debugging tool for checking pipeline health without
/// tailing logs.
///
/// 404 — source is not currently active (no pipeline exists for this id).
/// 503 — NDI SDK not available on this host, or the manager is busy (its
/// lock is held by a pipeline start/teardown) — retry; says nothing about
/// whether the source is active.
#[instrument(skip_all, fields(source_id = %source_id))]
pub(crate) async fn ndi_snapshot(
    axum::extract::Path(source_id): axum::extract::Path<String>,
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, AppError> {
    let manager = state
        .ndi_manager()
        .ok_or_else(|| AppError::service_unavailable("NDI SDK not available"))?;
    let snap = manager
        .pipeline_snapshot(&source_id)
        .await
        .map_err(snapshot_error)?
        .ok_or_else(|| AppError::not_found("NDI source not active"))?;
    let body = serde_json::to_value(snap)
        .map_err(|err| AppError::internal(format!("NDI snapshot not serializable: {err}")))?;
    Ok(Json(body))
}

/// #1021: ONE WARN line per half-rate WHEP session a display restarted, so the
/// journal shows every such reconnect (`grep 'half-rate WHEP'`).
fn log_half_rate_reconnect(beacon: &Picture, reason: &str) {
    tracing::warn!(
        display_id = beacon.display_id.as_deref(),
        source_id = %beacon.source_id,
        profile = beacon.profile.as_deref(),
        screen = beacon.screen.as_deref(),
        frames_decoded = ?beacon.frames_decoded,
        frames_dropped = ?beacon.frames_dropped,
        frames_received = ?beacon.frames_received,
        reconnect_reason = reason,
        "NDI stage display restarts a half-rate WHEP session (#1021)"
    );
}

/// Classification of a display's `estimatedPlayoutTimestamp` for the #509 (T0)
/// device-capability probe: which real TVs expose a trustworthy value — the
/// field T4's true server→display metric would be defined on. `report_timestamp`
/// is the SAME inbound-rtp getStats snapshot's own Unix-epoch `.timestamp` (ms),
/// the epoch reference the playout value is compared against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayoutClass {
    /// Field absent (the WebView doesn't expose `estimatedPlayoutTimestamp`) →
    /// the metric would be permanently `n/a` on this device (repeats #479).
    Absent,
    /// Present but non-finite (NaN / ±Inf) → unusable.
    NonFinite,
    /// Present but a literal `0` — pre-first-RTCP-SR. `Reflect::get(...).as_f64()`
    /// returns `Some(0.0)` for a literal 0, so a naive check would read it as a
    /// real timestamp and surface a bogus huge latency; classified separately.
    Zero,
    /// Finite, non-zero, and in the SAME Unix-epoch domain as the report's
    /// `.timestamp` → trustworthy (T4's metric can be built on it here).
    ValidUnixEpoch,
    /// Finite, non-zero, but a different domain than the report's `.timestamp`
    /// (or no report to compare against) → present but domain-suspect.
    ValidOtherDomain,
}

impl PlayoutClass {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            PlayoutClass::Absent => "absent",
            PlayoutClass::NonFinite => "nonfinite",
            PlayoutClass::Zero => "zero",
            PlayoutClass::ValidUnixEpoch => "valid-unix-epoch",
            PlayoutClass::ValidOtherDomain => "valid-other-domain",
        }
    }
}

/// Max |playout − report| (ms) for the two to count as the same epoch domain.
/// `estimatedPlayoutTimestamp` leads the report time only by the buffer depth
/// (tens of ms); an epoch mismatch (NTP-1900 vs Unix-1970, or the TV's own
/// unsynced clock) is off by years, so a generous 5-minute window cleanly
/// separates "same domain" from "wrong domain".
const PLAYOUT_EPOCH_MATCH_WINDOW_MS: f64 = 300_000.0;

/// Classify a display's `estimatedPlayoutTimestamp` for the T0 probe. Pure so it
/// is unit-tested directly (RED→GREEN) and reused by T4's trust predicate.
pub(crate) fn classify_playout(
    estimated_playout_ms: Option<f64>,
    report_timestamp_ms: Option<f64>,
) -> PlayoutClass {
    let Some(v) = estimated_playout_ms else {
        return PlayoutClass::Absent;
    };
    if !v.is_finite() {
        return PlayoutClass::NonFinite;
    }
    if v == 0.0 {
        return PlayoutClass::Zero;
    }
    match report_timestamp_ms {
        Some(r) if r.is_finite() && (v - r).abs() <= PLAYOUT_EPOCH_MATCH_WINDOW_MS => {
            PlayoutClass::ValidUnixEpoch
        }
        _ => PlayoutClass::ValidOtherDomain,
    }
}

/// Stage displays POST a compact getStats summary every 15s. Log-only (MVP):
/// journald keeps the history, so "the stage was laggy at 19:40" is
/// answerable from data (fps, jitter buffer, freezes per display).
#[instrument(skip_all)]
pub(crate) async fn ndi_client_stats(call: Call<ReportPicture>) -> Result<(), AppError> {
    log_picture(&call.ask);
    Ok(())
}

fn log_picture(beacon: &Picture) {
    if let Some(reason) = beacon.reconnect_reason.as_deref() {
        return log_half_rate_reconnect(beacon, reason);
    }
    let playout_class =
        classify_playout(beacon.estimated_playout_timestamp, beacon.report_timestamp).as_str();
    tracing::info!(
        display_id = beacon.display_id.as_deref(),
        source_id = %beacon.source_id,
        codec = beacon.codec.as_deref(),
        profile = beacon.profile.as_deref(),
        screen = beacon.screen.as_deref(),
        frames_decoded = beacon.frames_decoded,
        fps = beacon.fps,
        jitter_buffer_ms = beacon.jitter_buffer_ms,
        freeze_count = beacon.freeze_count,
        frames_dropped = beacon.frames_dropped,
        max_present_gap_ms = beacon.max_present_gap_ms,
        present_gaps_over100 = beacon.present_gaps_over100,
        presented_fps = beacon.presented_fps,
        frames_received = beacon.frames_received,
        estimated_playout_timestamp = beacon.estimated_playout_timestamp,
        report_timestamp = beacon.report_timestamp,
        playout_class,
        video_latency_ms = beacon.video_latency_ms,
        clock_offset_ms = beacon.clock_offset_ms,
        clock_rtt_ms = beacon.clock_rtt_ms,
        decoder_implementation = beacon.decoder_implementation.as_deref(),
        power_efficient_decoder = beacon.power_efficient_decoder,
        user_agent = beacon.user_agent.as_deref(),
        "NDI stage-display client stats beacon"
    );
}

/// `POST /ndi/sessions/:session_id/client-stats` — store the latest client
/// frame-stats sample on the matching WHEP session (#768 D6).
///
/// 204 — stored. 404 — no active pipeline has this session (unknown/expired);
/// the stage reporter stops for good on it. 503 — NDI SDK not available on
/// this host, or the manager was busy (the reporter retries next tick).
#[instrument(skip_all, fields(session_id = %call.at))]
pub(crate) async fn ndi_session_client_stats(
    State(state): State<AppState>,
    call: Call<ReportConnection>,
) -> Result<(), AppError> {
    let report = call.ask;
    let manager = state
        .ndi_manager()
        .ok_or_else(|| AppError::service_unavailable("NDI SDK not available"))?;
    let sample = presenter_ndi::pipeline::client_stats::ClientStatsSample {
        presented_fps: report.presented_fps,
        max_present_gap_ms: report.max_present_gap_ms,
        jitter_buffer_ms: report.jitter_buffer_ms,
        frames_decoded: report.frames_decoded,
        frames_live: report.frames_live,
        received_at: std::time::Instant::now(),
    };
    let kept = manager.record_client_stats(&call.at, sample).await;
    kept.map_err(client_stats_error)
}

/// Render one NDI pipeline snapshot as a JSON object for the `/healthz`
/// response. Stable schema:
/// - `source_id`: UUID string identifying the video source
/// - `state`: one of `starting | streaming | stopped | errored`
/// - `last_error`: present ONLY when `state == "errored"`; never null
///
/// Extracted as a free function so the schema can be unit-tested without
/// constructing a full NdiManager (which requires libndi-loadable runtime).
fn render_ndi_pipeline_entry(
    source_id: &str,
    pipeline_state: &presenter_ndi::pipeline::PipelineState,
) -> serde_json::Value {
    use presenter_ndi::pipeline::PipelineState as Now;
    let (state, last_error) = match pipeline_state {
        Now::Starting => (PipelineState::Starting, None),
        Now::Streaming => (PipelineState::Streaming, None),
        Now::Stopped => (PipelineState::Stopped, None),
        Now::Errored(detail) => (PipelineState::Errored, Some(detail.as_str())),
    };
    let mut entry = serde_json::json!(Pipeline {
        source_id: source_id.to_string(),
        state,
    });
    if let Some(err) = last_error {
        entry["last_error"] = serde_json::Value::String(err.to_string());
    }
    entry
}

/// One `/healthz.ndi_pipelines[]` entry: state (+ last_error) and delivery health.
pub(crate) fn render_ndi_health_entry(
    h: &presenter_ndi::pipeline::health::PipelineDropHealth,
) -> serde_json::Value {
    let mut entry = render_ndi_pipeline_entry(&h.source_id, &h.state);
    // #768: per-pipeline delivery health so an external watchdog AND
    // the post-deploy self-heal gate detect a pipeline dropping most
    // of its encoded frames (the boot-restore incident: dropRatio
    // ~0.75 with consumers attached, while `state` stayed "streaming").
    entry["dropRatio"] = serde_json::json!(h.drop_ratio);
    entry["consumers"] = serde_json::json!(h.consumers);
    // #768 D3: trailing-30s aggregate so the watchdog sees CURRENT
    // health (the cumulative dropRatio is diluted on a long-lived
    // pipeline). Always present; `null` until a window exists.
    entry["dropRatio30s"] = serde_json::json!(h.drop_ratio_30s);
    entry["pushedFps30s"] = serde_json::json!(h.pushed_fps_30s);
    // #854: shared-encoder timestamp health — the lead that overflowed the PP
    // consumer queues (`null` without frames), the guard's correction, whether
    // the guard is installed, and drift self-heal rebuilds. Always present.
    entry["timestampLeadMs30s"] = serde_json::json!(h.timestamp_lead_ms_30s);
    entry["encoderTimestampCorrectionMs"] = serde_json::json!(h.encoder_timestamp_correction_ms);
    entry["encoderTimestampGuard"] = serde_json::json!(h.encoder_timestamp_guard);
    entry["driftRebuilds"] = serde_json::json!(h.drift_rebuilds);
    // #925: where the finder sees the sender, and the address the receiver
    // connects to instead when that one is on a side network (null = by name).
    // Always present (null, never omitted) on every pipeline entry. A source
    // that stays silent has an entry only while a start is in flight (`starting`,
    // <= 8 s of each 30 s reconnect cycle); between starts its diagnosis is the
    // one #925 WARN and `urlAddress` on `GET /ndi/sources`.
    entry["advertisedAddress"] = serde_json::json!(h.advertised_address);
    entry["connectAddress"] = serde_json::json!(h.connect_address);
    entry
}

/// HTTP status for a refused `/ndi/snapshot`. "Not active" is `Ok(None)`
/// (→ 404), never an error, so every refusal — `Busy`, the lock wait expired
/// mid source switch — answers 503: retry, the source may well be active.
/// Pure → unit-tested without libndi.
fn snapshot_error(err: presenter_ndi::manager::NdiSessionError) -> AppError {
    AppError::service_unavailable(format!("NDI snapshot not taken: {err}"))
}

/// HTTP status for a refused client-stats sample. Only an unknown/expired
/// session may answer 404 — the stage reporter stops for good on it — so
/// every other refusal (a busy manager, `Busy`; variants this path cannot
/// produce today) answers 503 and the reporter retries. Pure → unit-tested
/// without libndi.
fn client_stats_error(err: presenter_ndi::manager::NdiSessionError) -> AppError {
    use presenter_ndi::manager::NdiSessionError;
    match err {
        NdiSessionError::SessionNotFound { .. } => AppError::not_found("NDI session not found"),
        NdiSessionError::Busy
        | NdiSessionError::SourceNotActive
        | NdiSessionError::ConsumerCapReached { .. } => {
            AppError::service_unavailable(format!("NDI client stats not stored: {err}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::asked::raw;
    use axum::http::{Method, StatusCode};
    use axum::response::IntoResponse;

    #[tokio::test]
    async fn the_report_of_a_television_is_taken() {
        let state = AppState::in_memory().await.unwrap();
        // `lite` is of an old page and not of the contract.
        let report = serde_json::json!({
            "sourceId": "test-src",
            "displayId": "a1b2c3d4e5f60718",
            "codec": "video/H264",
            "profile": "compat",
            "screen": "1280x720",
            "framesDecoded": 100,
            "fps": 30.0,
            "jitterBufferMs": 12.5,
            "freezeCount": 0,
            "framesDropped": 1,
            "lite": true
        });
        let (status, _) = raw(&state, Method::POST, "/ndi/client-stats", Some(report)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    /// Schema regression for #333 item 7 (deep-review 🟡 #3): the snapshot
    /// renderer must produce stable JSON for every PipelineState variant and
    /// MUST include `last_error` only on the `errored` variant. Previously
    /// the test only asserted the field name; this test pins the per-variant
    /// shape so mutations to state labels or last_error inclusion are caught.
    #[test]
    fn render_ndi_pipeline_entry_emits_correct_shape_per_variant() {
        use presenter_ndi::pipeline::PipelineState;

        let starting = render_ndi_pipeline_entry("src-1", &PipelineState::Starting);
        assert_eq!(starting["source_id"], "src-1");
        assert_eq!(starting["state"], "starting");
        assert!(
            starting.get("last_error").is_none(),
            "Starting must NOT include last_error: {starting:?}"
        );

        let streaming = render_ndi_pipeline_entry("src-2", &PipelineState::Streaming);
        assert_eq!(streaming["state"], "streaming");
        assert!(streaming.get("last_error").is_none());

        let stopped = render_ndi_pipeline_entry("src-3", &PipelineState::Stopped);
        assert_eq!(stopped["state"], "stopped");
        assert!(stopped.get("last_error").is_none());

        let errored = render_ndi_pipeline_entry(
            "src-4",
            &PipelineState::Errored("pipeline died: ndisrc EOS".to_string()),
        );
        assert_eq!(errored["state"], "errored");
        assert_eq!(
            errored["last_error"], "pipeline died: ndisrc EOS",
            "Errored MUST carry last_error verbatim so dashboards surface the cause"
        );
    }

    /// #854: every `/healthz.ndi_pipelines[]` entry carries the shared-encoder
    /// timestamp health, and `timestampLeadMs30s` stays present as `null`
    /// (never omitted) when no frame was in the window.
    #[test]
    fn render_ndi_health_entry_emits_encoder_timestamp_fields() {
        use presenter_ndi::pipeline::health::PipelineDropHealth;
        use presenter_ndi::pipeline::PipelineState;

        let mut h = PipelineDropHealth {
            source_id: "src-1".to_string(),
            state: PipelineState::Streaming,
            drop_ratio: 0.0,
            consumers: 2,
            drop_ratio_30s: Some(0.0),
            pushed_fps_30s: Some(60.0),
            timestamp_lead_ms_30s: Some(-3),
            encoder_timestamp_correction_ms: 173,
            encoder_timestamp_guard: true,
            drift_rebuilds: 1,
            advertised_address: None,
            connect_address: None,
        };
        let entry = render_ndi_health_entry(&h);
        assert_eq!(entry["timestampLeadMs30s"], -3);
        assert_eq!(entry["encoderTimestampCorrectionMs"], 173);
        assert_eq!(entry["encoderTimestampGuard"], true);
        assert_eq!(entry["driftRebuilds"], 1);
        assert_eq!(entry["state"], "streaming");

        h.timestamp_lead_ms_30s = None;
        h.encoder_timestamp_guard = false;
        let entry = render_ndi_health_entry(&h);
        assert!(
            entry
                .get("timestampLeadMs30s")
                .is_some_and(serde_json::Value::is_null),
            "a window without frames must render null, not vanish: {entry}"
        );
        assert_eq!(entry["encoderTimestampGuard"], false);
    }

    /// #925: every entry names where the finder sees the sender and the address
    /// the receiver connects to instead — `null` (never omitted) when unknown /
    /// connected by name.
    #[test]
    fn render_ndi_health_entry_emits_the_sender_addresses() {
        use presenter_ndi::pipeline::health::PipelineDropHealth;
        use presenter_ndi::pipeline::PipelineState;

        let mut h = PipelineDropHealth {
            source_id: "src-1".to_string(),
            state: PipelineState::Starting,
            drop_ratio: 0.0,
            consumers: 0,
            drop_ratio_30s: None,
            pushed_fps_30s: None,
            timestamp_lead_ms_30s: None,
            encoder_timestamp_correction_ms: 0,
            encoder_timestamp_guard: true,
            drift_rebuilds: 0,
            advertised_address: Some("10.77.7.107:5961".to_string()),
            connect_address: Some("10.77.9.201:5961".to_string()),
        };
        let entry = render_ndi_health_entry(&h);
        assert_eq!(entry["advertisedAddress"], "10.77.7.107:5961");
        assert_eq!(entry["connectAddress"], "10.77.9.201:5961");

        h.advertised_address = None;
        h.connect_address = None;
        let entry = render_ndi_health_entry(&h);
        for key in ["advertisedAddress", "connectAddress"] {
            assert!(
                entry.get(key).is_some_and(serde_json::Value::is_null),
                "{key} must render null, not vanish: {entry}"
            );
        }
    }

    /// A busy manager is not "source not active": `/ndi/snapshot` answers
    /// 503 for every refusal; only `Ok(None)` reaches the 404.
    #[test]
    fn snapshot_busy_is_503_never_404() {
        use presenter_ndi::manager::NdiSessionError;
        let busy = snapshot_error(NdiSessionError::Busy).into_response();
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        let other = snapshot_error(NdiSessionError::SourceNotActive).into_response();
        assert_eq!(
            other.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "the not-active 404 comes from Ok(None), never from an error"
        );
    }

    /// The stage's session-stats reporter stops for good on a 404, so only an
    /// unknown/expired session may answer 404. A busy manager (the `active`
    /// lock wait expired mid source switch) must answer 503 so the reporter
    /// retries on its next tick.
    #[test]
    fn client_stats_busy_is_503_and_unknown_session_is_404() {
        use presenter_ndi::manager::NdiSessionError;
        let busy = client_stats_error(NdiSessionError::Busy).into_response();
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        let gone = client_stats_error(NdiSessionError::SessionNotFound {
            session_id: "s-1".to_string(),
        })
        .into_response();
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    }

    /// 404 is the "session gone, stop for good" contract — no other refusal
    /// may use it, even one `record_client_stats` cannot produce today.
    #[test]
    fn client_stats_only_an_unknown_session_is_404() {
        use presenter_ndi::manager::NdiSessionError;
        for err in [
            NdiSessionError::SourceNotActive,
            NdiSessionError::ConsumerCapReached { max: 8 },
        ] {
            let label = err.to_string();
            let status = client_stats_error(err).into_response().status();
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{label}");
        }
    }

    /// Build a fresh in-memory AppState that may or may not have a real NDI
    /// manager attached depending on whether libndi is loadable on the host.
    async fn fresh_state() -> AppState {
        AppState::in_memory().await.expect("in-memory AppState")
    }

    /// #1021: a stage display that restarts a half-rate WHEP session says so
    /// in ONE WARN line carrying the reason, not in the ordinary INFO beacon.
    #[tokio::test]
    async fn a_half_rate_reconnect_beacon_is_one_warn_line_with_its_reason() {
        let capture = crate::tracing_capture::Capture::install();
        let reason = "half-rate decode: 16.0 of 30.0 fps decoded, 47% dropped, reconnect 1 of 3";
        let body = serde_json::json!({
            "sourceId": "src-1",
            "displayId": "77197a44edaa52e9",
            "framesDecoded": 400.0,
            "framesDropped": 350.0,
            "reconnectReason": reason,
        });
        log_picture(&serde_json::from_value(body).expect("reconnect beacon parses"));

        let warns = capture.events_with_message("restarts a half-rate WHEP session");
        assert_eq!(warns.len(), 1, "{warns:?}");
        assert_eq!(warns[0].level, tracing::Level::WARN);
        let quoted = crate::tracing_capture::quoted(reason);
        assert_eq!(warns[0].field("reconnect_reason"), Some(quoted.as_str()));
        assert_eq!(warns[0].field("frames_dropped"), Some("Some(350.0)"));
        assert!(
            capture
                .events_with_message("client stats beacon")
                .is_empty(),
            "a reconnect report is not an ordinary beacon"
        );
    }

    #[test]
    fn classify_playout_absent_when_field_missing() {
        // The WebView doesn't expose estimatedPlayoutTimestamp → permanently n/a.
        assert_eq!(classify_playout(None, Some(1.75e12)), PlayoutClass::Absent);
    }

    #[test]
    fn classify_playout_zero_is_not_a_real_timestamp() {
        // The Some(0.0) gotcha: pre-first-SR literal 0 must NOT read as valid.
        assert_eq!(
            classify_playout(Some(0.0), Some(1.75e12)),
            PlayoutClass::Zero
        );
    }

    #[test]
    fn classify_playout_nonfinite_is_unusable() {
        assert_eq!(
            classify_playout(Some(f64::NAN), Some(1.75e12)),
            PlayoutClass::NonFinite
        );
    }

    #[test]
    fn classify_playout_valid_when_in_report_epoch() {
        // Playout leads the report by the buffer depth (tens of ms) → same domain.
        let report = 1_750_000_000_000.0;
        assert_eq!(
            classify_playout(Some(report + 80.0), Some(report)),
            PlayoutClass::ValidUnixEpoch
        );
    }

    #[test]
    fn classify_playout_other_domain_when_far_from_report_or_no_report() {
        let report = 1_750_000_000_000.0;
        // A tiny monotonic-ms value is finite+nonzero but a different domain.
        assert_eq!(
            classify_playout(Some(1000.0), Some(report)),
            PlayoutClass::ValidOtherDomain
        );
        // No report to compare against → domain unconfirmable.
        assert_eq!(
            classify_playout(Some(report), None),
            PlayoutClass::ValidOtherDomain
        );
    }

    #[tokio::test]
    async fn ndi_time_returns_finite_monotonic_pipeline_clock() {
        // #510 T3: the offset estimator's NTP-style round trip depends on
        // /ndi/time returning a sane, ADVANCING value — a stuck or garbage
        // clock would silently poison every downstream offset sample.
        let clock = || Call { at: (), ask: () };
        let first = ndi_time(clock()).await.expect("first /ndi/time call");
        assert!(
            first.server_time_ms.is_finite() && first.server_time_ms >= 0.0,
            "expected a finite, non-negative pipeline-clock ms value, got {}",
            first.server_time_ms
        );
        let second = ndi_time(clock()).await.expect("second /ndi/time call");
        assert!(
            second.server_time_ms >= first.server_time_ms,
            "pipeline clock must never go backwards: first={} second={}",
            first.server_time_ms,
            second.server_time_ms
        );
    }

    #[tokio::test]
    async fn ice_servers_empty_when_turn_unconfigured() {
        // #502: with no PRESENTER_TURN_KEY_* env (the test/CI default), the
        // endpoint returns an empty array so the browser uses LAN host
        // candidates only — exactly today's behavior.
        let state = fresh_state().await;
        let Json(value) = ndi_ice_servers(State(state)).await;
        assert_eq!(value, serde_json::json!([]));
    }

    #[tokio::test]
    async fn ndi_snapshot_returns_not_found_or_unavailable_for_unknown_source() {
        let state = fresh_state().await;
        let result = ndi_snapshot(
            axum::extract::Path("00000000-0000-0000-0000-000000000000".to_string()),
            State(state),
        )
        .await;
        assert!(result.is_err(), "expected Err for unknown source");
        let resp = result.unwrap_err().into_response();
        assert!(
            matches!(
                resp.status(),
                StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE,
            ),
            "expected 404 or 503, got {}",
            resp.status(),
        );
    }
}
