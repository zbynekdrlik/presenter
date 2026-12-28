//! Frame-presentation counters + the `requestVideoFrameCallback` observer.
//!
//! Frame observation is driven by `requestVideoFrameCallback` (fires once per
//! frame actually PRESENTED to the compositor, NOT throttled like setInterval
//! on TV WebViews). `FrameStats` holds the counters shared between the rVFC
//! observer (writer) and the health ticker (reader): presented-frame counts,
//! the proven-mode rate-gate anchors, and the per-interval presentation-gap
//! accumulators. Split out of `ndi_watchdog.rs` to keep that file under the
//! size cap (#418).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::wasm_bindgen::{closure::Closure, JsCast, JsValue};
use leptos::web_sys::{HtmlVideoElement, RtcPeerConnection};

use super::ndi_beacon::post_stats_beacon;
use super::ndi_clock_offset::{ClockOffsetEstimator, ClockOffsetSetter};
use super::ndi_profile::persist_proven_profile_mode;
use super::ndi_watchdog::{ReloadEscalation, Watchdog};
use crate::state::stage::{StageHealth, StageHealthReading};
use crate::utils::window::now_ms;

/// Callback that publishes the smoothed stage-side video latency (ms) to the
/// on-screen readout signal (`StageContext::video_latency_ms`). `Some(ms)`
/// updates the "video · N ms" readout; `None` clears it. Boxed behind `Rc` so
/// it threads cheaply from `NdiVideo` through `Watchdog::install` into the rVFC
/// observer. `None` (no setter) disables the readout entirely (e.g. a video
/// element with no StageContext).
pub(crate) type VideoLatencySetter = Rc<dyn Fn(Option<f64>)>;

/// Callback that publishes whether NDI frames are CURRENTLY presenting to the
/// shared `StageContext::ndi_frames_live` signal (#500). Called with `true` on
/// the first presented frame after a gap (so the neutral cover drops the instant
/// video is on screen) and `false` once frames go stale. Boxed behind `Rc` so it
/// threads cheaply from `NdiVideo` through `Watchdog::install` into both the rVFC
/// observer and the health ticker. `None` (no setter) disables the live-frame
/// gate entirely (e.g. a video element with no StageContext).
pub(crate) type FramesLiveSetter = Rc<dyn Fn(bool)>;

/// Read-side companion to `FramesLiveSetter` (#757): returns the CURRENT value
/// of the shared `StageContext::ndi_frames_live` signal via `get_untracked()`
/// (a POLL, never a subscription). The 1s health ticker uses it to detect and
/// heal a desync where an external `false` write left the shared signal `false`
/// while frames are genuinely still presenting — the per-session `frames_live`
/// Cell alone cannot see such an external write. Boxed behind `Rc` so it
/// threads through the same `StageSignalSetters` bundle as the setters. `None`
/// (no `StageContext`) disables the re-assert heal, same contract as every
/// other setter.
pub(crate) type FramesLiveReader = Rc<dyn Fn() -> bool>;

/// Callback that publishes per-display dropped-frame + freeze counts (#523) to
/// the shared `StageContext::dropped_frames` signal driving the stage's
/// "⬇N" (and "❄N") health readout beside the latency figure. Fed
/// `(frames_dropped, freeze_count)` from the SAME getStats inbound-rtp sample
/// the health beacon already reads (`ndi_beacon::extract_inbound_video`) —
/// this updates on the BEACON cadence (getStats is async and only sampled
/// there), not the 1s video-latency cadence. `None` (no setter) disables the
/// readout entirely (e.g. a video element with no StageContext).
pub(crate) type DroppedFramesSetter = Rc<dyn Fn(Option<(u32, u32)>)>;

/// Callback that publishes the recent-window stage-health verdict (#532) to
/// the shared `StageContext::stage_health` signal driving the stage's
/// "🟢/🟡/🔴" readout beside the latency figure — replacing the CUMULATIVE
/// ⬇N/❄N suffix `DroppedFramesSetter` used to drive on-screen (that plumbing
/// is kept for its own sake; only the readout moved to this signal). Fed from
/// the SAME per-interval accumulators `snapshot_present_gaps` already resets
/// each beacon, so the reading is inherently RECENT, never cumulative.
/// `None` (no setter) disables the readout entirely (e.g. a video element
/// with no StageContext).
pub(crate) type HealthSetter = Rc<dyn Fn(Option<StageHealthReading>)>;

/// Bundles the per-session stage-diagnostic signal setters that are threaded,
/// as a SINGLE unit, through the `NdiVideo` → `Watchdog::install` →
/// `start_rvfc_frame_observer` / `ndi_clock_offset::start` /
/// `start_health_ticker` call chain (#527). Each field is `None` under the
/// same "no `StageContext` → no setter → readout disabled" contract each
/// setter carried individually before this refactor. Adding a new stage
/// diagnostic signal now costs ONE new field here instead of a new positional
/// parameter threaded through every function in the chain.
#[derive(Clone, Default)]
pub(crate) struct StageSignalSetters {
    pub(crate) video_latency: Option<VideoLatencySetter>,
    pub(crate) frames_live: Option<FramesLiveSetter>,
    /// #757: read path for the shared `ndi_frames_live` signal so the health
    /// ticker can detect + heal a desync (external `false` write while frames
    /// flow). Untracked poll, not a subscription.
    pub(crate) frames_live_read: Option<FramesLiveReader>,
    pub(crate) clock_offset: Option<ClockOffsetSetter>,
    pub(crate) dropped_frames: Option<DroppedFramesSetter>,
    pub(crate) stage_health: Option<HealthSetter>,
}

/// How long after the last presented frame the video is considered no longer
/// "live" (#500). Once `now - last_frame_at` exceeds this, the 1s health ticker
/// flips `ndi_frames_live` back to `false` so a genuinely silent/stopped source
/// restores the neutral covering placeholder. Comfortably above one 30fps frame
/// interval (~33ms) and the ticker's own 1s cadence, but far below the 10s
/// real-freeze reconnect horizon — so a brief render hitch never drops the cover,
/// yet a truly stopped source restores it within ~1–2 ticks.
pub(crate) const FRAMES_LIVE_STALENESS_MS: f64 = 1500.0;

/// Pure: are presented frames stale (no frame for longer than `window_ms`)?
/// Strictly-greater so a frame exactly at the window edge still counts as live.
/// Host-unit-tested; the reactive wiring (`refresh_frames_live_staleness`) reads
/// the live `now_ms()` / `last_frame_at` and delegates here.
pub(crate) fn frames_are_stale(now_ms: f64, last_frame_at: f64, window_ms: f64) -> bool {
    now_ms - last_frame_at > window_ms
}

/// Mark frames as LIVE (#500). Idempotent within a session: the per-session
/// `stats.frames_live` cell tracks the last-emitted state, so the reactive
/// `setter(true)` fires only on the false→true transition — never ~30×/s from
/// the rVFC callback. Called from the rVFC frame path and the currentTime proxy.
pub(crate) fn mark_frames_live(stats: &FrameStats, setter: &Option<FramesLiveSetter>) {
    if !stats.frames_live.get() {
        stats.frames_live.set(true);
        if let Some(setter) = setter {
            setter(true);
        }
    }
}

