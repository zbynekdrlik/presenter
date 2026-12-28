//! Per-session client frame-stats reporter (#768 D6).
//!
//! A dedicated ~5s `setInterval` POSTs a compact frame-stats sample for THIS
//! WHEP session to `POST /ndi/sessions/{session_id}/client-stats`, so a
//! stuttering stage TV is visible server-side (in `GET /ndi/snapshot/{id}`)
//! without physical presence — the exact gap the 2026-09-13 incident exposed.
//!
//! Dedicated (not folded into the ~15s `ndi_beacon` path) for two reasons:
//! the boot-restore E2E needs a fresh sample within ~10s, and this reporter
//! reads the frame stats NON-DESTRUCTIVELY (its own cumulative-count window;
//! `max_present_gap_ms` / `frames_live` read without reset) so it never
//! disturbs the existing beacon's interval accumulators.
//!
//! Fire-and-forget: a failed POST is tolerated silently (no `console.warn`),
//! per the stage's zero-console-noise rule. The one exception is a 404: the
//! server reaped the session (e.g. ICE never connected), so the reporter stops
//! for good instead of logging a `Failed to load resource` error every ~5s.

use std::cell::Cell;
use std::rc::Rc;

use leptos::wasm_bindgen::{closure::Closure, JsCast};
use leptos::web_sys::RtcPeerConnection;
use presenter_api::picture::{Connection, ReportConnection};
use wasm_bindgen_futures::{spawn_local, JsFuture};

use crate::api::call::call;
use crate::api::ApiError;

use super::ndi_beacon::extract_inbound_video;
use super::ndi_frame_stats::FrameStats;
use crate::utils::window::now_ms;

/// Report cadence. ~5s keeps the snapshot fresh (the boot-restore E2E asserts a
/// live sample within ~10s) without adding meaningful load — one small POST per
/// session per interval.
const SESSION_STATS_INTERVAL_MS: i32 = 5_000;

/// Minimum window (ms) for a trustworthy presented-fps figure — below this the
/// frame delta is too small for a stable rate (mirrors `ndi_frame_stats`'s own
/// 1s floor). A tick shorter than this skips the report rather than send noise.
const MIN_FPS_WINDOW_MS: f64 = 1_000.0;

/// Extract the WHEP `session_id` (the last path segment) from a resource URL
/// like `http://host/ndi/whep/<source>/<session_id>` — the value the server
/// keys `POST /ndi/sessions/{session_id}/client-stats` on. Strips any query /
/// fragment first and rejects an empty trailing segment. Pure — host-testable.
pub(crate) fn session_id_from_resource_url(url: &str) -> Option<&str> {
    url.split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .find(|segment| !segment.is_empty())
}

/// Presented frames/s over `[prev_count, count_now]` across `elapsed_ms`, or
/// `None` when the window is shorter than `MIN_FPS_WINDOW_MS` or the count went
/// backwards (a fresh session's counter reset). Pure — host-testable without a
/// clock.
pub(crate) fn session_presented_fps(
    count_now: u32,
    prev_count: u32,
    elapsed_ms: f64,
) -> Option<f64> {
    if elapsed_ms < MIN_FPS_WINDOW_MS || count_now < prev_count {
        return None;
    }
    Some(f64::from(count_now - prev_count) / (elapsed_ms / 1000.0))
}

/// Does the server no longer have this session? Only a 404 says so, and that id
/// never comes back, so every further report would be one more console error.
/// Any other refusal (no NDI library, a busy manager: 503) and an answer that
/// never came say nothing final about the session.
fn is_gone(answer: &Result<(), ApiError>) -> bool {
    answer.as_ref().is_err_and(ApiError::is_not_found)
}

