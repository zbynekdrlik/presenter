---
paths:
  - "crates/presenter-core/src/stream.rs"
  - "crates/presenter-core/src/stream/**"
  - "crates/presenter-server/src/drive/**"
  - "crates/presenter-server/src/playback/**"
  - "tests/e2e/stream-playback.spec.ts"
  - "crates/presenter-persistence/src/repository/stream*.rs"
  - "crates/presenter-server/src/**/stream*.rs"
  - "crates/presenter-server/src/router/stream/**"
  - "crates/presenter-api/src/stream/**"
  - "crates/presenter-ui/src/**/stream*.rs"
  - "crates/presenter-ui/src/components/stream/**"
  - "crates/presenter-migration/src/*stream*.rs"
---

# Stream-graphics subsystem (Resolume replacement, epic #718)

A nameable transparent WASM page (`/stream/{slug}`, an OBS browser source) renders one exclusive
BASE scene + a set of OVERLAY scenes, composed of typed elements (image/countdown/lyrics/verse).
The BINDING design is epic #718 comment "Stream graphics architecture" + ADR `0009-stream-graphics.md`.
Layers shipped so far: #703 schema+entities, #704 core types, #705 repository. Router/state (#706+),
Companion, and the WASM pages come later — the invariants below cross those PRs.