/// Flip frames back to NOT-live (#500) when they have gone stale
/// (`frames_are_stale`). Idempotent: only acts on the true→false transition, so
/// the reactive `setter(false)` fires once when a live source stops. Called once
/// per 1s health tick. The neutral cover then reappears if the status is still
/// neutral (a genuinely silent/stopped source).
pub(crate) fn refresh_frames_live_staleness(stats: &FrameStats, setter: &Option<FramesLiveSetter>) {
    if stats.frames_live.get()
        && frames_are_stale(
            now_ms(),
            stats.last_frame_at.get(),
            FRAMES_LIVE_STALENESS_MS,
        )
    {
        stats.frames_live.set(false);
        if let Some(setter) = setter {
            setter(false);
        }
    }
}

/// Pure decision for the #757 ticker desync self-heal: should the 1s health
/// ticker RE-ASSERT `frames_live = true`? ONLY when ALL of:
/// - `cell_live` — the per-session `FrameStats.frames_live` Cell is already
///   `true` (a frame HAS presented this session and the frame path emitted
///   `true`), AND
/// - `!frames_stale` — the last frame is still fresh, AND
/// - `!shared_reads_live` — the shared `ndi_frames_live` signal wrongly reads
///   `false`.
///
/// That triad is the EXACT desync signature of #757: an external write (a
/// same-source re-activation, or any future stray reset) drove the shared
/// signal `false` while the per-session Cell / real frame flow say frames are
/// live. The `cell_live` gate is load-bearing: WITHOUT it, a fresh session that
/// has NOT yet decoded a frame (Cell `false`, `last_frame_at` seeded to install
/// time so `!frames_stale` holds for the first ~1s, shared reset `false` by
/// `Watchdog::install`'s #500 reset) would false-heal `true` on tick 1 and drop
/// the #500/#448 neutral "Connecting…" cover over a bare frameless `<video>`.
/// A never-presented session has `cell_live == false`, so it is structurally
/// unable to false-heal. Never fights the staleness path (stale → never
/// re-assert), never re-emits when the shared signal already reads `true`. Pure
/// so the branch is host-unit-testable without a clock — the clock-reading
/// wiring lives in `reassert_frames_live_if_desynced`, the same pure/wired split
/// as `frames_are_stale` / `refresh_frames_live_staleness`.
pub(crate) fn should_reassert_frames_live(
    cell_live: bool,
    frames_stale: bool,
    shared_reads_live: bool,
) -> bool {
    cell_live && !frames_stale && !shared_reads_live
}

/// #757 defense-in-depth: heal a `frames_live` desync once per 1s health tick.
/// When a frame HAS presented this session (per-session Cell already `true`) and
/// is still fresh, but the shared `ndi_frames_live` signal was left `false` by an
/// external write (a same-source re-activation, or any future stray reset),
/// re-emit `true` so the `<video>` is not stuck `stage-ndi-video--dormant` while
/// frames flow. Reads the live clock + the shared-signal `reader` + the local
/// Cell, delegates the decision to the pure host-tested
/// `should_reassert_frames_live` (whose `cell_live` gate keeps a never-presented
/// session from false-healing over the #500/#448 neutral cover), and applies the
/// write — the same clock-wired-over-pure split as `refresh_frames_live_staleness`
/// over `frames_are_stale`. `None` reader (no StageContext) → no-op.
pub(crate) fn reassert_frames_live_if_desynced(
    stats: &FrameStats,
    setter: &Option<FramesLiveSetter>,
    reader: &Option<FramesLiveReader>,
) {
    let Some(reader) = reader else { return };
    let stale = frames_are_stale(
        now_ms(),
        stats.last_frame_at.get(),
        FRAMES_LIVE_STALENESS_MS,
    );
    if should_reassert_frames_live(stats.frames_live.get(), stale, reader()) {
        // The Cell is already `true` (that is the gate) — the desync is purely
        // that the SHARED signal was left `false`, so only re-emit that.
        if let Some(setter) = setter {
            setter(true);
        }
    }
}

/// Cadence (ms) at which the smoothed video latency is pushed to the on-screen
/// signal. rVFC fires ~30×/s; writing the reactive signal that often would
/// re-run the StatusBar's reactive text (and, before #524, the autofit reflow
/// search it drove) every frame. ~1 update/s keeps the readout live without
/// churning the render.
const VIDEO_LATENCY_EMIT_INTERVAL_MS: f64 = 1000.0;

/// EMA responsiveness for the on-screen video-latency figure. Lower = smoother
/// (rides out per-frame jitter so the displayed number is stable and readable),
/// higher = more responsive. 0.2 gives a calm, legible stage readout.
const VIDEO_LATENCY_SMOOTHING_ALPHA: f64 = 0.2;

/// Derive the TRUE server→display video latency in milliseconds (#512, T4).
///
/// The number is the time from the frame leaving the server to it being painted
/// on the stage — the sum of two independently-measured, physically-real hops:
///
/// 1. **render residual** = `expected_display_time - receive_time` (rVFC).
///    `receiveTime` is when the frame's LAST RTP packet arrived in the browser;
///    `expectedDisplayTime` is when the UA will paint it. The span between them
///    is jitter-buffer + decode + present — i.e. everything AFTER arrival. (When
///    the receive/display pair is absent, decode duration `processing_duration_s`
///    is the closest residual proxy.)
/// 2. **network one-way** = `network_one_way_ms`, ≈ RTT/2 from the `/ndi/time`
///    offset handshake (#510). This is the server→browser transit that happens
///    BEFORE `receiveTime` — the hop the old #479 residual-only number MISSED
///    entirely (why Tailscale-from-home read the LOWEST latency: its WAN transit
///    was invisible, leaving only local paint delay).
///
/// `network_one_way_ms = None` (no fresh `/ndi/time` round-trip landed, or the
/// last one aged out) → returns `None` (**n/a**), NOT the residual alone: the
/// residual-only figure is exactly the misleading number #512 replaces, so it is
/// never shown as if it were the full latency. Honest n/a beats a plausible lie.
///
/// Negatives (clock skew) clamp to 0 so the stage never shows a nonsensical
/// negative latency; the sum is therefore always ≥ 0, and for a given residual a
/// higher RTT (e.g. Tailscale) always yields a higher — never lower — number.
pub(crate) fn derive_video_latency_ms(
    receive_time: Option<f64>,
    expected_display_time: Option<f64>,
    processing_duration_s: Option<f64>,
    network_one_way_ms: Option<f64>,
) -> Option<f64> {
    let residual = if let (Some(recv), Some(disp)) = (receive_time, expected_display_time) {
        (disp - recv).max(0.0)
    } else {
        (processing_duration_s? * 1000.0).max(0.0)
    };
    // Truthful server→display REQUIRES the network hop. Without it the residual
    // alone is the old misleading number → report n/a (design §3 trust predicate).
    Some(residual + network_one_way_ms?.max(0.0))
}

