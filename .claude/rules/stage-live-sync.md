---
paths:
  - "crates/presenter-ui/src/pages/operator_live.rs"
  - "crates/presenter-ui/src/ws/passive.rs"
  - "tests/e2e/operator-live-resync.spec.ts"
  - "crates/presenter-ui/src/ws/stage.rs"
  - "crates/presenter-ui/src/pages/stage.rs"
  - "crates/presenter-ui/src/pages/stage_events.rs"
  - "crates/presenter-ui/src/pages/camera.rs"
  - "crates/presenter-server/src/live.rs"
  - "crates/presenter-server/src/stage_connections.rs"
  - "crates/presenter-server/src/android_stage.rs"
  - "crates/presenter-server/src/android_stage/**"
  - "crates/presenter-server/src/state/stage_announce.rs"
  - "crates/presenter-core/src/android_stage_announce.rs"
  - "crates/presenter-persistence/src/repository/android_stage.rs"
  - "crates/presenter-core/src/stage_readiness.rs"
  - "crates/presenter-server/src/router/rig_status.rs"
  - "crates/presenter-ui/src/pages/settings/android.rs"
  - "tests/e2e/settings-android-announce.spec.ts"
  - "tests/e2e/stage-layout-sync.spec.ts"
  - "tests/e2e/stage-boot-recovery.spec.ts"
  - "crates/presenter-ui/index.html"
  - "scripts/build-ui.sh"
  - "android/presenter-stage/app/src/main/java/sk/newlevel/presenterstage/StageActivity.kt"
---

# Stage displays: lossless live events, adb hygiene, WS diagnostics (#793)

SNV 2026-09-27: sd2–sd4 "dropped out as if restarting" mid-event. Three separate causes; each has
a rule here so it does not come back.

`PRESENTER_ANDROID_STAGE_URL` is the address the launcher opens on every Android display. The deploy sets it
per site (`deploy-site.yml`, the dev unit). When it is unset the launcher warns and does nothing.

## 1. The launcher must NEVER install/uninstall on an unreadable adb state

`pm path` is read tri-state (`adb.rs::parse_package_state` → `Installed` / `NotInstalled` /
`Unknown`). Only a silent exit 0/1 is "absent"; ANY adb error text (`error: device offline`,
`error: device still authorizing`, `error: device '<ip>:5555' not found`), exit 255, or odd stdout
is `Unknown` → `ensure_app_installed` WARNs and skips the cycle. The old bool collapsed every adb
failure into "not installed" and the #734 uninstall fallback KILLED the running stage app
(logcat `Killing … due to installPackageLI`). Never add a new adb read that maps an error to a
destructive default — make it tri-state and treat Unknown as "do nothing this cycle".

## 2. Never churn a connected adb target

`adb_connect` reads `adb devices` once per cycle: a target in state `device` is left alone; a
missing/stuck target gets a plain `adb connect`; `adb disconnect` only after
`STALE_RECONNECT_CYCLES` (3) consecutive stuck cycles (`decide_connect` + the per-display
`AdbLinkState` owned by `run_device_worker`). Only `offline`/unexpected states count as stuck —
`unauthorized`/`authorizing` never get disconnected (that re-shows the TV's RSA prompt while
someone may be accepting it). The old unconditional disconnect+connect every 20 s itself produced
the offline/authorizing states. Repeating adb WARN/INFO lines (unknown package state, stale
reconnects) go through `should_log_adb_streak` (1st + powers of two) + one recovery line. Also: SNV had a legacy, repo-unmanaged
`stage-watchdog.timer` (`/opt/presenter/stage-watchdog.sh`) fighting the same adb server — it was
disabled on 2026-09-27 (rollback `sudo systemctl enable --now stage-watchdog.timer`); if adb flaps
again, check `systemctl list-timers` for a second adb client first.

## 3. Stage live events are applied directly, never through one latest-value signal

