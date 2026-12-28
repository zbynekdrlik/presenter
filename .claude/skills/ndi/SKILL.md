---
name: presenter-ndi
description: >
  NDI pipeline architecture, SDK setup, WebRTC testing, and debugging for the presenter project.
  Use when working on NDI stage display, WebRTC fanout, or debugging NDI video issues.
triggers:
  - NDI
  - WebRTC
  - stage display
  - nvh264enc
  - gstreamer
  - StreamProducer
---

# Presenter NDI Skill

## SDK Setup

- **Presenter receives with our own library, nstack** (private repo `zbynekdrlik/nstack`). `scripts/deploy/nstack_pin.json`
  names the version and its sum; `scripts/deploy/nstack.sh` puts it into `/usr/lib/nstack/libndi.so.6` of SNV, PP and dev
  before the service is swapped. The NDI lane of the pipeline and `ndi-latency.yml` fetch the same pin, so a new version
  is tested before a hall gets it. The runner on dev2 reads the private releases with its own `gh` login.
- **New version:** `version` and `sha256` (the release's `libnstack.so.sha256`) in the pin, push to dev, then
  `ndi-latency.yml`. Never below 0.5.4: an older one that joins a sender on Windows can stop it for a second, for
  everybody (nstack#31).
- **Way back:** the previous pin and `nstack.sh install <host>`, `docs/ops/runbook.md` "NDI Runtime". A rollback of
  presenter's binary leaves the library as it is.
- **It never uses the Dante network:** `NSTACK_KEEP_OFF=10.77.7.0/24`, beside `DANTE_SUBNET` in the drop-in
  `dante-subnet.conf` (dev: in the unit). Presenter runs in `dleg.slice`, so the Dante filter of the PC would let NDI
  through. No `ndi-config.v1.json`: an address in its `adapters.allowed` closes NDI when the router gives another one.
- Proof in the journal after a start: `loaded NDI library from /usr/lib/nstack/libndi.so.6`, `nstack <version>` and
  `NSTACK_KEEP_OFF: nothing goes over …`.
- `NDI_RUNTIME_DIR_V6` names the folder, and no other place is searched: finding the sources (`ndi_sdk.rs`) and
  receiving (gst-plugin-ndi) then always run on the same library.
- The closed SDK (`/usr/lib/ndi`) is only on dev2, for the test sender, because the senders in the halls run on it.
- `avahi-daemon` must run: the closed SDK's sender announces itself through it.

## Per-Consumer Pipeline Architecture

Since 0.4.109/0.4.110, NDI→stage fanout uses the gst-plugin-rs `webrtcsink` recipe:
encoder pipeline ends in `appsink` wrapped by `gstreamer_utils::StreamProducer`; each WHEP
consumer gets its OWN fresh `appsrc → rtph264pay → webrtcbin` pipeline on the encoder's
clock+base_time. Code: `crates/presenter-ndi/src/pipeline/consumers.rs`.

### 3 Load-Bearing Invariants (do NOT simplify away)

1. `StreamProducer::configure_consumer(&appsrc)` BEFORE pipeline goes PLAYING — basesrc latches
   `is-live` at PAUSED→PLAYING; flipping it later parks the task forever.
2. Per-consumer-pipeline bus watch MUST service `Latency` messages with `recalculate_latency()`
   — webrtcbin builds transports DURING negotiation.
3. `await_media_caps()` (waits for ssrc caps on webrtcbin sink pad) MUST run before create-answer,
   else the answer lacks `a=ssrc` and the browser drops all RTP (transport bytes climb,
   inbound-rtp stays 0).

### Low-Latency Invariants (PR #378 — also do NOT simplify away)

4. `ndisrc timestamp-mode=receive-time` — Auto mode couples PTS to Resolume's clock with drift
   correction via DISCONT → "lag builds then jumps". **The receive-time PTS reaches the consumers
   only through an encoder that KEEPS the input PTS** (x264enc on CI, NVENC on dev2, vah264enc
   ≥ 1.26). Prod's vah264enc **1.24.2** replaces it with a frame counter — see invariant 9 and the
   #854 chapter below. So "receive-time removes drift" was never true on prod.
5. `StreamProducer::with(.., ProducerSettings { sync: false })` — default sync=true holds every
   encoded frame to its clock deadline (~40ms).
6. GOP **60** (2 s @30fps; since 0dd403d5, 2026-06-15 — PR #378 had 240) + `request_keyframe()`
   (upstream ForceKeyUnit) on consumer join — GOP 30 caused 1s IDR pulses; a GOP longer than the
   join tolerance REQUIRES the join keyframe. Locked by `pipeline_tuning_properties_are_low_latency`.
7. **Encoder pinned to `constrained-baseline` H264 (capsfilter "profile_caps")** — High profile
   (encoder default) is rejected by strict TV HW decoders (Vestel sd2-4, 1GB RAM):
   Chromium falls back to NullVideoDecoder → black while RTP flows + endless watchdog reconnect.
   Diagnostic: logcat `NullVideoDecoder doesn't support decoding` + server sessions with
   `buffers_pushed>0` deleted every 10-30s.
8. Stage UI sets `jitterBufferTarget=0` + `playoutDelayHint=0` per receiver.
9. **Shared-encoder timestamp guard (#854)** — a pad probe on the encoder `src` pad
   (`pipeline/encoder_timing.rs`, installed by `build.rs::install_timing_probes`) guarantees no
   guarded frame leaves the encoder stamped more than **D = 50 ms** (`TIMESTAMP_DEADBAND_MS`)
   later than the pipeline clock; only the part of a lead above D is pulled back (the correction
   only grows while the timeline is continuous; a backward re-anchor can make it negative). It is
   an exact identity on PTS-preserving encoders and whenever the lead stays under D. On SNV
   (vah264enc 1.24 too, ≈ 0 ppm) that is most pipelines; a pipeline that starts with a late first
   frame above D or an NDI burst gets its constant start-up lead cut to D once (cadence
   unchanged, less latency), and a positive drift on a long-lived pipeline is capped like PP. On
   PP it caps the drift lead at D. **Do not remove it**; on prod it is the fix. Rules for touching
   it: `.claude/rules/ndi-encoder-timestamps.md`.

### GStreamer Tee Fanout Rule

Link the consumer branch (tee→queue→…) while it is still NULL, THEN `sync_state_with_parent()`
to PLAYING, so the tee's sticky events (caps/segment) propagate during the transition. Linking
AFTER the branch is already PLAYING → the new pad never forwards a buffer (connected, but black).

### Dev Deploy Wipes video_sources

Every `deploy-dev` run intentionally replaces dev DB with prod snapshot, then DELETEs
`video_sources` and `android_stage_displays`. **This is by design, not data loss.** To test NDI
on dev after deploy: `POST /integrations/video-sources {"ndiName":"RESOLUME-SNV (SP-live)"}`
then activate. Audit table is `video_source` (singular).

**The NDI name is a video source's ONLY identity (#789).** No `label` in the model, the API
DTOs or the settings UI; an old body that still sends `label` is accepted and the label
ignored (no `deny_unknown_fields`). The legacy `video_sources.label` column (NOT NULL) stays
in the schema — the repository writes it as `ndi_name` and never reads it; `list` orders by
`ndi_name`. Display splits `MACHINE (Source)` via `presenter_core::ndi_name_parts` (source
bold + PC secondary); the settings card adds a source by clicking a discovered name
(`[data-role="ndi-discovered-name"][data-ndi-name=…]`) or typing it. `LiveEvent::NdiSourceActivated`
carries `{source_id, ndi_name}` only.

## WebRTC Testing / Debugging

### Exercising a REAL Ok(Connected(_)) WHEP Session With No NDI Hardware (#670)

The default GitHub-hosted `e2e` lane has no NDI SDK, so `/ndi/whep/<id>` always answers 503/204
and `connect_whep()` (`ndi_video.rs`) never reaches `Ok(ConnectOutcome::Connected(_))` for real —
the NDI tests on this lane stay at the "not-producing placeholder" level. A test that needs a real
picture belongs to `ndi-webrtc-synthetic.spec.ts`, never behind a `test.skip()` here: nine such tests
never ran once (#1142). To test logic that only runs on a genuine Connected
session (e.g. per-reconnect state, teardown/dispose paths) WITHOUT needing the `@synthetic-ndi`
self-hosted GPU lane, mock the WHEP handshake at the network layer with `page.route()` instead of
faking data at the DOM layer:

1. Intercept the WHEP POST and, INSIDE `page.evaluate`, create an ephemeral `RTCPeerConnection` in
   the page, `setRemoteDescription` it with the real offer SDP the client posted, `createAnswer()` +
   `setLocalDescription()`, and hand that REAL Chrome-negotiated answer back as the fulfilled
   201 body (+ a fake `Location` header). Because this "fake server" pc runs in the SAME browser as
   the client, it always speaks a codec/payload-type set the client can actually parse —
   hand-crafting SDP text by hand is unnecessary and fragile by comparison. `setRemoteDescription`
   on the client then genuinely succeeds and `Ok(Connected(_))` fires for real, with ZERO actual
   media flow (no track ever attached server-side) — fine for testing session lifecycle, useless
   for testing decode/frames.
2. To force a DETERMINISTIC reconnect (never wait on real ICE-failure timing — unbounded and
   flaky), patch `RTCPeerConnection.prototype.oniceconnectionstatechange`'s setter (via
   `page.addInitScript`, walking the prototype chain for the descriptor defensively) to capture
   every `pc` Rust assigns a handler to, into a global array. Then, on demand,
   `Object.defineProperty(pc, "iceConnectionState", { get: () => "failed" })` on the target instance
   and `pc.dispatchEvent(new Event("iceconnectionstatechange"))` — this invokes the SAME real
   listener `install_ice_failure_listener` (`ndi_watchdog.rs`) registered, exactly as a genuine ICE
   failure would, on your own schedule.
3. No `@video-codec`/`@synthetic-ndi` tag needed — since no real media/H264 decode ever happens,
   this runs fine on the default `chromium` project/lane.

Full worked example (net add/remove-listener-count regression test, reused the #637
`EventTarget.prototype` instrumentation shape): `tests/e2e/stage-ndi-pagehide-teardown.spec.ts`.

### Codec: Use Real Chrome, Not Playwright Chromium

Playwright's bundled Chromium has NO H264 (proprietary). Always use real Chrome:
`chromium.launch({ headless:false, channel:'chrome' })` or the `chrome-video` Playwright project
(`@video-codec` tag). CI runner has Chrome at `/usr/bin/google-chrome`.

### Multi-Consumer Testing Requires Different-IP Clients

Two browsers on the same machine produce the same host ICE candidate → 2nd consumer media gets
misrouted → falsely looks like server bug. Use two different-IP clients:
1. Run Chrome on dev1: `--headless=new --remote-debugging-port=9222`
2. SSH-tunnel to dev2: `ssh -L 9222:localhost:9222 dev1`
3. Connect from dev2: `chromium.connectOverCDP('http://localhost:9222')`

### Media Flow Probe

- `getStats framesDecoded/bytesReceived` works headless — reliable.
- `<video>.videoWidth` is unreliable headless — use `xvfb-run` headed + canvas pixel variance.
- Synthetic SMPTE colorbars source (`ndi_test_sender`, name "PRESENTER-TEST") → high pixel
  variance when rendering, ~1 color when black.

### Offer Must Include Audio

A video-ONLY offer is a false guard — the deferred-tee-link bug delivered frames for video-only
but ZERO for video+audio (what every real client sends). Always:
`addTransceiver('video') + addTransceiver('audio')`.

### Debugging "Connected But Black"

Check transport-level `bytesReceived` vs `inbound-rtp`:
- High transport + 0 inbound = SSRC/demux issue
- 0 transport = no RTP sent (latency issue)

### Dev Encoder Note

Dev encoder on dev2 (RTX 5050) is the MODERN `nvcudah264enc`/`nvautogpuh264enc` (#541 — current
drivers reject the legacy `nvh264enc` preset API; `nvh264enc` is used only on hosts with an old
driver). `vah264enc` is NOT registered on this NVIDIA box, and CI's GitHub runners fall back to
`x264enc` — **neither CI nor dev2 runs prod's encoder**, which is why #854 hid for four months.
`GST_PLUGIN_FEATURE_RANK=nvh264enc:NONE` only affects autoplug rank, not `ElementFactory::find`.

**Encoder selection probes LOADABILITY, not name-presence (#443).** `hw_h264_encoder()`
(`presenter-ndi/src/lib.rs`) uses the pure helper `pick_h264_encoder(candidates, can_load)`
with the real probe `|name| ElementFactory::make(name).build().is_ok()` — NOT
`ElementFactory::find(name).is_some()`. Reason: a boot-race registry-cache drift (#333/#339)
can ADVERTISE `nvh264enc` while the plugin can't be instantiated → `find()` returns `Some` but
`make().build()` fails → picking on name-presence chose an unloadable encoder and the pipeline
build (+ the `pipeline::tests` skip-guards keyed on `hw_h264_encoder().is_none()`) failed with
`Failed to load element factory nvh264enc`. **When you need "is element X usable?", always
`make(X).build().is_ok()`, never `find(X).is_some()`.** It's cheap + side-effect-free
(construction only allocates the GObject; hardware opens at the READY transition), so it's safe
even on the 30s NDI-reconnect tick and is intentionally re-probed (un-memoized) so a self-healed
registry resumes without a restart. Diagnose locally with `gst-inspect-1.0 nvh264enc` (→ "No such
element" = not loadable). Unit-test the selection via the pure helper's injected `can_load` closure
— never depend on the machine's live registry.

## Cleanup After NDI/Stage Debug Sessions

After any NDI / stage-display debug session, clean up BEFORE ending:

### What Piles Up (silently, for days)

- **Test senders** `ndi_test_sender` / `ndi_clock_sender` (in `./target/debug/`) — run orphaned
  (PPID 1) at ~35% CPU EACH. `ndi_clock_sender` no longer exists in source (merged into
  `ndi_test_sender`) — any running one is a stale binary.
- **`/tmp` dumps** — `sd[1-4]*.png`, `ndi_*.png`, `*stage*.png`, `*.diff`, `stage-timings-*.log`
  (was 601MB!).
- **Playwright MCP chrome profiles** in `~/.cache/ms-playwright-mcp/` (~100-400MB each) — stale
  once owning Claude session dies.

### Cleanup Recipe

```bash
# Kill test senders by EXACT PID — NEVER pkill -f <binary-path> (kills your own shell)
kill <pid>

# Remove presenter /tmp dumps (leave other projects' files: bakerion/codex/card/torch-cuda)
rm /tmp/sd*.png /tmp/ndi_*.png /tmp/*stage*.png /tmp/*.diff /tmp/stage-timings*.log

# Prune stale playwright profiles (check owner via /proc/<pid>/cwd before deleting)
ls ~/.cache/ms-playwright-mcp/
```

**Map sessions to projects:** `readlink /proc/<pid>/cwd` to find each `claude` session's project.
Never kill another project's live session or its mcp/chrome. The heavy GPU load on dev2
(`backend-inference`, `ffmpeg`, `python3`) is the user's inference job — NOT mess, never touch.

## TURN relay — remote / Tailscale clients (#502)

WebRTC media needs a path the client can reach. The server gathers **LAN host candidates**
(10.77.x); a client off-LAN — OR on-LAN but with a **Tailscale subnet route hijacking 10.77.x
through DERP** — can't reach them → **black preview + reconnect spiral** (NOT the #500 cover bug;
that was the gray overlay). Proven by prod RTCP: affected client lost 519–4005 pkts vs a wired
client's 11. Fix = Cloudflare Realtime TURN relay.

- **Server** reads `PRESENTER_TURN_KEY_ID` + `PRESENTER_TURN_KEY_API_TOKEN` (unset → TURN off,
  LAN-only, unchanged). `crates/presenter-server/src/turn.rs` mints short-lived ICE creds from the
  Cloudflare key (12h cache, 10s mint timeout, 60s failure-throttle, stale-but-valid on error),
  exposed at **`GET /ndi/ice-servers`**.
- **Browser** (`ndi_video.rs`): fetches `/ndi/ice-servers` once/page (re-fetch >6h, before the 24h
  cred TTL), sets them on the `RtcPeerConnection`. `iceTransportPolicy` stays DEFAULT (all) — direct
  wins on LAN (no added latency), relay is the fallback.
- **Server `webrtcbin`** (`consumers.rs`) also gets `turn-server` so BOTH sides have a relay candidate.
- **Secrets:** GitHub Actions secrets `TURN_KEY_ID`/`TURN_KEY_API_TOKEN`; deploy writes a **0600
  root-only EnvironmentFile** `/etc/presenter/turn.env` (NOT a drop-in `Environment=`, which
  `systemctl show` exposes); unit has `EnvironmentFile=-/etc/presenter/turn.env`. NEVER commit values.
  Full setup + the Cloudflare token gotchas (API needs **Calls Read/Write**, NOT "Realtime Admin";
  product must be **activated via dashboard** first) are in local memory `project_cloudflare_turn.md`.

### Verify TURN works (relay-only probe — the definitive check)
On LAN the direct path wins, so TURN is never exercised by a normal load. To PROVE the relay path
carries video, force relay-only with REAL chrome (bundled Chromium has no H264):
```js
const ice = await (await fetch(origin+'/ndi/ice-servers')).json();
const pc = new RTCPeerConnection({ iceServers: ice, iceTransportPolicy: 'relay' }); // RELAY ONLY
// addTransceiver('video',{direction:'recvonly'}) → offer → ICE-gather → POST /ndi/whep/<src> → setRemote
// then getStats(): nominated candidate-pair's localCandidate.candidateType MUST be 'relay',
// inbound-rtp framesDecoded>0, and a canvas pixel-variance of the <video> >~500 (real pixels, not black).
```
Verified 2026-06-29 on prod: `selectedLocalCandidateType=relay`, 256 frames, variance 3875.
(Full script: scratchpad `relay_probe.mjs`.)

## Observability

- `/ndi/snapshot/{id}` — per-session `buffersPushed/Dropped` + `dropRatio` + `pushedFps`
  + `dropRatio30s`/`pushedFps30s` (#768 D3, trailing 30s) + RTCP rtt/jitter/loss, plus a
  per-pipeline aggregate `dropRatio` + `dropRatio30s`/`pushedFps30s`
- `/healthz.ndi_pipelines[]` — per-pipeline `{source_id, state, dropRatio, consumers,
  dropRatio30s, pushedFps30s, timestampLeadMs30s, encoderTimestampCorrectionMs,
  encoderTimestampGuard, driftRebuilds}` (#768; the `*30s` keys added in D3; the last four in
  #854) so an external watchdog can see a degraded fan-out — and its CURRENT health, not diluted
  history — without RTCP get-stats. `dropRatio30s`/`pushedFps30s` are `null` until >=2 in-window
  samples exist (always present as a key — stable schema). #854 keys:
  - `timestampLeadMs30s` — max(output running time − clock) at the producer appsink over the
    trailing 30 s, AFTER the guard. Healthy `<= 50` (the guard's deadband D: a larger lead is
    cut to D); `<= 0` on PTS-preserving encoders (dev2/CI); `null` without frames.
  - `encoderTimestampCorrectionMs` — how far the guard pulled the encoder's own timeline back. On
    PP (vah264enc 1.24, source +48 ppm) it stays 0 until the lead reaches D (~18 min), then grows
    ~173 ms/h: the lead the old code would have held, minus D. **At SNV 0 on most pipelines**; a
    pipeline that started with a lead above D (a late first frame, an NDI burst) shows that lead
    minus D, constant for its lifetime (≈ 150–210 ms after a burst); a positive drift adds
    ≈ ppm × age once the lead passes D. 0 on dev2/CI. Can go NEGATIVE after a source framerate
    rise (the counter rescales backwards and the guard re-anchors).
  - `encoderTimestampGuard` — guard + lead meter installed (`false` = a pad was missing: ERROR log).
  - `driftRebuilds` — drift self-heal rebuilds since process start. Must stay 0; anything else is
    a regression signal (the guard failed).
- `/ndi/snapshot/{id}` also carries `encoderTiming` `{installed, encoderFactory, framesSeen,
  framesPulledBack, framesReanchored, framesUnmeasured, correctionMs, rawLeadLastMs, rawLeadMaxMs,
  leadMs30s:{min,max}}` and per session `link.latenessMs.windowMin/windowMax` (#854)
- Stage UI beacons `getStats` to `POST /ndi/client-stats` every 15s (→ journald)
- Stage ALSO POSTs a compact per-session sample to
  `POST /ndi/sessions/{session_id}/client-stats` every ~5s (#768 D6); the server stores the
  latest on the WHEP session and exposes it in `/ndi/snapshot/{id}` under `sessions[].client`
  `{presentedFps, maxPresentGapMs, jitterBufferMs, framesDecoded, framesLive, ageMs}`

### Reading a stage TV's OWN view without being there (#768 D6)

`/ndi/snapshot` `buffersPushed/dropRatio/pushedFps` are the SERVER's view of the fan-out (what
it fed each consumer). They do NOT show what the TV actually PRESENTED — a frame can be pushed
+ decoded yet reach the screen late (WebView compositor hitch). The `sessions[].client` block
is the DISPLAY's own render-side view, reported by the stage WASM:
```bash
curl -s http://<host>/ndi/snapshot/<source_id> | python3 -c 'import json,sys; \
  [print(s["id"][:8], s.get("client")) for s in json.load(sys.stdin).get("sessions",[])]'
```
`client: null` = that session has not reported yet (or stopped — check `ageMs`: a large/growing
`ageMs` means the display went silent). `presentedFps < ~27` or a high `maxPresentGapMs` with a
healthy server `pushedFps ~30` = the stall is PRESENTATION-side, not the server fan-out. The
session id is the WHEP `Location` header's last path segment; the reporter reads the shared
`FrameStats` non-destructively (its own count window; never resets the 15s beacon accumulators
or the `frames_live` signal — the #757 desync). WASM POSTs are fire-and-forget (a 404 for an
expired session is swallowed, zero console noise).

### Join-time IDR coalescing under reconnect churn (#768 D5)

Each WHEP join forces an IDR on the SHARED encoder (`request_keyframe`, so a fresh consumer
decodes immediately). A TV re-creating its WHEP session every ~24-45s (incident: PP Sharp TV,
13 POST/10 min) would hammer a keyframe per join. `KeyframeThrottle`
(`crates/presenter-ndi/src/pipeline/keyframe_throttle.rs`, pure + unit-tested) coalesces to at
most ONE forced IDR per GOP (2s); a join inside the window rides the next scheduled keyframe
(a `debug!` "join-time IDR coalesced" logs it). The browser-PLI path is unchanged (StreamProducer
forwards force-key-unit internally, not via `request_keyframe`). Note: the incident's 75% DROP is
a SEPARATE mechanism (the encoder frame-counter lead, #854) — keyframe churn is not its cause, so
D5 is a load-reduction, not the drop fix.

### Boot-restore fan-out drop bug — dropRatio + self-heal (#768)

**Symptom (2026-09-13 SNV incident):** the NDI pipeline the service restores
AUTOMATICALLY at startup (`Cameras::restore` → `Turn::start` →
`start_pipeline`) fed every WHEP consumer ~9.5 fps and DROPPED ~75% of encoded frames in
the `StreamProducer`→appsrc bridge, while `/healthz` `state` stayed `"streaming"`. Pattern:
25% pushed = exactly the 500 ms appsrc `max-time` queue out of each 2 s GOP (`key-int-max/
gop-size=60`) — the queue fills, `enough_data` re-arms `needs_keyframe`, the rest of the GOP
is dropped until the next IDR. **A pipeline built by API `deactivate`+`activate` at runtime is
healthy (0 drops, 30 fps); the SAME server code builds both — the only difference is TIMING
(source-live-at-build + hours of encoder uptime before join) and synthetic-vs-real source, NOT
a different build path (both go through `Turn::start` of `presenter-cameras`).**
**Root cause found in #854** (see the chapter below): the shared vah264enc 1.24 output is stamped
by a frame counter that runs ahead of the clock on a fast source; "hours of encoder uptime before
the join" is exactly the time the lead needs to pass 500 ms. A fresh pipeline has no lead.

**Reading the drop ratio (the diagnostic the incident lacked):**
```bash
# per-pipeline, cheap, external-watchdog-friendly (no RTCP get-stats):
curl -s http://<host>/healthz | python3 -c 'import json,sys; \
  [print(p["source_id"], p.get("dropRatio"), p.get("consumers")) for p in json.load(sys.stdin).get("ndi_pipelines",[])]'
# per-consumer detail (dropRatio + pushedFps per session):
curl -s http://<host>/ndi/snapshot/<source_id> | python3 -m json.tool
# CURRENT health (trailing 30s, #768 D3) — what a watchdog should alert on:
curl -s http://<host>/healthz | python3 -c 'import json,sys; \
  [print(p["source_id"], "cum", p.get("dropRatio"), "30s", p.get("dropRatio30s"), "fps30s", p.get("pushedFps30s"), "cons", p.get("consumers")) for p in json.load(sys.stdin).get("ndi_pipelines",[])]'
```
Healthy: `dropRatio ~0.0`, `pushedFps ~30`. Degraded: `dropRatio ~0.75`, `pushedFps ~9.5`.
The plain `drop_ratio`/`pushed_fps` are **cumulative-since-session-join**
(`crates/presenter-ndi/src/pipeline/health.rs`, pure + unit-tested) — right for the
post-deploy self-heal gate (fresh pipeline) but they DILUTE a mid-life episode on a
long-lived pipeline. The **trailing-30s** `dropRatio30s`/`pushedFps30s` (#768 D3,
`crates/presenter-ndi/src/pipeline/health_window.rs`) reflect CURRENT health — use these,
not the cumulative ones, for a mid-life degradation alert (a 6h-healthy pipeline that drops
75% for 5 min reads cumulative ~0.0 but `dropRatio30s ~0.75`). They are sampled READ-DRIVEN
(min-2s spacing) on every `/healthz` + `/ndi/snapshot` read — two samples survive while they
are <= 30s (the window) apart, so a watchdog reads a value while it polls **faster than ~30s**
(the closer it polls, the fuller the window; a `>30s` interval evicts the prior sample and reads
`null`). `null` also means <2 samples yet. The pipeline aggregate folds each
LIVE session's own (monotonic) windowed delta — a consumer leaving never corrupts it.

**Manual remedy (also the automated deploy self-heal):** rebuild the pipeline —
`POST /integrations/video-sources/deactivate`, wait ~4 s, `POST /integrations/video-sources/{id}/activate`.
The 3 deploy workflows do this ONE time automatically when a post-deploy `/healthz` poll shows
`dropRatio > 0.2` with `consumers >= 1` (owner-visible `::error::`, never fails the deploy).

**Root-cause FIX status:** fixed by #854 (the encoder timestamp guard + a guarded drift self-heal
backstop). Never band-aid it by enlarging `max-time` (`no-timeout-band-aids.md`).

**#854 root cause (2026-10-13) — a future-timestamp hold IS possible (the old "structurally
impossible" D2 note was wrong):** the D2 lane-3 reasoning was right up to ndisrc (receive-time PTS =
running time at arrival, consumers share clock + base time) but assumed the ENCODER keeps that PTS.
GStreamer **1.24.2 `vah264enc`** (SNV + PP, Ubuntu 24.04) stamps its output
`pts = start_pts + frame_duration × frame_count` (`gstvah264enc.c:3051`, upstream fixed in 1.26):
- A source slightly faster than its declared rate by THIS server's clock makes that counter run
  ahead of the clock: PP +48 ppm (NTP off, −61…+106 ppm day to day) = **+173 ms per hour**. A
  source framerate drop rescales the counter into a forward jump, a rise into a backward one.
- webrtcbin 1.24 inserts `clocksync sync=TRUE` on every input stream (`gstwebrtcbin.c:5266`), so
  future-stamped buffers are HELD there; the consumer appsrc queue fills, and once the lead passes
  the 500 ms `max-time` every consumer overflows once per 2 s GOP: ~17 frames pushed, the rest
  dropped until the next IDR → broken GOPs (macroblocks), ~2 presented fps on PP SD1.
- Live evidence (PP): `latenessMs.max = −16` for a whole 50-min session (healthy ≈ +33),
  `min` −1532 ms matching the predicted 1518 ms lead, `maxQueueLevelMs` 1466; a headless desktop
  Chrome on the same pipeline degraded identically. The lead resets only on a rebuild — that is
  why a fresh pipeline (deploy, service restart, a source-stall rebuild) is always healthy.
- It is invisible on dev2/CI: their encoders keep the input PTS and the synthetic sender runs on
  the server's own clock (0 ppm). The regression test therefore emulates the frame counter on
  x264enc (`pipeline/tests/encoder_timestamps.rs`).

**The fix (#854):**
- **Guard** (invariant 9): `out = enc_rt − correction`, clamped to clock + D (D = 50 ms) if it would
  lead the clock by more (the correction grows by the excess), converted through the encoder's
  OUTPUT segment (1000 h `time_adjustment`). The decision is committed only after that conversion
  succeeded. Identity on PTS-preserving encoders and whenever the lead stays under D. On SNV
  (vah264enc 1.24, ≈ 0 ppm) the counter anchors on the first frame, so a late first frame or a
  start-up burst is a CONSTANT lead for the pipeline's lifetime (7.–13.10., 104 starts: first frame
  late by 23 ms p50, 38 ms p90, two starts 46–48 ms; 3 starts with a 6–8 frame burst of 199–258 ms).
  Most SNV pipelines stay under D and are untouched. A start-up lead above D is cut to D once, then
  the cadence is unchanged: today clocksync holds every frame of such a pipeline by that lead, so it
  gets ~150–210 ms less latency after a burst (bursts happen before any TV joins). A positive drift
  on a long-lived pipeline also crosses D (at +5 ppm ~2.8 h from a zero lead, ~43 min from the SNV
  identity test's ~37 ms start-up lead) and is capped like PP. The D = 0 first cut (never released
  to prod; it reached the dev instance as v0.4.317, where NVENC made it a no-op) would have pulled
  back SNV's ordinary early frames too (mostly in the first ~20 s after a build) and stopped
  clocksync pacing them, which is why D exists (review, 2026-10-13). On PP the lead is capped at D:
  a clocksync hold of <= 50 ms, ≈ +50 ms latency once the lead reaches D (~18 min), never the queue
  overflow. Deliberately NOT "copy the raw input PTS" (GStreamer 1.26 behaviour): that would hand
  every TV the NDI arrival jitter as RTP timestamps (SNV 11.10. service: worst frame gap per 5 s
  window 36.4 ms p50, 44.7 ms p99, 65 ms max), a risk to the weak SNV TVs' baseline.
- **`futureTimestamps` verdict** on a time-windowed lateness minimum (below).
- **Guarded drift self-heal** (`manager/drift_guard.rs`): on the supervisor's 30 s tick, when the
  lead meter's 30 s MINIMUM lead is >= 300 ms for two consecutive windows OF THE SAME PIPELINE
  (the count is keyed by pipeline generation; a tick on a pipeline younger than 30 s is neutral),
  the pipeline is marked Errored and rebuilt by the normal supervisor path. Recorded only once
  `request_self_heal_rebuild` confirmed it; >= 5 min apart, <= 3 per hour, memory in `NdiManager`.
  Triggered by the pipeline-level lead ONLY — never `dropRatio30s` (join drops and reconnect churn
  would loop rebuilds, the #263 lesson). With the guard working the lead stays <= 50 ms and it
  never fires.

**Verifying on a prod site (read-only):**
```bash
curl -s http://<host>/healthz | jq '.ndi_pipelines[] | {source_id, state, consumers, dropRatio30s,
  timestampLeadMs30s, encoderTimestampCorrectionMs, encoderTimestampGuard, driftRebuilds}'
curl -s http://<host>/ndi/snapshot/<id> | jq '{encoderTiming, s: [.sessions[] | {id,
  dropRatio30s, v: .link.verdict, l: .link.latenessMs, c: .client}]}'
journalctl -u presenter --since -1h | grep -E '#854|ndi_client_stats|NDI pipeline streaming'
```
Expect: guard `true`, lead `<= 50`, `driftRebuilds` 0, consumers `dropRatio30s ≈ 0`, verdict
`healthy`. Read `encoderTiming.rawLeadMaxMs`, `framesPulledBack` and `correctionMs` (plus
`encoderTimestampCorrectionMs` on `/healthz`) TWICE: at ~5 min and again at >= 1 h of pipeline age
(age = time since the LAST `NDI pipeline streaming` INFO line — one per pipeline that reached Streaming,
with `encoder=`, `timestamp_guard=installed|not-installed`, `silent_attempts_before=`; the build-time
`guard installed` / `pipeline built` lines are DEBUG since #858 — or `encoderTiming.framesSeen` ÷ the
source fps). A correction that changes by less than
~20 ms between the reads is the start-up anchor (a late first frame or an NDI burst above D; an
earlier-arriving frame can still shave a few ms off it): expected and harmless. Drift keeps growing
with age, by ≈ ppm × 3.6 ms per hour (≈ 18 ms/h at +5 ppm, ≈ 173 ms/h at +48 ppm): the lead stays
capped at D and the correction shows ≈ ppm × age − D (plus the start-up lead, if the pipeline had
one); when the difference is small, read once more hours later — an anchor stays put, drift keeps
growing. On PP after >= 1 h with a fast source, `encoderTimestampCorrectionMs ≈ ppm × age − 50` (≈
173 ms/h at +48 ppm once the lead passed D) — the direct proof the guard is absorbing the lead; INFO
lines `encoder timeline would be +N ms ahead of the clock — held back to +50 ms (#854)` every ~100
ms of correction growth (on a burst pipeline one such line right after the build). On a slow-source
day the correction stays 0 (the counter falls behind, which was always harmless) — re-check on a
fast day. **SNV passes when:** the guard is installed, `timestampLeadMs30s <= 50`, `driftRebuilds`
0, consumers' `dropRatio30s ≈ 0`, and the per-display presented fps from the `ndi_client_stats`
beacons is at its baseline (LEAP-S1 ≈ 30, Android TVs ≈ 25.1 / 24.8 / 22.9). A non-zero but constant
correction there is a start-up lead, not a failure.

**Receive-time drift note.** On vah264enc 1.24 the consumers' RTP timestamps are the frame counter
(perfectly regular), shifted back by the guard's correction once the lead passed D (on SNV: only
on a pipeline whose start-up lead or drift passed D); a slow source makes the stamps fall
progressively behind real time until a rebuild (existing, harmless). After a GStreamer >= 1.26
upgrade vah264enc keeps the input PTS: the guard becomes an identity and the TVs receive raw
receive-time stamps (NDI arrival jitter) — **re-measure the TVs' beacons at that upgrade.**

**D2b — that discriminator IS now instrumented (#768 D2b): read `sessions[].link.verdict`.**
`ConsumptionLink` exposes only `pushed()`/`dropped()` totals, so the discriminator is measured
from OUR side — a probe on each consumer `appsrc`
(`crates/presenter-ndi/src/pipeline/link_probe.rs`, attached in `build_consumer_pipeline_blocking`).
CRITICAL GOTCHA (#768 review #1): `StreamProducer::add_consumer` installs its OWN `enough-data`
CALLBACK on the consumer appsrc (it increments `dropped()` + posts a `dropped-buffer` message), and
per the GStreamer appsrc contract a slot with a callback NO LONGER emits its signal — so the
overflow count MUST be read from `ConsumptionLink::dropped()` (threaded into `to_snapshot` at
snapshot time), NOT from an `emit-signals` `enough-data` handler (which would stay stuck at 0 and
make `queueOverflow` unreachable). Only `need-data` (the slot `StreamProducer` leaves free) is read
via signal; everything else — DISCONT / keyframe counts, buffer lateness (consumer running-time −
`segment.to_running_time(pts)`, ms — segment-aware since #768 lane 6; see the lateness-anomaly note
below), and appsrc `current-level-time` — comes from a src-pad BUFFER probe, which fires
regardless of callbacks. A pure `classify()` (unit-tested) turns `dropped()` + those into a
`verdict`, surfaced per session in `GET /ndi/snapshot/{id}`:
```bash
curl -s http://<host>/ndi/snapshot/<source_id> | python3 -c 'import json,sys; \
  [print(s["id"], s.get("dropRatio"), json.dumps(s.get("link",{}))) for s in json.load(sys.stdin).get("sessions",[])]'
```
Each `link` block carries `droppedBuffers` (== the session's `buffersDropped`, the ground-truth
overflow count), `needDataEvents`, `discontBuffers`, `keyframeBuffers`, `maxQueueLevelMs`,
`latenessMs:{min,max,last,windowMin,windowMax}` (`window*` = trailing 30 s, #854) and `verdict`.

**`verdict` is a TRAILING-30s WINDOW judgement since #768 lane 7 — NOT since-join cumulative.**
It keys off drops IN THE TRAILING WINDOW (the lane-5 `dropRatio30s` / `HealthWindow`), so an old
join-time drop episode that has aged out of the window reads `healthy`, never a permanent fault.
Read it alongside `dropRatio30s` (the window's own drop ratio) to point the D2 fix WITHOUT re-doing
the math:
- **`healthy`** — no drops in the trailing window (`dropRatio30s == 0.0`), regardless of any
  historical join-time drops. The normal steady state; this link is not the source of any current
  drop. A session hours past its join with `droppedBuffers` in the tens (join drops) still reads
  `healthy` — that is correct.
- **`futureTimestamps`** (#854) — drops in the window while the trailing-30s lateness minimum
  (`latenessMs.windowMin`) was <= −100 ms: forwarded buffers were stamped in the FUTURE, a sync
  element (webrtcbin's clocksync) held them and the queue overflowed. Checked BEFORE both
  `keyframeWait` branches (each such overflow forwards a DISCONT; a session joining a led pipeline
  forwards its first IDR in the future). Cause: the shared encoder's timeline leads the clock —
  read `/healthz` `timestampLeadMs30s` / `encoderTiming`. Calibrated on the segment-aware
  lateness: healthy +5…+40 ms, join transient ≈ +250 ms, PP incident −1532 ms. A lead the guard
  allows (<= D = 50 ms) reads at most −50 ms, so it never trips the −100 ms threshold.
- **`keyframeWait`** — drops in the window while the session was still pre-first-IDR
  (`keyframeBuffers <= 1`) OR a DISCONT landed within the window: forwarding was IDR-gated (the
  producer re-armed `needs_keyframe` and resumed at a keyframe). Points at producer keyframe cadence
  / re-arm behaviour or a source glitch, NOT queue overflow. A fresh join whose join drops are still
  in the window reads `keyframeWait` (or `unknown` while its discont window fills) — never
  `queueOverflow`.
- **`queueOverflow`** — drops in the window AFTER the first keyframe, with POSITIVELY no DISCONT in
  the window (its discont window has >= 2 samples and did not climb), the appsrc queue near its
  500 ms `max-time` bound (`maxQueueLevelMs >= 450`) and buffers not in the future
  (`latenessMs >= 0`): downstream draining slower than realtime — the incident signature. The fix
  belongs on the drain side (encoder throughput / consumer sink pacing / real VA-API uptime), NOT on
  GOP or `max-time`. NOTE: the queue/lateness evidence is since-join cumulative, so the DISCONT
  window is the load-bearing discriminator — the verdict is only concluded `queueOverflow` when the
  discont window can POSITIVELY rule out a recent keyframe wait; until it can, the verdict is
  `unknown`, so poll `/ndi/snapshot` a few times (≥ 2 reads within 30s) to let it settle.
- **`unknown`** — the drop window is too young to judge (< 2 samples: a session in its first couple
  of seconds, `dropRatio30s == null`, but with cumulative drops), OR drops after the first keyframe
  whose DISCONT window is not yet established, OR drops matching no known signature (queue not full,
  or buffers in the future). Self-heals to `healthy`/`keyframeWait`/`queueOverflow` once the windows
  fill; poll `/ndi/snapshot` again a few seconds later.

**Calibration gotcha (why lane 7 existed):** a classifier built on a WRONG measurement inherits the
wrong thresholds. The lane-4 verdict gated `queueOverflow` on `lateness_max > 250 ms` against the
PRE-lane-6 lateness, which read a constant ≈ −3600 s (always < 250 → everything fell through to
`keyframeWait`). When lane 6 fixed the lateness to be segment-aware (real values), an ordinary join
transient (~+256 ms, from the queue backing up while waiting for the first IDR) suddenly tripped the
250 ms gate and mis-classified every healthy session as `queueOverflow`. Lane 7 recalibrated the
verdict to the trailing WINDOW. Lesson: after fixing a probe's INPUT, recheck every threshold
CALIBRATED on the old input — don't assume a classifier is still correct just because its own code
didn't change.

The deploy self-heal step (all 3 workflows) already prints each session's `link` block into the
job log right before its one-shot deactivate/activate — a deploy restart reproduces the
source-live-at-boot ordering, so that log is the natural place the next occurrence is captured.
The probe changes NO drop/timeline mechanism; it is pure instrumentation so the next prod
occurrence is self-explaining. The D2 root cause was found and fixed in #854 (chapter above).

**Editing the self-heal step (workflows):** the step embeds a bash heredoc with an inline
`python3 -c '…'`. Inside a YAML `run: |` block scalar the python lines must be indented AT LEAST
to the block base (10 spaces here) — a line at column 0 terminates the scalar and breaks YAML
parsing. After editing, validate locally:
`python3 -c "import yaml; yaml.safe_load(open('.github/workflows/pipeline.yml'))"`, extract the
remote heredoc body and `bash -n` it, and `python3 -c 'import ast; ast.parse(open(...).read())'`
the embedded program. Keep the step non-blocking (bare-echo else-branch, `if…then break; fi`
never `[ … ] && break` under `set -e`).
- Regression guards: `tests/e2e/ndi-webrtc-synthetic.spec.ts` + `tests/e2e/ndi-latency.spec.ts`
  (glass-to-glass median ≤350ms, p95 ≤600ms; measured dev 173/190ms, CI 168/192ms)

### #768 lateness anomaly — RESOLVED: it was a probe measurement bug (lane 6)

The D2b `link.latenessMs` read a CONSTANT `≈ −3 599 967 ms` on every session, healthy or not, in
both live measurements — suspicious because it is almost exactly −3600 s (1 h). It is NOT a real
base_time skew (which would stall a sync sink for an hour); it was a MEASUREMENT bug in the probe:
- The probe subtracted the RAW `buffer.pts()` from `current_running_time()`. A buffer PTS is a
  SEGMENT-relative timestamp; its running-time is `segment.to_running_time(pts)`. The
  ndisrc → StreamProducer → appsrc path presents a segment carrying a constant ~1 h base, so the raw
  subtraction was off by that ~1 h — the −3600 s. The residual ~33 ms was the TRUE realtime lateness
  (≈ one frame behind).
- Proof it is (a) a measurement bug and not (b) a real skew, WITHOUT a live box: GStreamer's own
  sinks synchronise on `segment.to_running_time(pts)`; a genuine 1 h-future running-time would hold
  each buffer 1 h and stall. Media flowed at realtime 30 fps with no stall ⟹ the segment-applied
  running-time is ≈ now ⟹ the offset lived only in our raw-PTS subtraction.
- Fix (lane 6, `pipeline/link_probe.rs`): capture the active TIME segment from the sticky SEGMENT
  event on the src-pad probe and compute `lateness = current_running_time − segment.to_running_time(pts)`.
  Diagnostic-only — no change to media flow / drop mechanism / GOP / max-time / base_time adoption.
  Self-verifying on the next live read: `sessions[].link.latenessMs` now reads ≈0 instead of −3600 s.

### #768 H4 — source-interruption mid-pipeline (lane 6): structural prediction + e2e guard

H4: the Resolume/cg-obs NDI SENDER restarts/stalls while the presenter pipeline runs with 0
consumers; on the source's return a ndisrc timestamp jump / DISCONT could leave the producer branch
in a state where every later consumer join drops ~75%. Code-level prediction (like lane 3's
base_time refutation): ndisrc `timestamp-mode=receive-time` re-stamps each buffer with the CURRENT
running-time on reconnect (never a future timestamp), and a SILENT source does NOT error the pipeline
— the ~30 s auto-reconnect loop holds `state=streaming` while the source is silent (see the
"pipeline built ≠ flowing" note above), so the supervisor never rebuilds on a mere source gap. So H4
most likely does NOT reproduce on the synthetic path (same limitation lane 3 named: real ndisrc
network jitter + hours of VA-API state on prod N100 are not reproducible by a seconds-long local
synthetic run). Variant "sender kept running, source re-discovered" is a predicted no-op: a stable
NDI name holds the same receiver, no timestamp jump. Guard: `ndi-webrtc-synthetic.spec.ts` Test 9
(`@synthetic-ndi`) spawns a DEDICATED sender (unique ndi-name, isolated from the shared lane sender),
kills it ~20 s mid-stream with 0 consumers, restarts it, attaches 2 WHEP consumers, and asserts
`dropRatio30s`/cumulative `dropRatio` < 0.2 — printing `link.verdict` so a red is attributable
(queueOverflow = H4 reproduced; keyframeWait = join transient). The #768 D2 root cause turned out to
be the vah264enc 1.24 frame-counter lead (#854), not a source interruption.

### Stage status-bar readouts (#479)

The stage status bar (`crates/presenter-ui/src/components/stage/status_bar.rs`) renders TWO
separate latency readouts: `CONNECTED · N ms` (WS RTT, ALWAYS present once the WS is up) and
`video · N ms` (rVFC decode→render latency). **The `video · N ms` readout only renders on an
NDI layout while frames are actually flowing** (it derives from the rVFC metadata observer in
`ndi_frame_stats.rs`). On a lyrics/worship layout, or with broadcast off, it is correctly
ABSENT — do NOT treat its absence as a regression when post-deploy-verifying a non-NDI stage.
To see it live, switch the stage to an NDI layout (`ndi_fullscreen`/`worship_snv`/`api_stage`)
with an active stream; otherwise its behavior is proven by the green NDI WebRTC E2E + the
`status_bar` Playwright spec on the deployed tree.

### Surfacing a per-frame signal to a StageContext UI signal (#479, #500)

To drive any UI state from "is video actually presenting / what is its rVFC metadata", REUSE the
setter-threading pattern — do NOT re-derive it:

1. Add an `RwSignal<…>` to `StageContext` (owned by `StagePage`, so it survives `NdiVideo`
   mount/unmount; safe to clear from `on_cleanup`).
2. In `NdiVideo`, build a `Rc<dyn Fn(…)>` setter from that signal (`VideoLatencySetter` /
   `FramesLiveSetter` in `ndi_frame_stats.rs`) and thread it through `Watchdog::install` into
   `start_rvfc_frame_observer` (per presented frame) AND, if it must also react to STALLS,
   `start_health_ticker` (the 1s tick is the ONLY place that can mark "no longer flowing", and the
   `approximate_frame_from_current_time` proxy is the rVFC-less browsers' frame signal — wire BOTH).
3. Transition-guard the reactive write with a per-session `Cell` on `FrameStats` (rVFC fires ~30×/s
   — write the signal only on the false→true / true→false edge, never every frame).
4. `Watchdog::install` already has `#[allow(clippy::too_many_arguments)]`; `start_rvfc_frame_observer`
   needs it too once you add a setter (it hits 8 args). Clone the setter to share it across the rVFC
   observer + the ticker (`Option<Rc<…>>` is Clone).
5. Reset the signal on `NdiVideo` `on_cleanup` AND in `pages/stage.rs` on `NdiSourceDeactivated` /
   `NdiSourceActivated` / `sync_ndi_source_state` (no-source + changed-source) so it never carries a
   stale value across a source change.

**#500 cover gate:** the ndi-fullscreen neutral covering placeholder (`stage-ndi__placeholder--cover`)
is gated on `should_show_neutral_cover(ndi_active, status, frames_live)` = `ndi_active &&
ndi_overlay_kind(status)==Neutral && !frames_live`. ONLY `ndi_fullscreen.rs` has this cover —
`api_stage.rs` / `timer_layout.rs` draw NDI as a BACKGROUND and render NOTHING for a neutral state
(only their red Error overlay), so there is no cover to gate there. The Error overlay is a separate,
unchanged gate (a failed source has no frames → errors still show).

### Deterministic stage-NDI E2E on the GH-hosted (no-NDI/GPU) lane

The GitHub-hosted `e2e` lane has NO NDI SDK, so `POST /integrations/video-sources` +
`…/{id}/activate` SUCCEEDS without starting a pipeline and the client holds the neutral
`connecting`/`no-signal` state — exactly the late-join / not-producing UI state, with NO live source
needed (the `ndi-webrtc.spec.ts` #448 cover test + `stage-ndi-frames-live-cover.spec.ts` #500 test
both rely on this). To drive a WASM-internal signal a server WS event can't reach deterministically,
expose a `__presenterStageSet*` global in `pages/stage.rs` (mirror `__presenterStageSetVideoLatency`
/ `__presenterStageSetNdiFramesLive`) and call it from the spec — these globals are always compiled
(not feature-gated) and never called in production. Allow-list the expected 503/204 WHEP-backoff
console lines (TIGHT regexes) so console-zero still catches real errors.

### Swapping what a readout DISPLAYS while keeping the underlying signal alive (#532)

When a ticket says "replace the on-screen X with Y, but keep X's plumbing" (X = a signal other code
might still rely on, e.g. `dropped_frames` feeding server-side per-TV telemetry): DO exactly that —
keep the OLD `RwSignal`/setter/beacon-population code fully intact and just stop READING it in the
render closure (`status_bar.rs`'s `video_latency_text` switched from `ctx.dropped_frames` to the new
`ctx.stage_health`). Don't delete the old signal "because nothing renders it now" — a review pass
will flag it as write-only, but that's the CORRECT shape when the issue explicitly asks for it; note
the decision in the PR/commit rather than reverting under review pressure.

**Beacon-classification pattern:** if the new signal can be computed from data the beacon ALREADY
gathers synchronously (e.g. `snapshot_present_gaps`'s `(max_gap, over100, fps)`, no getStats/network
round-trip needed), classify it in `post_stats_beacon` BEFORE the `spawn_local` async block — it's
both simpler and lands independent of getStats succeeding.

**Multi-source-fps gotcha:** `stage_health`-style classifiers keyed on presented-fps must account for
BOTH beacon-trigger paths: (a) the two ~15s-cadenced rVFC-count and 1s-ticker paths share one
`FrameStats` and drift into near-coincidence, leaving one a sub-second window (`presented_fps_for_
window`'s `MIN_FPS_INTERVAL_MS` floor fixes this — always floor a computed rate below ~1s); (b)
rVFC-LESS browsers' `approximate_frame_from_current_time` proxy counts ≤1 "frame"/tick — a
stall-detection signal, NEVER a real rate — so it always computes ≈1fps regardless of real
smoothness; gate the classified-signal setter itself on `rvfc_supported` (see
`health_setter_for_ticker_beacon` in `ndi_health_ticker.rs`) rather than trying to special-case the
classifier's thresholds for that path.

**Verifying a new per-TV signal on PRODUCTION with a genuinely live stream:** the deterministic
`__presenterStageSet*` test hooks are LOCAL signal overrides with no protection against being
overwritten by the real beacon — on an ACTUALLY STREAMING production source, the live telemetry
keeps firing every ~15s and will race with (and usually win against) a manual test-hook call within
a couple of round-trips. Don't fight this or treat it as a bug. Instead, read the REAL computed value
as the verification evidence (e.g. `server→displej · 22 ms · 🟢 plynulé · 30 fps` sourced from the
actual live NDI stream) — that's actually STRONGER proof than a synthetic override, since it exercises
the entire real pipeline end-to-end. Use `/stage?preview=1` (the operator-preview mirror mode) to open
a read-only tab that never grabs a wake lock or changes the broadcast layout for real displays.

## Encoder selection — the two lies (#443, #541)

`hw_h264_encoder()` picks the H264 encoder for the shared-encoder pipeline. Two hard-won rules:

1. **Registry presence lies** (#443): an element can be advertised and fail to instantiate.
2. **Instantiation lies too** (#541): NVIDIA driver 595.71.05 (dev2, 2026-07-03) dropped the LEGACY
   nvenc preset API — `nvh264enc` still registers AND still constructs, then dies at caps negotiation
   with *"Selected preset not supported"*, surfacing only as an opaque
   `Could not configure supporting library` at pipeline start.

So the probe pushes ONE real frame through `videotestsrc ! <encoder> ! fakesink` and requires EOS.
Verdicts are cached per element per process (a driver rejection cannot heal without a driver change,
and a live probe would open a second NVENC session mid-stream — consumer GeForce caps those).

Candidate order: `vah264enc` (prod N100) → `nvcudah264enc` → `nvautogpuh264enc` → `nvh264enc` (legacy,
older drivers only) → `x264enc`. The modern nvcodec elements ignore the legacy `zerolatency` boolean —
they need `tune=ultra-low-latency` + `zero-reorder-delay=true` + `rate-control=cbr`, or you silently
ship a B-frame (reordering) encoder to the stage TVs.

**Triage recipe when e2e-ndi starts failing with an encoder error and the #445 GPU preflight PASSES:**

```bash
# 1. Is it the GPU, or the encoder element?
nvidia-smi --query-gpu=utilization.gpu,memory.used --format=csv,noheader   # wedge = 100% + no process
# 2. Can each encoder actually encode RIGHT NOW?
for e in vah264enc nvh264enc nvcudah264enc nvautogpuh264enc x264enc; do
  gst-inspect-1.0 --exists $e && gst-launch-1.0 -q videotestsrc num-buffers=5 \
    ! video/x-raw,width=640,height=360 ! videoconvert ! $e ! h264parse ! fakesink 2>&1 | head -2
done
# 3. Did a driver land after the last green run?  (this is what #541 turned out to be)
grep -h nvidia /var/log/dpkg.log* | grep -E ' install | upgrade ' | tail -5
gh run list --branch dev --workflow=pipeline.yml --limit 12 --json createdAt,conclusion
```

## GPU access on a deployed host (#540)

The service runs as an ordinary user; `/dev/dri/renderD128` is `root:render 0660`. Without
`SupplementaryGroups=render` in the unit the process cannot open it, the GStreamer `va` plugin
registers **zero** elements, and NDI dies silently with every driver package installed. Do NOT rely on
the systemd-logind console ACL (`getfacl /dev/dri/renderD128` showing `user:<u>:rw-`) — it exists only
while somebody is logged in at the physical console, and it is what made prod *look* healthy while PP
was dead. Check with `gst-inspect-1.0 va | grep -c '^  va'` (0 = no access).

## "No video on the stage" — triage in the order the layers actually fail (#544, #546)

Four independent layers must ALL hold, and each fails silently. Walk them in THIS order — the PP
outage cost hours because the investigation kept re-checking layer 3 while layer 1 was the cause,
and then declared victory at layer 3 while layer 4 was the real remaining blocker.

```bash
H=companion-pp.lan   # or presenter-snv.lan / dev2.lan:8080

# 1. Can the service reach the GPU?  (#540 — zero features = no render-group access)
ssh $H "sudo -u newlevel GST_REGISTRY=/opt/presenter/gstreamer-registry.bin gst-inspect-1.0 va | grep -c '^  va'"

# 2. Did an encoder actually get SELECTED at startup?  (#541 / #544)
ssh $H "sudo journalctl -u presenter -b --no-pager | grep -E 'encoder-gate|WebRTC encoder|no hardware'"
#    "encoder-gate: vah264enc registered" + "NDI WebRTC encoder: vah264enc" = layers 1+2 green.

# 3. Is the NDI source the operator mapped ACTUALLY BROADCASTING?  ← the one that is easy to miss
curl -s http://$H/ndi/sources                      # what is on the network RIGHT NOW
curl -s http://$H/integrations/video-sources       # what is mapped
curl -s http://$H/healthz | jq .ndi_pipelines      # [] = nothing producing; [{state:"streaming"}] = live
#    Mapped name absent from /ndi/sources → the SENDING machine is off/renamed. Not our bug, and no
#    amount of server-side debugging will fix it. The log says so:
#    "NDI source activated but not yet producing — broadcaster silent (#448)" (with `attempt=N`;
#    INFO only on attempts 1,2,4,8,... of a silent streak — #858 — DEBUG in between).
#    The UI does not surface this yet — that gap is #546.

# 4. Does the BROWSER decode it?  (Chromium ≠ Chrome — see below)
```

**A "pipeline built" log line does NOT mean video is flowing.** The pipeline is (re)built every ~30 s
by the auto-reconnect loop even when the NDI source is silent (#858: that build logs only at DEBUG,
and the "not yet producing" line is power-of-two gated; ONE INFO `NDI pipeline streaming` line marks a
pipeline that really reached Streaming, with `silent_attempts_before=N` = the silent ticks it ended).
Proof of flow is `healthz.ndi_pipelines[].state == "streaming"`, nothing less.

### `gst-inspect --exists` answers from the registry CACHE — it is not a plugin scan (#547)

This burned a whole class of "fix" that could never have worked, so keep it in mind for anything
that polls GStreamer:

- `gst-inspect-1.0 --exists <element>` is a **lookup in the cached registry file** (`$GST_REGISTRY`),
  not a plugin load. Measured on dev2: **14 ms warm vs 916 ms cold** (only the cold run emits
  `vaInitialize`). So a poll loop built on it performs ONE real scan and then re-reads that same
  verdict — it can **never observe a late-registering encoder**, which is the entire reason a
  boot-time gate exists.
- `GST_REGISTRY_UPDATE=yes` does **not** save you: it only rescans plugins whose **file** changed.
  A permission change (#540) or a driver change leaves the plugin file untouched, so a cached
  "va has 0 features" verdict survives it forever (that IS #544).
- **The only way to force a real rescan is to DELETE the registry file** — which is what the
  encoder gate now does before every poll, and what every deploy does before starting the service.
- A name lookup also answers a different question than the server asks. Since #541 the server only
  trusts an encoder after a **real one-frame encode** (`videotestsrc num-buffers=1 ! … ! <enc> !
  fakesink`). Probe the same way, or the gate green-lights an encoder the server then rejects.
- Bound every gst call with `timeout`. A wedged driver (#445) makes one hang forever; inside an
  `ExecStartPre` that hangs the unit past `TimeoutStartSec` and **fails the whole service** — the
  `-` prefix only ignores a non-zero exit, not a start timeout.

### Probing WHEP yourself: use `channel: "chrome"`, never bundled Chromium

Playwright's bundled Chromium has **no H264** — the server correctly rejects its offer with
`WHEP offer carries no H264 rtpmap — rejecting consumer`, which reads like a server fault and is not.
Launch real Chrome (same as `playwright.config.ts` does) and read the decoded-frame count:

```js
const browser = await chromium.launch({ channel: 'chrome', args: ['--autoplay-policy=no-user-gesture-required'] });
// … page.goto('http://<host>/stage'); wait ~15 s
const v = document.querySelector('video');          // in page.evaluate
v.videoWidth /* 1280 */, v.getVideoPlaybackQuality().totalVideoFrames /* > 0 */
```

To verify the chain WITHOUT a live broadcaster (e.g. to prove a build before an event), publish the
synthetic source and map it — this is exactly what the `e2e-ndi` lane does:

```bash
NDI_RUNTIME_DIR_V6=/usr/lib/ndi PRESENTER_NDI_TEST_NAME=PRESENTER-TEST \
  cargo run -p presenter-ndi --features test-helpers --bin ndi_test_sender &
# it appears as "DEV2 (PRESENTER-TEST)"; POST it to /integrations/video-sources, then
# POST /integrations/video-sources/<id>/activate   ← activation is a POST to /activate, NOT a PATCH
```

Clean up afterwards (`/deactivate`, `DELETE` the source, pid-targeted `kill` of the sender — never
`pkill -f`, it matches your own shell).

---

## "No pipeline in the snapshot map" is NOT "the source is silent" (#546)

The `active`-map readers give up on the mutex after a bounded wait (200 ms for the probes) while
a pipeline start/teardown holds it. A consumer that treats "no entry" as a fact about the SOURCE
(rather than about our ability to LOOK) reports a healthy activation as "broadcaster silent".

So every reader returns "could not look" SEPARATELY: **`pipeline_snapshots_checked()` and
`pipeline_health_snapshots()` return `Option<Vec<..>>`** — `None` = the lock timed out (the manager
is busy) → say *Connecting*; `Some(vec![])` = we looked and there really is nothing → the
silent-broadcaster case (#448). `/healthz` keeps `ndi_pipelines` an array but adds
`ndi_pipelines_busy: true` on `None`, which the stage's last-resort reload guard reads as "unknown →
reload" (an empty list from a busy manager used to veto the reload). The single-source
`pipeline_snapshot()` returns `Result<Option<_>, NdiSessionError>` — `Err(Busy)` → `/ndi/snapshot`
503, only `Ok(None)` → 404 "NDI source not active". The old empty-on-timeout
`pipeline_snapshots()` wrapper was removed for exactly this reason; don't reintroduce one.

Same shape one level up: a **discovery failure** (`discover_sources` errors, or the finder thread
never came up because `NDIlib_find_create_v2` returned null) is NOT an empty network. Degrading it to
"nothing is on the air" makes a broken server tell the operator that every sending machine at the
site is off. Model the two apart (`Discovery::Blind` vs `Discovery::Names(..)`) and say *NDI
unavailable*, never *not found on the network*, when blind. The classifier that encodes all of this
is `presenter-cameras/src/status.rs` — pure, unit-tested, and the rule ORDER is the
part that lies to the operator when it is wrong.

**E2E consequence:** never hard-assert `ndiAvailable === false` in a default-lane spec. The GitHub
runners have no libndi, **dev2 does** — and the same suite is run on dev2 before a merge. A spec that
is green only on one host is not a guard. Branch on what the server reports about itself
(`tests/e2e/video-source-status.spec.ts`), and assert something real in both branches.

**`discover_sources()` CANNOT fail — do not model blindness as an `Err`.** It is
`Ok(self.source_list.read())` (lifecycle.rs). A "discovery failed" branch keyed on `Err` is
therefore dead code in production and green in tests only because the fake fabricates an
impossible error — that exact mistake shipped once. The blindness the server really has is
**an empty list from a finder that never looked**: `NDIlib_find_create_v2` returned null (the
finder thread exits and the list stays empty forever) or it simply has not completed its first
~5 s scan yet (every restart). Ask `NdiManager::discovery_snapshot() -> Option<Vec<..>>`, which
is `None` until the finder has published a scan.

## Testing the `<video>` play/pause lifecycle without a live NDI source (#568)

To E2E-test playback-recovery logic (a pause/ended/suspend listener, an autoplay retry) with NO
NDI SDK/GPU needed: activate a not-producing bogus source (mounts `<video data-role="ndi-video">`
with no real stream, per the "Deterministic stage-NDI E2E" pattern above), then bypass WHEP
entirely by assigning a synthetic `canvas.captureStream(fps)` MediaStream directly onto that
`<video>` element's `srcObject` from `page.evaluate` — repaint the canvas on an interval so the
captured track has real frame changes. This produces a genuinely playing/pausable element your
guard code reacts to exactly like a real stream, on any runner (`stage-ndi-playback-guard.spec.ts`).

**A fast-reacting guard makes "confirm it paused" itself flaky — assert the EVENT, not the
boolean.** If your fix makes the element recover from `pause()` near-instantly, a
`expect.poll(() => video.paused).toBe(true)` sanity check can miss the brief paused window
entirely (the poll only ever samples `false`). Attach a one-shot `pause` event listener that
flips a flag BEFORE calling `.pause()`, and poll that flag instead — a discrete fact, not a
racing sample of a fast-changing state.

**Verify a `-webkit-media-controls*` CSS suppression rule via CSSOM, not `getComputedStyle`.**
`getComputedStyle(el, '::-webkit-media-controls-overlay-play-button')` resolves inconsistently
across headless Chromium builds for internal UA pseudo-elements. Instead, walk
`document.styleSheets` → `CSSStyleRule`s whose `selectorText` contains `media-controls`, strip the
`::-webkit-media-controls*` suffix from each comma-separated selector, and check
`element.matches(strippedSelector)` + `rule.style.getPropertyValue('display') === 'none'`. This
deterministically proves the rule's SELECTOR reaches the element — which is what #568 actually
broke (the rule existed, it just didn't target two of the three stage layouts' video elements).

## The grey play-arrow is CSS-UNREACHABLE on Chrome ≥150 — hide the `<video>`, not its pseudos (#732)

**Never rely on `::-webkit-media-controls*` rules to suppress the grey play-arrow on the real stage
TV WebViews.** #448/#478/#568 all tried this and all failed on the field (4 recurrences). Proven
live on the real stage TV **SD1** (Tesla/Skyworth **LEAP-S1**, Android 12, **Chrome/150 WebView** —
NOT an old vendor Chromium) via adb screencap + CDP:

- The visible arrow is `-internal-media-controls-overlay-play-button-internal` — a Chrome ≥150
  **UA-INTERNAL** pseudo-element. **Author CSS cannot select any `-internal-*` pseudo**, so the
  #478/#568 `[data-role="ndi-video"]::-webkit-media-controls-overlay-play-button{display:none}` rule
  (which DOES compute `display:none` on the field engine — verified) only hides the `-webkit-`-named
  wrapper and never reaches the `-internal-…-internal` glyph that actually paints. Injecting
  `::-webkit-media-controls-overlay-enclosure{display:none}` left the `-internal` button
  `display:block` and the arrow unmoved — decisive.
- It paints INSIDE an **empty/frameless** `<video data-role="ndi-video">` (no `srcObject`,
  `readyState 0`, `paused`). Reproduced states: the coverless **timer / api** layouts (broadcast off
  → arrow for hours), every layout's **cold-open WHEP window** (t+2..t+5s during negotiation —
  manufactured on every watchdog cold-reload, #734), and stalls. ndi-fullscreen hid it only because
  its "Connecting…" cover happened to sit over the frameless video — which is exactly why every
  emulator/desktop probe (and #478's fullscreen-only CSS) missed it.

**THE INVARIANT: the NDI `<video>` element must be INVISIBLE whenever it is not delivering frames.**
`NdiVideo` (`ndi_video.rs`) toggles a `stage-ndi-video--dormant` class → `opacity:0` (stage.css)
whenever frames are not presenting, revealed only when real frames flow — proven live on SD1 that
`opacity:0` on the ELEMENT removes the arrow. It is gated on the existing **`ndi_frames_live`**
signal (the #500 rVFC-frame-observer signal — set true per presented frame, flipped false after
`FRAMES_LIVE_STALENESS_MS`=1.5s of no frames / on cleanup / on (de)activate), so there is no new
signal and no new timer, and a 1-frame hiccup never flickers the element. Keep the element MOUNTED
(`opacity`, never `display:none`/unmount) so WHEP negotiation + autoplay are unaffected. The
`::-webkit-media-controls*` block stays as a harmless belt but is NOT the fix.

**E2E it (no NDI/GPU needed):** activate a not-producing bogus source (mounts the coverless
`<video>`), then drive the frames-live flag with the `__presenterStageSetNdiFramesLive` test hook
(the SAME signal the rVFC observer writes) — dormant with no frames → visible on `true` → dormant on
`false`. Assert via the **class attribute + `getComputedStyle(el).opacity`**, never Playwright
`toBeVisible()` (an `opacity:0` element still reports visible — see `.claude/skills/ui/SKILL.md`).
`stage-ndi-hidden-until-frames.spec.ts` covers all three layouts.
