---
paths:
  - "crates/presenter-server/src/listen/translate/**"
  - "crates/presenter-server/src/router/listen_guest.rs"
  - "crates/presenter-server/src/router/listen_guest/**"
  - "crates/presenter-server/src/ui/guest/**"
  - "crates/presenter-server/src/main.rs"
  - "crates/presenter-core/src/listen/guest.rs"
  - "crates/presenter-ui/src/pages/guest/**"
  - "crates/presenter-ui/src/state/guest.rs"
  - "crates/presenter-ui/src/ws/guest.rs"
  - "crates/presenter-ui/src/api/guest.rs"
  - "crates/presenter-ui/guest-player.js"
  - "crates/presenter-ui/styles/guest.css"
  - "tests/e2e/guest-translate.spec.ts"
  - "tests/e2e/fake-gemini.ts"
---

# Guests' live translation — the guest listener (#999)

A guest who does not understand Slovak opens the guests' own hostname (SNV: `listen.newlevel.media`,
ROZHODNUTÉ 27.11 — never a path like `/poslech`) on their own phone, picks a language and hears the
sermon translated live, with the text on screen. Design: #999 comment "DESIGN D1";
engine: "FINDING R2" (`gemini-3.5-live-translate-preview`, 3.2–3.6 s phrase-end lag EN/DE); since R3 (#1033, 4.12.2026) `gemini-4-live-translate` — better quality in EN/DE/HU, start ~1.7 s, HU keeps speaking through pauses (+1–2 s content lag).

## The wire (raw probes 2026-11-27, no SDK — `listen/translate/wire.rs`)

- URL `wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent`,
  the key ONLY in the `x-goog-api-key` upgrade header (`set_sensitive`; never `?key=`, never a log /
  `Debug` — `GeminiEnv` prints `<set>`).
- Setup `{"setup":{"model":"models/<id>","generationConfig":{"responseModalities":["AUDIO"],"translationConfig":{"targetLanguageCode":"en"}},"inputAudioTranscription":{},"outputAudioTranscription":{},"contextWindowCompression":{"slidingWindow":{}},"sessionResumption":{…}}}`;
  audio `{"realtimeInput":{"audio":{"data":<b64 s16le>,"mimeType":"audio/pcm;rate=16000"}}}`.
- EVERY server frame is BINARY holding JSON (parse Text and Binary alike): `setupComplete`,
  `serverContent.modelTurn.parts[].inlineData` (`audio/pcm;rate=24000`, 250 ms chunks live),
  `outputTranscription` (the guest's text, arrives with its audio), `inputTranscription` (Slovak),
  `sessionResumptionUpdate {newHandle, resumable}` ~1/s, `goAway {timeLeft}`.
- A refusal is a CLOSE after the upgrade, never an HTTP status: **1007** = bad key → stop;
  **1008** + "not found" = bad model → stop; **1008 "client inactivity"** = the 120 s idle cut →
  reconnect AT ONCE with the handle (no back-off), so the next phrase never pays a connect.
- When the input stops, the model still speaks out its backlog: pausing the send loses nothing.
- The model streams audio ALL the time, its pauses included (a silent minute: `output_ms=60000`,
  `sent_ms=0`): "any output chunk" is never a latency or stall signal — only output above −45 dBFS
  (`session::OUTPUT_VOICED_DBFS`; R2: pauses ≤ −50, the first chunk after a pause ≥ −41.8).
- No fast / latency mode exists (doc 27.11.2026: `translationConfig` = `targetLanguageCode` +
  `echoTargetLanguage` only). We send **20 ms** input chunks (#999 L6e; the doc shows 100 ms): they
  measured 60–100 ms sooner speech (3.32 vs 3.38 s, 3.33 vs 3.43 s, 5 runs each). They come from the
  mic's CHUNK channel (`ListenService::chunk_sender`, 320 samples, cut by `Resampler16k` the moment
  each is complete); the 100 ms frame stays the unit of everything else (Soniox, recorder, health) —
  never move the translate session back onto the frame channel, and never split frames into chunks
  inside the session (that still waits for the frame to fill).
- `systemInstruction` (setup-only) IS honoured: `config::DEFAULT_CONTEXT` (override
  `PRESENTER_LISTEN_GEMINI_CONTEXT`) took "Newlevel Church" from 0/36 to 36/36 on Slovak TTS clips and
  removed "veríme" → "in Rome" and "zbor" → "choir" (#999 comment "FINDING L6c"). It also improves the
  INPUT transcription. Keep only public facts in it (the repo is public).
- The provider check after each site's deploy (#852 C7a, `listen/providers.rs`) opens one extra connection, without
  audio, outside the registry and the meters. It shares `wire::classify_status` / `classify_close` with
  the session; its rules are in `listen-asr.md`. The guest listener answers 404 to its route.
- Parallel sessions on one key: past the account's concurrency quota the server closes **1011 "You
  exceeded your current quota"** right after the setup (6 at once did; 4 languages is our cap) →
  `Retry`, the back-off.

- **`usageMetadata` (#999 FINDING C1, raw probe 30.11.2026, 100 s sent, one resumption):** an INCREMENT
  per message, about one per second of audio SENT (25 in + 25 out tokens, the first of a connection
  50 + 50), only the `AUDIO` modality, next to an empty `serverContent`: add them up. It starts afresh
  on a resumed connection (nothing carried over). Up to ~1 s per connection stays unreported. 60 s with
  nothing sent = 60 s of output audio and NO tokens, no catch-up later. Token counts, NOT an invoice:
  whether Google bills that output is unproven, and so are long sessions and an overlapping `goAway`.
  Read leniently (`read_usage`): an odd count never loses the message's speech.

## The session (`listen/translate/session.rs`, `mod.rs`)

- ONE session per ACTIVE language shared by every listener (`GuestTranslate::join`); the first
  listener starts it, it ends `LINGER` (60 s) after the last left (a reload keeps it). ≤ 4
  languages (`MAX_LANGUAGES`; a running language takes more guests when full). Cost scales with
  languages, never listeners.
- Source = `PRESENTER_LISTEN_GUEST_MIC` (default `pulpit`, #852 28.11: the ONE voiced Dante handheld,
  `listen/pulpit.rs` — Gemini detects the spoken language, so a Slovak pastor or a foreign guest needs
  no switch), its 16 kHz 20 ms chunks. A box without that source refuses (`noSource`,
  `ListenService::has_source`) — PRBA, CI; dev names a VBAN mic (PP has `pulpit` from its first release with #1004).
- Audio goes out only while the mic is voiced: a chunk > −50 dBFS opens the gate, `HANGOVER` 2 s of
  quiet closes it, the last 1 s (`PRE_ROLL_CHUNKS` = 50) is sent with every onset. A silent mic = no
  messages = no reported tokens (FINDING C1). Chunks before a connection is ready wait in `pending` (≤ 5 s = 250, oldest
  dropped); `CHUNK_MS` = 20 is what `sent_ms` and the cap count per chunk sent. The gate judges
  each 20 ms chunk on its own (#999 comment "FINDING L6e": on 17 min of sermon audio no extra gate
  opens vs 100 ms frames, onsets seen 60–80 ms sooner; a rolling 100 ms window gained less);
  a send NEVER opens a connection while a retry is scheduled (the back-off would be bypassed).
- `goAway` opens the next connection with the newest handle; at its `setupComplete` the audio moves
  there and the old one drains `DRAIN` 4 s — but its speech is DROPPED once the new connection spoke
  (`Conn::spoke`; two voices never overlap; counted `overlap_dropped_ms`). Any other close / connect
  failure backs off 1, 2, 4 … 30 s. An idle cut of a connection younger than `IDLE_CUT_MIN_AGE`
  (60 s) or never ready backs off too (no connect loop). `NO_ANSWER`: a ready connection that answers
  nothing for 10 s while audio goes out (counted from the gate opening, never across a quiet stretch)
  is dropped and reopened — a half-open TCP never errors, and this bounds its unbounded queue. A
  promoted, not-yet-ready successor shows `reconnecting`.
- Daily cap: `DAILY_CAP_MINUTES` = 480 audio minutes SENT per local day over every language
  (`DayMeter`, in memory — a restart starts the count again), charged only when a frame really goes
  out (`deliver`, 20 ms per chunk), never for one dropped from `pending`.
- **Cost (#999 C1, `stats.rs`):** the prices are constants in core `listen::guest` with source and date
  (the hour the page shows, `HOUR_USD_CENTS` = 220, follows from them); a new model or price list
  changes them. Integers only: the meter adds up nano-dollars, the wire and the page use whole
  micro-dollars in `u32`. `on_message` counts EVERY connection's usage before its "is it still mine" check (a
  draining one costs too). `CostMeter` = the listener COUNT and the running share under ONE lock (never
  a second counter: a cost between a join's count and its starting share would be lost): each cost /
  the listeners of that moment, the rest of the division goes into the next one; a listener's part =
  the share now − at its join; with nobody connected (linger) it belongs to no device. The daily cap
  still counts sent audio only. `GuestWsMessage::Cost` goes out after the first `state`, then on a
  change every `COST_EVERY` (5 s; 300 ms in tests), so a device misses up to its last 5 s, and a
  half-open socket counts as a listener until the keepalive drops it. The minute summary logs
  `input_tokens` / `output_tokens` (compare them with the invoice).
- `MAX_LISTENERS` = 300 over every language (`busy`); no per-IP cap — every guest on the church Wi-Fi
  shares one public address. A linger timer carries the entry's `epoch` (bumped by every join), so a
  leave → rejoin → leave ends the session 60 s after the LAST leave. Reached → the language stops
  (`stopped/dailyCap`), new joins are refused.
- Logs on `presenter::listen::guest`: session start/stop, every state change, connection open /
  ready / close (code + reason + class), goAway, back-off WARN (power-of-two), stall WARN, and ONE
  INFO `guest translation minute summary` per language (listeners, sent_ms, output_ms,
  `first_voiced_timed` + `first_voiced_ms` median/max, stalls = 6 s without translated SPEECH while
  the preacher spoke, reconnects, `dropped_chunks`, and our own segments in µs: `to_gemini_us_*` = a
  live 20 ms mic chunk reaching the session → written to Gemini's socket (`to_gemini_chunks` of them;
  both renamed from `*_frames` at L6e, when the unit changed), `to_guest_us_*` = a Gemini frame read →
  written to each guest's WebSocket). A silent minute logs nothing.
- `first_voiced_ms` (#999 L6a): EVERY onset (a voiced input chunk after `ONSET_GAP` 1.5 s quiet) waits
  in `Session::onsets` for the first VOICED output chunk that follows the model's own pause
  (`OUTPUT_GAP` 750 ms of unvoiced output audio, or 750 ms with no voiced output); speech before such a
  pause is the previous phrase's backlog. 750 ms from replaying R2 (0 ms read 0.0–0.2 s backlog, 500 ms
  once 0.14 s, 750 ms gives 2.0–3.6 s). ALL waiting onsets take that speech (oldest-only drifted to a
  10 s median: the model merges phrases), so a 2nd onset inside a merged phrase reads short and one
  heard during the backlog long. Unanswered after 20 s (or pushed out past 8) → `onsets_expired`; a
  stall counts from the onset too, so a model answering only silence is a stall. Tests: the fake's
  `Script::quiet` ranges answer near-silence (the model's latency), everything else speech level.
- `goAway` + streamed silence: the new connection `spoke` only on VOICED output, and its silence is
  skipped while the old one drains, so the old backlog plays in one piece (silence once marked it
  spoken and dropped the old backlog — review of L6a).
- `PRESENTER_LISTEN_GEMINI_CONTEXT` has no deploy input (no `listen.env` line, not in invariant 7):
  every site runs the default; another site sets it in a hand-made systemd drop-in.

## The guest listener (`PRESENTER_GUEST_PORT`, arch review 27.11 — fail CLOSED)

- The public no-login hostname (SNV `listen.newlevel.media`, ROZHODNUTÉ 27.11) is a Cloudflare
  tunnel that points at a SECOND TCP port, never at 80: `PRESENTER_GUEST_PORT` (SNV 8099, checked
  free on presenter.lan 27.11). `main.rs::spawn_guest_listener` binds it on the main port's
  interface and serves `router::build_guest_router` = `listen_guest::guest_routes()` (+ the request
  log) ONLY: `/` (WASM shell), `/manifest.json`, `/sw.js`, `/icon-192.png`, `/icon-512.png`,
  `/ui-pkg/*`, `/healthz`, `/listen/guest/languages`, `/listen/guest/ws`; every other path 404
  (`GUEST_NOT_FOUND`). The guest `/healthz` is `{status, version, channel}` only — the full one names
  NDI addresses and AI errors. A new guest route goes into `guest_routes()` on purpose, nothing else.
- Why a port and not Host routing on 80 (the first cut, reverted): Host routing fails OPEN — a lost
  `PRESENTER_GUEST_HOST` (or a tunnel that rewrites Host) handed the public hostname the WHOLE app.
  With a port, a missing setting = no listener = the tunnel answers 502, never the app. Unset → INFO
  "no guest listener"; a bind / serve failure → ERROR, the main server goes on; never in validate
  mode.
- The main port never serves the guest page: its `/` stays the SSR home, whatever the Host. It carries
  the two guest endpoints (an operator can try them) and the operator's QR page `/ui/guest-qr`
  (`GET /listen/guest/qr` → `https://<PRESENTER_GUEST_HOST>/` + SVG from the `qrcode` crate; `url:
  null` without one). `PRESENTER_GUEST_HOST` is ONLY that printed address now.
- Deploy: `deploy-site.yml` inputs `guest_port` + `guest_host` → the drop-in `guest-host.conf`
  (`PRESENTER_GUEST_PORT` digits only, `PRESENTER_GUEST_HOST` host-name characters only; both empty
  removes it). SNV: `guest_port: "8099"` in deploy.yml + the repository variable `SNV_GUEST_HOST`
  (`listen.newlevel.media`); PP (#1004): the same inputs in release.yml + `PP_GUEST_HOST`
  (`listen-pp.newlevel.media`); PRBA / dev have none. "Verify deployment" curls the guest port:
  `/` = 200, `/ui/operator`, `/ui/settings`, `/settings`, `/listen/status`, `/listen/mics`,
  `/libraries/summary` = 404, and fails if the main port's `/` is the WASM shell.
- The hostname itself (DNS + tunnel ingress to the guest port) is airuleset's publish-app lane
  (airuleset#1403), not here.

## The page (`presenter-ui` `pages/guest`, WASM route `/`)

- WASM like every UI here (house stack; the AudioWorklet module `guest-player.js` is the one JS file
  the platform requires, copied by Trunk to `/ui-pkg/guest-player.js`, unit-tested by
  `guest-player.test.js` under `node --test` (`npm run test:guest-player`, the Companion Tests job).
  It has no content hash, so `wasm_ui::asset_cache_control` serves an unhashed `.js` `no-cache`
  (every fingerprinted asset stays `immutable`). The WASM route `/` is the
  guest page — the server serves the shell at `/` ONLY on the guest listener. The shell does NOT install
  `ui_usage` there (that listener has no `/ui/usage`).
- Phone first, ENGLISH copy (owner 27.11: the page is for foreigners), language names in English with
  their own name in brackets (owner 28.11: Cyrillic alone is unreadable for the team →
  "Ukrainian (Українська)", core `GUEST_LANGUAGES`); `?lang=` keeps the pick. Play = the gesture that creates +
  resumes the `AudioContext` synchronously in the tap (iOS unlock), asked for 24 kHz (a refusing phone gets a linear
  resample, `state::guest::resample`). The worklet starts at 150 ms queued and drops back to 150 ms
  when > 1 s queued (latency first); while playing it cuts a SILENT chunk (≤ −45 dBFS) so at most
  `TRIM` 650 ms stay queued (#999 L6b): the session's start burst otherwise stayed queued all session
  (R2 replay: 0.48–0.70 s standing). 650 ms = the lowest TRIM with no added gap in speech on the R2
  arrivals, also with ±80 ms mobile jitter (550 ms: 3–5 gaps / 5 min, 450 ms: 24); never lower the
  150 ms start (a 250 ms chunk always exceeds it, so it costs nothing). Screen Wake Lock via `navigator.wakeLock` (Reflect; not in
  stable web-sys), re-taken on `visibilitychange`, released on Stop / refusal / `stopped`; every
  Play and Stop bumps `Listening::start`, so a slow start of an earlier Play drops what it made.
- **Cost lines (#999 C1, owner 30.11: the guest should see it is not free), under the transcript, above
  the footer:** one `data-role=guest-cost` text of two lines ("Live translation is not free: this language costs about US$2.20 an
  hour.", once the server sent a `cost`; and "This device's share today: about
  US$0.04"; also right after a reload). The numbers live in
  `Listening`, the text in ONE `RwSignal<String>`: a new signal type or a second text closure grows the
  WASM, and on 30.11.2026 the gzip budget had 1.2 kB left (C1, measured as a local delta: two signals
  +2890 B gzip, this version +2230 B; the brotli delta moved by 3 kB between builds of the same feature). USD, marked approximate, no payment request, no link. The hour
  carries the message: with many listeners a share is only cents. `DayCost` (`state/guest.rs`, stored
  as `presenter:guest-cost`) adds only what is new on this connection (`hello` resets the base) to the
  larger of the page's and the stored amount, so two tabs add up and blocked storage still works; a
  new local day starts at 0 (a page that becomes visible again reads the date again; one left visible
  over midnight changes with its next `cost`). Version mismatch: an unknown message type is logged with `console.log`
  and skipped, never a reconnect (old page, new server); without `cost` nothing is shown (new page,
  old server). Never turn that parse error into a console error or a closed stream.
- E2E hooks: `body[data-guest-chunks]` (speech frames received), `body[data-guest-played]` (samples
  the worklet played), `[data-role=guest-state][data-state]` (`idle` / `connecting` / `waiting` /
  `live` / `reconnecting` / `stopped` / `refused`).

## Tests

- Rust: `listen/translate/test_fake.rs` = the scripted fake Gemini (duplex `Connector`, records
  headers / setups / audio SAMPLES per connection and every message's size + arrival; counts in
  100 ms "units" of input whatever the chunk size: answers 100 ms of audio + `w<n> ` + a handle the
  moment unit n STARTS, `Script` triggers (goAway / close after n, deaf after n, `quiet` ranges)
  count units, goAway / close fire once unit n is fully heard; idle cut after a time, late speech
  after a goAway). The session tests `feed` 20 ms chunks every 20 ms (`count` = 100 ms steps) and
  assert exact SAMPLES (`ms100(n)`), never whole units (a floor hides up to 4 extra chunks); a wait
  for audio is a `timeout` around a `sleep` loop (the paused clock moves, a regression fails instead
  of spinning). Session tests on the paused clock; the session's 1 s tick starts with
  the session, so a time rule (`NO_ANSWER`, stalls) fires on the first WHOLE second past its bound —
  feed past it (the deaf test feeds 12.5 s for a 10 s rule + 1 s retry), never shorten the rule;
  router tests (`router/listen_guest/tests.rs`) on a real loopback server, incl. the guest
  listener's 404 boundary (`build_guest_router`) and the main port's `/` staying the home. Keys `test-key-not-real`.
- E2E `guest-translate.spec.ts` + `fake-gemini.ts`: the test server gets `PRESENTER_GUEST_PORT`
  (a free port) and the page is `http://127.0.0.1:<guest port>/` (a secure context, so the
  AudioWorklet exists); phone, pick → Play →
  `waiting` (nothing sent) → the real VBAN sender → `live`, chunks + played samples, transcript,
  original toggle; the guest listener 404s everything else; zero console errors. The PLAYED-samples
  proof runs in Firefox through a private null-sink PulseAudio (`startNullSink`): the runner has no
  sound server (a browser never resumes its AudioContext without one), and dev2's Chromium never
  loads an AudioWorklet module at all — `addModule` stays pending without even fetching the file,
  headless or headed, with or without a sound server (probed 27.11.2026). Never assert
  `data-guest-played` in a Chromium test. `support.ts` gives
  every other server a dead Gemini URL, NO key, no guest port and no guest host.
- Deploy: the Gemini key rides the SAME "Configure listening transcription" step as Soniox
  (invariant 7's canonical text in `scripts/ci/check_deploy_workflows.py`; both secrets, one file).
- **Guest page layout:** the root `html` is `overflow: hidden`, so `.guest` needs a fixed `height: 100dvh` (never only
  `min-height`): otherwise the `flex: 1` transcript grows below the screen and neither scrolls nor follows (PP
  29.11.2026). The phone test in `guest-translate.spec.ts` adds 80 lines and checks the box stays on the screen.
  On a screen too short for everything (sideways, 320x568) `.guest` scrolls (#999 C1): the player never
  shrinks (`flex: 1 0 auto`) and the transcript's flex BASIS is a fixed `160px`. With an `auto` basis it
  grows to its text (the PP bug), with a shrinking player the footer covers the cost lines. No
  screen-height media query: the needed height depends on how the text wraps.
