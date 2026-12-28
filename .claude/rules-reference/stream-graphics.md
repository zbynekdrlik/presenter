# Full text of `.claude/rules/stream-graphics.md` (kept by `airuleset.py rules-split`)

# Stream-graphics subsystem (Resolume replacement, epic #718)

A nameable transparent WASM page (`/stream/{slug}`, an OBS browser source) renders one exclusive
BASE scene + a set of OVERLAY scenes, composed of typed elements (image/countdown/lyrics/verse).
The BINDING design is epic #718 comment "Stream graphics architecture" + ADR `0009-stream-graphics.md`.
Layers shipped so far: #703 schema+entities, #704 core types, #705 repository. Router/state (#706+),
Companion, and the WASM pages come later — the invariants below cross those PRs.

## serde tag is `"kind"`, not `"type"`
`StreamElementProps` is `#[serde(tag = "kind", rename_all = "snake_case")]` — the tag VALUE must
equal the `stream_elements.kind` column (`image|countdown|lyrics|verse`). Some early scoping text
said `"type"`; the schema column, the ADR, and the code all say `"kind"`. `ContentTransition`
defaults to `Fade{300}` (an omitted `content_transition` field deserialises to it).

## Entity ids are `i32`; DTOs + repository params are `i64`
Every `stream_*` entity `id` is `i32` (SQLite AUTOINCREMENT). The shared `presenter-core` DTOs and
the repository method signatures use `i64` (WASM/API friendly). When a client-supplied `i64` id
crosses into an entity lookup, use `i32::try_from(id).map_err(|_| RepositoryError::NotFound(...))?`
— NEVER `id as i32`, which wrap-truncates an out-of-range id into a DIFFERENT existing row (a
wrong-resource / IDOR-shaped bug). This bites the router PR the moment a route forwards a path id.

## `config_revision` bumps on CONFIG writes, NOT activation
`stream_outputs.config_revision` is bumped (via the single `bump_config_revision` helper) on every
CONFIG write: output/scene/element create/rename/patch/delete + scene reorder. It is DELIBERATELY
NOT bumped on activation (`set_active_scene` / `set_overlay_active` / `clear_stream_output`) —
activation is show-state, broadcast by the separate `StreamState` LiveEvent (arch §6/§8). Bumping
it on every scene switch would force a full def refetch and defeat the lightweight event. The client
refetches the def only when `config_revision` advances (`StreamConfigChanged`).

## Repository error-status taxonomy (on top of `repository-error-pattern.md`)
- duplicate output slug / scene name (case-insensitive, compared in Rust with `to_lowercase` — SQLite
  `lower()` is ASCII-only, names are Slovak) → `Conflict` (409).
- asset delete while referenced by an `image` element's props → `ConflictDetail(String)` (409),
  message naming the referencing scenes.
- wrong-kind activation (base-as-overlay / overlay-as-base), scene-not-in-output, props tag≠kind,
  core `validate_props` failure → `Invalid(String)` (422).
- a MISSING body-referenced scene (activation) → `TargetNotFound` (422, the documented "missing body
  target" variant), distinct from a missing URL resource → `NotFound` (404).
`RepositoryError::ConflictDetail(String)`→409 and `Invalid(String)`→422 were added in #705 and are
already wired in `router.rs`'s central `From<anyhow::Error> for AppError` — reuse them, don't add a
parallel taxonomy.

## `load_output_def` degrades per-element, never whole-def
An element whose stored `props` JSON fails to parse is SKIPPED with a `tracing::warn!` — the def
still returns. Order is deterministic: scenes by (kind: base<overlay, then position, then id),
elements by z_order.

## Repository tests: isolated single-connection in-memory DB
`Repository::connect_in_memory()` (`sqlite::memory:?cache=shared`) gives EACH call its own DB: sqlx
rewrites `:memory:` to a unique `file:sqlx-in-memory-{seqno}` per parsed URL (sqlx-sqlite 0.8.6
`options/parse.rs:20-24`; sea-orm 1.1.20 parses once per `Database::connect`), shared only by that
pool's connections. So it does NOT contaminate across tests (corrected in #813; this section used to
claim one process-wide DB). `stream_tests.rs` builds its own repo for the PRAGMA/single-connection
control: `ConnectOptions` with `max_connections(1).min_connections(1)`,
`execute_unprepared("PRAGMA foreign_keys = ON")` (required for the FK CASCADE-delete tests to fire),
`Migrator::up`, then `Repository { db }` (the `db` field is `pub(crate)`). Copy this idiom for any
stream repo test.