/// Fold one latency `sample` (ms) into the running EMA. `prev = None` (no
/// sample yet) passes the first sample through unchanged. `alpha` in (0, 1].
pub(crate) fn smooth_latency(prev: Option<f64>, sample: f64, alpha: f64) -> f64 {
    match prev {
        Some(p) => p + alpha * (sample - p),
        None => sample,
    }
}

/// Read the rVFC metadata object's timing fields and run them through
/// `derive_video_latency_ms`. The metadata is a plain JS object; web_sys has no
/// typed binding for it, so the fields are read via `Reflect` (missing/non-numeric
/// → `None`, never an error/log). Returns `None` when the frame carries no
/// usable timing metadata.
fn video_latency_from_meta(meta: &JsValue, network_one_way_ms: Option<f64>) -> Option<f64> {
    let get = |k: &str| {
        js_sys::Reflect::get(meta, &JsValue::from_str(k))
            .ok()
            .and_then(|v| v.as_f64())
    };
    derive_video_latency_ms(
        get("receiveTime"),
        get("expectedDisplayTime"),
        get("processingDuration"),
        network_one_way_ms,
    )
}

/// Per presented frame: derive this frame's stage-side video latency from its
/// rVFC `meta`, fold it into the smoothed value on `stats`, and push the
/// smoothed figure to the on-screen `setter` at most once per
/// `VIDEO_LATENCY_EMIT_INTERVAL_MS` (#479). No-op when the frame carries no
/// usable timing metadata, so a browser whose rVFC omits the timing fields
/// simply never shows the readout (rather than showing a wrong value).
fn update_video_latency(
    meta: &JsValue,
    stats: &FrameStats,
    setter: &Option<VideoLatencySetter>,
    network_one_way_ms: Option<f64>,
) {
    let now = now_ms();
    let due = now - stats.last_latency_emit_at.get() >= VIDEO_LATENCY_EMIT_INTERVAL_MS;
    match video_latency_from_meta(meta, network_one_way_ms) {
        Some(sample) => {
            let smoothed = smooth_latency(
                stats.video_latency_ms.get(),
                sample,
                VIDEO_LATENCY_SMOOTHING_ALPHA,
            );
            stats.video_latency_ms.set(Some(smoothed));
            if due {
                stats.last_latency_emit_at.set(now);
                if let Some(setter) = setter {
                    setter(Some(smoothed));
                }
            }
        }
        // No trustworthy figure this frame (no fresh /ndi/time offset yet, or it
        // aged out): show n/a rather than a stale-but-confident number. Reset the
        // EMA so a resumed reading starts fresh instead of dragging an old value.
        None => {
            stats.video_latency_ms.set(None);
            if due {
                stats.last_latency_emit_at.set(now);
                if let Some(setter) = setter {
                    setter(None);
                }
            }
        }
    }
}

/// Frame-presentation counters shared between the rVFC observer (writer)
/// and the health ticker (reader). All timestamps are `now_ms()` values.
pub(crate) struct FrameStats {
    /// Frames PRESENTED to the compositor this session (rVFC count, or the
    /// coarse currentTime proxy on rVFC-less browsers).
    pub(crate) frames_presented: Cell<u32>,
    /// Timestamp of the FIRST presented frame (0.0 until one arrives) —
    /// anchors the proven-mode rate gate (`PROVEN_MODE_WINDOW_MS`).
    pub(crate) first_frame_at: Cell<f64>,
    /// Timestamp of the most recently presented frame.
    pub(crate) last_frame_at: Cell<f64>,
    /// When this session's watchdog was installed (≈ connect time).
    pub(crate) started_at: Cell<f64>,
    /// PRESENTATION-GAP accumulators for the CURRENT beacon interval. These
    /// measure render-side cadence (how evenly frames reach the screen) —
    /// distinct from getStats' decode-side `framesDecoded`/`framesPerSecond`.
    /// A frame can decode on time yet be PRESENTED late (WebView compositor
    /// or main-thread hitch from the WASM page's periodic work); that late
    /// presentation is the user-visible "lag every ~20s" the decode metrics
    /// cannot see. All three reset on each beacon (see `snapshot_present_gaps`).
    ///
    /// Largest inter-present gap (ms) observed this interval.
    pub(crate) max_present_gap_ms: Cell<f64>,
    /// Count of inter-present gaps > 100ms this interval (perceptible hitches).
    pub(crate) present_gaps_over100: Cell<u32>,
    /// Frames presented this interval (rVFC callback count) — the numerator
    /// of the render-side fps, paired with the interval wall-clock duration.
    pub(crate) presented_in_interval: Cell<u32>,
    /// `now_ms()` when the current beacon interval started (last reset).
    pub(crate) interval_started_at: Cell<f64>,
    /// Smoothed stage-side VIDEO latency in ms (#479) — the "received →
    /// displayed" decode+present lag derived from each frame's rVFC metadata
    /// (`derive_video_latency_ms`) and folded through an EMA. `None` until the
    /// first frame carries usable timing metadata. This is the figure shown in
    /// the stage's separate "video · N ms" readout (distinct from the WS
    /// connection round-trip in the "CONNECTED · N ms" readout).
    pub(crate) video_latency_ms: Cell<Option<f64>>,
    /// `now_ms()` of the last push of `video_latency_ms` to the on-screen
    /// signal. The rVFC callback fires ~30×/s; the readout is updated at most
    /// once per `VIDEO_LATENCY_EMIT_INTERVAL_MS` so the StatusBar's reactive
    /// text does not re-run every frame. Seeded to 0.0 so the first sample
    /// emits at once.
    pub(crate) last_latency_emit_at: Cell<f64>,
    /// Last-EMITTED frames-live state for THIS session (#500). Tracks what was
    /// last pushed to `StageContext::ndi_frames_live` via the `FramesLiveSetter`
    /// so the reactive signal is written only on transitions (frame path sets
    /// true once; the health ticker sets false once on staleness) — not ~30×/s.
    /// Per-session (reset to `false` each `FrameStats::new`), so a fresh session
    /// re-emits `true` on its first presented frame.
    pub(crate) frames_live: Cell<bool>,
}

impl FrameStats {
    /// Create a fresh per-session `FrameStats`, anchoring every timestamp
    /// (except `first_frame_at`, which stays 0.0 until the first presented
    /// frame) to `now` (≈ connect time).
    pub(crate) fn new(now: f64) -> Rc<Self> {
        Rc::new(Self {
            frames_presented: Cell::new(0),
            first_frame_at: Cell::new(0.0),
            last_frame_at: Cell::new(now),
            started_at: Cell::new(now),
            max_present_gap_ms: Cell::new(0.0),
            present_gaps_over100: Cell::new(0),
            presented_in_interval: Cell::new(0),
            interval_started_at: Cell::new(now),
            video_latency_ms: Cell::new(None),
            last_latency_emit_at: Cell::new(0.0),
            frames_live: Cell::new(false),
        })
    }
}