The full text of this rule is in `.claude/rules-reference/stream-graphics.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 11: serde tag is `"kind"`, not `"type"`
- 17: Entity ids are `i32`; DTOs + repository params are `i64`
- 24: `config_revision` bumps on CONFIG writes, NOT activation
- 32: Repository error-status taxonomy (on top of `repository-error-pattern.md`)
- 45: `load_output_def` degrades per-element, never whole-def
- 50: Repository tests: isolated single-connection in-memory DB
- 61: JSON test fixtures with hex colors break `r#"..."#`
- 68: Companion `stream_*` commands (companion/stream.rs, #711)
- 86: Server-side (state/router) tests: one DB per `AppState::in_memory()`; unique slugs anyway (#706/#707)
- 106: Stream API is SLUG-addressed; show state lives in `/def` + the outputs list (no `/show` route)
- 115: Element create/PATCH body is the RAW props object, flattened — NOT `{"props":…}`
- 128: Frame validation is SPLIT (position off-canvas-OK vs size positive) — a bound change touches 3 test layers
- 142: Asset pipeline on disk (#708)
  - 146: Where the dir comes from:
  - 154: Route split: upload is `POST /stream/assets` (multipart field `file`), list is `GET /stream/api/assets`
  - 156: axum default body limit is 2 MiB
  - 160: `tokio::fs` works in presenter-server
  - 162: Serve/delete are id-addressed, traversal-safe:
  - 167: **Deploy survival:** no deploy step touches the folder; Import Data deletes only inside `…/libraries/`.
  - 170: `NewStreamAsset` is now re-exported at the persistence crate root
- 172: WASM output page (`/stream/{slug}`, #709+) — page-lane gotchas
  - 174: OBS transparency needs an `html` override, not just `body`.
  - 181: The timer model has NO id-addressable registry.
  - 190: Parallel-lane WS decoupling: parse NEW LiveEvents from RAW JSON, don't import them.
  - 199: Client def-sync rule (arch §6/§8):
  - 205: **Route precedence:** register `GET /stream/{slug}` (the program `display`) AFTER the `/stream/api/*` (#707) +…
- 209: Content elements — lyrics + verse (#710)
  - 211: Content REUSES existing events; events that EXIST on-tree are IMPORTED, not mirror-parsed.
  - 221: `Stage.current` (main/translation) is LAYOUT-INDEPENDENT — the surface=stream client gets worship content under ANY operator layout.
  - 230: Cold-load content on WS connect (parity with the countdown's `/timers/overview`).
  - 236: Leptos double-move trap: a non-`Copy` `String` style can be captured by only ONE `<Show>` child closure.
  - 245: The 4000-char / overflow AC is satisfied by `.stream-element { overflow:hidden }`
  - 250: Shared text-style CSS helpers live in `components/stream/style.rs`
  - 253: Shadow px are px at the 1080-px canvas, emitted in `vh` (#860).
- 259: Transitions — scene crossfade + content fade/cut (#716)
  - 261: CSS crossfade primitive = `@starting-style` + a SINGLE `opacity` transition + inline dynamic `transition-duration`.
  - 268: Fade-OUT before unmount needs a leaving BUFFER — Leptos has no "animate before removal" for changing keyed content.
  - 273: KEY layers on a monotonic `seq`, never the scene/content id.
  - 275: The keyed-`<For>` reactive-field trap (#496/#693) applies to EVERY mutable per-layer field, not just the obvious one.
  - 283: Content fade = ONE layer machinery, `components/stream/transition.rs::Crossfade` (#716, generalised in #863), used by LYRICS and VERSE only.
  - 303: Verse AND lyrics fade as ONE text block (#863, `components/stream/text_block.rs`).
  - 331: Scene reconcile = a `RwSignal<Vec<SceneLayer>>` + one Effect on `def`+`show_state`.
  - 339: Transition resolution is a THREE-level chain since #752, NOT two — `scene.transition_ms ?? kind-level ?? default_transition_ms`.
  - 351: Countdown content-transition default is `Fade{300}` from core
  - 355: `FadeThrough { duration_ms }` (#834, wire `fade_through`) = fade the old text OUT, then mount the new one and fade it IN.
- 373: Bundled OFL fonts (#717) — trunk `copy-dir` + relative `@font-face url()`
- 393: Adding a new element KIND (#753 added `color`) — every exhaustive-match site
  - 396: core `stream.rs`: `kind_str()` + `validate_props()` arms.
  - 397: output `components/stream/scene_render.rs`: the `match el.props` dispatch → add a new per-kind component…
  - 398: editor `components/stream_editor/props_access.rs`: the `|`-patterns in `read_frame`/`with_frame_mut` (EVERY kind has a `Frame`); and…
  - 399: editor `props_access.rs::default_element_props`: add the `"<kind>" =>` arm **BEFORE the defensive `_ => Verse` fallback** — a missing arm…
  - 400: editor: a line in `KINDS` of `element_list.rs` and an arm with its fields in `ElementForm` (`element_form.rs`)…
  - 402: NON-exhaustive sites that DON'T need touching (they have `_`/`if let`/`matches!`): `props_access.rs` `read_ts`/`with_ts_mut` (`_ =>…
- 404: Uploaded web fonts (#778) — table + FontStore + read-fonts + font-wait
  - 408: `validate_props(props, extra_families: &[String])`
  - 409: Storage mirrors `stream_assets`:
  - 410: **Magic-byte gate:** accept only raw ttf (`00 01 00 00` / `true`) + otf (`OTTO`); reject `.ttc` (`ttcf`), woff/woff2 (`wOFF`/`wOF2`) → 422…
  - 411: `read-fonts` (Google fontations) API
  - 412: `document.fonts` font-wait (no fallback flash):
  - 413: **Editor picker:** `TextStyleForm` takes a `fonts: RwSignal<Vec<StreamFont>>` prop (threaded from `ctx.fonts` at all 6 call sites); options…
  - 414: Test trap (shared `cache=shared` in-memory DB + family-global delete scan):
  - 415: Browser loadability gate (#778 reopen) — read-fonts accepting a font does NOT mean a browser will render it.
  - 416: Broken-font test fixtures are DERIVED in memory, never committed
  - 417: Face weight from the STYLE NAME (#830) — never trust a default OS/2 weight alone.
  - 424: Stored faces are re-derived (#830), no schema change.
  - 434: `StreamFont.styleName` (#830) is NOT a column.
  - 435: `TextStyle.italic: Option<bool>` (#830)
  - 436: Deriving test FACES (#830):
  - 440: Import script `scripts/ops/import-resolume-fonts.sh <base-url> [--dry-run]`
- 442: Lower thirds / nameplates ("menovky", #779) — a NEW pattern class: runtime "transient content" separate from the element
  - 446: `StreamElementProps::LowerThird` is the LOOK only
  - 447: The plate LIST is a NEW table `stream_nameplates`
  - 448: WHICH plate is on air is IN-MEMORY runtime state
  - 449: The editor preview holds a SAMPLE plate (#970).
  - 450: Auto-hide runs SERVER-side
  - 451: **Output animation** (`components/stream/element_lower_third.rs`) mirrors the scene crossfade: seq-keyed `PlateLayer` list…
  - 452: **API:** `GET|POST /stream/api/outputs/{slug}/nameplates`, `PATCH|DELETE /stream/api/nameplates/{id}`, `PUT…
  - 453: **Companion** got its FIRST server-populated dropdown + presets: a `nameplates {output, plates:[{id,name,role}]}` OutgoingMessage (sent on…
  - 454: Companion nameplate GRID (#870): a button addresses a SLOT = a 1-based position in the `stream` plate list, never a plate id.
- 465: Timer overlay as a stream output — letter spacing + countdown box + timer_id honoured (#785)
  - 469: `TextStyle.letter_spacing_em: Option<f32>`
  - 470: `TextStyle.uppercase: Option<bool>` (#831)
  - 471: `Countdown.box: Option<TextBox>`
  - 472: `element_countdown` now HONOURS `timer_id`
  - 473: Seed migration `m20260920_000001_seed_timer_output`
- 475: Playback element (#843) — a keyless Google Drive folder mirror
  - 481: **Core** lives in the `stream/playback.rs` submodule (`stream.rs` sat at 920 prod lines): `parse_drive_folder_url` (pure; host…
  - 491: Drive client = ONE module, `presenter-server/src/drive/`
  - 512: **Types the mirror keeps** (`playback/manifest.rs::playable`): jpeg/png/webp/gif/avif/bmp and `video/mp4|webm` — NOT `image/*` wholesale…
  - 516: Sync (`playback/sync.rs::sync_folder`)
  - 522: Per-file failures (review finding: a file that always fails used to be re-downloaded and WARN-logged on every pass)
  - 528: Mirror byte budget (review finding: only a per-file cap existed)
  - 534: Retired files (found while fixing the review)
  - 538: Worker (`state/stream_playback.rs`)
  - 554: **`syncing`** = the folder is in `PlaybackSync.pending`: a refresh marks its folders at once (so the API shows it before the worker wakes)…
  - 562: **Clippy trap seen here**: a `loop { match x.try_recv() { … => {}, … => break } }` fails `clippy::while_let_loop` under `-D warnings`…
  - 564: Routes (`router/stream/playback.rs`)
  - 574: Output (`components/stream/element_playback.rs` + pure `playback_model.rs`)
  - 597: Hidden page = the loop holds; a removed video drops its media (#868).
  - 615: E2E (`stream-playback.spec.ts`)
  - 626: Live check of the playback element on dev (2026-10-12)
- 646: Composition presets (#1022) — scenes are owned by ONE preset, linked by others

<!-- rules-split f3e38f97 a7343fdb 670e51a9 9ce6bc9e 96f90ed1 f7959798 0d2eca65 2fc2fd7b fa175980 d4277cc1 450b12ef a8d5d74e 5dfb1407 2edbcd26 b79c658b 17f28da2 7ad37d53 a9003ef2 f397a12e e2546432 9b58ebf2 cb13ef54 7af9d6ba -->

## Newest sections, in full

## Playback element (#843) — a keyless Google Drive folder mirror

[… the earlier parts of this section are in the reference file]

- **Clippy trap seen here**: a `loop { match x.try_recv() { … => {}, … => break } }` fails
  `clippy::while_let_loop` under `-D warnings` — write `while let … = x.try_recv() {}`.
- **Routes (`router/stream/playback.rs`)**: `GET /stream/api/playback?url=` (422 for a non-folder
  link), `POST /stream/api/playback/refresh {url?}` → 202 (the url's folder joins the next pass
  even unsaved; a bare POST without Content-Type works too), `GET /stream/playback/{folder_id}/{file_id}` — both segments must be Drive ids
  AND the file must be in the manifest's items or retirees (which supply ext + `Content-Type`). A small
  single-range handler (`router/ranges.rs`, `parse_range`: `a-b`, `a-`, `-n`; multi-range / other unit / reversed →
  200 whole; past the end → 416 `bytes */len`), body streamed by `async_stream::try_stream!` in a
  fn whose return type `impl Stream<Item = io::Result<Bytes>>` pins the macro's `e.into()` error
  type. The playlist URL carries `?v=<12-hex of size|date>`, so `max-age=3600` never serves a
  replaced file. The playlist leaves out items whose file is missing on disk (no 404 on air),
  logged at DEBUG only — every playlist GET passes there, and the next sync re-downloads the file.
- **Output (`components/stream/element_playback.rs` + pure `playback_model.rs`)**: fetch the
  playlist (only for a parseable link — a 422 would log on the broadcast page), refetch every
  60 s (every 5 s while empty) via a self-rescheduling `Timeout` that stops once the element is
  disposed. A `Cursor` with
  a TICKET per step: a photo's timer, a video's `ended`/`error` and a pending fade-through mount
  act only while their ticket is current. Layers keyed on `seq`; `Cut` swaps; `Fade` fades the
  new layer in over the old one, which stays OPAQUE (`held`, no `--leaving` class) until it is
  dropped — two layers fading against each other dip a full-frame photo to ~75 % mid-fade (review
  finding); `FadeThrough` fades the old out, then mounts the new (`settle`). The fade is clamped
  to half a photo (`Change::clamped`) so layers never pile up. The CSS state is read reactively
  by seq inside the keyed `<For>` child (`MediaLayer::fading_out`). Photos hold `image_seconds`,
  plus the fade-out only when the photo had to WAIT for it. A ONE-item folder: the photo stays
  put; its video gets `prop:loop` (reactive on the playlist length, so a folder that gains items
  lets it end) instead of remounting each loop. Videos: `prop:muted` + bare `autoplay playsinline` + an explicit
  `play()` on mount; an unmuted video the browser refuses (`NotAllowedError`) is retried muted, a
  video that still will not start / errors is skipped after 1 s, and a STALLED one (neither
  `ended` nor `error`) by a watchdog armed on `loadedmetadata` (`video_watchdog_ms`: duration +
  15 s, so a late or buffering start is not cut; 10 min when the duration is unknown) or 30 s
  without metadata. An image that fails to load
  is skipped too. Media failures log with
  `console.log`, NOT warn: the editor's preview iframe runs in open-source Chromium, which cannot
  decode H.264 (`canPlayType` "", `play()` rejects `NotSupportedError`, no console line of its
  own) — a warn there would red every zero-console editor spec.
- **Music (`components/stream/music.rs`, #1185) belongs to the page, not to the element:** a new
  `config_revision` rebuilds every scene, so an element's own player would begin anew at every edit.
  The songs are `songs` of the playlist, apart from `items`. A `?preview=1` page has no player. A browser
  outside OBS needs one click, or `--autoplay-policy=no-user-gesture-required`.
- **Copies for a browser without the licensed codecs (#1188).** OBS plays H.264 and AAC, a plain Chromium
  (vswitcher, streamer, Playwright) does not. Each `mp4` and `m4a` gets a `<file id>.plain.webm` beside it:
  `playback/plain.rs` runs `ffmpeg`, `state/stream_copies.rs` says of which file, after each pass, one at a
  time, the smallest first. The playlist names both; the page asks its browser (`components/stream/codecs.rs`)
  and leaves out what it can play neither way. So a wrong or missing copy never touches OBS. The service's
  `CPUQuota` counts `ffmpeg` too, so it has one thread: a copy takes about the film's length. A new version of the
  original stops the conversion or throws the copy away. Copies use at most half of the byte budget.
- **Hidden page = the loop holds; a removed video drops its media (#868).** obs-browser calls
  `WasHidden(true)` for a source no view shows (also with `shutdown` off), so the OBS `pre` page
  is a HIDDEN page most of a 30 h session. It used to mount a new `<img>`/`<video>` per item
  unseen, and a removed `<video>` kept its media player + buffers until a major GC that a ~2 MB
  JS heap seldom runs (the stream-pp renderer reached ~3.3 GB). Now `item_done` parks a finished
  item's ticket in `Player.due` while `document.visibilityState == "hidden"`, and ONE
  `window_event_listener_untyped("visibilitychange")` per element (the event bubbles from the
  document to the window; removed in `on_cleanup`) resumes a still-current `due` once visible:
  a parked PHOTO gets a fresh full `image_seconds` hold (the page turns visible when a view first
  shows the output, OBS preview or program, and an item change must not land on that moment), a
  parked video advances at once. The first mount, the playlist refetch and the settle/fade timers are unchanged.
  `PlaybackVideo`'s `on_cleanup` runs `pause()` + `removeAttribute("src")` + `load()`: with no
  source the load algorithm ends at NETWORK_EMPTY without an `error` event, and `load()` cancels
  queued media events. Not for `<img>` (not needed: each URL is one memory-cache entry). Logs are
  `console.log`. Playwright disables renderer backgrounding, so a test reaches this path only by
  overriding `document.visibilityState`/`hidden` as own properties (the WASM getter is
  structural, it reads them) and dispatching a BUBBLING `visibilitychange` — `new Event(…)`
  defaults to `bubbles: false`, which a window listener never sees.
- **E2E (`stream-playback.spec.ts`)**: a Node mock Drive inside the spec (listing + HEAD/GET
  download, fixtures `tests/e2e/fixtures/playback/` = two 64×64 PNGs + a 1 s 64×64 H.264
  baseline MP4, `-movflags +faststart`). The output-loop test is `@video-codec` → the
  `chrome-video` project (branded Chrome, H.264, `--autoplay-policy=user-gesture-required`; muted
  `play()` is allowed there). It records layer mounts with a `MutationObserver` + `ended`/`error`
  CAPTURE listeners on `document` (media events do not bubble) from an init script, and asserts
  red → blue → clip → red back to back with the clip's `ended`. The editor test's Obnoviť step
  first REMOVES a photo from the mock folder, so "1 fotka / 1 video" can only come from the
  refresh (review finding: the old step passed even if refresh did nothing). `support.ts` defaults
  both Drive URLs to a dead loopback.

### Live check of the playback element on dev (2026-10-12)

A real public Drive folder (5 JPEGs) through the editor on dev: „+ Prehrávanie", paste the link,
seconds 3, Uložiť → the status line read „5 fotiek / 0 videí, synchronizované HH:MM" within a few
seconds, the files sat in `/opt/presenter-dev/stream-assets/playback/<folder>/` with a
`manifest.json`, and `/stream/<slug>` cycled three photos in playlist order with a transparent
background and a clean console. Use a throwaway output on DEV for this (`POST
/stream/api/outputs`), never an operator's output on SNV/PP.

A release check on SNV/PP stays read-only (v0.4.314):
- Probe `GET /stream/api/playback?url=https%3A%2F%2Fexample.com%2Fx`. It answers 422 with
  „neplatný odkaz na priečinok Google Drive" and nothing is queued.
- An unknown `/stream/playback/<25 zeros>/<25 zeros>` must answer 404.
- In the browser, open `/ui/stream?tab=scenes&output=stream`. The editor otherwise reopens the
  output the profile last used, which may have no scene.
- The `[data-role^="stream-add-element-"]` buttons exist only after a scene's „Upraviť prvky"
  (`stream-scene-edit`, UI only). Read `stream-add-element-playback`, but never click an add
  button there: it creates an element on the operator's scene.


## Composition presets (#1022) — scenes are owned by ONE preset, linked by others
- Tables: `stream_presets` (one `is_active`), `stream_scenes.preset_id` = the OWNER, `stream_preset_scenes`
  = what a preset SHOWS (own + linked): `position` (the preset's own order), `remembered_active` (its
  look when switched away), `forked_from_scene_id` ("znova zdieľať"). Repository: `repository/stream_presets.rs`
  + the `_in` / `_for` variants in `stream.rs` (`create_stream_scene_in`, `set_scene_order_in`,
  `load_output_def_for(slug, preset)`); the plain names mean "the ACTIVE preset" (Companion, OBS page).
- Live state never moved: `stream_outputs.active_scene_id` + `stream_scenes.is_active` belong to the
  ACTIVE preset. `scene_in_output` refuses (422) a scene the active preset does not show, so nothing
  outside it can go on air. A switch writes the outgoing preset's live look into `remembered_active`,
  applies the incoming one's (nothing remembered → the output is cleared) and bumps EVERY output.
- **A write in a preset that is not on air must not bump `config_revision`** (`bump_if_shown`, and
  `preset.is_active` checks in create / reorder / fork / reshare / unlink): a bump makes every OBS page
  of that output rebuild its layers = a visible blink on air. The editor of an off-air preset therefore
  refetches on EVERY `StreamConfigChanged` of its output (`stream_editor.rs`) and installs any def it
  fetched (`reload_def` skips `should_install` when not live: the revision orders nothing there).
- Anything that scans "all elements" (the playback mirror) reads `all_stream_element_props`, never the
  per-output defs: those list only the active preset, and an off-air preset's folder would be pruned.
- A new preset references the scenes its source SHOWS, so a chain always links the owning scene. A
  scene name is unique per output WITHIN each preset that shows it (`ensure_scene_name_free`); a fork
  keeps the name (it replaces the link in its preset).
- Seeded test DBs already hold scenes / elements (the timer output seed): never count ALL elements in
  a repository test, look for your own.