/// Start the ~5s per-session stats reporter. Returns the `setInterval` handle
/// (or `-1`), which the `Watchdog` clears on `stop()`/drop like the health
/// ticker. Reads the frame stats non-destructively so the existing beacon's
/// accumulators are untouched; getStats supplies `framesDecoded` /
/// `jitterBufferMs`, this session's own count window supplies `presentedFps`.
/// Stops posting for good after the first 404 (the session is gone).
pub(crate) fn start_session_stats_reporter(
    pc: &RtcPeerConnection,
    session_id: String,
    stats: &Rc<FrameStats>,
    active: &Rc<Cell<bool>>,
) -> i32 {
    let pc = pc.clone();
    let stats = Rc::clone(stats);
    let active = Rc::clone(active);
    // This reporter's OWN presented-fps window: (last cumulative count, last ts).
    let window: Rc<Cell<(u32, f64)>> = Rc::new(Cell::new((stats.frames_presented.get(), now_ms())));
    // Set once the server answers 404: the session was reaped, never post again.
    let gone = Rc::new(Cell::new(false));
    let cb = Closure::<dyn FnMut()>::new(move || {
        if !active.get() || gone.get() {
            return;
        }
        let now = now_ms();
        let count_now = stats.frames_presented.get();
        let (prev_count, prev_ts) = window.get();
        let Some(presented_fps) = session_presented_fps(count_now, prev_count, now - prev_ts)
        else {
            return;
        };
        window.set((count_now, now));
        // Non-destructive reads — never reset the shared accumulators / cell.
        let max_present_gap_ms = stats.max_present_gap_ms.get();
        let frames_live = stats.frames_live.get();
        let pc = pc.clone();
        let session_id = session_id.clone();
        let gone = Rc::clone(&gone);
        spawn_local(async move {
            if let Ok(report) = JsFuture::from(pc.get_stats()).await {
                let inbound = extract_inbound_video(&report);
                let connection = Connection {
                    presented_fps,
                    max_present_gap_ms,
                    jitter_buffer_ms: inbound.jitter_buffer_ms,
                    frames_decoded: inbound.frames_decoded.unwrap_or(0.0),
                    frames_live,
                };
                // An earlier POST's 404 may have landed during the getStats await.
                if gone.get() {
                    return;
                }
                let answer = call(ReportConnection, session_id.clone(), connection).await;
                // `replace` keeps the log to one line even if two POSTs race.
                if is_gone(&answer) && !gone.replace(true) {
                    leptos::logging::log!(
                        "ndi session stats: session {session_id} gone (404), reporter stopped"
                    );
                }
            }
        });
    });
    let handle = leptos::web_sys::window()
        .and_then(|window| {
            window
                .set_interval_with_callback_and_timeout_and_arguments_0(
                    cb.as_ref().unchecked_ref(),
                    SESSION_STATS_INTERVAL_MS,
                )
                .ok()
        })
        .unwrap_or(-1);
    cb.forget();
    handle
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_is_the_last_path_segment() {
        assert_eq!(
            session_id_from_resource_url("http://10.77.9.205/ndi/whep/cam1/abc-123"),
            Some("abc-123")
        );
        assert_eq!(
            session_id_from_resource_url("/ndi/whep/cam1/xyz"),
            Some("xyz")
        );
    }

    #[test]
    fn session_id_strips_query_and_trailing_slash() {
        assert_eq!(
            session_id_from_resource_url("http://h/ndi/whep/s/sess-9?foo=1"),
            Some("sess-9")
        );
        assert_eq!(
            session_id_from_resource_url("http://h/ndi/whep/s/sess-9/"),
            Some("sess-9"),
            "an empty trailing segment must be skipped"
        );
    }

    #[test]
    fn presented_fps_over_a_real_window() {
        // 150 frames over 5s = 30fps.
        assert_eq!(session_presented_fps(150, 0, 5_000.0), Some(30.0));
        // 30 frames over 1s = 30fps.
        assert_eq!(session_presented_fps(180, 150, 1_000.0), Some(30.0));
    }

    #[test]
    fn presented_fps_none_for_a_too_short_window() {
        assert_eq!(
            session_presented_fps(150, 100, 500.0),
            None,
            "a sub-1s window is too short for a stable rate"
        );
    }

    #[test]
    fn presented_fps_none_when_the_counter_reset() {
        assert_eq!(
            session_presented_fps(5, 200, 5_000.0),
            None,
            "a fresh session's reset counter must not report a negative-delta fps"
        );
    }

    #[test]
    fn a_404_means_the_session_is_gone_so_reporting_stops() {
        let reaped = "NDI session not found".to_string();
        assert!(is_gone(&Err(ApiError::Refused(404, reaped))));
        assert!(is_gone(&Err(ApiError::Status(404, String::new()))));
    }

    #[test]
    fn a_stored_report_and_every_other_refusal_keep_reporting() {
        assert!(!is_gone(&Ok(())));
        for status in [400, 429, 500, 502, 503] {
            let refused = Err(ApiError::Refused(status, "busy".to_string()));
            assert!(!is_gone(&refused), "{status} does not say it is gone");
        }
    }
}