/// Record ONE presented frame into `stats` and run the proven-mode check.
/// Shared by the rVFC observer and the currentTime proxy so both enforce
/// the SAME rate gate: when the `PROVEN_MODE_FRAMES`th frame lands, the
/// current profile mode is persisted ONLY if that frame arrived within
/// `PROVEN_MODE_WINDOW_MS` of the FIRST presented frame (≥~10fps
/// sustained). 100 frames dribbling in at 1fps over 100s must NOT prove a
/// mode — that's a broken decode, not a working one. Missing the window
/// persists nothing (the stored mode, if any, is left untouched).
///
/// Returns the new presented-frame count. Note the proxy path counts at
/// most one frame per 1s tick, so it can never reach 100 frames in 10s —
/// rVFC-less browsers therefore never persist a proven mode, which is the
/// honest outcome of a measurement too coarse to prove a frame RATE.
/// #732 diagnostics: stamp a window global with the wall-clock (`Date.now()`)
/// time of the most recent presented frame, so the stage-display diagnostics
/// collector (`live/video_diag.rs`) can report `last_frame_age_ms` without
/// coupling to the per-session `FrameStats`. `Date.now()` (not `now_ms()`'s
/// `performance.now()`) so the collector's own `Date.now()` age math lines up.
fn stamp_last_frame_global() {
    let _ = js_sys::Reflect::set(
        &js_sys::global(),
        &JsValue::from_str(crate::live::video_diag::LAST_FRAME_AT_GLOBAL),
        &JsValue::from_f64(js_sys::Date::now()),
    );
}

pub(crate) fn record_presented_frame(stats: &FrameStats) -> u32 {
    let n = stats.frames_presented.get().saturating_add(1);
    stats.frames_presented.set(n);
    let now = now_ms();
    // Inter-present gap = wall-clock since the PREVIOUS presented frame. Skip
    // the first frame of the session (no predecessor) so a long pre-roll wait
    // is never charged as a presentation hitch. Update the present-gap
    // accumulators BEFORE overwriting last_frame_at so the delta is correct.
    if n > 1 {
        record_present_gap(stats, now - stats.last_frame_at.get());
    }
    stats
        .presented_in_interval
        .set(stats.presented_in_interval.get().saturating_add(1));
    stats.last_frame_at.set(now);
    stamp_last_frame_global();
    if n == 1 {
        stats.first_frame_at.set(now);
    }
    if n == Watchdog::PROVEN_MODE_FRAMES
        && now - stats.first_frame_at.get() <= Watchdog::PROVEN_MODE_WINDOW_MS
    {
        persist_proven_profile_mode();
    }
    n
}

/// Threshold (ms) above which an inter-present gap is a perceptible render-side
/// hitch. At 30fps the nominal gap is ~33ms; >100ms means ≥3 frame-times'
/// worth of stall reached the screen even if the decoder kept up.
const PRESENT_GAP_HITCH_MS: f64 = 100.0;

/// Fold one inter-present gap (ms) into the current-interval accumulators:
/// track the maximum and count the ones over the perceptible-hitch threshold.
fn record_present_gap(stats: &FrameStats, gap_ms: f64) {
    if gap_ms > stats.max_present_gap_ms.get() {
        stats.max_present_gap_ms.set(gap_ms);
    }
    if gap_ms > PRESENT_GAP_HITCH_MS {
        stats
            .present_gaps_over100
            .set(stats.present_gaps_over100.get().saturating_add(1));
    }
}

/// Minimum interval span for a presented-fps figure to be trustworthy. Below
/// this the frame count is too small to give a stable rate — the dominant
/// cause is beacon INTERLEAVE: the rVFC observer (every `RVFC_BEACON_FRAME_
/// PERIOD` frames) and the 1s health ticker (every 15th tick) BOTH call
/// `snapshot_present_gaps` on the SAME `FrameStats`, each resetting the
/// interval; they run on independent clocks and drift into near-coincidence,
/// so whichever fires second can see a sub-frame window with 0-1 frames →
/// `fps ≈ 0`. Feeding that to the #532 health verdict would flash a spurious
/// 🔴/🟡 on a perfectly smooth TV. A 1s floor is far above frame-period noise
/// yet far below the ~15s legitimate beacon cadence, and (because consecutive
/// beacons partition each ~15s rVFC cycle) at least one path per cycle always
/// spans well over 1s — so the verdict still refreshes at least every ~15s.
/// A genuine freeze is unaffected: its full ~15s window with 0 frames still
/// yields `Some(0.0)` → `Bad`, correctly.
const MIN_FPS_INTERVAL_MS: f64 = 1000.0;

/// Presented frames per second over an interval, or `None` when the interval
/// is shorter than `MIN_FPS_INTERVAL_MS` (too short for a stable rate — see
/// that constant). Pure so the window floor is host-testable without a clock.
pub(crate) fn presented_fps_for_window(presented: u32, elapsed_ms: f64) -> Option<f64> {
    (elapsed_ms >= MIN_FPS_INTERVAL_MS).then(|| f64::from(presented) / (elapsed_ms / 1000.0))
}

/// Snapshot the present-gap accumulators for a beacon and RESET them so the
/// NEXT beacon reports only the next interval (last-interval semantics, not
/// cumulative). Returns `(maxPresentGapMs, presentGapsOver100, presentedFps)`:
/// - `max_present_gap_ms` — largest inter-present gap this interval (ms).
/// - `present_gaps_over100` — count of >100ms gaps this interval.
/// - `presented_fps` — frames presented / interval-seconds (render-side fps,
///   distinct from getStats' decode-side fps). `None` when the interval is
///   shorter than `MIN_FPS_INTERVAL_MS` (interleaved beacons leaving a
///   sub-frame window — see `presented_fps_for_window`).
pub(crate) fn snapshot_present_gaps(stats: &FrameStats) -> (f64, u32, Option<f64>) {
    let now = now_ms();
    let max_gap = stats.max_present_gap_ms.get();
    let over100 = stats.present_gaps_over100.get();
    let presented = stats.presented_in_interval.get();
    let elapsed_ms = now - stats.interval_started_at.get();
    let fps = presented_fps_for_window(presented, elapsed_ms);
    stats.max_present_gap_ms.set(0.0);
    stats.present_gaps_over100.set(0);
    stats.presented_in_interval.set(0);
    stats.interval_started_at.set(now);
    (max_gap, over100, fps)
}

/// fps at/above this (out of a 30fps NDI source), with a clean recent window,
/// classifies as 🟢 (#532). A shade under the nominal 30fps so a single
/// dropped frame in the window doesn't flip a genuinely smooth TV to yellow.
const HEALTH_FPS_GOOD_MIN: f64 = 27.0;
/// fps below this classifies as 🔴 regardless of gap count — the decode/
/// render path is badly starved, not just occasionally hitching.
const HEALTH_FPS_BAD_MAX: f64 = 15.0;
/// This many (or more) >100ms presentation gaps (`present_gaps_over100`,
/// keyed on `PRESENT_GAP_HITCH_MS`) in one recent window is "repeated"
/// stutter (as opposed to one isolated hitch) — escalates straight to 🔴
/// even when fps looks fine (an average can hide a hitch burst). Note: when
/// this count is 0, `max_present_gap_ms` is necessarily <= 100ms too (no gap
/// exceeded the 100ms accumulator threshold), which is what makes the 🟢
/// branch below not need its own separate gap-size check.
const HEALTH_REPEATED_GAPS_MIN: u32 = 2;
/// A SINGLE inter-present gap at/above this many ms is a severe freeze on its
/// own, escalating straight to 🔴 regardless of `present_gaps_over100`'s
/// count. Without this, one multi-second stall inside an otherwise-normal
/// window registers as exactly ONE `present_gaps_over100` — indistinguishable
/// from one trivial 101ms hitch — and (with fps still averaging fine) would
/// wrongly land on 🟡 "mierne seká" instead of 🔴 "výpadky" for a freeze the
/// operator absolutely needs flagged. Comfortably above the "repeated
/// hitches" bar: a full second of frozen video is an outage, not stutter.
const HEALTH_SEVERE_FREEZE_MS: f64 = 1_000.0;

