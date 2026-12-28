use leptos::prelude::*;
use presenter_core::{LiveEvent, StageDisplaySnapshot};
use wasm_bindgen::prelude::*;

use crate::components::stage::{
    api_ambient::ApiAmbient, api_stage::ApiStage, bible_layout::BibleLayout,
    fulltext_layout::FulltextLayout, ndi_fullscreen::NdiFullscreen, preach_layout::PreachLayout,
    timer_layout::TimerLayout, worship_pp::WorshipPp, worship_snv::WorshipSnv,
};
use crate::live::display;
use crate::state::stage::{StageContext, StageHealth, StageHealthReading};
use crate::utils::autofit::provide_measuring;
use crate::utils::window::set_global;

/// Until the server says which layout the displays have.
const FIRST_LAYOUT: &str = "worship-snv";

#[component]
pub fn StagePage() -> impl IntoView {
    if let Some(body) = crate::utils::window::document_body() {
        let _ = body.set_attribute("class", "stage");
    }

    // #460: a preview mirror (`/stage?preview=1`, embedded in the operator
    // header) is a small passive snapshot of the stage, NOT a real display —
    // it must not grab a screen wake lock (that's for the operator's own
    // screen, and the redundant request just logs a permissions warning in
    // the iframe). Detect preview mode once and skip the wake lock for it.
    let preview = crate::utils::window::url_flag_enabled("preview");

    // Keep the TV screen awake for the whole service (issue #402). Acquires a
    // screen wake lock now and re-acquires it on every visibilitychange back
    // to visible (the browser auto-releases the lock when the page hides).
    if !preview {
        crate::components::stage::wake_lock::start_wake_lock_guard();
    }

    let ctx = StageContext::of_a_display();
    provide_context(ctx.clone());

    // Test hook (#479): drive the stage-side video-latency readout
    // deterministically from the E2E without a live NDI pipeline (the
    // GitHub-hosted e2e lane has no NDI source/GPU). Accepts a number (ms) to
    // show "video · N ms", or null/undefined to clear it. In production this
    // global is simply never called — the real value is written per-frame by
    // `NdiVideo`'s rVFC observer.
    {
        let video_latency = ctx.video_latency_ms;
        let setter = Closure::wrap(Box::new(move |v: JsValue| match v.as_f64() {
            Some(ms) => video_latency.set(Some(ms)),
            None => video_latency.set(None),
        }) as Box<dyn Fn(JsValue)>);
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__presenterStageSetVideoLatency"),
            setter.as_ref(),
        );
        setter.forget();
    }

    // Test hook (#523): drive the per-display dropped-frame + freeze counters
    // deterministically from the E2E without a live NDI/GPU pipeline (getStats
    // beacons need a real WebRTC connection). Accepts two numbers (dropped,
    // freeze) — the SAME pair the getStats beacon writes — or null/null to
    // clear. In production this global is simply never called.
    {
        let dropped_frames = ctx.dropped_frames;
        let setter = Closure::wrap(Box::new(move |dropped: JsValue, freeze: JsValue| {
            match (dropped.as_f64(), freeze.as_f64()) {
                (Some(d), Some(f)) => dropped_frames.set(Some((d as u32, f as u32))),
                _ => dropped_frames.set(None),
            }
        }) as Box<dyn Fn(JsValue, JsValue)>);
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__presenterStageSetDroppedFrames"),
            setter.as_ref(),
        );
        setter.forget();
    }

    // Test hook (#532): drive the recent-window stage-health verdict
    // deterministically from the E2E without a live NDI/GPU pipeline (the
    // classifier normally runs off real beacon-interval accumulators).
    // Accepts a state string ("good"|"degraded"|"bad") + the recent-fps
    // number it was derived from — the SAME reading the beacon-driven
    // classifier writes — or null/null to clear. In production this global
    // is simply never called.
    {
        let stage_health = ctx.stage_health;
        let setter = Closure::wrap(Box::new(move |state: JsValue, fps: JsValue| {
            let reading = match (state.as_string().as_deref(), fps.as_f64()) {
                (Some("good"), Some(fps)) => Some(StageHealthReading {
                    state: StageHealth::Good,
                    fps,
                }),
                (Some("degraded"), Some(fps)) => Some(StageHealthReading {
                    state: StageHealth::Degraded,
                    fps,
                }),
                (Some("bad"), Some(fps)) => Some(StageHealthReading {
                    state: StageHealth::Bad,
                    fps,
                }),
                _ => None,
            };
            stage_health.set(reading);
        }) as Box<dyn Fn(JsValue, JsValue)>);
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__presenterStageSetHealth"),
            setter.as_ref(),
        );
        setter.forget();
    }

    // Test hook (#500): drive the "frames are presenting" flag deterministically
    // from the E2E without a live NDI/GPU pipeline (the GitHub-hosted e2e lane
    // has neither). Accepts a boolean — the SAME signal the rVFC observer /
    // proxy write per frame — so a spec can simulate frames flowing while the
    // status is still a stale `connecting` and assert the neutral cover drops.
    // In production this global is simply never called.
    {
        let frames_live = ctx.ndi_frames_live;
        let setter = Closure::wrap(Box::new(move |v: JsValue| {
            frames_live.set(v.as_bool().unwrap_or(false));
        }) as Box<dyn Fn(JsValue)>);
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__presenterStageSetNdiFramesLive"),
            setter.as_ref(),
        );
        setter.forget();
    }

    // Test hook (#512): drive the "NDI source active" flag deterministically from
    // the E2E without a real NDI source. `ndi_active` gates the server→display
    // latency readout's visibility (shown whenever NDI is the active source; the
    // value is a number or honest "n/a"). Accepts a boolean. Production never calls
    // this — `ndi_active` is set from the live stage snapshot.
    {
        let ndi_active = ctx.ndi_active;
        let setter = Closure::wrap(Box::new(move |v: JsValue| {
            ndi_active.set(v.as_bool().unwrap_or(false));
        }) as Box<dyn Fn(JsValue)>);
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__presenterStageSetNdiActive"),
            setter.as_ref(),
        );
        setter.forget();
    }

    // Test/diagnostic hook (#510 T3): read-only getter for the browser<->server
    // pipeline-clock offset estimate. Returns `{offsetMs, rttMs}` once a
    // fresh, low-RTT NTP-style round trip against `/ndi/time` has landed, or
    // `null` before the first sample / once it ages out (honest `n/a` — see
    // `ndi_clock_offset`'s trust predicate). A later ticket (#512, T4) will
    // read the SAME `ctx.clock_offset` signal to build the true server→display
    // latency metric; in production this getter is simply never called.
    {
        let clock_offset = ctx.clock_offset;
        let getter = Closure::wrap(Box::new(move || -> JsValue {
            match clock_offset.get_untracked() {
                Some((offset_ms, rtt_ms)) => {
                    let obj = js_sys::Object::new();
                    let _ = js_sys::Reflect::set(
                        &obj,
                        &"offsetMs".into(),
                        &JsValue::from_f64(offset_ms),
                    );
                    let _ = js_sys::Reflect::set(&obj, &"rttMs".into(), &JsValue::from_f64(rtt_ms));
                    obj.into()
                }
                None => JsValue::NULL,
            }
        }) as Box<dyn Fn() -> JsValue>);
        let _ = js_sys::Reflect::set(
            &js_sys::global(),
            &JsValue::from_str("__presenterStageClockOffset"),
            getter.as_ref(),
        );
        getter.forget();
    }

    let layout = Memo::new({
        let snapshot = ctx.snapshot;
        move |_| snapshot.with(|picture| layout_of(picture.as_ref()))
    });
    let heard = {
        let ctx = ctx.clone();
        move |event: LiveEvent| {
            ctx.on_now.take(&event);
            take_video(&ctx, &event);
        }
    };
    provide_measuring();
    provide_context(display::open(
        ctx.client_id.clone(),
        move || layout.get_untracked(),
        heard,
    ));

    // Sync body attributes for E2E test compatibility
    {
        let verse = ctx.on_now.verse;
        Effect::new(move |_| {
            if let Some(body) = crate::utils::window::document_body() {
                let active = if verse.with(Option::is_some) {
                    "true"
                } else {
                    "false"
                };
                let _ = body.set_attribute("data-bible-active", active);
            }
        });
    }
    Effect::new(move |_| {
        let code = layout.get();
        set_global("__presenterStageLayout", &code);
        if let Some(body) = crate::utils::window::document_body() {
            let _ = body.set_attribute("data-layout-code", &code);
        }
    });

    move || match layout.get().as_str() {
        "worship-pp" => view! { <WorshipPp /> }.into_any(),
        "timer" => view! { <TimerLayout /> }.into_any(),
        "preach" => view! { <PreachLayout /> }.into_any(),
        "ndi-fullscreen" => view! { <NdiFullscreen /> }.into_any(),
        "bible" => view! { <BibleLayout /> }.into_any(),
        "fulltext" => view! { <FulltextLayout /> }.into_any(),
        "api" => view! { <ApiStage /> }.into_any(),
        // #799: API lyrics over fullscreen NDI/CG video + the status bar.
        "api-ambient" => view! { <ApiAmbient /> }.into_any(),
        _ => view! { <WorshipSnv /> }.into_any(),
    }
}