`use_stage_websocket(client_id, layout_code, on_event)` calls the `StageEventHandler` synchronously
for every event in arrival order. A `ReadSignal<Option<LiveEvent>>` "last event" slot COALESCES a
burst (`StageLayout` immediately followed by the `Stage` snapshot the switch publishes) and the
earlier event is lost before the page effect runs.
Since #850 B1d no surface keeps a latest-value event slot: the operator, the Bible tablet, the
stream editor, the interpreter tablet and the šepkár page all use
`ws::passive::use_passive_websocket` (a handler per frame, a 5 s silence watchdog, an immediate
reconnect after > 30 s hidden, `connects` → resync). `use_live_websocket` is deleted; never bring
back a `ReadSignal<Option<LiveEvent>>`.

Layout reconciliation (`pages/stage_events.rs::stage_snapshot_action`): the server publishes ONLY
the selected layout's snapshot plus the always-on `camera-crew` one (api snapshot only while an
API layout — `api`/`api-ambient`, #799 — is selected, stamped with THAT layout —
`broadcasting.rs::publish_stage_context`, `api_stage.rs`). So on `/stage` a snapshot
for another layout means "this is the active layout" → adopt it; `camera-crew` → ignore. If the
server ever starts publishing snapshots for non-selected layouts, this invariant breaks — update
`stage_snapshot_action` in the same PR. `/ui/camera` stays pinned to `camera-crew`.

**Server ordering invariant (load-bearing for adoption):** `switch_stage_layout` publishes
`StageLayout` INSIDE the `stage_layout` write-lock block; every `LiveEvent::Stage` publisher reads
the selected code and publishes under the READ lock with no await in between (build/enrich FIRST):
`publish_stage_context`, `update_api_stage`, and the switch's own api-snapshot publish. So layout
events are totally ordered and a snapshot for the previous layout can never follow a switch's
`StageLayout`. Any NEW `Stage` publisher must follow the same rule, or a late stale snapshot flips
every display back. Never await while holding the guard (tokio RwLock is write-preferring — a
nested read behind a queued writer deadlocks).

The live hub does NOT replay: anything published while a display's socket is resetting is lost.
`pages/stage.rs::resync_stage_state` re-reads layout + snapshot + broadcast + Bible overlay on page
load and on every `Connected` transition — the same pattern as `sync_ndi_source_state`. Its
layout/snapshot answers are discarded when a live `StageLayout` or an APPLIED `Stage` event arrived
while the fetch was in flight (`StageSyncGeneration`) — the live event is newer. The ignored
camera-crew snapshot must NOT count (it is published on every broadcast; with api selected it is
the only one) or every resync would be voided.

**E2E technique:** `page.routeWebSocket(/\/live\/ws/, ws => { const server = ws.connectToServer();
server.onMessage(m => { …filter…; ws.send(m); }); })` reproduces lost frames deterministically
(drop a frame type, or black out one specific route object and then `route.close({ code: 4000 })`
to force a reconnect). Filter per-ROUTE object, not with a time window — a frame published before
the flag flips can still be in flight. See `tests/e2e/stage-layout-sync.spec.ts`.

## 4. Live WS diagnostics

`main.rs` serves with `into_make_service_with_connect_info::<SocketAddr>()`; `/live/ws` extracts
the peer as `Option<Extension<ConnectInfo<SocketAddr>>>` (axum 0.8's `ConnectInfo` has no optional
extractor, and tests serving `axum::serve(listener, app)` have no connect-info — a bare
`ConnectInfo<_>` extractor would 500 them). `extract_client_ip`: a non-loopback peer IS the client
(its forwarding headers are ignored — no spoofing); only from a loopback peer (cloudflared) or no
peer is X-Forwarded-For → X-Real-IP used; else `anonymous`. `serve_websocket` ends when EITHER
side ends (the write-side task is raced only against the cancel-safe `receiver.next()`, never
against an in-progress `dispatch_inbound`) and logs `reason=` (`WsEndReason`: client close code/reason, read error, stream ended,
send failed, hub closed) + `stage_client` + `connected_ms`. Layout switches log
`presenter::stage::layout` INFO `from`/`to`. Read them with
`journalctl -u presenter | grep -E 'live ws client|stage::layout'`.