/// Pure classifier (#532): recent-window presented-fps + presentation-gap
/// stats → a health verdict answering "is this stage TV usable right now?".
/// Unlike getStats' cumulative freeze/drop counters, every input here resets
/// each beacon interval (`snapshot_present_gaps`), so the verdict reflects
/// only the LAST ~15-20s, never a stale blip from an hour ago. Thresholds are
/// the named constants above — tune there, never inline.
pub(crate) fn stage_health(
    presented_fps: f64,
    max_present_gap_ms: f64,
    present_gaps_over100: u32,
) -> StageHealth {
    if presented_fps < HEALTH_FPS_BAD_MAX
        || present_gaps_over100 >= HEALTH_REPEATED_GAPS_MIN
        || max_present_gap_ms >= HEALTH_SEVERE_FREEZE_MS
    {
        StageHealth::Bad
    } else if presented_fps >= HEALTH_FPS_GOOD_MIN && present_gaps_over100 == 0 {
        StageHealth::Good
    } else {
        StageHealth::Degraded
    }
}

/// Classify this beacon's recent-window stats and push the reading to the
/// on-screen signal (#532). `presented_fps = None` (the window was shorter
/// than `MIN_FPS_INTERVAL_MS` — see `presented_fps_for_window`) leaves
/// whatever verdict is already on screen alone rather than flipping it on a
/// meaningless input. This is NOT just a same-instant double-call: the rVFC
/// and 1s-ticker beacon paths run on independent clocks and routinely drift
/// into near-coincidence, leaving one of them a sub-second window — see
/// `MIN_FPS_INTERVAL_MS`'s doc for why that's expected on real beacon
/// cadence, not a rare edge case.
pub(crate) fn notify_stage_health(
    presented_fps: Option<f64>,
    max_present_gap_ms: f64,
    present_gaps_over100: u32,
    setter: &Option<HealthSetter>,
) {
    let Some(setter) = setter else { return };
    let Some(fps) = presented_fps else { return };
    setter(Some(StageHealthReading {
        state: stage_health(fps, max_present_gap_ms, present_gaps_over100),
        fps,
    }));
}

/// Shared holder for the self-rescheduling rVFC closure (the closure needs a
/// handle to itself to re-register for the next presented frame). `pub(crate)`
/// so `ndi_clock_offset`'s independent rVFC-driven handshake loop (#510) can
/// reuse the SAME scheduling idiom instead of duplicating it.
pub(crate) type SharedRvfcClosure = Rc<RefCell<Option<Closure<dyn FnMut(JsValue, JsValue)>>>>;

/// Start a self-rescheduling `requestVideoFrameCallback` loop on `video`,
/// maintaining `stats.frames_presented` / `stats.last_frame_at`. rVFC fires
/// once per frame PRESENTED to the compositor and — unlike setInterval — is
/// NOT throttled by TV power-saving timer policies, so the counters stay
/// truthful exactly where the wall-clock heuristics lied.
///
/// Side effects driven from the frame path (see `record_presented_frame`):
/// - at `Watchdog::PROVEN_MODE_FRAMES` presented frames — IF they arrived
///   within `Watchdog::PROVEN_MODE_WINDOW_MS` of the first frame — the
///   current profile mode is persisted to localStorage (proven-mode
///   stickiness, rate-gated);
/// - every `Watchdog::RVFC_BEACON_FRAME_PERIOD` frames (~15s at 30fps) a
///   stats beacon posts — reliable on throttled displays where the 1s-tick
///   beacons can become sparse.
///
/// Returns false when the browser lacks rVFC (non-Chromium): the health
/// ticker then approximates frames from currentTime advance instead.
///
/// The closure is gated by `active`: once cleared it returns WITHOUT
/// rescheduling, ending the chain (the leaked holder cycle goes inert —
/// same bounded-leak idiom as the rest of this file).
pub(crate) fn start_rvfc_frame_observer(
    video: &HtmlVideoElement,
    pc: &RtcPeerConnection,
    source_id: &str,
    active: &Rc<Cell<bool>>,
    stats: &Rc<FrameStats>,
    escalation: &Rc<ReloadEscalation>,
    clock_offset: &Rc<ClockOffsetEstimator>,
    setters: &StageSignalSetters,
) -> bool {
    if !video_supports_rvfc(video) {
        return false;
    }
    let video_latency_setter = setters.video_latency.clone();
    let frames_live_setter = setters.frames_live.clone();
    let dropped_frames_setter = setters.dropped_frames.clone();
    let stage_health_setter = setters.stage_health.clone();

    let holder: SharedRvfcClosure = Rc::new(RefCell::new(None));
    let cb = {
        let active = Rc::clone(active);
        let stats = Rc::clone(stats);
        let video = video.clone();
        let pc = pc.clone();
        let source_id = source_id.to_string();
        let holder = Rc::clone(&holder);
        let escalation = Rc::clone(escalation);
        let clock_offset = Rc::clone(clock_offset);
        Closure::<dyn FnMut(JsValue, JsValue)>::new(move |_now: JsValue, meta: JsValue| {
            if !active.get() {
                return;
            }
            // A frame reached the screen: clear the page-level reload timer so
            // the last-resort reload (#401) only ever fires while video is
            // genuinely dead across reconnects, never during healthy playback.
            escalation.note_decoded_frame();
            // #500: frames are presenting → drop the neutral covering placeholder
            // (idempotent: only the false→true transition writes the signal).
            mark_frames_live(&stats, &frames_live_setter);
            // #512: TRUE server→display latency = network one-way (RTT/2 from the
            // /ndi/time offset handshake, #510) + this frame's render residual.
            // `None` RTT (no fresh offset yet) → update_video_latency shows n/a.
            let network_one_way_ms = clock_offset.current().map(|(_offset, rtt)| rtt / 2.0);
            update_video_latency(&meta, &stats, &video_latency_setter, network_one_way_ms);
            let n = record_presented_frame(&stats);
            if n % Watchdog::RVFC_BEACON_FRAME_PERIOD == 0 {
                post_stats_beacon(
                    &pc,
                    &source_id,
                    &stats,
                    clock_offset.current(),
                    dropped_frames_setter.clone(),
                    stage_health_setter.clone(),
                );
            }
            schedule_video_frame_callback(&video, &holder);
        })
    };
    *holder.borrow_mut() = Some(cb);
    schedule_video_frame_callback(video, &holder);
    true
}