/// A display shows the layout of the picture it was given last, so the two
/// never differ.
fn layout_of(picture: Option<&StageDisplaySnapshot>) -> String {
    match picture {
        Some(picture) => picture.layout.code.clone(),
        None => FIRST_LAYOUT.to_string(),
    }
}

/// What the server says of the video source.
fn take_video(ctx: &StageContext, event: &LiveEvent) {
    match event {
        LiveEvent::NdiSourceActivated { source_id, .. } => {
            let current = ctx.ndi_active_source_id.get_untracked();
            let resets_gate = ndi_activation_resets_gate(source_id, current.as_deref());
            ctx.ndi_active.set(true);
            ctx.ndi_active_source_id.set(Some(source_id.clone()));
            if resets_gate {
                // Without a word of the server on the source, the page says that
                // it connects until the first frame is decoded (#448, #500).
                ctx.ndi_status.set("connecting".to_string());
                ctx.ndi_frames_live.set(false);
            }
        }
        LiveEvent::NdiSourceDeactivated => {
            ctx.ndi_active.set(false);
            ctx.ndi_active_source_id.set(None);
            ctx.ndi_status.set(String::new());
            ctx.ndi_frames_live.set(false);
        }
        LiveEvent::NdiConnectionStatus { status } => ctx.ndi_status.set(status.clone()),
        _ => {}
    }
}