**Per-display layout (#797):** the `StagePresence` frame is sent on socket open, BEFORE the layout
resync, so it carries the `worship-snv` default — never read the register-time layout as the truth.
The client reports the DISPLAYED layout (`body[data-layout-code]`, `ws/stage_diag.rs::displayed_layout_code`)
on TWO carriers and the tracker adopts any non-empty value from either via one helper
(`stage_connections.rs::adopt_layout`): `InboundMessage::StageHeartbeatAck.layout_code` (every
heartbeat, EVERY layout — `StageConnections::record_heartbeat_ack` adopts it under the same lock
before building the ack snapshot) and `NdiVideoDiag.layout_code` (`record_diag`, only while an NDI
`<video>` is mounted). The heartbeat carrier is what makes a switch to a non-NDI layout visible;
don't drop it thinking diag covers it. The (non-empty) layout is also part of `DiagLogKey`, so a
switch between NDI layouts logs `presenter::stage::diag` on the first diag frame that reports it.
The heartbeat path logs one `stage display layout reported (#797)` from/to line per real change —
including `worship-snv → X` right after every (re)connect, since register seeds the default; that
line is a reconnect, not an operator switch.

## 5. Operator resync (#850 B1d)

`pages/operator_live.rs`: `live_event_handler` applies every event; `setup_live_sync` re-reads the
Bible state (`/bible/active-slide` + `/bible/active`), the stage, the layout, the lists, the
Prepared lists (`bible_presentations_version`) and the text mode on EVERY connect, the first too:
`connects` counts sockets that delivered a frame, so a restart during the initial load would
leave the lists empty otherwise. Only a reconnect feeds the snapshot through `on_stage_snapshot`
(a first read is no stage change for Follow). `SyncGenerations` drops a resync answer when a live
event of the same kind (any Bible event, `Stage`, `StageLayout`, `StageTextMode`) arrived while it
was in flight. The tablet (`resync_tablet`) clears the card mark on a missed clear and trusts no
cached slides; the stream editor re-reads the def, outputs and plates (`connects` > 1). The lazily
mounted Menovky view hears events through `LiveSink` (a handler it registers once mounted, never a
signal) and reloads when `connects` changes. E2E: `operator-live-resync.spec.ts` (a deaf
`routeWebSocket` route, then `close({ code: 4000 })`; a route that forwards nothing is replaced
within ~6 s).

## The last-resort reload backs off (#850 spec §14)

A page that can never decode (a tunnel, 2026-10-12) reloaded every 61 s, a new NDI video session each time, because a reload starts a new page. `ReloadEscalation` keeps `fruitless_reloads` in `sessionStorage`: 60 s, 2, 4, 8, then 15 min; the first decoded frame clears it. The reconnect loop runs meanwhile, so a TV still recovers without a reload.

## 6. A dead page heals itself (#990)

SNV SD2, 2026-11-21: the wasm download was reset at boot, Trunk's loader rejected, and the TV stayed
dark 11 h with our app foreground. Three layers, each sees a failure the others cannot:

- **Boot guard** (`crates/presenter-ui/index.html`, inline, before Trunk's loader, every page): an
  `unhandledrejection` / `error` before `body[data-wasm-ready="true"]`, or not ready in time → reload
  after 5, 10, 20, 40, 60 s (`presenter.bootAttempts` in sessionStorage, try/catch, cleared once
  ready). The ready deadline is 20 s and DOUBLES per failed attempt (cap 160 s): a flat deadline
  reloads a slow but healthy device forever (a cut-off download is not cached). ONE
  `console.warn` per failed attempt, nothing on the happy path. `build-ui.sh`'s Safari-12 `})();`
  patch is scoped to the `<script type="module">` block (an unscoped `s|</script>|…|` breaks the
  guard's own `</script>`) and asserts both halves landed exactly once. E2E
  `stage-boot-recovery.spec.ts`: `route.abort("connectionreset")` once (must recover via the
  rejection, < 15 s), a held route once, every download 25 s (the growing deadline); console
  asserted per page load.
- **Server keep-alive** (`android_stage/page_liveness.rs`): "our app is foreground" is not proof of
  life. `live.rs` records each stage connection's real client IP (`set_client_ip`, canonical), the
  tick resolves the display's `host` (`lookup_host`, like adb) and asks
  `has_live_connection_from` (any non-`Disconnected` connection). No live connection for 3 min →
  the tick runs the FORCED launch (VIEW intent → `onNewIntent` → `loadUrl`). Fruitless relaunches
  back off 5, 10, 20, 40, 60 min per display (`relaunch_gap`; only a FIRED relaunch counts — a TV that is off all night must
  not start the morning at a 60 min gap; a #419-gate launch or `forced_launch` ends the streak) — a page that connects from an address the `host` does not resolve to
  (two NICs) must not blink every 5 min forever. The relaunch line goes through
  `should_log_adb_streak` (INFO on the 1st, 2nd, 4th …, only when the intent fired), plus ONE
  `connected again` INFO when a live connection ends a streak. Unknown liveness (no registry, host
  does not resolve within 2 s) changes nothing. Any launch (`forced_launch` too) gives the fresh
  page the full 3 min. `connect_and_launch` returns whether it launched; the #419 gate lives in
  `stage_already_foreground`.
- **APK** `StageActivity.onRenderProcessGone` → destroy + recreate the WebView, reload `currentUrl`
  after 3 s doubling per death to ~96 s (a renderer alive 5 min resets it), the new WebView paused
  when the activity is (versionCode 3).

## 7. A stage display announces itself; its Android row follows it (#1062)

PP 30.11: a TV got a new DHCP address and stayed dead until the owner edited the IP by hand — the
launcher dials the row's stored `host`.

- **Identity = the stage page's `client_id`** (`state/stage.rs::load_or_create_client_id`,
  localStorage of the TV WebView; origin = the SERVER, so it survives the TV's own address change;
  the APK has `domStorageEnabled`). No APK or wire change. Clearing the app's data gives a new id:
  the operator re-pairs by changing the row's host.
- **Only a DIRECT LAN peer announces** (`live.rs::is_direct_peer`): behind the tunnel the address
  is the client-supplied first `X-Forwarded-For` hop, and every `client_id` is public
  (`/stage/connections`), so a tunnel client could otherwise point a row anywhere. A `?preview=1`
  page never registers at all. The direct address lives in its own field (`announce_ip`), never
  `client_ip` (#990 records a tunnel page's forwarded address too): `reannounce_live` re-queues
  ONLY announced connections — re-queuing `client_ip` let a tunnel page that sent a bound TV's id
  move its row at the next operator save (re-review finding).
- ONE task (`state/stage_announce.rs`) takes the announcements in order, resolves every row's host
  at once (2 s limit, like #990) and applies the pure `presenter_core::decide_announce`:
  - never for a loopback / unspecified / link-local / multicast / broadcast address;
  - bound id + same address → `Seen` (only `announced_host` / `announced_at`, no audit);
  - bound id + new IPv4 → `Move` (host := ip) — only when the row's host is an IP literal (a NAME
    is the operator's choice, two NICs) and no OTHER row points at the new address; otherwise
    `Blocked`: one WARN per reconnect, the announcement is still recorded so Settings shows it.
    A bound NAME that does not resolve right now is `Ignore` (a DNS hiccup is no move). Every
    applied Move re-announces the live connections: a display Blocked on the address that just
    became free (two TVs swapped leases) follows at once;
  - an id bound nowhere + exactly ONE row at this address and that row UNBOUND → `Bind`. A bound row
    is never re-bound by address (an off TV's lease can go to another device between events).
- The write re-checks the row's host + binding inside its transaction
  (`AndroidStageAnnounce::expected_*` → `RepositoryError::Conflict(ANNOUNCE_STALE)`, DEBUG): an
  operator save between the decision and the write wins.
- Bind / Move = `settings_audit` source `display_announce`, actor `display:<client_id>`, one INFO
  `presenter::android_stage` line (Move: from/to). A Move hands the worker the new config via
  `AndroidStageRegistry::refresh_display` = `RefreshConfig` ONLY, never `LaunchNow` (the page that
  announced runs; a forced launch would reload it). The next tick dials the new address with a fresh
  #793 link streak and #990 page memory.
- An operator save that CHANGES the host clears `device_id` (the explicit re-pair); every manual
  create / update re-announces the live connections, so a TV already connected from the typed
  address binds at once. Settings row line `android-announced`.
- E2E `settings-android-announce.spec.ts` talks to the server over two of the runner's own
  non-loopback addresses (server on 0.0.0.0): the real stage page binds over the first, a node `ws`
  socket with `localAddress` = the second plays the same TV after a new lease. Fails loudly with
  fewer than two addresses (a GitHub runner has eth0 + docker0).

## 8. Each TV's readiness for dcontroller: `GET /api/status` (#1092, dcontroller#294)

PP 18.12.2026: the stage TV was off during the rig test and nothing said so. dcontroller's venue
readiness reads every rig thing's verdict from its own project, through the rig-service contract v2
(`dcontroller/docs/rig-service-contract.md`), and never judges it itself.

- **One status, per-TV verdicts inside it:** dcontroller's service id is `host:port` and the read is
  always `/api/status`, so a URL per TV is impossible. `stage_displays.<page id>` (the Android row's
  bound `device_id` = the page's persistent `client_id` = its `/stage/connections` id; an unbound row
  or a second row naming the same page: `row-<row id>`; the rows that are on take the page key first,
  so a switched-off old row never hides the live TV). An event set reads one with `pointer
  /stage_displays/<id>/health`, `equals "ok"`.
- **Presenter's own `health` stays `ok`:** a TV off between events must not paint presenter red on
  the Map. `state: "on"`, `switchable: false` (no `PUT /api/state`), `machine` only from
  `/etc/mediabox/machine.json` (read once per process), never the hostname.
- **The verdict is pure core** (`presenter_core::stage_readiness::judge_display`): ok = row enabled,
  page bound, connection `connected` with a heartbeat < 30 s (not only the ticker's status), the
  displayed layout = the selected one, and on `ndi-fullscreen` / `api-ambient` a video report < 20 s
  old, not paused, no cover, last frame < 3 s. Only a bad verdict of an ENABLED row adds the
  launcher's reason (adb not confirming our app for 90 s, its `last_error`; the launcher never dials
  a disabled row): a working page with flaky adb is ok — the job is the picture (#990: an app in
  front can show a dead page).
- **The frame age is judged as the page reported it, never aged by the report's age:** the diag
  rides every heartbeat (1.5 s), so a freeze shows in the next report, and a page that stops
  reporting loses its connection within 12 s. Adding the report's age would turn a healthy video bad
  whenever one heartbeat is late (grace 4.5 s) — PR #1093 review, rejected.
- **`links` (#1143, contract §1.6): the line on the Map for the NDI source that is switched on**
  (`router/rig_status/links.rs`). The state is Settings' own (`video_source_status.rs`), only the words
  are the contract's. A picture no TV page asks for (`wants_video`: a live page whose layout opens the
  video, also behind the text of `api` and `timer`) is `off` and never a fault; a source tried again
  every 30 s stays `bad` with the same reason between the tries.
- **The LED walls (#1148):** `walls.<Resolume host id>` with a verdict each, read by an event set like
  a TV's, and one entry in `links` per switched-on wall (`router/rig_status/walls.rs`). From 22. to
  27.12.2026 the SNV wall was not connected (its PC got a new address, the row in Settings held the
  number) and nothing outside presenter said so. A connected Arena without our clips stays `ok`: the
  songs wall has them only in the decks of some songs. Hosts are set by name (`resolume-snv.lan`).
- **Each TV that is switched on has a line too (#1154):** `links` entry `stage-<row id>` (never the page's id, which changes
  when a TV is paired anew), `to` = its address in Settings, the verdict of its entry (`router/rig_status/displays.rs`).
- **No new probe:** the route reads the tracker, `stage_layout_code`, the launcher's and the Resolume
  workers' snapshots.
  `/api/status` is a quiet GET (`is_quiet_get_path`): dcontroller reads it every round, so a failed
  read of the Android rows WARNs on the 1st failure and every power of two, then one INFO when it
  reads again; the machine file is read once on the blocking pool and only a finished read is kept.
- **Problems are Slovak** (the owner reads them on dcontroller's Map); the tests pin the texts.