/// Does `video` support `requestVideoFrameCallback`? `pub(crate)` so
/// `ndi_clock_offset`'s independent rVFC-driven handshake loop (#510) shares
/// this same feature check instead of duplicating it.
pub(crate) fn video_supports_rvfc(video: &HtmlVideoElement) -> bool {
    js_sys::Reflect::get(
        video.as_ref(),
        &JsValue::from_str("requestVideoFrameCallback"),
    )
    .map(|f| f.is_function())
    .unwrap_or(false)
}

/// Invoke `video.requestVideoFrameCallback(cb)` via Reflect (web_sys has no
/// stable binding for rVFC). Silent no-op if the method is missing.
/// `pub(crate)` so `ndi_clock_offset`'s independent rVFC-driven handshake loop
/// (#510) can reuse the SAME scheduling idiom instead of duplicating it.
pub(crate) fn schedule_video_frame_callback(video: &HtmlVideoElement, holder: &SharedRvfcClosure) {
    let Ok(f) = js_sys::Reflect::get(
        video.as_ref(),
        &JsValue::from_str("requestVideoFrameCallback"),
    ) else {
        return;
    };
    let Some(f) = f.dyn_ref::<js_sys::Function>() else {
        return;
    };
    if let Some(cb) = holder.borrow().as_ref() {
        let _ = f.call1(video.as_ref(), cb.as_ref().unchecked_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::{
        derive_video_latency_ms, frames_are_stale, mark_frames_live, notify_stage_health,
        presented_fps_for_window, should_reassert_frames_live, smooth_latency, stage_health,
        FrameStats, FramesLiveSetter, HealthSetter, StageSignalSetters, VideoLatencySetter,
        FRAMES_LIVE_STALENESS_MS, HEALTH_FPS_BAD_MAX, HEALTH_FPS_GOOD_MIN,
        HEALTH_REPEATED_GAPS_MIN, HEALTH_SEVERE_FREEZE_MS, MIN_FPS_INTERVAL_MS,
        VIDEO_LATENCY_SMOOTHING_ALPHA,
    };
    use crate::state::stage::{StageHealth, StageHealthReading};
    use std::cell::Cell;
    use std::rc::Rc;

    // ─────────────────────────────────────────────────────────────────────
    // #527 refactor: the four stage-diagnostic signal setters are bundled into
    // ONE `StageSignalSetters` struct threaded through the watchdog chain. This
    // guards that the struct actually carries + exposes each optional setter and
    // that a held setter still fires (the refactor must not drop a signal).
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn stage_signal_setters_defaults_all_none() {
        let setters = StageSignalSetters::default();
        assert!(setters.video_latency.is_none());
        assert!(setters.frames_live.is_none());
        assert!(setters.frames_live_read.is_none());
        assert!(setters.clock_offset.is_none());
        assert!(setters.dropped_frames.is_none());
        assert!(setters.stage_health.is_none());
    }

    #[test]
    fn stage_signal_setters_hold_and_fire_each_signal() {
        let latency_seen = Rc::new(Cell::new(None::<f64>));
        let live_seen = Rc::new(Cell::new(false));
        let video_latency: VideoLatencySetter = {
            let latency_seen = Rc::clone(&latency_seen);
            Rc::new(move |v: Option<f64>| latency_seen.set(v))
        };
        let frames_live: FramesLiveSetter = {
            let live_seen = Rc::clone(&live_seen);
            Rc::new(move |v: bool| live_seen.set(v))
        };
        let setters = StageSignalSetters {
            video_latency: Some(video_latency),
            frames_live: Some(frames_live),
            frames_live_read: None,
            clock_offset: None,
            dropped_frames: None,
            stage_health: None,
        };
        // The bundled setters still reach their targets (no signal dropped by
        // the struct-bundling refactor).
        (setters
            .video_latency
            .as_ref()
            .expect("video_latency setter"))(Some(42.0));
        (setters.frames_live.as_ref().expect("frames_live setter"))(true);
        assert_eq!(latency_seen.get(), Some(42.0));
        assert!(live_seen.get());
    }

    // ─────────────────────────────────────────────────────────────────────
    // #500 frames-live gate: the neutral covering placeholder must reflect
    // whether frames are ACTUALLY presenting. `frames_are_stale` is the pure
    // staleness decision; `mark_frames_live` is the transition-guarded setter.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn frames_are_stale_only_past_the_window() {
        // Just decoded → not stale.
        assert!(!frames_are_stale(1000.0, 1000.0, FRAMES_LIVE_STALENESS_MS));
        // Within the window → not stale.
        assert!(!frames_are_stale(
            1000.0 + FRAMES_LIVE_STALENESS_MS - 1.0,
            1000.0,
            FRAMES_LIVE_STALENESS_MS
        ));
        // Exactly at the window edge → still live (strictly-greater boundary).
        assert!(!frames_are_stale(
            1000.0 + FRAMES_LIVE_STALENESS_MS,
            1000.0,
            FRAMES_LIVE_STALENESS_MS
        ));
        // Past the window → stale.
        assert!(frames_are_stale(
            1000.0 + FRAMES_LIVE_STALENESS_MS + 1.0,
            1000.0,
            FRAMES_LIVE_STALENESS_MS
        ));
    }

    #[test]
    fn mark_frames_live_emits_only_on_the_false_to_true_transition() {
        let stats = FrameStats::new(0.0);
        assert!(!stats.frames_live.get());
        let calls = Rc::new(Cell::new(0u32));
        let last = Rc::new(Cell::new(false));
        let setter: FramesLiveSetter = {
            let calls = Rc::clone(&calls);
            let last = Rc::clone(&last);
            Rc::new(move |v: bool| {
                calls.set(calls.get() + 1);
                last.set(v);
            })
        };
        // First call flips the cell and emits true once.
        mark_frames_live(&stats, &Some(Rc::clone(&setter)));
        assert!(stats.frames_live.get());
        assert_eq!(calls.get(), 1);
        assert!(last.get());
        // Subsequent calls while already live do NOT re-emit (no ~30×/s churn).
        mark_frames_live(&stats, &Some(Rc::clone(&setter)));
        mark_frames_live(&stats, &Some(setter));
        assert_eq!(calls.get(), 1);
    }

    // ─────────────────────────────────────────────────────────────────────
    // #757 ticker desync self-heal: `should_reassert_frames_live` decides
    // whether the 1s ticker re-emits `true` after an external write left the
    // shared `ndi_frames_live` signal `false` while frames are still fresh
    // (the same-source re-activation desync). Pure so it is host-testable
    // without a clock; the emit-exactly-once property is proven by walking the
    // shared-signal state across two simulated ticks.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn reasserts_when_cell_live_frames_fresh_and_shared_reads_false() {
        // The exact #757 desync: a frame HAS presented (Cell true) + frames NOT
        // stale (fresh) + shared signal wrongly false → heal (re-emit true).
        assert!(should_reassert_frames_live(true, false, false));
    }

    #[test]
    fn does_not_reassert_when_no_frame_ever_presented() {
        // The #757-review 🔴 guard: a fresh session that has NOT decoded a frame
        // yet (Cell false) — where `last_frame_at` is seeded to install time so
        // frames read "fresh" and the shared signal is the #500 install reset
        // (false) — must NOT false-heal, or it would drop the #500/#448 neutral
        // "Connecting…" cover over a bare frameless <video>.
        assert!(!should_reassert_frames_live(false, false, false));
    }

    #[test]
    fn does_not_reassert_when_shared_already_true() {
        // Shared already live → nothing to heal (idempotent, no ~1×/s churn).
        assert!(!should_reassert_frames_live(true, false, true));
    }

    #[test]
    fn does_not_reassert_when_frames_are_stale() {
        // Never fight the staleness path: a genuinely stopped source keeps the
        // shared signal false, so the ticker must NOT re-assert regardless of
        // the Cell / shared value.
        assert!(!should_reassert_frames_live(true, true, false));
        assert!(!should_reassert_frames_live(true, true, true));
    }

    #[test]
    fn reasserts_true_exactly_once_across_two_ticks() {
        // Simulate the ticker's emit path over two 1s ticks with a live Cell +
        // fresh frames. A `shared` cell stands in for the shared
        // `ndi_frames_live` signal; the setter writes it, the reader reads it —
        // exactly the wiring `reassert_frames_live_if_desynced` performs (minus
        // the live clock). The Cell stays `true` throughout (a frame presented).
        let shared = Rc::new(Cell::new(false));
        let emits = Rc::new(Cell::new(0u32));
        let tick = || {
            if should_reassert_frames_live(true, false, shared.get()) {
                shared.set(true);
                emits.set(emits.get() + 1);
            }
        };
        tick(); // shared false → heals once
        tick(); // shared now true → no re-emit
        assert!(shared.get());
        assert_eq!(emits.get(), 1);
    }

    #[test]
    fn mark_frames_live_without_setter_still_updates_the_cell() {
        // No StageContext → no setter, but the per-session cell still flips so
        // the staleness logic remains consistent.
        let stats = FrameStats::new(0.0);
        mark_frames_live(&stats, &None);
        assert!(stats.frames_live.get());
    }

    // ─────────────────────────────────────────────────────────────────────
    // #479 stage-side VIDEO latency derivation (received → displayed).
    //
    // The figure shown in the stage's separate "video · N ms" readout is the
    // decode+present lag of each frame, derived from rVFC metadata. These
    // tests pin the derivation math (the JsValue field-reading shim is a thin
    // wrapper over `derive_video_latency_ms`, covered by the E2E render test).
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn sums_render_residual_and_network_one_way() {
        // residual = expectedDisplayTime(1080) - receiveTime(1000) = 80ms;
        // network one-way = 20ms → true server→display = 100ms. processingDuration
        // is IGNORED when the receive/display pair exists.
        assert_eq!(
            derive_video_latency_ms(Some(1000.0), Some(1080.0), Some(0.005), Some(20.0)),
            Some(100.0)
        );
    }

    #[test]
    fn falls_back_to_processing_duration_then_adds_network() {
        // No receiveTime → decode duration residual (0.012s = 12ms) + 10ms network.
        assert_eq!(
            derive_video_latency_ms(None, Some(1080.0), Some(0.012), Some(10.0)),
            Some(22.0)
        );
        // processingDuration alone (no receive/display pair) + network.
        assert_eq!(
            derive_video_latency_ms(None, None, Some(0.02), Some(5.0)),
            Some(25.0)
        );
    }

    #[test]
    fn n_a_without_a_network_sample() {
        // #512 trust predicate: no fresh /ndi/time offset → n/a, NOT the
        // residual-only figure (that is exactly the old misleading number).
        assert_eq!(
            derive_video_latency_ms(Some(1000.0), Some(1080.0), Some(0.005), None),
            None
        );
        assert_eq!(derive_video_latency_ms(None, None, Some(0.02), None), None);
    }

    #[test]
    fn none_when_no_residual_source() {
        // No residual source at all → n/a regardless of a network sample.
        assert_eq!(derive_video_latency_ms(None, None, None, Some(10.0)), None);
        // receiveTime without expectedDisplayTime and no processingDuration.
        assert_eq!(
            derive_video_latency_ms(Some(1000.0), None, None, Some(10.0)),
            None
        );
    }

    #[test]
    fn clamps_negative_residual_but_keeps_network() {
        // Clock skew making display appear BEFORE receive clamps the residual to
        // 0; the (real) network term still contributes. Never negative.
        assert_eq!(
            derive_video_latency_ms(Some(1080.0), Some(1000.0), None, Some(10.0)),
            Some(10.0)
        );
        // Negative processingDuration (defensive) also clamps to 0 residual.
        assert_eq!(
            derive_video_latency_ms(None, None, Some(-0.01), Some(5.0)),
            Some(5.0)
        );
    }

    #[test]
    fn tailscale_reading_is_never_lower_than_lan() {
        // The core #512 regression invariant: for the SAME stream/residual, a
        // higher network one-way (Tailscale/WAN) must yield a HIGHER — never
        // lower — latency than LAN. This is the exact bug (Tailscale read the
        // LOWEST) the redefinition fixes: the old residual-only number ignored
        // network transit entirely.
        let lan = derive_video_latency_ms(Some(1000.0), Some(1080.0), None, Some(3.0))
            .expect("lan reading");
        let tailscale = derive_video_latency_ms(Some(1000.0), Some(1080.0), None, Some(60.0))
            .expect("tailscale reading");
        assert!(
            tailscale > lan,
            "tailscale ({tailscale}) must exceed lan ({lan}) for the same residual"
        );
    }

    #[test]
    fn latency_is_always_non_negative() {
        for (recv, disp, proc, net) in [
            (Some(1000.0), Some(1080.0), None, Some(0.0)),
            (Some(1080.0), Some(1000.0), None, Some(0.0)),
            (None, None, Some(0.0), Some(0.0)),
            (Some(1000.0), Some(1080.0), None, Some(1000.0)),
        ] {
            if let Some(v) = derive_video_latency_ms(recv, disp, proc, net) {
                assert!(v >= 0.0, "latency must never be negative, got {v}");
            }
        }
    }

    #[test]
    fn ema_passes_first_sample_through_then_smooths() {
        // First sample (prev=None) passes through unchanged.
        let first = smooth_latency(None, 100.0, VIDEO_LATENCY_SMOOTHING_ALPHA);
        assert_eq!(first, 100.0);
        // Next sample moves the average toward it by alpha (0.2): 100 + 0.2*(200-100) = 120.
        let second = smooth_latency(Some(first), 200.0, VIDEO_LATENCY_SMOOTHING_ALPHA);
        assert!((second - 120.0).abs() < 1e-9, "EMA second = {second}");
        // A steady stream of equal samples converges to that value.
        let mut v = smooth_latency(None, 50.0, VIDEO_LATENCY_SMOOTHING_ALPHA);
        for _ in 0..100 {
            v = smooth_latency(Some(v), 50.0, VIDEO_LATENCY_SMOOTHING_ALPHA);
        }
        assert!((v - 50.0).abs() < 1e-6, "EMA converged = {v}");
    }

    // ─────────────────────────────────────────────────────────────────────
    // #532 — `stage_health`: recent-window fps + presentation-gap stats → a
    // 🟢/🟡/🔴 verdict. Boundary cases at every named threshold, so a future
    // threshold tweak has to consciously touch these assertions.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn good_when_fps_high_and_no_gaps() {
        assert_eq!(stage_health(30.0, 20.0, 0), StageHealth::Good);
    }

    #[test]
    fn good_at_exact_fps_boundary_with_clean_gaps() {
        // fps exactly at the GOOD floor, zero hitch count → still 🟢
        // (boundaries are inclusive on the good side). `max_present_gap_ms`
        // is irrelevant to the Good branch as long as no gap crossed the
        // 100ms accumulator threshold — see the constant's doc.
        assert_eq!(
            stage_health(HEALTH_FPS_GOOD_MIN, 20.0, 0),
            StageHealth::Good
        );
    }

    #[test]
    fn degraded_when_fps_between_good_and_bad_thresholds() {
        assert_eq!(stage_health(20.0, 50.0, 0), StageHealth::Degraded);
    }

    #[test]
    fn one_isolated_gap_over_hitch_is_degraded_not_bad() {
        // A single >100ms gap (not "repeated", and well under the severe-
        // freeze bar) with otherwise-fine fps must NOT sink straight to 🔴 —
        // that's what "repeated" (or a severe single freeze) gates.
        assert_eq!(stage_health(29.0, 200.0, 1), StageHealth::Degraded);
    }

    #[test]
    fn bad_when_fps_below_floor_even_with_clean_gaps() {
        assert_eq!(
            stage_health(HEALTH_FPS_BAD_MAX - 0.1, 20.0, 0),
            StageHealth::Bad
        );
    }

    #[test]
    fn fps_exactly_at_bad_floor_is_not_bad_via_fps_alone() {
        // Strictly-less-than on the bad side: fps == floor does not itself
        // trigger 🔴 (falls through to the fps>=GOOD_MIN check, which also
        // fails at this fps, landing on 🟡).
        assert_eq!(
            stage_health(HEALTH_FPS_BAD_MAX, 20.0, 0),
            StageHealth::Degraded
        );
    }

    #[test]
    fn repeated_gaps_escalate_to_bad_even_with_healthy_fps() {
        assert_eq!(
            stage_health(29.0, 200.0, HEALTH_REPEATED_GAPS_MIN),
            StageHealth::Bad
        );
    }

    #[test]
    fn repeated_gaps_boundary_one_below_min_is_not_bad() {
        assert_eq!(
            stage_health(29.0, 200.0, HEALTH_REPEATED_GAPS_MIN - 1),
            StageHealth::Degraded
        );
    }

    // ─────────────────────────────────────────────────────────────────────
    // #532 review fix — a SINGLE severe freeze must escalate to 🔴 even when
    // it only registers as ONE `present_gaps_over100` (indistinguishable by
    // count alone from one trivial 101ms hitch) and fps still averages fine.
    // Caught in code review: pre-fix, a multi-second on-screen freeze with a
    // healthy average fps classified as 🟡 "mierne seká" instead of 🔴
    // "výpadky" — understating the exact outage this feature exists to catch.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn single_severe_freeze_escalates_to_bad_even_as_an_isolated_gap() {
        assert_eq!(
            stage_health(29.0, HEALTH_SEVERE_FREEZE_MS, 1),
            StageHealth::Bad
        );
    }

    #[test]
    fn just_under_the_severe_freeze_bar_is_still_degraded() {
        assert_eq!(
            stage_health(29.0, HEALTH_SEVERE_FREEZE_MS - 0.1, 1),
            StageHealth::Degraded
        );
    }

    // ─────────────────────────────────────────────────────────────────────
    // #532 — `notify_stage_health`: the beacon-facing glue that classifies +
    // pushes to the on-screen signal, mirroring `notify_dropped_frames`'s
    // early-return shape in `ndi_beacon.rs`.
    // ─────────────────────────────────────────────────────────────────────

    fn capturing_health_setter() -> (HealthSetter, Rc<Cell<Option<StageHealthReading>>>) {
        let captured = Rc::new(Cell::new(None));
        let setter = {
            let captured = Rc::clone(&captured);
            Rc::new(move |v: Option<StageHealthReading>| captured.set(v)) as HealthSetter
        };
        (setter, captured)
    }

    #[test]
    fn notify_pushes_the_classified_reading() {
        let (setter, captured) = capturing_health_setter();
        notify_stage_health(Some(30.0), 10.0, 0, &Some(setter));
        assert_eq!(
            captured.get(),
            Some(StageHealthReading {
                state: StageHealth::Good,
                fps: 30.0,
            })
        );
    }

    #[test]
    fn notify_is_a_no_op_when_fps_is_none() {
        // Interval had no elapsed time to compute a rate — leave whatever is
        // already on screen alone rather than push a meaningless verdict.
        // Seed a prior reading first so a wrongly-firing setter is caught
        // (an unseeded `None` capture would pass either way).
        let (setter, captured) = capturing_health_setter();
        captured.set(Some(StageHealthReading {
            state: StageHealth::Bad,
            fps: 3.0,
        }));
        notify_stage_health(None, 10.0, 0, &Some(setter));
        assert_eq!(
            captured.get(),
            Some(StageHealthReading {
                state: StageHealth::Bad,
                fps: 3.0,
            })
        );
    }

    // ─────────────────────────────────────────────────────────────────────
    // #532 review fix — `presented_fps_for_window`: a beacon window shorter
    // than MIN_FPS_INTERVAL_MS yields None so an interleaved rVFC/ticker pair
    // (which leaves one path a sub-frame window) can't flash a false 🔴/🟡.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn fps_over_a_full_window_is_the_rate() {
        // 450 frames over a 15s window → 30 fps.
        assert_eq!(presented_fps_for_window(450, 15_000.0), Some(30.0));
    }

    #[test]
    fn fps_at_exact_window_floor_is_computed() {
        // Exactly MIN_FPS_INTERVAL_MS is inclusive: 30 frames in 1s → 30 fps.
        assert_eq!(
            presented_fps_for_window(30, MIN_FPS_INTERVAL_MS),
            Some(30.0)
        );
    }

    #[test]
    fn fps_is_none_for_sub_floor_interleave_window() {
        // The failure the review caught: two beacons fire ~one frame apart, so
        // the second sees ~16ms with 0 frames. Without the floor this is
        // Some(0.0) → Bad → spurious 🔴. With it, None → verdict unchanged.
        assert_eq!(presented_fps_for_window(0, 16.0), None);
        // Even a couple of frames in a ~150ms sub-window (which would compute a
        // misleading ~13-20 fps → false 🟡) is suppressed.
        assert_eq!(presented_fps_for_window(2, 150.0), None);
    }

    #[test]
    fn fps_is_none_for_zero_window() {
        // Same-instant double call (elapsed 0) — the original guard's case,
        // still None under the tightened floor.
        assert_eq!(presented_fps_for_window(0, 0.0), None);
    }
}