/// #757: Decide whether a `NdiSourceActivated` live event should RESET the NDI
/// gate signals (`ndi_status`→"connecting", `ndi_frames_live`→false). Resetting
/// is correct ONLY for a NEW/changed source: a same-source re-activation (the
/// operator pressing "zapnúť NDI" on the already-active source) must NOT touch
/// the frames gate, because the WHEP pipeline never stopped — the per-session
/// `FrameStats.frames_live` Cell is still `true`, so `mark_frames_live` would
/// never re-emit `true` and the shared `ndi_frames_live` signal would stay
/// `false` forever, leaving the `<video>` stuck `stage-ndi-video--dormant`
/// (opacity:0) while frames flow. A page that connected again is told the
/// source again too, and its video never stopped.
fn ndi_activation_resets_gate(incoming_id: &str, current_id: Option<&str>) -> bool {
    current_id != Some(incoming_id)
}

#[cfg(test)]
mod tests {
    use super::{layout_of, ndi_activation_resets_gate};

    // ─────────────────────────────────────────────────────────────────────
    // #757 — the `NdiSourceActivated` handler must reset the neutral-cover /
    // frames gate ONLY when the source actually CHANGED. A same-source
    // re-activation (the operator re-pressing "zapnúť NDI") must leave the
    // live frames gate alone, or the desync in `mark_frames_live` leaves the
    // <video> stuck `stage-ndi-video--dormant` while frames keep presenting.
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn a_display_without_a_picture_has_the_first_layout() {
        assert_eq!(layout_of(None), "worship-snv");
    }

    #[test]
    fn same_source_reactivation_does_not_reset_the_gate() {
        // The regression: re-activating the ALREADY-active source must NOT
        // reset the frames gate.
        assert!(!ndi_activation_resets_gate("src-1", Some("src-1")));
    }

    #[test]
    fn changed_source_resets_the_gate() {
        // A different active source is genuinely new → reset (neutral cover
        // until the new WHEP video decodes).
        assert!(ndi_activation_resets_gate("src-2", Some("src-1")));
    }

    #[test]
    fn first_activation_from_none_resets_the_gate() {
        // No prior source (fresh page load / first activation) → reset.
        assert!(ndi_activation_resets_gate("src-1", None));
    }
}