## JSON test fixtures with hex colors break `r#"..."#`
A raw-string fixture containing a color like `"#ffffff"` contains the sequence `"#`, which CLOSES an
`r#"..."#` raw string early → a confusing `unknown prefix` parse error. Use `r##"..."##` for any
JSON fixture that embeds a `#rrggbb`/`#rrggbbaa` value. (Building the fixtures with
`serde_json::json!({...})` instead of raw strings sidesteps this entirely — the `#` lives in a
normal string literal — and is what the #707 router tests do.)

## Companion `stream_*` commands (companion/stream.rs, #711)
Wire contract is FIXED (arch §7 + the built JS plugin `ops/companion/presenter/lib/stream.js`):
`stream_scene_set` / `stream_overlay_on` / `_off` / `_toggle` → `{scene, output?}`;
`stream_scene_clear` / `stream_clear` → `{output?}`. `output` defaults to `"stream"` (both plugin- and
server-side); the payload structs use `#[serde(deny_unknown_fields)]` (the plugin sends exactly those
fields). Scenes are addressed by NAME, case-insensitively — there is NO scene-by-name repository query,
so `companion/stream.rs` resolves name→id via `load_output_def(slug)` + a `to_lowercase()` match
(consistent with the repo's own uniqueness rule; unique-per-output ⇒ first match is unambiguous, and it
can't leak across outputs since the def is per-slug). Execute via the `AppState::stream_activate_scene /
stream_set_overlay / stream_clear` methods (NEVER the repository directly) so `LiveEvent::StreamState`
fires. Kind validation is delegated to those methods (base-as-overlay / overlay-as-base →
`RepositoryError::Invalid`); surface EVERY refusal (unknown output/scene, wrong kind, bad payload) as the
non-fatal `OutgoingMessage::Error` reply the plugin logs — never a panic. Variables `stream_scene`
(active base name or `-`) / `stream_overlays` (comma-joined active overlay names or `-`) are resolved
async in the live-loop (see `live-events.md`), not in the sync `apply_live_event`. The dispatch arm goes
in `protocol.rs::handle_command` (where every command dispatches, post the protocol.rs extraction), NOT
literally in `mod.rs` — the arch's "mod.rs" wording predates that split.

## Server-side (state/router) tests: one DB per `AppState::in_memory()`; unique slugs anyway (#706/#707)
`AppState::in_memory()` uses `Repository::connect_in_memory()`, which is a separate DB per call (see
above, corrected in #813: the old "ALL server tests share ONE DB" claim was wrong). Two tests on two
`AppState`s never see each other's rows; two tasks on ONE `AppState` share it. The convention stays:
**each test creates its own uniquely-slugged output** (`s706-<name>` / `t-<name>`) and operates on
THAT, not the seeded `stream` output, so the intent stays readable and a test that shares one state
between tasks cannot race on `active_scene_id`. The per-`AppState`
`LiveHub` is NOT shared, so hub-subscription assertions (`live_hub().subscribe()` + `try_recv`) are
safe as-is.

When a server test asserts across ALL outputs (a global list, or "unchanged → nothing sent"), the
#814 reference uses a fully isolated `AppState` over a temp-file SQLite DB (that also works; given
the per-call isolation above, `AppState::in_memory()` would be isolated as well):
`presenter_persistence::Repository::connect(&DatabaseSettings::new(format!("sqlite://{}?mode=rwc",
tempdir.join("x.db").display())))` + `AppState::new(repo, None, <companion_enabled>, 18_175,
ResolumeRegistry::new()?, AndroidStageRegistry::new(), OscBridge::new(&OscConfig::default()),
AbleSetBridge::new())`, keeping the `TempDir` alive (reference: `companion/catalog_tests.rs::
isolated_state`, #814). sqlx turns on the shared cache for any `:memory:` URL (`parse.rs:22`); only
`cache=private` would give each pooled connection its own empty, un-migrated DB.

## Stream API is SLUG-addressed; show state lives in `/def` + the outputs list (no `/show` route)
Output-scoped routes take the output SLUG, not the numeric id: `/stream/api/outputs/{slug}/scenes`,
`.../active-scene` (PUT, body `{"sceneId":N}`), `.../overlays/{scene_id}` (PUT), `.../clear` (POST),
`.../def` (GET). Only scene/element mutation routes take numeric ids (`/stream/api/scenes/{id}`,
`/stream/api/elements/{id}`). There is NO `/show` endpoint — read current show state from
`GET /stream/api/outputs` (summaries) or `GET /stream/api/outputs/{slug}/def` (`activeSceneId`,
`configRevision`). A verification curl against `/outputs/1/...` 404s with `"stream output not found"`
(the numeric string is looked up as a slug).

## Element create/PATCH body is the RAW props object, flattened — NOT `{"props":…}`
`POST /stream/api/scenes/{id}/elements` and `PATCH /stream/api/elements/{id}` take the RAW
`StreamElementProps` JSON DIRECTLY as the whole body: the serde-tagged enum flattened at the top
level (the `kind` tag + that kind's fields, top-level snake_case; a nested `frame`/`TextStyle` is
camelCase). It is NOT wrapped in `{"props": {…}}` — wrapping it 422s with `missing field \`kind\``
(the handler deserialises the body straight into `StreamElementProps`, and `kind` is then absent at
the top level). The WASM editor does this correctly (`components/stream_editor/mod.rs::save_props`
PATCHes `&props`); a hand-rolled curl must send the flattened object, e.g.
`{"kind":"image","asset_id":2,"fit":"contain","frame":{"xPct":10,"yPct":10,"wPct":30,"hPct":20},"opacity":1}`.
Verified live 2026-08-24 (#751). PATCH replaces props only — `z_order` is preserved (reorder is the
`/elements/order` route); `frame` position may be off-canvas (x/y negative or past 100, bounded by
`presenter_core::STREAM_FRAME_POS_*`) — the editor warns when fully off-canvas but never clamps (#751).

## Frame validation is SPLIT (position off-canvas-OK vs size positive) — a bound change touches 3 test layers
`validate_frame` (core `stream.rs`) is NOT one range: `validate_frame_pos` (x/y) allows off-canvas
`STREAM_FRAME_POS_MIN_PCT..=MAX_PCT` (-200..=300) so an element can slide in / bleed off / move up
past the top; `validate_frame_size` (w/h) stays `0 < v <= STREAM_FRAME_SIZE_MAX_PCT` (300). `validate_pct`
(0..=100) is now ONLY for text `size_pct` — do not fold frame back into it. When you change a frame
bound, a hardcoded boundary-value assertion lives in THREE places: the core unit tests (`stream.rs` `#[cfg(test)]`), the server router test
(`crates/presenter-server/src/router/stream_tests.rs` — the `xPct` "invalid → 422" case), AND the
editor E2E (`tests/e2e/stream-editor.spec.ts` — the `stream-frame-x` "invalid → inline 422" case).
`#751` widened 100→300 and both the router test and the E2E asserted `xPct=150 → 422`, which silently
became VALID; grep every `150`/`xPct`/`out of range` frame assertion before pushing a bound change.
New `StreamValidationError` variants are additive-safe (no exhaustive `match` on it outside `stream.rs`),
but a new `pub const` needs adding to the `lib.rs` `pub use stream::{…}` re-export or `presenter_core::NAME`
won't resolve (per `quality-gates.md`; #751 review 🔵).

## Asset pipeline on disk (#708)
Uploaded images live at `<stream_assets_dir>/<sha256>.<ext>` (ext ∈ png|jpg|webp), one file per
sha256 (dedup), NOT DB blobs. The bytes layer is `state/stream_assets.rs` (`AssetStore` + pure
`detect_image`/`sha256_hex`/`image_dims`/`resolve_dir`); the metadata row is #705's repository.
- **Where the dir comes from:** `AppState.stream_assets_dir` (one field, resolved once at construction
  via `stream_assets::resolve_dir()`): `PRESENTER_STREAM_ASSETS_DIR` → sibling of `PRESENTER_DB_URL`'s
  sqlite file → cwd `./stream-assets`. Prod/dev units set both `WorkingDirectory` and `PRESENTER_DB_URL`,
  so all paths land on `<deploy-dir>/stream-assets`. Handlers get `state.asset_store()`; tests set an
  isolated `TempDir` via `#[cfg(test)] set_stream_assets_dir`. The startup `ensure_stream_assets_dir()`
  is wired in `main.rs` — and is therefore `pub`, not `pub(crate)`: `main.rs` is a SEPARATE crate root
  from the lib, so a `pub(crate)` method called only from `main.rs` is dead code to clippy (`-D warnings`
  failed CI on exactly this, Pipeline 32455457688). Any `AppState` method `main.rs` calls must be `pub`.
- **Route split: upload is `POST /stream/assets` (multipart field `file`), list is `GET /stream/api/assets`**
  — a `POST /stream/api/assets` 405s. Verification curl: `curl -F 'file=@x.png;type=image/png' $P/stream/assets`.
- **axum default body limit is 2 MiB** — ANY multipart/upload route MUST add
  `.layer(DefaultBodyLimit::max(N))` (on the `post(..)` MethodRouter) or real images 413 before the
  handler. The 20 MiB business cap is enforced separately in the handler (precise 413 + message);
  the layer is a higher DoS ceiling.
- **`tokio::fs` works in presenter-server** even though the workspace `tokio` features omit `fs` —
  it's on via feature unification (`ai/proxy.rs` uses it in prod). Don't waste time re-adding the feature.
- **Serve/delete are id-addressed, traversal-safe:** `GET/DELETE /stream/assets/{id}` (DB i64 id); the
  file name is built from the stored sha256 + mime→ext, never client input. `AssetStore::path_for`
  refuses anything not `^[0-9a-f]{64}$` + whitelisted ext. Serve sets
  `Cache-Control: public, max-age=31536000, immutable`. Delete = row first (guard → 409 via
  `ConflictDetail`) then best-effort file removal.
- **Deploy survival:** the deploy `rsync --delete` is scoped to `…/libraries/`, never the deploy-dir
  root; the binary is `scp`'d. So `stream-assets/` (sibling of `libraries/`) is never deleted — no
  workflow change needed; documented in `docs/configuration.md`.
- **`NewStreamAsset` is now re-exported at the persistence crate root** (`presenter_persistence::NewStreamAsset`),
  not only under the private `repository` module.
## WASM output page (`/stream/{slug}`, #709+) — page-lane gotchas

- **OBS transparency needs an `html` override, not just `body`.** `styles/tablet.css` ships a BARE
  GLOBAL `html { background:#1e293b }` that trunk bundles into EVERY page. A transparent stream page
  must force BOTH transparent: the page sets `class="stream"` on `<body>` AND `data-stream="true"` on
  `document.documentElement`, and `styles/stream_output.css` overrides
  `html[data-stream="true"]` + `body.stream` to `background: transparent !important`. Scope every new
  stream CSS rule to `html[data-stream]`/`body.stream`/`.stream-*` (bundled globally, must not touch
  other pages). E2E asserts `getComputedStyle(document.documentElement).backgroundColor` == `rgba(0, 0, 0, 0)`.
- **The timer model has NO id-addressable registry.** `presenter_core::TimersOverview` has exactly
  `countdown_to_start` (a `CountdownTimerSnapshot`) + `preach_timer` — there is no per-id timer. The
  Countdown element's `timer_id` prop is currently FORWARD-LOOKING: every countdown binds to
  `countdown_to_start`. Reuse `presenter_core::format_countdown(seconds_remaining)` (the shared stage
  formatter). Tick smoothly BETWEEN server `Timers` pushes with a received-at delta —
  `seconds_remaining - floor((now_ms - received_at_ms)/1000)` — never absolute `target - Date::now()`
  (client-clock-skew footgun) and never server-cadence-only (no smooth tick). Render nothing when
  there is no snapshot, when `state == TimerState::Idle` (the un-started default), or when
  `format_countdown` returns "".
- **Parallel-lane WS decoupling: parse NEW LiveEvents from RAW JSON, don't import them.** The
  `stream_state`/`stream_config_changed` variants live in `presenter-core::live::LiveEvent` on the
  #706 branch. A WASM page lane that must compile BEFORE #706 merges parses those two frames as
  `serde_json::Value` (switch on `"type"`) into LOCAL mirror structs matching the #706 wire shape
  (`tag="type"`, snake_case, extra `type` field ignored — no `deny_unknown_fields`), and parses the
  already-existing `Timers`/`Heartbeat` through the real `LiveEvent` type. The wire shape IS the
  contract, so nothing changes at integration. Model the reconnect/backoff/zombie hook on
  `ws/stage.rs`; a stream output page is a passive CONSUMER — send NO presence and NO heartbeat ACK
  (like the plain `ws/mod.rs` hook), just read + reset the zombie deadline on any frame.
- **Client def-sync rule (arch §6/§8):** apply `StreamState` directly; refetch the def on an unknown
  scene id OR a higher `config_revision`, on `StreamConfigChanged`, and on every WS reconnect (the
  live hub does not replay). Derive show-state from the def on cold load
  (`active_scene_id` + overlay `is_active` flags). The OBS output page is deliberately CHROME-FREE:
  NO version label (it would leak onto the broadcast) — the project's version display lives on the
  operator UI, not here.
- **Route precedence:** register `GET /stream/{slug}` (the program `display`, `router/wasm_ui.rs`) AFTER
  the `/stream/api/*` (#707) + `/stream/assets/*` (#708) prefixes; axum 0.8 / matchit 0.8 resolve a
  static segment before a `{param}` sibling, and `api`/`assets` are reserved slugs, so no collision.

## Content elements — lyrics + verse (#710)

- **Content REUSES existing events; events that EXIST on-tree are IMPORTED, not mirror-parsed.** The
  raw-JSON mirror-struct trick above is ONLY for the not-yet-merged #706 events. Lyrics bind to
  `LiveEvent::Stage { snapshot }` (tag `stage`) → `snapshot.current` (a `StageDisplaySlide`:
  `.main`/`.translation`); verse binds to `LiveEvent::BibleSlide { output: BibleSlideOutput }`
  (tag `bible_slide`: `main_text`/`main_reference`/`secondary_text`/`secondary_reference`) and
  `LiveEvent::BibleCleared` (tag `bible_cleared`). All three exist in `presenter-core::live` today,
  so `ws/stream.rs` parses them through the REAL `LiveEvent` type in `handle_text`. `bible_slide`
  ⇒ `Some(output)`, `bible_cleared` ⇒ `None` — one `RwSignal<Option<BibleSlideOutput>>` (None = no
  verse). Stage never needs a separate clear event: a broom/clear arrives as a `Stage` snapshot with
  `current == None`, which the lyrics element already renders as nothing.
- **`Stage.current` (main/translation) is LAYOUT-INDEPENDENT — the surface=stream client gets worship
  content under ANY operator layout.** `state/stage.rs::build_stage_snapshot` sets
  `current: context.resolution.current.clone()` for EVERY layout, and
  `state/broadcasting.rs::publish_stage_context` ALWAYS publishes the camera-crew snapshot (same
  `current`) alongside (or, for the `api` layout, instead of) the operator-layout snapshot. So a
  worship trigger reaches `/live/ws?surface=stream` with a populated `current` regardless of the
  globally-selected stage layout — no `?layout=` workaround is needed for the LIVE path. Cold-load
  uses the selected `GET /stage/snapshot` (agrees with the live path's last event for worship layouts;
  it reflects the default first-presentation slide on a never-triggered server, same as the stage page).
- **Cold-load content on WS connect (parity with the countdown's `/timers/overview`).** A reconnecting
  OBS source must recover the CURRENT lyrics/verse, not wait for the next trigger — so the connected
  Effect also `spawn`s `GET /stage/snapshot` → `ctx.stage` and `GET /bible/active-slide`
  (`Option<BibleSlideOutput>`) → `ctx.bible`. Both API clients already exist (`api::stage::get_snapshot`,
  `api::bible::get_active_slide_output`). Wire the WS `stage` signal only-Some (a clear is a snapshot
  with `current: None`); wire the WS `bible` signal Some AND None (None IS the `BibleCleared` clear).
- **Leptos double-move trap: a non-`Copy` `String` style can be captured by only ONE `<Show>` child
  closure.** `<Show>` children are `move` closures that must OWN their captures. A single `line_style(...)`
  String reused across two `<Show>` children (e.g. the same `reference_style` for BOTH the main and
  secondary reference lines) is a double-move compile error — build ONE owned String per `<Show>`
  child. Inside each child, `style=css.clone()`
  (the child is `Fn`, may run on every mount, so clone). The reactive text closures (`main_text` etc.)
  ARE reusable in both the `<Show when=>` guard and the `{text}` child because they capture only the
  `Copy` `ctx.stage`/`ctx.bible` signal, so the closure is itself `Copy` (read the needed field via
  `.with()`, never `.get()` the whole large snapshot).
- **The 4000-char / overflow AC is satisfied by `.stream-element { overflow:hidden }`** (already in
  `stream_output.css`) plus per-line `white-space: pre-wrap; overflow-wrap: anywhere` — text wraps
  within the Frame and anything past the box is clipped; the container never grows past its Frame
  height. Assert `getComputedStyle(el).overflow === "hidden"` + the container's `boundingClientRect`
  height stays ≈ the Frame `h_pct`% of the viewport.
- **Shared text-style CSS helpers live in `components/stream/style.rs`** (`frame_css`, `text_style_css`,
  `css_font_family`/`css_align`/`css_justify`) — used by countdown/lyrics/verse. Add a new text element
  by reusing these, not by re-inlining the mapping (the #709 countdown was refactored onto them).
- **Shadow px are px at the 1080-px canvas, emitted in `vh` (#860).** `Shadow.{x_px,y_px,blur_px}` render
  as `value / 10.8` `vh` (`style.rs::px_at_1080_to_vh`, four decimals), because the font size is `vh` and
  the editor preview iframe is box-sized, not a scaled 1920×1080 page: an absolute-px shadow was 2-2.4×
  too big there relative to the text. OBS at 1080p is unchanged, no data migration. NEVER add another
  absolute-px render value to the stream output (every length scales with the canvas height: `vh`/`%`).

## Transitions — scene crossfade + content fade/cut (#716)

- **CSS crossfade primitive = `@starting-style` + a SINGLE `opacity` transition + inline dynamic
  `transition-duration`.** Resting `opacity:1`; `@starting-style { .X { opacity:0 } }` fades a
  freshly-inserted node IN with zero JS timing (no next-frame `requestAnimationFrame`/0-ms `Timeout`);
  a `--leaving` class (`opacity:0`) fades it OUT; `transition-duration` set inline per node (dynamic
  per scene/element). One animated property throughout ⇒ a mid-fade interruption (rapid A→B→A)
  interpolates smoothly. Chosen over `@keyframes` (animation-vs-transition conflict, pop on interrupt)
  and JS-rAF (timing fragility). Works in OBS CEF (Chromium 120+) + Playwright chromium.
- **Fade-OUT before unmount needs a leaving BUFFER — Leptos has no "animate before removal" for
  changing keyed content.** Keep the outgoing node in the list with a `leaving` flag, schedule its
  removal with `gloo_timers::callback::Timeout::new(dur + ~80, ...).forget()`, and remove via
  `layers.try_update(|ls| ls.retain(...))` — `try_update` is DISPOSE-SAFE (a Timeout firing after the
  page/element disposed is a no-op; the crate can't use `on_cleanup` for a `!Send` gloo timer).
- **KEY layers on a monotonic `seq`, never the scene/content id.** A scene/text re-entering while its
  previous copy is still leaving (A→B→A) would key-collide on the natural id.
- **The keyed-`<For>` reactive-field trap (#496/#693) applies to EVERY mutable per-layer field, not
  just the obvious one.** A keyed `<For>` does NOT re-run `children` when a field flips, so BOTH
  `leaving` AND `duration_ms` must be read REACTIVELY by seq (`Signal::derive(move || layers.with(...))`),
  and the child must apply them via reactive closures (`class:...=leaving`, `style=move || format!(...)`).
  Real #716 bug: `duration_ms` was passed as a plain `u32` baked into the inline style at creation, so
  `mark_leaving` re-pointing the outgoing base to the incoming scene's duration was a DEAD WRITE — the
  scene faded over its creation duration while its removal timeout used the new one → a pop when
  per-scene overrides differ. Catch it by reading + review.
- **Content fade = ONE layer machinery, `components/stream/transition.rs::Crossfade` (#716,
  generalised in #863), used by LYRICS and VERSE only.** (The countdown left it in #776: its digits
  swap in place in one text node.)
  - Props:
    - `content: Memo<String>`, a content KEY: the Memo dedups, so unchanged re-derived content never
      animates;
    - a `ContentTransition`;
    - the wrapper's role and class;
    - a `fill` flag;
    - `render: LayerRender` (`Arc<dyn Fn(CrossfadeLayer) -> AnyView + Send + Sync>`): draws ONE
      layer. `CrossfadeLayer { content, leaving }` are `Signal`s read by seq, because `Cut` updates a
      layer in place and `leaving` flips later (the keyed-`<For>` trap above). `Send + Sync` because
      the layers render inside a `<Show>`; the `<For>` children closure is built once outside the
      `view!` and `.clone()`d into it.
  - Layers stack in ONE CSS grid cell: `.stream-crossfade { display:grid }`, every layer
    `grid-area:1/1`, and `--fill` (`grid-template-columns: minmax(0,1fr)`) lets the text wrap.
  - `Fade` marks old layers leaving and adds the new one. `Cut` replaces atomically (never 2
    layers). `FadeThrough` is described below.
  - The wrapper renders ONLY when a layer exists, so empty or cleared content is DOM-ABSENT. That
    preserves the #710 `toHaveCount(0)` count-0-on-clear/toggle contract.
- **Verse AND lyrics fade as ONE text block (#863, `components/stream/text_block.rs`).** Never give
  the lines of one element separate crossfades: before #863 each line was its own crossfade in a
  centred flex column, so an unchanged line (the verse reference, the lyrics translation) never
  faded and JUMPED (151 px measured on dev) when the taller outgoing layer of the line above was
  removed and its grid cell shrank.
  - The element encodes the lines it SHOWS into one key, `block_key(&[String])`: a JSON array, empty
    when nothing is shown. A toggled-off line (`show_secondary`, `show_main`, `show_translation`) is
    passed as `""`, so it is never rendered and never fades the block.
  - `block_render(Vec<BlockLine { role, class, style }>)` is the `LayerRender`: every layer renders
    the whole stack, one line div per non-empty line, read reactively from the key.
  - CSS `.stream-text-block` (the wrapper class): `height:100%` + `grid-template-rows:
    minmax(0,1fr)`, so every layer is the Frame box, and each layer is its own vertically centred
    flex column. The element container is just `frame_css`.
  - **A line's `data-role` is withdrawn while its layer leaves** (`data-role=move ||
    (!leaving.get()).then_some(role)`). Mid-fade both layers hold a line div, and a Playwright
    `toHaveText` on a 2-match locator fails AT ONCE with a strict-mode violation (thrown inside the
    evaluate, never retried). So a role always names the copy that stays: specs that assert the new
    text right after a change keep working, and a clear drops the roles when the fade-out STARTS
    (the DOM still fades out and empties after it). The wrapper roles are `stream-verse-block` /
    `stream-lyrics-block`; the layers keep `stream-crossfade-layer`.
  - E2E for "nothing visible moves" (`stream-verse-block-fade.spec.ts`, verse + lyrics): an
    init-script rAF recorder records line nodes BY CLASS (`.stream-verse__reference`,
    `.stream-lyrics__line`; the class stays on the leaving copy, the role does not) with a stable id
    (WeakMap on node identity), their top and their EFFECTIVE opacity (own times every ancestor's;
    the layer fades, not the line). Assert no node is seen at opacity >= 0.99 at two tops > 2 px
    apart, and that the unchanged line is sampled mid-fade. Trigger the FIRST content before
    `page.goto`: a connect-time cold-load response (`GET /bible/active-slide`, `GET /stage/snapshot`)
    handled after a live event would overwrite it.
- **Scene reconcile = a `RwSignal<Vec<SceneLayer>>` + one Effect on `def`+`show_state`.** A
  `config_revision` bump ⇒ rebuild fresh (config edits are not the smooth path); same revision ⇒
  crossfade the base + reconcile overlays individually. Read `layers` only via `with_untracked`/`update`
  inside the Effect (never tracked `.get()`) or it self-triggers. Keep base layers before overlays with
  a STABLE sort (`isolation:isolate` ⇒ cross-scene layering is DOM order); gate the sort on an actual
  base add (a new base is pushed at the vec end and must move before overlays; overlays pushed at the
  end are already ordered). Incoming scene's duration governs both fades; a clear/leaving uses the
  outgoing layer's own duration.
- **Transition resolution is a THREE-level chain since #752, NOT two — `scene.transition_ms ?? kind-level
  ?? default_transition_ms`.** The middle (kind-level) is `stream_outputs.base_transition_ms` /
  `overlay_transition_ms` (nullable; `NULL`=inherit default, `0`=cut), the LAYER-level controls the editor
  exposes (all base switches / all overlay toggles at once — the per-scene `transition_ms` column stays in
  model+API but has NO editor UI). Resolve via the core helpers `StreamOutputDef::resolve_transition_ms(scene)`
  (has the full scene) and `kind_transition_ms(kind)` (= `kind col ?? default`, when only the KIND is known).
  In the reconcile Effect (`pages/stream_output.rs`), rebuild/base-switch/overlay-incoming call
  `resolve_transition_ms`; **base-clear + overlay-leaving call `kind_transition_ms(kind)`** because the
  outgoing `SceneLayer` tuple carries only the raw per-scene `transition_ms`, and the layer's kind is fixed
  by the filter — algebraically identical to `resolve_transition_ms` for that kind. A new nullable output
  column is a double-`Option` nullable PATCH on `PATCH /stream/api/outputs/{slug}` (reuse
  `deserialize_double_option`) + `set_stream_output_kind_transitions` (one txn, one config bump).
- **Countdown content-transition default is `Fade{300}` from core** (`ContentTransition::default()`),
  but the recommended default for a countdown is `Cut` (per-second fades look wrong). The OUTPUT page
  HONORS whatever is stored; setting the `Cut` default belongs in the EDITOR's new-element defaults
  (`stream_editor.rs`, not built yet) — a CONTRACT-ASSUMPTION for the editor lane, not a core-default change.
- **`FadeThrough { duration_ms }` (#834, wire `fade_through`) = fade the old text OUT, then mount
  the new one and fade it IN.** The two never coexist in the DOM.
  - A change marks the visible layer leaving and keeps the new text as PENDING, with no layer yet.
    `content_layers::fade_through_change` does this.
  - ONE removal-buffer Timeout (`fade_ms + 80`) then calls `fade_through_settle` inside a single
    `try_update`. It drops that wave's layers and, once nothing is left, mounts the pending text.
    Because drop and mount happen in one update, the `<Show>` wrapper never unmounts between the
    two.
  - Changes during the fade-out only replace the pending text, so a burst shows only the newest.
    An empty text clears it, so a clear only fades out. Only one wave is ever in flight.
  - The pending text is a `StoredValue`: copy it out, update, write back. Use the `try_` variants
    inside the timer.
  - `validate_transition` is a TOTAL match (it was `if let Fade`, the #745 silent-skip shape), so
    every timed variant hits the ms cap.
  - E2E recorder: a rAF loop collecting each layer's text, `--leaving` class and opacity. Assert
    that no frame holds both texts, that the old text is sampled mid-fade with the new one absent,
    and that a B→C→D burst never mounts C (`stream-output-transitions.spec.ts`).

## Bundled OFL fonts (#717) — trunk `copy-dir` + relative `@font-face url()`

The three whitelisted OFL families (`STREAM_FONT_FAMILIES`: Inter / Bebas Neue / Oswald) are
bundled as `woff2`, two files each (`latin` and `latin-ext`, the Slovak letters: #1180), so the OBS output page renders identically OFFLINE at the rig:
- Files live in `crates/presenter-ui/fonts/*.woff2` (+ `OFL.txt`). Grab both files from Google
  Fonts with a Chrome User-Agent so the API serves `woff2` (`curl -A "Mozilla/5.0 … Chrome/120 …"
  "https://fonts.googleapis.com/css2?family=Inter:wght@100..900"` → take the `/* latin */` and the `/* latin-ext */` block's
  gstatic `url()` and its `unicode-range` → `curl -A "<chrome UA>" -o <file>.woff2 <url>`; gstatic 404s without the UA).
- `page.html` carries `<link data-trunk rel="copy-dir" href="../../fonts">`; trunk copies the dir to
  `dist/fonts/`, served under `/ui-pkg/fonts/` by `wasm_ui_asset` (`include_dir!` of `../presenter-ui/dist`).
- `@font-face` lives in `styles/base.css` with a RELATIVE `src: url("fonts/<f>.woff2")` — trunk
  copies `rel="css"` verbatim (no `url()` rewrite), so it resolves against the CSS's own `/ui-pkg/` path.
  The `font-family` name MUST match `components/stream/style.rs::css_font_family`'s output (`"Inter"` /
  `"Bebas Neue"` / `"Oswald"`), which keeps a `system-ui, sans-serif` fallback; add `font-display: swap`.
- `wasm_ui.rs::mime_from_path` serves `.woff2` as `font/woff2` (the browser uses the `format("woff2")`
  hint regardless, but correct MIME is cheap). A wrong `@font-face` path 404s and the zero-console E2E
  gate catches it — so a spec that renders text in a bundled family (e.g. countdown=Oswald,
  lyrics/verse=Inter, verse-reference=Bebas Neue) verifies the bundling end-to-end. Bebas Neue ships
  ONE weight (400); request weight 400 in a `TextStyle` to avoid synth-bold.

## Adding a new element KIND (#753 added `color`) — every exhaustive-match site

A new `StreamElementProps` variant breaks these EXHAUSTIVE matches:
- core `stream.rs`: `kind_str()` + `validate_props()` arms. `validate_color` (private) accepts `#rrggbb` OR `#rrggbbaa` — the ONE canonical color validator; reuse it (a superset of a strict-6-digit spec), don't add a parallel one. `stream_elements.kind` is a FREE `text()` column (no CHECK) → a new kind needs **NO migration**.
- output `components/stream/scene_render.rs`: the `match el.props` dispatch → add a new per-kind component (`components/stream/element_<kind>.rs` + a `pub mod` in `stream/mod.rs`). A static fill (no live content) mirrors `ElementImage`: an absolute `div.stream-element.stream-element--<kind>` with inline `left/top/width/height/…/z-index` from the `Frame` + `z_order`; `.stream-element` already gives `position:absolute; overflow:hidden`.
- editor `components/stream_editor/props_access.rs`: the `|`-patterns in `read_frame`/`with_frame_mut` (EVERY kind has a `Frame`); and `read_transition`/`with_transition_mut` — a kind WITHOUT a `content_transition` joins the `Image { .. } | <New> { .. }` no-transition arm.
- editor `props_access.rs::default_element_props`: add the `"<kind>" =>` arm **BEFORE the defensive `_ => Verse` fallback** — a missing arm compiles fine and SILENTLY makes the add-button create a Verse element (the trap this rule exists for; there is no E0004 here because the match is on a `&str`, not the enum).
- editor: `editor_panel.rs` `AddElementButton` (`kind="<kind>"`) + a `kind_label_sk` arm; a `<Show when=move || kind()=="<kind>">` fields section in `element_form.rs`; if the kind is STATIC, widen the `TransitionFields` guard (`kind() != "image" && kind() != "color" && …`).

NON-exhaustive sites that DON'T need touching (they have `_`/`if let`/`matches!`): `props_access.rs` `read_ts`/`with_ts_mut` (`_ => None`/`{}`), `repository/stream_assets.rs` asset-ref guard, and the per-kind `<Show when=…>`/`matches!`/`if let` reads inside `element_form.rs` (they only run for their own kind's draft). Test layers to add: core `validate_props` units (round-trip + tag + reject junk), a persistence `load_output_def` round-trip, a router create/patch (StreamElementDef serializes camelCase `{id, zOrder, props}`; the flattened variant fields are snake_case), and an editor E2E. E2E stacking check: element ↑/↓ "up" moves an element to a LOWER z_order (earlier in the def array = rendered BEHIND) — verified against the existing z-order test.

## Uploaded web fonts (#778) — table + FontStore + read-fonts + font-wait

Custom fonts are RUNTIME data served by Presenter (repo is PUBLIC — font bytes NEVER in git; only a tiny OFL fixture `tests/e2e/fixtures/fonts/Gruppo-Regular.ttf` + `OFL.txt`). Allowed font families = built-in `STREAM_FONT_FAMILIES` ∪ uploaded families.

- **`validate_props(props, extra_families: &[String])`** — core stays pure; the repository loads `distinct_font_families()` and passes it before every element create/update. `validate_text_style(style, extra_families)` unions the built-in whitelist with `extra_families`. Only prod callers: `repository/stream.rs` create/update. presenter-ui does NOT call `validate_props`.
- **Storage mirrors `stream_assets`:** `stream_fonts` table (one row per FACE = family+weight+italic; sha256 UNIQUE; NO sync cols, NO FK — referenced by family NAME), `repository/stream_fonts.rs` (sha dedup; guarded delete → 409 `ConflictDetail` ONLY when removing the LAST face of an IN-USE family — the scan is by family name GLOBALLY across all elements), `state/stream_fonts.rs` `FontStore` over `<stream-assets>/fonts/`. The sha/atomic-write primitives (`store_content_addressed`/`read_content`/`remove_content`/`sweep_tmp_dir` + `is_valid_sha256`/`sha256_hex`) are EXTRACTED as free fns in `state/stream_assets.rs` and REUSED by both `AssetStore` and `FontStore` — never copy them.
- **Magic-byte gate:** accept only raw ttf (`00 01 00 00` / `true`) + otf (`OTTO`); reject `.ttc` (`ttcf`), woff/woff2 (`wOFF`/`wOF2`) → 422 (a browser can't `@font-face` a TTC and read-fonts can't read woff2). `"fonts"` is a RESERVED slug (`/stream/fonts` + `/stream/fonts.css` shadow `/stream/{slug}`).
- **`read-fonts` (Google fontations) API** (presenter-server ONLY, never core/WASM — bloats the WASM bundle; replaced the unmaintained `ttf-parser` per RUSTSEC-2026-0192 in a later commit). `use read_fonts::{FontRef, TableProvider};` + `read_fonts::types::NameId`, `read_fonts::tables::os2::SelectionFlags`, `read_fonts::tables::head::MacStyle`. `FontRef::new(bytes) -> Result<_, ReadError>`; the `name`/`os2`/`head` tables come from the `TableProvider` trait (`font.name()`/`font.os2()`/`font.head()` each `-> Result<_, ReadError>`). Family = `NameId::TYPOGRAPHIC_FAMILY_NAME` (16) → fallback `NameId::FAMILY_NAME` (1): iterate `name.name_record()` (a `&[NameRecord]`), filter `record.name_id() == want` (`NameId` is `PartialEq`) and `record.platform_id()` ∈ {0 Unicode, 3 Windows}, decode via `record.string(name.string_data()) -> Result<NameString, _>` then `NameString`'s `Display` (`.to_string()`). Weight = `os2.us_weight_class() -> u16` (clamp 1..=1000, default 400 when no OS/2). Italic = `os2.fs_selection().contains(SelectionFlags::ITALIC)`, falling back to `head.mac_style().contains(MacStyle::ITALIC)` when the OS/2 table is absent. Default (`std`) feature enables the `NameString` string decoding.
- **`document.fonts` font-wait (no fallback flash):** `components/stream/fonts.rs`. `refresh_font_css` reads `/stream/fonts.css` (`font-display: block`, `no-cache` + ETag) into ONE `<style>` and replaces it only when the text differs: new rules drop every face already loaded. `OutputFonts::load_for(def)` loads only the faces the definition's text styles name (`StreamElementProps::text_styles`, all scenes, on air or not), never every uploaded one (#1112: 396 faces kept two cores of the strih busy for 27 s). `FontFaceSet.load` matches like the text does, so weight 700 of a family without it loads the nearest face. First definition: shown at once, text hidden (`data-fonts-ready="false"`, CSS on `.stream-element--*`) until loaded, 2 s at most. Later definition: its new faces first, then the definition is read AGAIN and shown (an activation may have come meanwhile). Needs web-sys feature `FontFaceSet`; `Document::fonts()` and `FontFaceSet::load(&str) -> js_sys::Promise` are NOT Results. The countdown div ALWAYS renders (with the font style) even when idle → E2E reads its computed `font-family` on the output page.
- **Editor picker:** `TextStyleForm` takes a `fonts: RwSignal<Vec<StreamFont>>` prop (threaded from `ctx.fonts` at all 6 call sites); options = built-ins ∪ uploaded (each styled in its own face); an uploaded family's weight control becomes a `<select>` of its faces, named "<style> <weight>" (#830, `stream_editor/font_faces.rs`; built-ins keep the numeric input). Upload/delete UI = `editor_fonts.rs` (`FontPanel`, multi-file, mounted in `pages/stream_editor.rs`).
- **Test trap (shared `cache=shared` in-memory DB + family-global delete scan):** every font upload in a router test dedups the SAME fixture to ONE process-wide row, and the guarded delete scans families GLOBALLY — so a test that DELETES a font must seed a UNIQUE family (via `repository().insert_or_get_stream_font` + `font_store().store`), never the shared fixture, or it races the in-use element another test leaves behind. (Same spirit as `stream_assets` tests using distinct image BYTES per test.) Also the #616 test-only-import class bit here: `state/stream_fonts.rs` names `Path` only in `#[cfg(test)]` code → `#[cfg(test)] use std::path::Path;`.
- **Browser loadability gate (#778 reopen) — read-fonts accepting a font does NOT mean a browser will render it.** read-fonts parses each table LAZILY (`Os2::read` only checks the 78-byte v0 `MIN_SIZE`; version-dependent fields come back as `Option`), but Chrome/Firefox run OTS on every web font and drop the WHOLE font on a structural defect ("Failed to decode downloaded font" + "OTS parsing error: …" console warnings on every page loading `fonts.css`). Real case: SNV/PP font id 71 "Brigends Expanded NL" = OS/2 **version 5 in a 96-byte table** (v5 needs 100). `state/stream_fonts/browser_check.rs::check_browser_loadable` mirrors the OTS hard-fails read from its source (`ots.cc ProcessGeneric` record alignment/bounds/non-empty/no-overlap; `supported_tables` 8 required tables `maxp head OS/2 cmap hhea hmtx name post` + read-fonts header size; `os2.cc` version→length ladder). OTS gotcha: its OS/2 "downgrade" thresholds are `offsetof` in a PADDED C struct (84 / 96), not on-disk offsets (cpr2 ends at 86): a v1+ table < 84 B → silently v0 (accepted), 84–85 B → fail; a v2+ table < 96 B → silently v1 (accepted); v5 < 100 B → fail. Never reject the accepted-downgrade cases (over-rejection hides fonts Chrome renders). Upload → 422 naming the defect (`router/stream_fonts.rs::validate_font_bytes`). Stored fonts → `AppState::loadable_stream_fonts()` (feeds BOTH `GET /stream/api/fonts` and `GET /stream/fonts.css` — never call `list_stream_fonts()` directly for a browser-facing list) hides faces failing the check or whose file is MISSING; the verdict is cached per content sha256 in the `Arc` `FontVerdictCache` on `AppState` (computed + warn-logged once per process, warmed in the background at startup by `spawn_stream_font_startup` from `main.rs`, right after the #830 re-derive — skipped in validate mode; a missing file is NOT cached, so it is re-checked per request but WARN-logged only once per sha, then DEBUG — #484 log-flood rule). Nothing is deleted (`DELETE /stream/fonts/{id}` still works for cleanup). Element validation (`distinct_font_families`) deliberately still counts a hidden family, so an existing element naming it stays editable. Layout/variation tables (GDEF/GPOS/GSUB…) are deliberately NOT checked: Chrome's OTS context passes them to HarfBuzz (`BlinkOTSContext::GetTableAction` → `TABLE_ACTION_PASSTHRU`), so the standalone `ots-sanitize` CLI over-rejects (15 of the 397 stored fonts vs Chrome's 1) — never "verify with real OTS" and tighten towards the CLI. Before tightening the check, run a mirror of it over ALL stored fonts — list them from the DB (`sqlite3 -readonly /opt/presenter/presenter.db 'SELECT id, sha256, format FROM stream_fonts'`), NOT `GET /stream/api/fonts` (it now hides refused faces); bytes via `GET /stream/fonts/{id}` (still served by id) — on 2026-10-01 only id 71 of 397 failed.
- **Broken-font test fixtures are DERIVED in memory, never committed** (`state/stream_fonts/test_fonts.rs`, `#[cfg(test)]`): byte surgery on the OFL Gruppo fixture (OS/2 v4, 96 B) — `with_os2_version(GRUPPO_TTF, 5)` IS the id-71 defect; also `with_table_length` / `with_table_offset` / `with_table_renamed` (pick a sorted-neighbour tag, e.g. `post`→`pozt`). OTS ignores checksums, so no re-checksum. A modified OFL font must not carry the reserved name, so never commit one. In router tests seed an already-stored broken face with a UNIQUE family + unique bytes (append trailing zero bytes — legal sfnt — to get a fresh sha). Since `loadable_stream_fonts` hides file-less rows, a router test sees only faces whose bytes are in ITS OWN `TempDir` — other tests' shared-DB rows drop out of its list/css (assert on your own ids only, as before).
- **Face weight from the STYLE NAME (#830) — never trust a default OS/2 weight alone.** Nexa (Fontfabric) on SNV/PP declares `usWeightClass 400` for Light/Heavy/Black/XBold; the style is only in name 17. `state/stream_fonts/weight.rs` (pure):
  - `weight_from_style_name` reads name 17 → 2 → full name (4) → original filename.
  - It strips spaces/punctuation, lower-cases, and matches compound words before the words they contain (`extrabold` before `bold`).
  - The family name is cut OUT of the full name/filename, so "Blackadder Italic" is not a Black face.
  - `resolve_weight`: a non-default OS/2 weight is trusted; the default 400 (or no OS/2) yields to the keyword.
  - `family_weights`: a style-derived Heavy moves below a Black face at 900, to 800, or to **850** when another face already holds 800. Nexa: XBold 800, Heavy 850, Black 900. This gap-fill was flagged on the ticket.
  - Italic = the fsSelection italic/oblique bit (`head.macStyle` without OS/2) OR "Italic"/"Oblique" in name 17/2.
- **Stored faces are re-derived (#830), no schema change.** `state/stream_fonts/rederive.rs` re-reads each family's bytes and updates `weight`/`italic` that differ via `update_stream_font_face`, with an INFO line per change.
  - It runs at startup (`spawn_stream_font_startup`: re-derive, then the verdict warm-up; skipped in validate mode).
  - It also runs after EVERY upload AND delete for that family: a new Black face moves a stored Heavy at once, and deleting Black moves it back to 900.
  - Both passes take `AppState.stream_font_rederive_lock`. Without it, two concurrent uploads could write a weight computed before the other face existed.
  - A missing file is skipped (the once-per-sha WARN); an unparseable face keeps its row (WARN).
  - A row deleted mid-pass is skipped, because `update_stream_font_face` returns `false` for it. A failing family is skipped (WARN) without holding back the rest of the startup pass.
  - `colliding_styles` WARNs when two faces still share a (weight, italic) after the pass, e.g. an OS/2-declared Heavy 900 next to a name-derived Black 900, which the rule never moves.
  - The upload answers with the re-derived row (`get_stream_font` after the pass, falling back to the inserted row). The re-derive never fails an upload or a delete.
  - The font panel's `<For>` key carries id + weight + italic + style name, because a re-derive moves a stored row and a keyed `<For>` never re-renders an unchanged key.
  - An OBS output that is already open keeps its old `fonts.css` until it reloads or a config bump re-injects it. After the first #830 deploy, refresh the browser sources.
- **`StreamFont.styleName` (#830) is NOT a column.** It is read from the bytes and cached per sha256 in `FontVerdictCache` (`FaceVerdict { loadable, style_name }`) next to the browser verdict. `loadable_stream_fonts` fills it; `font_from_model` leaves it `None`. The re-derive pre-warms that cache from the bytes it already read, so the warm-up after it reads nothing twice. `FontVerdictCache::get` (loadable only) is `#[cfg(test)]`: production reads `face()`.
- **`TextStyle.italic: Option<bool>` (#830)** has the same serde shape as `uppercase`; every full literal needs it (E0063). `text_style_css` emits `font-style:italic`. The output font gate's `face_spec` names an italic face `italic <w> 1em "<fam>"`, or `FontFaceSet.load` only matches the upright face.
- **Deriving test FACES (#830):** Rust `test_fonts::{with_names, with_os2_weight, with_os2_italic}`.
  - `with_names` rebuilds a format-0 name table (Windows/BMP/en-US records sorted by id; the other existing names are kept). It APPENDS the table 4-byte aligned and repoints the `name` record. The old table is left as a gap, which OTS accepts.
  - The E2E mirror is `tests/e2e/font-surgery.ts` (`withNames`, `withItalicFlag`), and `stream-font-faces.spec.ts` uploads its four in-memory faces through `setInputFiles` buffers.
  - The derived faces were verified to load as `FontFace` in Chromium.
- **Import script `scripts/ops/import-resolume-fonts.sh <base-url> [--dry-run]`** (+ `read-font-metadata.py`, stdlib sfnt name-table reader): pulls `C:/Windows/Fonts` via tar-over-ssh (`sshpass -f ~/.secrets/resolume-ssh`). Windows gotchas: the Fonts SPECIAL folder rejects `dir *.ttf` wildcards ("path not found") → enumerate plainly + filter in bash; `dir /b` output is CRLF → `tr -d '\r'`; extracted fonts are read-only → `chmod -R u+w` before `rm`. Skips `.ttc`/`.fon` + Microsoft/stock (name-table "Microsoft" + a stock-filename list, filtered LOCALLY). Dry-run vs resolume.lan (2026-09-18): 674 ttf/otf → 417 upload, 172 Microsoft-name, 85 stock-file, 34 .ttc, 192 .fon (some MS "Nova/Pro"/CJK families whose name table omits "Microsoft" leak through — owner reviews before the real import).

## Lower thirds / nameplates ("menovky", #779) — a NEW pattern class: runtime "transient content" separate from the element

The lower third splits WHO is on air from HOW it looks, which is different from every other element (whose content comes from a live pipeline the OUTPUT binds to):

- **`StreamElementProps::LowerThird` is the LOOK only** (bar/accent colours, `bar_opacity`, `accent_width_pct`, two `TextStyle`s, `padding_pct`, `AnimationPreset` = `slide_left|slide_up|wipe`, `in_ms`/`out_ms` ≤ `STREAM_TRANSITION_MAX_MS`, `auto_hide_s` 0..=`STREAM_NAMEPLATE_AUTO_HIDE_MAX_S`=120). It carries NO text and NO `content_transition` (the enter/leave IS the transition). Validation is `validate_lower_third` (extracted so `validate_props` stays under the fn-length gate). Exhaustive sites all got an arm — grep `StreamElementProps::LowerThird` (core `kind_str`/`font_families`/`validate_props`; editor `props_access` `read_ts`/`with_ts_mut` (new `TsSlot::LowerThird{Primary,Secondary}`), `read_transition`/`with_transition_mut` + `read_opacity`/`with_opacity_mut` NO-op arms (it has `bar_opacity`, not the top-level `opacity`), `read_frame`/`with_frame_mut`, `default_element_props` before `_ => Verse`; `editor_panel` add-button + `kind_label_sk`; `element_form` `<Show>` + `LowerThirdFields`; output `scene_render::render_element`).
- **The plate LIST is a NEW table `stream_nameplates`** (person plates only; the SONG plate is VIRTUAL — resolved at show time from the camera-crew stage snapshot by `presenter_core::song_plate_title` (#956/#962: ONLY the on-stage `presentation_name` — Presenter's title with diacritics; AbleSet's `song_name` is never used, not even as a fallback (owner 2026-11-16); ONE leading 1–4 digit setlist number + space, or + `.`/`,`/`-`/`–`/`:` + space or letter (`233.Boh je tu`), dropped; never look a title up by its number, prod has two "040" songs) + `library_name`, empty song → typed `NameplateError::EmptySong` (409, a STATE-layer error, NOT a `RepositoryError` — router downcasts it). FK → `stream_outputs` ON DELETE CASCADE + index; NO sync cols. `Nameplate` DTO always `kind: Person` for a row; `sort_order` maps the `position` column. The list is NOT part of `config_revision` — its own `StreamNameplatesChanged` live event drives the editor/Companion refetch, so plate CRUD never forces an output-def refetch.
- **WHICH plate is on air is IN-MEMORY runtime state** (`NameplateManager`, `state/stream_nameplates.rs`) — NEVER persisted (a restart must not pop a plate back on air). Scene activation is the OPPOSITE and must stay so: the base scene (`stream_outputs.active_scene_id`) and the overlays (`stream_scenes.is_active`) are in the DB and survive a restart — the owner relies on it for the static `pre` / `post` outputs (2026-10-14; test `state_survives_a_simulated_restart`; PP `pre` activated 13.10. kept its scene through two restarts). Show/hide broadcast `LiveEvent::StreamNameplate { output, active: Option<ActiveNameplate> }` (activation-class, applied inline, no `config_revision` bump). The event carries the RESOLVED texts so the output page needs no lookup.
- **The editor preview holds a SAMPLE plate (#970).** `NameplateSlot.last` = the last plate shown (in memory, kept by hide / auto-hide, set only in `set_active(Some)`); `GET /stream/api/outputs/{slug}/nameplates/sample` = last → song plate → first person plate → `null`, `seq` 0, never broadcast, never on air. Only a `?preview=1` page loads it on WS connect, and only while it holds no plate (a Prehrať is never replaced). A spec that plays a plate in a preview finds it BY TEXT (`{ hasText }`): the sample may still be leaving, so `.first()` can be the old layer.
- **Auto-hide runs SERVER-side** (so Companion feedback + the output both turn off): a tokio task sleeps the max `auto_hide_s` over the output's `lower_third` elements, guarded by the plate's monotonic `seq` — a newer show / explicit hide bumps the active seq so the older task's `seq` check mismatches and no-ops. `auto_hide_s == 0` = stay until hidden.
- **Output animation** (`components/stream/element_lower_third.rs`) mirrors the scene crossfade: seq-keyed `PlateLayer` list, `@starting-style` enter + `--leaving` exit + a `duration_ms` read reactively by seq (in_ms on create, out_ms on `mark_leaving`) + a JS removal buffer. Preset chosen by a `data-animation` attr → CSS (transform/opacity/clip-path only, no `@keyframes`). Bar transparency is an `rgba()` background (NOT the plate's `opacity`, which the fade animates). `ws/stream.rs` parses `stream_nameplate` into a `NameplateMsg` mirror (like `StreamStateMsg`); cold-load = `GET /stream/api/outputs/{slug}/nameplates/active`. The `?preview=1` page ALSO installs a `nameplate_preview` postMessage listener (the editor "Prehrať" — a fake plate, no broadcast; sibling of `draft_preview`).
- **API:** `GET|POST /stream/api/outputs/{slug}/nameplates`, `PATCH|DELETE /stream/api/nameplates/{id}`, `PUT /stream/api/outputs/{slug}/nameplates/order {ids}` (full set), `GET|PUT /stream/api/outputs/{slug}/nameplates/active` (`{source:"person",id}` | `{source:"song"}` | `{source:null}` = hide).
- **Companion** got its FIRST server-populated dropdown + presets: a `nameplates {output, plates:[{id,name,role}]}` OutgoingMessage (sent on connect + `StreamNameplatesChanged` + lag recovery) feeds the plugin's dropdown choices + DYNAMIC per-plate variable defs (`nameplate_<id>_name/role`) + `setPresetDefinitions` (one preset per plate + song; button text `$(presenter:nameplate_<id>_name)`; down = toggle; feedback `stream_nameplate_active` matched against `nameplate_active_id`). The plugin's `applyVariablesMessage` allowlist is DYNAMIC (`_variableIds()` = static ∪ per-plate) so the per-plate values are accepted. A show+song action REMAPS to the `stream_nameplate_song` wire command (`buildNameplateInvocation`). `nameplate_song_name/role` derive from the existing stage `presentation_name`/`song_name`/`band_name` state through the SAME `song_plate_title` as the on-air plate (#956 — the label and the plate never differ; the plain `song_name` variable keeps the older 3-digit `state/stage.rs::sanitize_song_title` rule, `stage_presentation_name` is raw).
- **Companion nameplate GRID (#870): a button addresses a SLOT = a 1-based position in the `stream` plate list, never a plate id.** A per-id button carries the id twice (action option + text variable) and Companion never ties them, so they can diverge. The slot is resolved SERVER-side from ONE list for both halves:
  - label: `nameplate_slot_<n>_name/_role/_id` (`companion/nameplates.rs::write_slot_variables`), n = 1..=max(plates, `NAMEPLATE_MIN_SLOTS` = 11), an empty slot = `""` in all three;
  - press: `stream_nameplate_slot {slot ≥ 1, mode: toggle|show (default toggle), expect_id?, expect_empty?, output?}` (`companion/nameplate_slot.rs`) reads `list_stream_nameplates` AT PRESS TIME, entry `slot - 1`. Every press logs ONE line (INFO fired / refused, WARN failed; the plate name quoted via `?`).
  - Both read the same repository order (position, then id), so a reorder / rename / delete moves label and press together (every list write publishes `StreamNameplatesChanged`).
  - **Only `stream` has slot variables**, so a press for any other output is refused (non-fatal) and the module's slot action has NO output option (it always sends `stream`): with one, a button could show `stream`'s slot N and fire another output's slot N. Per-output slots would need per-output slot variables first.
  - **`expect_id` closes the label→press gap**: the press reads the DB live while the label waits for the push. The module sends the slot's cached `nameplate_slot_<n>_id` (the value its label and feedback come from); when slot N now holds another plate, or none, the server refuses "nameplate slot N changed — press again" and fires nothing. A label showing an EMPTY slot (cached id `""`) sends `expect_empty: true` instead, so a plate that filled the slot before the new label arrived is refused the same way (the two exclude each other → parse error). No cached value (an older button, no cache yet) = no check. An empty slot = "slot N is empty".
  - Deleting the `stream` output publishes `StreamNameplatesChanged` (router `delete_output`), so the slot labels clear, and `stream_nameplate_evict` announces a plate that was on air as hidden (`StreamNameplate {active: None}`), so `nameplate_active_*` and lit buttons clear too. Other outputs' deletes stay silent ON PURPOSE: an editor still showing a deleted output would refetch its plate list and log a 404, which the #855 real-404 E2E counts.
  - `send_snapshot` sends `nameplates` BEFORE `variables`: the module drops a value whose variable it has not defined yet, so the old variables-first order left per-plate labels and slots > 11 blank after a connect until the next variables message.
  - Module: `stream_nameplate_slot` action (slot dropdown "Pozícia N — <name>", `allowCustom`, mode; the callback passes the cached slot id into the pure `buildNameplateInvocation` as `context.slotPlateId`), boolean feedback `stream_nameplate_slot_active` (slot id non-empty AND = `nameplate_active_id`), presets category "Menovky — mriežka" = the song, then slots 1..11 from ONE loop (the same n in text, action and feedback). A `nameplates` message prunes the variable cache (`forgetUndefinedVariables`): a slot past 11 that left and came back with the same text would otherwise be diffed away as "unchanged".
  - Tests: `companion/nameplate_slot_tests.rs` (incl. a real-socket frame-order + delete test), `lib/stream.test.js`, `lib/nameplate-grid.test.js`, `lib/variable-batch.test.js`, E2E `stream-companion.spec.ts` test D (slot press → `/nameplates/active` + the OBS plate, reorder → slot variable follows, stale `expect_id` refused).

## Timer overlay as a stream output — letter spacing + countdown box + timer_id honoured (#785)

The old SSR `/overlays/timer` (a second, hand-styled renderer) is GONE. The OBS timer is now a seeded stream OUTPUT `slug=timer` designed in the normal editor; `/overlays/timer` → `302 /stream/timer` (`ui_routes::timer_overlay_redirect`), and `ui/timer_overlay.rs` + its CSS + the now-orphaned `ui/utils.rs` (`json_safe`/`format_seconds_compact` were used ONLY by the SSR page — `mod ui` is PRIVATE so they were dead code, not public API) are deleted.

- **`TextStyle.letter_spacing_em: Option<f32>`** — serde `default` + `skip_serializing_if`, validated `-0.2..=1.0` (`STREAM_LETTER_SPACING_MIN/MAX_EM`, re-exported in `lib.rs`), rendered by `components/stream/style.rs::text_style_css` as `letter-spacing:{v}em`. `None` = no rule (browser default).
- **`TextStyle.uppercase: Option<bool>` (#831)** — same serde shape, so it needs no validation. `text_style_css` emits `text-transform:uppercase` only for `Some(true)`. Capitals are a RENDER choice: the stored and library text keeps its case, and the DOM `textContent` is unchanged while `innerText` is uppercase. The editor's "VEĽKÉ PÍSMENÁ" checkbox stores `None` when unticked. A new `TextStyle` field needs every full literal updated (E0063). That covers the core / persistence / server test helpers, `props_access::default_text_style`, AND the timer seed migration, whose `None` is serialisation-neutral (the seeded JSON stays byte-identical).
- **`Countdown.box: Option<TextBox>`** — `TextBox { color, opacity, padding_pct, radius_pct }`. `box` is a Rust KEYWORD → the field is `r#box` with `#[serde(rename = "box")]`; serde would strip the `r#` anyway, but the explicit rename documents the wire key. It joins EVERY exhaustive `Countdown { … }` destructure/literal (core `validate_props`, `props_access` defaults, `scene_render`, and every test literal in core/persistence/server) — grep `Countdown {` before touching it. Validated by `validate_text_box` (reuses `validate_color`/`validate_opacity`/`validate_pct`). Rendered by `element_countdown` as an INNER `.stream-countdown-box` wrapper: its translucency is an `rgba()` background (opacity baked into the alpha via `style.rs::text_box_css` + `hex_rgb`), NEVER a CSS `opacity` — a wrapper `opacity` would fade the digits too (same rule as `element_lower_third::bar_background`).
- **`element_countdown` now HONOURS `timer_id`** (reverses #709's "always countdown_to_start"): `1` = `countdown_to_start` (count-DOWN via `format_countdown`), `2` = `preach_timer` (count-UP via the NEW shared `presenter_core::format_elapsed`, `MM:SS`/`HH:MM:SS`); any other id renders empty. Both interpolate whole seconds since the server push only while `Running`. `format_elapsed` is the shared count-up sibling of `format_countdown` (camera-crew's private copy was consolidated onto it).
- **Seed migration `m20260920_000001_seed_timer_output`** — NOTE the name is `_seed_`, NOT `_create_`, so it does NOT match the `m*_create_*.rs` size/fn-gate exemption and IS gated (keep it small). Additive + idempotent on top of `m20260820_000001`: `INSERT OR IGNORE` the output, `NOT EXISTS`-guarded scene + element, `IS NULL`-guarded active-scene set. The element `props` JSON is built from the REAL `StreamElementProps` via `serde_json::to_string` (typo-proof — a hand-written JSON that mis-shapes a field would be SILENTLY skipped by `load_output_def`'s per-element degrade). `timer` is NOT in `RESERVED_STREAM_SLUGS` — the seed simply owns it.

## Playback element (#843) — a keyless Google Drive folder mirror

`StreamElementProps::Playback { source_url, fit, frame, opacity, image_seconds, muted,
content_transition }` plays a shared Drive folder's photos + videos in a loop. The design
(issue #843 comments "Drive access research" + "Design before code") is binding.

- **Core** lives in the `stream/playback.rs` submodule (`stream.rs` sat at 920 prod lines):
  `parse_drive_folder_url` (pure; host `drive.google.com`, `/drive/(u/N/|mobile/)?folders/<ID>` or
  `id=` on `/open|/folderview|/embeddedfolderview`, id `[-\w]{25,128}`, `resourcekey` from the
  query, a `/file/d/…` link → `DriveLinkError::FileLink`), `is_valid_drive_{folder,file}_id`,
  the playlist DTOs (`PlaybackPlaylist {folderId, items:[{fileId, kind, name, url}], syncedAt,
  error, syncing}`), and `validate_playback` (called from `validate_props`; it reaches the
  parent's private `validate_frame/opacity/transition` via `super::`). An EMPTY `source_url` is
  VALID — the add button creates the element before the operator pastes a link.
  `image_seconds` 1..=600 (serde default 5), `muted` serde default `true`. `"playback"` is a
  RESERVED slug (`/stream/playback/{folder}/{file}`). No migration (free `kind` column).
- **Drive client = ONE module, `presenter-server/src/drive/`** (an API-key path can replace it).
  Listing `GET {PRESENTER_DRIVE_URL}/embeddedfolderview?id=&resourcekey=` → `listing.rs` splits
  on the literal `<div class="flip-entry" id="entry-` and reads href / MIME icon
  (`…googleusercontent.com/16/type/<mime>`) / title (entity-decoded) with `LazyLock<Option<Regex>>`
  statics (`.ok()`, never `expect`). **A 200 page WITHOUT `class="flip-entries"` is
  `DriveError::UnexpectedListing`, never "empty folder"** — otherwise a sign-in page or a format
  change would prune the whole mirror. HEAD/GET `{PRESENTER_DRIVE_DOWNLOAD_URL}/download?id=&export=
  download&confirm=t` (never the old `uc?export=download`: its redirect drops `confirm=t`). Read
  `content-length` from the HEADER — `Response::content_length()` is the body size hint (0 for a
  HEAD). A `text/html` answer is `HtmlPage` (error / virus-scan page), never cached. Downloads
  stream with `Response::chunk()` (no reqwest `stream` feature needed) into
  `.download-<uuid>.tmp`, then rename; `download_file(.., max_bytes)` refuses more than the
  caller's cap (the mirror budget) or the 2 GiB per-file cap — before the first byte when the
  `content-length` says so, else mid-stream (a chunked body has none). The client is built with
  `.read_timeout(60 s)`: in reqwest 0.12 it also guards the wait for the RESPONSE HEADERS (the
  `Pending` future), so a GET whose peer never answers cannot wedge the single worker (a
  per-`chunk()` timeout alone did not cover that — review finding). A timeout names the bound that
  fired (`is_connect()` → the 10 s connect timeout). `DriveError` text is SLOVAK: it is the
  editor's status line. Live-verified 2026-10-12 with our User-Agent (`presenter/<ver>`): the
  listing markup, a resource-key folder (200 with the key, 401 without), HEAD size +
  last-modified; a file's download worked even without its own resource key.
- **Types the mirror keeps** (`playback/manifest.rs::playable`): jpeg/png/webp/gif/avif/bmp and
  `video/mp4|webm` — NOT `image/*` wholesale (HEIC does not render in Chromium/OBS; an
  `image/svg+xml` served from our origin could run script when opened directly). MIME from the
  LISTING icon, not the download. Subfolders skipped.
- **Sync (`playback/sync.rs::sync_folder`)**: list → per playable file HEAD → download only when
  missing / size / last-modified changed (`needs_download`; a field the HEAD did not send is not
  compared) → write `manifest.json` (tmp + `sync_all` + rename; the tmp is removed on failure) →
  prune. A failed HEAD/download keeps the cached copy with its OLD size/date; without one the file
  is left out. A failed LISTING returns `Err` and touches nothing; the state glue records the error
  in the manifest and the items keep playing.
- **Per-file failures (review finding: a file that always fails used to be re-downloaded and
  WARN-logged on every pass)**: each failure is a `FileFailure {streak, retry_at, reason}` in the
  manifest. Until `retry_at` (`retry_backoff`: 5 min doubling to 6 h) the file gets no request at
  all (`backed_off`); a WARN is logged only on #484 power-of-two streaks (DEBUG otherwise), one
  INFO on recovery; `last_error` = `failure_summary` (count + the FIRST file's name and Slovak
  reason). „Obnoviť" (`force`) retries at once.
- **Mirror byte budget (review finding: only a per-file cap existed)**: `Budget {limit, used}` per
  pass — `limit` from `PRESENTER_PLAYBACK_MAX_GB` (whole GiB, default 20), `used` = every
  manifest's item + retired sizes. Files that left the listing count as free at once; replacing a
  cached file frees its old size; a download whose HEAD size would pass the remainder is refused
  before any GET (`DriveError::BudgetExceeded`, Slovak), and a size-less one is capped mid-stream.
  There is NO free-space check: std has no `statvfs` and no libc crate is a direct dependency.
- **Retired files (found while fixing the review)**: a file that left the folder is NOT deleted at
  once — the manifest keeps it in `retired` and the file route still serves it for 5 min
  (`RETIRE_GRACE_SECS`), because an output's playlist is up to 60 s old and would otherwise
  request a pruned file (a 404 on the broadcast page). A retiree that comes back is played again.
- **Worker (`state/stream_playback.rs`)**: spawned from `spawn_background_tasks`, so validate mode
  (#771) never starts it. A tiny FORWARDER task reads the live hub and only bumps a
  `tokio::sync::watch` counter on `StreamConfigChanged`, so the hub receiver is drained in
  microseconds and never lags. (The first version read the hub inside the worker: every long
  download pass lagged, and the `Lagged` started another pass at once, which lagged again —
  review finding.) The worker's `select!`: the 5-min `interval` (first tick = startup pass), the
  refresh `Notify` (a stored permit if busy → Forced) and `config.changed()`; non-periodic
  triggers debounce 2 s, then `mark_unchanged()` swallows the changes the pass covers. The Drive
  client is a `OnceLock` built (and INFO-logged) on the first sync, so a validate-mode boot or a
  unit test never builds one.
  A ConfigChanged pass skips folders synced < 60 s ago (an element drag must not re-HEAD every
  file); a new folder, a periodic pass and „Obnoviť" always sync. Folders come from every
  output's def (`load_output_def`); if ANY def fails to load the pass prunes nothing. A folder no
  element names is deleted only 24 h after its last sync/error (`should_prune_unreferenced`) —
  covers a refresh of an unsaved link and an element removed for a moment. Repeated failures of
  one folder log on the #484 power-of-two gate, with ONE recovery line.
- **`syncing`** = the folder is in `PlaybackSync.pending`: a refresh marks its folders at once
  (so the API shows it before the worker wakes), a pass marks what it syncs and clears each after.
  A Forced pass also clears the marks that existed when it STARTED but that it did not sync (the
  element was deleted meanwhile) — never "clear all": a refresh clicked during a pass belongs to
  the next pass (its `Notify` permit queues it), and wiping its mark made the editor stop polling
  (review finding). Without a worker (tests) a mark stays set — tests call `run_playback_pass`
  directly. Rust tests swap the client with `set_playback_drive_client` (never env:
  process-global, parallel tests race).
- **Clippy trap seen here**: a `loop { match x.try_recv() { … => {}, … => break } }` fails
  `clippy::while_let_loop` under `-D warnings` — write `while let … = x.try_recv() {}`.
- **Routes (`router/stream_playback.rs`)**: `GET /stream/api/playback?url=` (422 for a non-folder
  link), `POST /stream/api/playback/refresh {url?}` → 202 (the url's folder joins the next pass
  even unsaved; `Option<Json<_>>`, so a bare POST without Content-Type works too), `GET /stream/playback/{folder_id}/{file_id}` — both segments must be Drive ids
  AND the file must be in the manifest's items or retirees (which supply ext + `Content-Type`). A small
  single-range handler (`parse_range`: `a-b`, `a-`, `-n`; multi-range / other unit / reversed →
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
