---
paths:
  - "crates/presenter-ui/src/pages/stage.rs"
  - "crates/presenter-ui/src/pages/stage_events.rs"
  - "crates/presenter-ui/src/components/stage/ndi_frame_stats.rs"
  - "crates/presenter-ui/src/components/stage/ndi_health_ticker.rs"
  - "crates/presenter-ui/src/components/stage/ndi_video.rs"
  - "crates/presenter-ui/src/components/stage/ndi_session_stats.rs"
  - "crates/presenter-ui/src/components/stage/ndi_watchdog.rs"
  - "crates/presenter-ui/src/components/stage/ndi_half_rate.rs"
---

# `ndi_frames_live` — the per-session Cell vs shared-signal desync (#757, #732, #500)

The stage "are NDI frames presenting?" state lives in TWO places that MUST stay in sync:

1. **The shared reactive signal** `StageContext::ndi_frames_live: RwSignal<bool>` — what the UI
   binds to. Since #732 the `<video>`'s `stage-ndi-video--dormant` (opacity:0) class is
   `move || !ndi_frames_live.get()` (`ndi_video.rs`), so a stuck-`false` signal HIDES live video.
2. **The per-session `FrameStats.frames_live: Cell<bool>`** (`ndi_frame_stats.rs`) — the
   last-EMITTED state. `mark_frames_live` writes the shared signal `true` ONLY on the Cell's
   `false→true` transition (so the rVFC observer doesn't churn the signal ~30×/s), and
   `refresh_frames_live_staleness` writes `false` ONLY on the `true→false` staleness transition.

**The trap:** any code that writes the SHARED signal `false` directly — WITHOUT also resetting the
per-session Cell — creates a permanent desync. The Cell is still `true` (frames never stopped), so
`mark_frames_live` sees no transition and NEVER re-emits `true`. The shared signal stays `false`
forever → the video is hidden while frames flow. #757 was exactly this: the `NdiSourceActivated`
handler (then in `stage.rs`, now `pages/stage_events.rs::apply_stage_event`, #793) unconditionally did `ndi_frames_live.set(false)` on EVERY activation, so
re-activating the already-active source (operator "zapnúť NDI") stuck the stage TV black.

**Rules when touching this state:**

- **A same-value / same-source re-activation must NOT reset the gate.** The `NdiSourceActivated`
  handler guards with `ndi_activation_resets_gate(incoming, current)` (== `sync_ndi_source_state`'s
  `ndi_active_source_id != id` guard) — reset the neutral cover / frames gate ONLY when the source
  genuinely CHANGED (or was `None`). A fresh/changed source legitimately resets (no frames yet);
  a same-source re-activation leaves the live gate alone.
- **Never write the shared `ndi_frames_live` signal directly `false` while frames may be flowing**
  unless you ALSO reset `FrameStats.frames_live` to `false`. If you can't reach the Cell (it's
  per-`NdiVideo`-session), don't touch the shared signal — let the frame path / staleness ticker
  own it.
- **Defense-in-depth already exists:** the 1s health ticker calls
  `reassert_frames_live_if_desynced` (decided by pure `should_reassert_frames_live`), which
  re-emits `true` on the EXACT desync signature — **per-session Cell `true` (a frame HAS
  presented) + frames fresh (`!frames_are_stale`) + shared signal reads `false`**. It reads the
  shared signal via the `FramesLiveReader` (`StageSignalSetters.frames_live_read`, an untracked
  `get_untracked()` poll — a poll, NOT a subscription). So a stray desync self-heals within ~1s —
  but that is a SAFETY NET, not a licence to write the shared signal false carelessly.
  **The `cell_live` gate is load-bearing (was the #757-review 🔴):** without it, a fresh session
  that has NOT yet decoded a frame (Cell `false`, `last_frame_at` seeded to install time so frames
  read "fresh" for the first ~1s, shared reset `false` by `Watchdog::install`'s #500 reset) would
  false-heal on tick 1 and drop the #500/#448 neutral "Connecting…" cover over a bare frameless
  `<video>`. Never re-assert unless a frame has actually presented (Cell `true`).

**Testing pattern (presenter-ui is host-tested via `cargo test --lib` in the crate dir):**
keep the DECISION pure and clock-free (`ndi_activation_resets_gate`, `should_reassert_frames_live`)
so it is host-unit-testable; the clock-reading wiring (`reassert_frames_live_if_desynced`, which
calls `now_ms()`) is exercised only in WASM/E2E — the same pure-core / clock-wired split as
`frames_are_stale` (tested) vs `refresh_frames_live_staleness` (not). `now_ms()` calls
`js_sys::Date::now()` on host and panics, so a host test must never call it. The end-to-end guard
is `ndi-webrtc-synthetic.spec.ts` "keeps NDI video revealed after re-activating the ALREADY-active
source" — real frames flowing, POST activate the SAME source, then SAMPLE the dormant class on every
poll ACROSS the frame-advance settle window (frame advance is the settle signal, not a sleep) and
fail if `stage-ndi-video--dormant` is EVER observed. Sampling the whole window (not just the end
state via a trailing `.not.toHaveClass`, which retries until absent) is what catches BOTH the
permanent stuck-dormant (original bug) AND a transient ~1s blink from a layer-1-guard-only
regression that the layer-2 ticker would otherwise heal before an end-state check samples.

## Per-session client-stats reporter: stop on 404 (2026-10-10)

`ndi_session_stats::start_session_stats_reporter` POSTs `/ndi/sessions/{id}/client-stats` every
~5 s while the watchdog is `active`. When a WHEP session's ICE never connects, the server reaps
the session while the client still waits on it (up to the 61 s last-resort reload). Every POST then
answers 404, and Chrome logs `Failed to load resource … 404` for EACH one, no matter that the code
swallows the result (13 console errors seen on SNV `/ui/operator`). A beacon aimed at a
server-owned resource must READ the status: `keep_reporting_after(Some(404)) == false` sets the
reporter's `gone` flag, leaving at most one console error per dead session. 503 (no NDI SDK), other
statuses and network errors keep reporting.

A client that stops for good on 404 makes 404 a CONTRACT on the server: it may mean ONLY "this
session is gone". `record_client_stats` used to answer `SessionNotFound` (→ 404) also when its
200 ms `active` lock wait expired — e.g. a source switch, where `retain_only_active` tears the old
pipeline down under the lock — which silently killed a healthy TV's stats for its whole session.
It now waits up to 2 s for the lock (not a probe; a Busy 503 is itself one console error) and
then returns `NdiSessionError::Busy` (→ 503, `client_stats_error` in `router/integrations/ndi.rs`;
every refusal except `SessionNotFound` is 503), seam `clone_active_pipelines` tested against a
held bare map. The wiring (one POST per session, then silence) is pinned by the 404-routed Test 8b
in `ndi-webrtc-synthetic.spec.ts`; the reporter also re-checks `gone` after the `getStats` await,
right before the POST.

## Half-rate session restart (#1021, interim — root cause still open)

Some WHEP sessions on the PP Sharp TV (Android 11 WebView) receive ~30 fps but decode ~16 and drop
the rest; a new session is usually fine. `ndi_half_rate.rs` samples `getStats()` every ~2 s per
session (its own interval, cleared by `Watchdog::stop` like the ticker). Pure core: after the first
presented frame + 5 s settle, an UNBROKEN 10 s run of intervals with decoded < 70 % of the expected
rate (max of `framesReceived` and decoded + dropped per second) AND >= 30 % dropped (offered
>= 10 fps; a stall or trickle is not judged) trips it. It then reconnects through the SAME
`on_failure` as the frame watchdog (no page reload, never a profile flip), at most 3 times per
`<NdiVideo>` mount with 0 / 30 / 120 s back-off; a session good for 5 min refills the budget. Each
restart POSTs `reconnectReason` to `/ndi/client-stats`, which the server logs as ONE WARN line
`NDI stage display restarts a half-rate WHEP session (#1021)` instead of the INFO beacon. Remove it
when #1021's root cause is fixed.
