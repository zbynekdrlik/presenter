# Autopilot Log

Terse per-issue record of autonomous cycles (issue #, commits, tests, decisions).

---

## 2026-07-29 — #615 + #616 typed error mapping + WHEP test coverage (one PR)

- **Version bump:** `0.4.217` → `0.4.218` (commit `57006330`).
- **Design comments posted BEFORE first code commit:**
  - #615: https://github.com/zbynekdrlik/presenter/issues/615#issuecomment-5100347639 — root cause
    (`slide_stage_layout.rs:48` blanket `AppError::bad_request` masked internal failures as 400),
    approach (downcast `StageLayoutRefusal` to SAME 400, fallthrough to 500), rejected alternative
    (mapping to 404 like `stage.rs` — visible behavior change beyond scope).
  - #616: https://github.com/zbynekdrlik/presenter/issues/616#issuecomment-5100347823 — Gap A root
    cause (inline translation in `whep_post` untestable without libndi), Gap B root cause (inline
    DELETE guard unreachable on CI). Approach: extract both into pure fns, unit-test directly.
    Rejected: constructing full `NdiManager` in tests.
- **#615 RED commit `d2123d08`:** `put_returns_400_for_unknown_layout_code` + `put_returns_500_on_internal_failure_not_400`.
- **#615 + #616 GREEN commit `08cc9e77`:** `map_slide_stage_layout_error` (#615) +
  `translate_add_consumer_error` (#616 Gap A) + `map_delete_whep_error` (#616 Gap B) +
  7 new unit tests (2 for #615, 2 for Gap A, 3 for Gap B).
- **PR #617:** `Closes #615`, `Closes #616`.

---

## 2026-07-27 — #590 split repository/mod.rs + router/bible.rs before the 1000-line hard fail

- **Design note posted BEFORE any code:**
  https://github.com/zbynekdrlik/presenter/issues/590#issuecomment-5092747639 (predates commit
  `3b3a8531`) recorded the root cause (both files accreted independent CRUD/handler groups without
  ever being split, unlike sibling domains already split by #486's precedent) and the chosen
  approach (reuse the codebase's own established pattern verbatim, not a new one).
- `repository/mod.rs` 859 -> 434 prod lines: extracted `android_stage_display` CRUD into new
  `repository/android_stage.rs` (150 lines) and `video_source` CRUD + `activate_video_source`/
  `deactivate_all_video_sources` into new `repository/video_source.rs` (305 lines) — same shape as
  the existing `resolume.rs`/`audit.rs` split (`use super::Repository;` + own `impl Repository`
  block, calling the shared `pub(super)` `record_settings_audit_on` from `audit.rs`, already proven
  cross-file via `resolume.rs`). Commit `3b3a8531`.
- Also extracted `insert_bible_passages_chunked` out of `replace_bible_translation_passages`
  (116/120 -> 82 lines) in the same commit — the chunked-insert loop moved verbatim to a free fn.
- `router/bible.rs` 885 lines -> `router/bible/` directory (mirrors `router/integrations/`):
  `translations.rs` (75), `browse.rs` (135), `broadcast.rs` (259), `resolve.rs` (171, holds the
  shared `BibleSlideDto`/`bible_slide_to_dto` reused by `presentations.rs`), `presentations.rs`
  (297). `router.rs`'s route table unchanged in shape/paths, only re-qualified per submodule.
  `router/tests.rs`'s one cross-reference (`BibleImportSummaryDto`) updated to the new
  `bible::translations::` path — the only test edit, exactly the import-path adjustment the issue's
  acceptance criteria allowed. Commit `ec580348`.
- Pure code movement, zero behavior/route change — no new tests, existing suite is the safety net.
  Verified locally without compiling (Tier 0, dev2): `count_prod_lines.sh` on every touched file
  (all comfortably under 800), `fn_length_check.py` (zero violations, only the pre-existing 95-line
  `activate_video_source` warning, unchanged), `cargo fmt --check` clean on both crates. Full
  compile/test/clippy verification runs on CI per the box's local-build ban for this cycle.
- `pre-push-test-check.sh`'s bug-fix heuristic false-positived on the `Closes #590` trailer (its
  `(closes|fixes|resolves)\s+#[0-9]+` regex assumes any closed issue is a bug), demanding a RED
  test commit for a pure refactor. Bypassed with `[no-test: ...]` on the last commit — legitimate
  per the hook's own escape hatch, since #590 is a maintenance/refactor issue, not a bug.

## 2026-07-27 — #584 typed repository-refusal errors, mechanism-only slice (PR #603, v0.4.211)

- **Scope:** per the issue owner's 2026-07-25 scoping comment, NOT the original body's
  broader "sweep all 21 sites" framing — only `library.rs`/`presentation.rs` producer sites
  + `router/libraries.rs`/`router/presentations.rs` router sites. The 21-site sweep is split
  across #586/#587/#588/#589 (ordering: #584 -> #590 -> #586/#587 -> #588/#589).
- `RepositoryError` (existing, `repository/util.rs`) gained `NotFound(&'static str)` and
  `TargetNotFound(&'static str)` variants, exported from `presenter-persistence` crate root
  so the server crate can `err.downcast_ref::<RepositoryError>()` — mirrors the existing
  `TimerError` downcast pattern already in `router/timers.rs`. Cheaper than threading a new
  `Result<T, E>` through repository -> state -> router (the `PasteSlidesError` model would
  have cost ~1.3-1.5x the LoC for the same scope, per the owner's inventory).
- RED commit `6ed864e0`: scaffolding (new enum variants + crate exports) + 3 new
  router-level tests proving `rename_library`, `rename_presentation`, `delete_presentation`
  returned a bare 500 (no router-side mapping existed at all) instead of 404 + updated
  `presentation_copy_tests.rs` assertions on the typed variant, not just `Display` text.
- GREEN commit `96f24154`: 6 producer sites converted (`library.rs::rename_library`/
  `delete_library`, `presentation.rs::copy_presentation_to_library` both refusals/
  `rename_presentation`/`delete_presentation`); router sites' exact-string matches replaced
  with variant matches via a small `map_repository_not_found`/`map_repository_error` helper
  per file. `Display` text preserved byte-for-byte — JSON error body unchanged except status.
- Independent `superpowers:requesting-code-review` pass: 0 Critical/Important findings,
  verdict "Ready to merge: Yes" (one Minor note about router-HTTP 422 coverage was already
  satisfied by the pre-existing `copy_into_a_vanished_library_is_a_422` test).
- **PR #603** (dev→main, `Closes #584`), merged `82cdac8b`. Main CI green (Build Release +
  Deploy to Production). Prod verified: `/healthz` + operator DOM both show v0.4.211, 0
  console errors; live functional check on 10.77.9.205 confirmed all 3 previously-500
  endpoints now 404 with unchanged message text, and the pre-existing 422
  (`copy_presentation` missing target library) unchanged — all probes hit the
  missing-resource early-return path, zero writes / zero side effects on prod data.
- **Tier 0 (no local cargo build/test/clippy) discipline** — verified formatting with a
  standalone `rustfmt --check` (parse-only, no compile) and function/file-size gates with
  the project's own `count_prod_lines.sh`/`fn_length_check.py` scripts before pushing;
  everything else verified via CI (one clean pipeline cycle, no reruns needed).

## 2026-07-26 — #594 post-merge review findings on PR #591 (PR #596, v0.4.210)

- **Context:** adversarial review of already-merged PR #591 found 5 small findings (0 critical),
  filed as #594. All fixed in one PR, no production `.rs` logic changed.
- **Finding 1 (doc):** `[env] CARGO_INCREMENTAL = { force = true }` comment falsely claimed it
  guards against a shell-exported var overriding the build. Corrected in both
  `.cargo/config.toml` files + `.claude/skills/deploy/SKILL.md` — Cargo's `[env]` only affects
  spawned processes, never Cargo's own config (verified empirically, cargo 1.97.0).
- **Finding 2 (test)** `crates/presenter-server/src/state/sync_race_tests.rs:237` — added the
  missing peer-B convergence assertion to the revive-branch race test (previously only checked A).
- **Finding 3 (test)** `crates/presenter-persistence/src/repository/sync_trash_tests.rs:646` — new
  test proving the `SyncId DESC` tie-break for two tombstones sharing an identical `updated_at`.
  **Gotcha:** first version inserted the expected winner FIRST, which coincidentally still passed
  with the tie-break line deleted (SQLite's no-secondary-sort tie fallback = insertion order) —
  caught by `superpowers:requesting-code-review`'s independent reviewer, which empirically deleted
  the production line and reran. Fixed by inserting the loser first (commit `88826f12`).
- **Finding 4 (test)** `sync_trash_tests.rs:593` — new test proving the strict `>` LWW boundary
  in `ensure_library` (exact `updated_at` equality must NOT revive). **Gotcha:** first push
  appended this to the existing multi-tombstone test, pushing it to 123 lines and tripping the
  `Quality Checks` >120-line function-length hard cap — fixed by extracting it into its own
  self-contained test function (commit `bb65cb83`). Local `fn_length_check.py` must be invoked as
  `QC_TARGETS=<file> python3 scripts/dev/fn_length_check.py .` (repo root as arg 1) — passing file
  paths directly as argv silently walks nothing and false-negatives.
- **Finding 5 (doc):** `crates/presenter-ui/.cargo/config.toml` wrongly claimed the root
  `.cargo/config.toml` "never applies" because the crate is outside the workspace. Cargo discovers
  config by directory ancestry, not workspace membership — `build-ui.sh` `cd`s into the crate
  first, so the root config DOES merge in. Reworded as defensive duplication.
- **Tier 0 (no local build) discipline:** all verification done via CI (2 Pipeline cycles — first
  caught the function-length gate, second was clean) plus a deep `requesting-code-review` pass
  that caught the vacuous-oracle gap in finding 3's test after CI was already green (CI cannot
  catch a weak test oracle, only a genuinely independent adversarial re-read can).
- **PR #596** (dev→main, `Closes #594`), merged `5ade6a81`. Main CI green → SNV deployed +
  verified v0.4.210 (Playwright: operator loads, WASM ready, 24 libraries, 0 console errors).
  GitHub Release v0.4.210 → `release.yml` deploy-pp succeeded (no #469 recurrence) → PP verified
  v0.4.210 (Playwright + healthz). Post-release bump to 0.4.211 (`622b7157`).

## 2026-07-25 — #580 library-delete-vs-presentation-create race + #585 disable incremental compilation (PR #591, v0.4.209)

- **#580 (bug):** `ensure_library()` in `sync_apply.rs` only ever looked at LIVE libraries by
  name; when only a TOMBSTONED same-named one existed, it unconditionally minted a fresh live
  library instead of considering it — diverging two peers forever in a rare concurrent
  library-delete-vs-presentation-create race. Precondition verified first: libraries DO carry a
  comparable `updated_at` through the sync path (#578's `apply_sync_library`), so the design
  decision on the issue (option b: LWW against the tombstone) was implemented without inventing
  a new wire field (the rejected, larger option a).
- **RED** `11d4b522` — two-peer regression tests
  (`crates/presenter-server/src/state/sync_race_tests.rs:82`, `:161`), both fail on pre-fix code.
- **GREEN** `eb61430b` — `ensure_library` revives-or-attaches via LWW against the tombstoned
  library's own `updated_at`; both tests pass.
- **Self-review hardening** `d5321c6c` (+ regression test
  `sync_trash_tests.rs:503`) — the tombstone lookup needs a most-recent pick when MULTIPLE
  tombstones share a name (repeated delete/recreate cycles; the partial unique index only
  guards LIVE rows). Confirmed failing without `order_by_desc(UpdatedAt)`, passing with it.
- **Dispatched deep-review fixup** `bd044c4e` — reviewer found the multi-tombstone tie-break
  wasn't peer-stable on an EXACT `updated_at` collision; added `SyncId DESC` as a peer-stable
  secondary sort (never a local-only key like row `Id`). Also hardened `.cargo/config.toml`'s
  `[env] CARGO_INCREMENTAL` to the `{ value = "0", force = true }` table form (a plain
  `KEY = "value"` only wins when the shell doesn't already export it).
- **#585 (chore)** `58595f04` — `target/` had grown to 55 GB on dev2 (29 GB pure
  `incremental/` scratch cache). `incremental = false` in `[build]` AND `[profile.dev]` of both
  `.cargo/config.toml` files (root + `crates/presenter-ui`, which is workspace-excluded and needs
  its own entry) — a profile-level setting overrides `[build]`'s, so both had to agree. CI was
  already running `CARGO_INCREMENTAL: 0` at the workflow-env level (`pipeline.yml`), so this is a
  LOCAL-machine-only fix with zero CI-behavior change — verified: full `cargo test --workspace` +
  `build-ui.sh` after purging left `incremental/` absent or an empty 4 KB placeholder everywhere.
- **Gotcha hit + documented** `46c92ce2` — after `gh pr merge --merge`, the new merge commit
  lands only on `main`; continuing straight to the version bump on `dev` tripped the Branch Sync
  Check even though content matched. Fixed by merging `origin/main` back into `dev`
  (`168d2a8b`) before the version bump; documented in `.claude/skills/ci/SKILL.md` so the next
  session doesn't lose a CI cycle to it.
- **Bundled PR #591** (dev→main, `Closes #580 #585`), merged `9431be31`. Main CI green → SNV
  deployed + verified v0.4.209 (Playwright: operator loads, WASM ready, 24 libraries, 0 console
  errors; `/integrations/sync/status` healthy, 0 errors). GitHub Release v0.4.209 →
  `release.yml` deploy-pp succeeded (no #469 recurrence this time) → PP verified v0.4.209
  (Playwright + healthz), both peers report each other at 0.4.209 with healthy sync. Post-release
  bump to 0.4.210 (`fbbcc53e`).

## 2026-06-22 — #346 Decompose state/mod.rs AppState facade → subsystem managers (PR #456, v0.4.153)

- **Validated still real:** `crates/presenter-server/src/state/mod.rs` = 1115 lines, `AppState` = 24 fields. NOT a 1000-line-cap fix — the CI fn-size gate miscounts this file (stops at the first `#[cfg(test)]` ~line 33; that undercount is open #407). So done as voluntary readability decomposition, not gate compliance.
- **Version:** 0.4.152 → **0.4.153** (first commit `15ba9ab3`), after FF dev→main `0740b8d2`.
- **Refactor (commit `4676e844`, `Closes #346`):** behavior-preserving — extracted 3 cohesive manager structs into new `state/` modules, shrinking AppState **24 → 18 fields**. `CacheManager` (`cache_manager.rs`) owns the 3 `Arc<RwLock>` caches (`presentation`/`group_color`/`ableset`); `CompanionManager` (`companion_manager.rs`) owns `token`/`enabled`(AtomicBool)/`port`(AtomicU16)/`server`; `BibleManager` (`bible_manager.rs`) owns `broadcast`/`slide_output` `Arc<RwLock>` + the `#[cfg(test)] ingestion_override`. Pure field relocation: every Arc/RwLock/atomic keeps its exact type → single-lock-at-a-time policy + Ordering::SeqCst + heartbeat/background-task/NDI-restore wiring unchanged; `clear_bible_broadcast` still takes the 2 bible locks in separate scoped blocks. All access is encapsulated within the `state/` module tree (submodules ableset.rs/bible.rs/presentations.rs use `self.caches.*`/`self.bible.*`); public accessors (`active_bible_broadcast`, `companion_enabled`, etc.) unchanged → zero cross-crate call-site churn.
- **No new tests (no-behavior-change refactor):** existing `state/tests.rs` + `router/tests.rs` are the net (active/clear_bible_broadcast, set_test_bible_ingestion, `state.api_stage` direct read at tests.rs:665 — `api_stage` deliberately left inline so that test stays untouched). Marker commits `f64b7198`/`9b8769fd` carry `[no-test: ...]` per the pre-push hook contract (the multi-line bracket form is invisible to the single-line hook regex — must be one line).
- **Local gates:** `cargo fmt --all --check` clean; `cargo check -p presenter-server --all-targets` clean; `cargo clippy -p presenter-server --all-targets -D warnings` clean (0 warnings).
- **Shared branch:** `dev` concurrently owned by the #347 worker — its docs commit `d5439b23` (autopilot-log) rode onto this PR's diff (docs-only, no `Closes #347`); harmless.

## 2026-06-22 — #347 Migrate settings_script.js (1307-line JS blob) → Leptos WASM component

- **Validated still real:** `settings_script.js` = 1307 lines, included via `ui/scripts/mod.rs`, injected in `ui/settings.rs:883`; route `/ui/settings` was pure SSR. The orphan `pages/settings.rs` (185-line NDI-only `SettingsPage`, zero callers) was NOT the migration — folded its NDI piece into the full page.
- **Version:** 0.4.151 → **0.4.152** (first commit `b8ad2bb4`), after FF dev→main `aa6686ff`.
- **Implementation (commit `a48949c7`, PR #454 → merge `0740b8d2`):** built `pages/settings/` Leptos module (mod + companion/preferences/resolume/android/ableton/video_sources cards) driven by signals + `on:*` + the existing `api::settings`/`api::ndi` client fns; added the resolume/android/osc/feature client fns + camelCase DTOs to `api/settings.rs`; wired `/ui/settings` → WASM shell (router + lib.rs route); folded settings CSS into the WASM bundle (`styles/settings.css` + index.html). **Deleted −1809 lines net:** `settings_script.js`, SSR `ui/settings.rs` (918), orphan `ui/components/settings.rs` (608), `ui/scripts/mod.rs`, `ui/styles/settings.css`, `escape_script_tag`, `styles::SETTINGS`, `AppState::feature_flags()`. 5s status poll, toast, and the #272 line-limit pref preserved (now keyed `presenter:lineLimit` to match what the operator reads — fixed a latent cross-page key mismatch). Split into 7 submodules to stay under the 1000-line file cap (`#[component]` fns are fn-length-exempt).
- **Tests:** `tests/e2e/settings.spec.ts` updated to wait for `data-wasm-ready` + a migration safety-net test (all cards render, version label, toast on save, line-limit persists, **0 console errors**). `quality-check.sh` §3 UI-page gate dropped `settings` (migrated to WASM, like tablet); `router/tests.rs` → `settings_route_serves_wasm_shell` (accepts 503 when bundle unbuilt).
- **Gates:** full Pipeline green — Clippy/Format/TS/Quality/Version/Coverage/Build, all 16 mutation shards, all 3 Playwright E2E shards, NDI synthetic E2E, Deploy-Dev + Deploy. mergeable=clean.
- **Deploy verified (Playwright):** prod SNV `http://10.77.9.205/ui/settings` — WASM mounts, version label `v0.4.152` (matches deployed prod binary), all 6 cards render, real settings read back (3 resolume hosts, 4 android displays, ableset host `fohabl.lan`, OSC 39051, companion 18175), 0 console errors. Dev also verified `v0.4.152 (dev)`.
- **Post-merge review findings → #455** (could not land in the already-merged #454; `dev` was concurrently owned by the #346 worker): (1) `parse_port` overflow silently substitutes fallback for >65535 ports (should reject); (2) video_sources activate/deactivate/delete discard the Result → false success toast. Both small, fully described + patch preserved on #455.

## 2026-06-16 — #374 CI: function-length gate self-test (regression guard for abs/rel no-op)

- **Scope (rescoped by ticket-validator):** only the remaining-open item — add a self-test so the function-length gate's abs/rel no-op bug can't silently return. Gate fix (`5f5fe9f`) + the 4 over-cap NDI/WebRTC fns were already resolved (PR #368); not re-touched.
- **Version:** 0.4.131 → **0.4.132** (commit `18849e2`), after merging main into dev (FF to `58dbe9b`).
- **Implementation:**
  - Extracted the embedded checker out of `quality-check.sh` §7 into standalone `scripts/dev/fn_length_check.py` (identical behavior) so the test exercises the exact CI code (no drift). Commit `f7960d8`.
  - Added the self-test, then aligned it to the repo's `tests/ci/*.test.sh` convention → **`tests/ci/fn-length-gate.test.sh`**, run via the Test job's existing "Run CI shell tests" step. Commit `4b11f37`.
- **RED→GREEN proof:** test passes against the real (fixed) checker; reintroducing the abs/rel bug (`rel`→`path` in the relpath compare) makes the test FAIL (exit 1); restoring it passes again. Asserts: gate fires on a relative-path over-cap fixture, buggy abs-path variant no-ops, absolute target no-ops, unscoped scan fires.
- **PR #399** dev→main, merged `2cf145a`. Dev pipeline all green (incl. self-test step); deploy-dev verified `/healthz` = 0.4.132. Main Deploy → prod.
- **Side findings (filed):** `#404` — prod android stage relaunch fails (Fully Kiosk `launchComponent` activity missing on sd1-sd4; TVs still show prod `/stage` via TCL browser). Verified dev presenter has ZERO android-stage config (no prod/dev watchdog conflict); cleaned up stray dev2 adb client connections to sd1-sd4.
- **NDI audit (user concern):** current `dev` confirmed intact — every NDI stutter-debug experiment (VP8/480p/sw-encode/silent-audio/playout-delay/RTCP-SR/lite/diag) fully reverted, zero residue; Resolume/audio/HW-H264/30s-reaper/watchdogs all live (verified by grep + clean cargo check/clippy).

## #370 — NDI: source-switch leaks old source's pipeline + encoder (2026-06-16)
- **Bug (rescoped from validator PARTIAL):** switching active video source (deactivate A → activate B) started B's pipeline but never stopped A's. `repository.activate_video_source` flips sibling rows `is_active=false` without notifying the manager; `manager.start_pipeline` only touches the new id; no reaper covers a whole orphaned source pipeline. → two source pipelines = two `nvh264enc` encoders after every switch (NVENC contention). "Two encoders per source" was already gone (PR #390 single shared H264); deactivate-all + delete-active already tear down.
- **Fix:** `retain_only_active(active, keep_id)` (manager.rs) removes+stops every active-map entry whose source_id != keep; `NdiManager::stop_other_pipelines(keep_id)` (lifecycle.rs); `activate_video_source` (integrations.rs) calls it AFTER the new source confirms Streaming (no stage gap; start-failure returns early without reaping).
- **RED→GREEN:** RED `5d90b29` (no-op stub + tests, FAIL left:2/4 right:1), GREEN `8b52d03`. Tests: `crates/presenter-ndi/src/manager.rs` `stop_other_pipelines_tests::{activate_switch_leaves_exactly_one_source, activate_reaps_all_stale_siblings, reactivate_same_source_keeps_it}`.
- **Version:** 0.4.132 → 0.4.133 (`fa6205c`). Local: fmt/clippy clean, 48 ndi + 251 server tests pass.
- **Live-verify caveat:** dev has no video sources (`/healthz ndi_pipelines:[]`), prod has a single source — a real 2-source switch can't be exercised on a live target; the CI regression test is the behavioral proof.

## #384 — Stage layout resets to default on server restart — persist it in DB (2026-06-16)
- **Bug:** selected stage layout (`POST /stage/layout`) lived only in `AppState.stage_layout` RwLock (init to `DEFAULT_STAGE_LAYOUT_CODE` `worship-snv`); `set_stage_layout_code` wrote RwLock + live event only, never the DB. Every `presenter.service` restart/deploy silently reset the layout → blanked NDI stage displays (false "TVs not connecting" alarms, found during PR #382 prod testing).
- **Fix:** persist via existing `app_settings` k/v table, key `feature.stage.layout` (same mechanism as Companion `feature.companion.*`, which intentionally bypass `settings_audit` — only typed singleton tables are audited). `set_stage_layout_code` (`state/stage_display.rs`) writes the code after the RwLock update (failed write logs+continues, never aborts the live switch). `from_config` (`state/mod.rs`) loads it on startup (pure read, seeds RwLock; falls back to default if unset/unknown). NO migration: `app_settings` already exists (core migration); only a new key added.
- **RED→GREEN:** RED `48963a9` (`stage_layout_persists_across_restart` fails: after restart layout=`worship-snv` not `timer`), GREEN `f75e226`. Tests in `crates/presenter-server/src/state/tests.rs`: `stage_layout_persists_across_restart` (2nd AppState from same on-disk DB) + `stage_layout_load_on_startup_writes_no_audit_rows` (no-audit invariant).
- **Version:** 0.4.134 → 0.4.135 (`9751f1c`). Local: fmt/clippy clean, server 253 + persistence 50 (incl. `second_startup_writes_no_audit_rows`) + migration 3 pass.
- **PR #411** dev→main — opened, NOT merged (supervisor drives CI→merge→deploy; project CI ~30-40 min).

## #404 — Prod android stage relaunch fails (dead Fully Kiosk launchComponent) (2026-06-16)
- **Bug (confirmed live):** all 4 prod displays (sd1-sd4) stuck `state:"error"` — seeded `launch_component` `com.fullykiosk.videokiosk/de.ozerov.fully.MainActivity` activity doesn't exist; periodic `adb shell am start -n <component>` failed every attempt (Error type 3). TVs actually run `com.tcl.browser` opened via VIEW intent at the stage URL.
- **Fix (variant B, per supervisor decision on #404):** `launch_component` is now a browser PACKAGE (default `com.tcl.browser`; `DEFAULT_LAUNCH_COMPONENT`→`DEFAULT_LAUNCH_PACKAGE`). `validate()` relaxed to accept a bare package; legacy `package/activity` still valid + launcher extracts the package before `/`. New env `PRESENTER_ANDROID_STAGE_URL` (read once at `AndroidStageRegistry::new`); launcher fires `am start -a android.intent.action.VIEW -d <url> <package>`. Unset/empty URL → structured WARN + skip (records error so dashboard shows the misconfig, no broken intent). Per-env in deploy units (prod `http://10.77.9.205/stage`, dev `http://10.77.8.134:8080/stage`); documented in CLAUDE.md. Incremental migration `m20260616_000001` rewrites only dead-value rows to `com.tcl.browser` (idempotent, leaves customised rows, never edits the seed). `connect_and_launch` refactored → `adb_connect` + `adb_launch` helpers (all functions ≤120 cap; was 124). Settings UI labels/placeholders updated off the dead component.
- **RED→GREEN:** RED `5fd25fd` (launcher VIEW-intent/package-extraction/skip + validate-bare-package tests fail to compile / assert dead value), GREEN `3f8e29e`. Tests: `crates/presenter-server/src/android_stage.rs::tests::{build_launch_args_emits_view_intent_with_url_and_package, build_launch_args_extracts_package_from_legacy_component, build_launch_args_skips_when_url_unset, launch_package_strips_legacy_activity_suffix}`; `crates/presenter-core/src/android_stage_display.rs::tests::{validate_accepts_bare_package_name, validate_still_accepts_legacy_package_activity, validate_rejects_shell_metacharacters_in_package, default_launch_component_is_bare_browser_package}`; `crates/presenter-migration/src/m20260616_000001_fix_android_stage_launch_package.rs::tests::{migration_replaces_dead_component_and_is_idempotent, migration_no_op_when_table_missing}`.
- **Version:** 0.4.135 → 0.4.136 (`15173ee`). Local: fmt/clippy clean, quality-check `--strict` exit 0 (connect_and_launch 124→59 lines), core 5 + migration 2 + server android_stage 6 + persistence android_stage/seed 4 pass.
- **PR** dev→main — opened, NOT merged (supervisor drives CI→merge→deploy).

## #402 — Stage TVs: keep-screen-awake (sd1 has 5-min screen_off_timeout) (2026-06-16)
- **Validated STILL_VALID:** zero `wakeLock`/`WakeLock` matches in source (only build artifacts); sd1 Tesla = `screen_off_timeout=300000` → risk of black stage after 5 min idle. Feature never existed.
- **Feature:** new `crates/presenter-ui/src/components/stage/wake_lock.rs`. `should_acquire(held_live, visible)` pure decision fn + 3 host unit tests. `wasm_impl` (`target_arch="wasm32"`): acquires `navigator.wakeLock.request('screen')` on `StagePage` mount, re-acquires on `visibilitychange`→visible (browser auto-releases when hidden). Graceful `leptos::logging::warn!` on reject/unsupported, never panics. Wired into `StagePage`; added stable `VisibilityState` web-sys feature.
- **Design decision:** reached the API via RAW JS interop (`js_sys::Reflect`+`Function.call`), NOT web-sys typed `WakeLock` bindings — those need `--cfg=web_sys_unstable_apis`, which flips `HtmlElement::set_scroll_top` to `f64` and breaks 6 unrelated slide-scroll call sites (`slide_list_scroll.rs`/`ai.rs`). Raw interop keeps the change self-contained; no cfg flag, only the stable `VisibilityState` feature added.
- **Tests (feature, same PR):** `crates/presenter-ui/src/components/stage/wake_lock.rs::tests::{acquires_when_visible_and_no_live_lock, does_not_reacquire_when_already_held_live, does_not_acquire_when_hidden}`. No E2E (wakeLock spying is non-deterministic cross-browser; per maintainers, do not add flaky E2E).
- **Version:** 0.4.136 → 0.4.137 (`5687f0d`). Local: `cargo test --lib wake_lock` 3/3; clippy `--lib` host + `--target wasm32` clean; `cargo check --lib --target wasm32-unknown-unknown` (real run target) compiles clean; fmt clean; quality-check `--strict --against origin/main` exit 0.
- **Out-of-repo follow-ups (noted in PR, ops handles):** set `screen_off_timeout=max` on sd1 via adb; fix prod `stage-watchdog.sh` stale "VP8" comment (script not in repo).
- **PR #414** dev→main — opened, NOT merged (supervisor drives CI→merge→deploy).

---

## 2026-06-20 — Batch: #364 + #366 (one PR, one CI cycle) → PR #427, merge 5f8e5f9

**Version:** 0.4.140 → 0.4.141 (`9b91706`).

### #364 — quality-check.sh placeholder/TODO gate was a silent no-op (BUG FIX, RED→GREEN)
- **Root cause:** `crates/**/*.rs` rg include glob is version-fragile (older rg misses nested files) + both rg calls ended in `2>/dev/null || true` (swallowed real scan errors → gate passed silently). No self-test.
- **Fix:** extracted scan into `scripts/dev/placeholder_check.sh` — scans explicit relative `crates` path via `--type rust`/`--type ts`, branches on rg exit code (0 match / 1 no-match / ≥2 error) so a real scan error exits 2 loudly. quality-check.sh §16 calls it + maps exit code. Self-test `tests/ci/placeholder-gate.test.sh` wired into CI "Run CI shell tests".
- **Regression test:** `tests/ci/placeholder-gate.test.sh` — RED `4716b45` (test only, gate absent / old shallow-glob no-ops), GREEN `723881f` (robust gate fires on deeply-nested marker, fails loudly on scan error). `Closes #364`.
- **Review fixes:** `456e200` (rel scan path fixes spaced-checkout false-positive in comment filter; meaningful RED-pin), `a65000f` (assertion 3 → genuine differential pin vs $GATE), `5407f6b` (CI: install ripgrep in Test job — runner lacked it, self-test failed on missing rg).

### #366 — consolidate cargo-audit/deny advisory-ignore config (REFACTOR, no behavior change) — `a840fe7`
- Moved RUSTSEC-2026-0097 + RUSTSEC-2026-0173 from CI `--ignore` flags into `.cargo/audit.toml` (file cargo-audit actually reads); dropped `--ignore` from pipeline.yml + security-schedule.yml (kept in sync); added cross-ref comment to deny.toml; deleted dead repo-root `audit.toml` (empirically proven never read). RUSTSEC-2026-0173 stays ignored (blocked by #367). Verified: `cargo audit --deny warnings` (no flags) + `cargo deny check advisories / bans licenses sources` all green.

**Audits:** /review (code-review skill) + /requesting-code-review (deep) — all findings fixed. CI all 13 required checks + Mutation advisory green; PR mergeable+clean. Deployed v0.4.141: dev DOM `v0.4.141 (dev)`, prod DOM `v0.4.141`, 0 console errors.

---

## 2026-06-20 — #429 CI: make the Mutation Testing PR gate airuleset-compliant (joins PR #428)

**Version:** unchanged — dev already at 0.4.142 (> main 0.4.141). No bump.

### #429 — Mutation gate full-`--workspace` shard timed out at 45min (`|| true` fake-green) → every PR UNSTABLE (CI-FOUNDATION FIX)
- **Root cause:** `pipeline.yml` `mutation` job ran `cargo mutants --workspace --timeout 120 --no-shuffle --shard 1/12 ... || true` with `timeout-minutes: 45` — a full-tree shard that timed out at the 45-min cap → run conclusion `cancelled` → PR mergeStateStatus UNSTABLE, despite all required checks green. The `|| true` made it a fake-green advisory, never a real gate.
- **Fix (airuleset `ci/mutation-testing.md` two-tier shape):**
  - `pipeline.yml` `mutation` job → **diff-scoped REAL gate**: `timeout-minutes: 20` (hard cap), checkout `fetch-depth: 0`, install cargo-mutants+cargo-nextest via `taiki-e/install-action@v2` (prebuilt), run `git diff origin/${{ github.base_ref || 'main' }}...HEAD > pr.diff` then `cargo mutants --in-diff pr.diff --baseline=skip --test-tool=nextest --jobs 2 -- --all-targets`. Removed `|| true` + `--workspace --shard 1/12`.
  - `.cargo/mutants.toml`: `profile = "mutants"`, `test_workspace = false` (per-package tests only — `test_package = true` is invalid TOML; the boolean key is `test_workspace`), `exclude_globs` for migrations / proto vendor / companion protocol / build.rs.
  - `Cargo.toml`: `[profile.mutants]` `inherits = "test"`, `debug = "none"`.
  - `.github/workflows/mutation-full.yml`: `workflow_dispatch`-only full-tree sweep, sharded 1..8 on `ubuntu-latest`, survivors → `gh issue create` label `test-quality` (label auto-created). The `/mutation-sweep` target.
  - `.gitignore`: `mutants.out/` + `/pr.diff`.
- **Diff mutation result (local, verified):** 3 mutants in the PR diff — 1 CaughtMutant (`stage_display_snapshot` match-arm, killed by #383 unit tests), 2 Unviable, **0 survivors** → no new tests needed. `Closes #429`.

**Cycle:** local fmt + clippy (`-D warnings`) + `cargo test --workspace` (all green) + quality-check `--strict --against origin/main` (exit 0) + diff-scoped `cargo mutants` (0 survivors). PR #428 body extended with `Closes #429`.

## 2026-06-21 — batch #392 + #421 (Android stage launcher) — PR #432, v0.4.143

- **#392** (provisioning bug): `bootstrap-host.sh` did not install `adb` (hard runtime dep of the Android Stage Launcher). RED `caa6abe` (tests/ci/bootstrap-adb.test.sh asserts `android-tools-adb` in APT_PACKAGES — failed against adb-less bootstrap) → GREEN `0d4b4f9` (added the package; updated runbook.md; added "Ensure ADB is installed" step to release.yml PP deploy, mirroring deploy.yml — closes PP coverage gap). CI self-test wired into pipeline.yml "Run CI shell tests".
- **#421** (test-addition gated on DI refactor): keep-alive wiring untested (bare `Command::new(adb_bin)`, no seam). Seam refactor `3d0cd79` (`trait AdbRunner`; `ProcessAdbRunner` prod impl; `&dyn AdbRunner` threaded through run_device_worker/connect_and_launch/adb_connect/adb_launch/adb_foreground_package; `async-trait` moved dev-dep→dep). Wiring test `4d705ba` (FakeAdbRunner; tests: tick_skips_am_start_when_browser_foreground, tick_fires_am_start_when_backgrounded, tick_fires_am_start_when_foreground_unknown, launch_now_always_fires_am_start_without_probing, worker_launch_now_command_forces_am_start). Proven non-tautological: bypassing `if !force_launch` failed all 3 tick tests (reverted).
- **Mutation:** diff-scoped `cargo mutants` first run = 1 survivor (`adb_connect -> Ok(())`). Killed by `61208d9` (launch_aborts_when_adb_connect_fails + connect_calls assertion); targeted re-run = 1 caught → **0 survivors**.
- **Reviews:** /review correctness (2 cosmetic notes — timeout wording, fact still surfaced), /review ci-ops ([]), requesting-code-review (Ready to merge, 0 Critical/Important).
- Decision: the two cosmetic timeout-message notes left as-is — the propagated io error message still names "adb command timed out", so the timeout fact is preserved on the operator dashboard's last_error.

**Cycle:** local fmt + clippy (`-D warnings`) + `cargo test --workspace` (277 passed, 0 fail) + diff-scoped `cargo mutants` (0 survivors after the kill). One push, one Pipeline CI run, PR #432 (`Closes #392`, `Closes #421`).

### Follow-up on PR #432 — mutation gate timed out (#430), sharded + warmed

- **Root cause (#430):** the single-job diff-scoped `mutation` gate (#429) hit its 20-min `timeout-minutes` cap. cargo-mutants builds the `mutants` profile in an isolated dir that the `ci` rust-cache (keyed for the debug/test profile in `target/`) does NOT warm, so the heavy dep graph (gstreamer/NDI/leptos/seaorm) cold-built from scratch; CI run 27887309677 logged "Found 11 mutants" then cancelled at 20m16s with ZERO mutants tested → PR mergeStateStatus UNSTABLE (all REQUIRED checks green; mutation is non-required, deploy-dev does not `needs` it, so v0.4.143 already deployed to dev).
- **Fix (airuleset `ci/mutation-testing.md` "Budget overrun = setup bug" — SHARD + WARM, never raise the cap):**
  - `pipeline.yml` `mutation` job → 4-job matrix `shard: [0,1,2,3]` (cargo-mutants `--shard k/4` is 0-indexed; `4/4` is rejected). `--in-diff` then `--shard` splits the 11 diff mutants 3+3+3+2.
  - Dedicated `mutants`-keyed `Swatinem/rust-cache` (separate from `ci`) + a `cargo build --tests --profile mutants --workspace --all-targets` warm step, then `cargo mutants --in-place` reuses the warm `target/` directly (dropped `--jobs 2` — in-place serializes). `timeout-minutes: 20` UNCHANGED (now per shard).
  - `.gitignore`: added `mutants.out.old/` (cargo-mutants rotates the previous run aside).
- **Local verification (warm):** cold warm-build 7m21s (8-core dev2 under GPU load); full-diff `cargo mutants --in-place` = **11 mutants in 6m: 9 caught, 2 unviable, 0 survivors** (exit 0). With 4 shards each ≈ warm build + ~3 mutants → comfortably under the 20-min cap. No new tests needed — the seam diff is fully covered.
- **PR #432 body** extended with `Closes #430` (keeps `Closes #392`, `Closes #421`).
- 2026-06-21 batch#3 PR #432 (merge cc80c06) — Closes #392 (adb in bootstrap-host.sh + release.yml adb step + lock test), #421 (AdbRunner seam + keep-alive wiring integration test), #430 (mutation gate: 4-way shard + warm mutants-profile cache, fits 20-min cap). main Deploy success, v0.4.143 dev+prod (healthz verified). Filed #433 (deploy.yml set -e twin).

## batch#4 — #394 verse-split + #433 deploy.yml set -e (v0.4.144)

- 2026-06-21 batch#4 — bump 0.4.144 (c1668d8c). One PR closes #394 + #433.
- **#394 (verse-split bug, path A — deterministic composer layer, no agent.rs/LLM-prompt changes):**
  - RED: `9a5550bb` — new/updated tests assert a verse is never split mid-text. GREEN: `703d562b`.
  - `compose.rs` `compose_bible_items_into_slides`: (a) merge consecutive `Verse` items sharing the SAME number into one whole line/slide; (b) lone oversized verse kept WHOLE (`would_overflow` returns false on empty acc); (c) review-found edge — when a same-number continuation fragment would over-pack a slide already holding an earlier verse, `flush_keeping_last` flushes the earlier verses so the growing verse lands whole on its own slide (`df940402`). Closure → `VerseAccumulator` struct; extracted `build_reference_label` + `group_reference` to keep both composer fns < 120-line cap.
  - `bible_validator.rs` `is_lone_whole_verse`: validator ACCEPTS a lone whole verse over the char limit (single verse-prefixed line + non-empty reference; autofit shrinks). Multi-verse over-pack + oversized emphasis still rejected.
  - Tests updated to new behavior: `create_bible_presentation_accepts_lone_oversized_verse_whole` (was `_rejects_oversized_single_verse`), `length_rule_accepts_lone_verse_one_char_over_limit` (was `_rejects_slide_one_char_over_limit`), `length_rule_accepts_lone_oversized_verse` (was `_rejects_slide_well_over_limit`), `compose_items_single_verse_longer_than_limit_kept_whole_on_own_slide` (renamed). New: `_same_verse_number_split_is_merged_whole_*`, `_same_number_merge_then_next_verse_overflows_*`, `_same_number_fragment_after_earlier_verse_moves_growing_verse_to_own_slide`, `_same_number_fragment_that_still_fits_stays_*`, `length_rule_rejects_multi_verse_slide_over_limit`.
  - `bible_presentation.rs`: refreshed 2 stale comments (validator no longer guarantees `main.len() <= limit`); extracted `parse_bible_items` to keep `create_bible_presentation` < 120 (`635b5511`). Doc comment on `compose_bible_items_into_slides` refreshed (`7a5c3872`).
  - Filed #434 (stale agent.rs prompt step 8 — "separate slides" now wrong; blocked by fn-length gate on `build_system_prompt`/`run_agent`, out of scope).
- **#433 (deploy.yml ADB `set -e` twin):** `fafe0f57` — `set -e` in deploy.yml ADB heredoc mirroring release.yml 47d466a; new `tests/ci/adb-install-set-e.test.sh` (genuine guard: fails when set -e removed). Review found a THIRD gap → `ae8e6cbe` added `set -e` to pipeline.yml deploy-dev ADB step + extended the test to all 3 workflows.
- Reviews: `/code-review` + `/requesting-code-review` both clean (0 critical/important; one minor doc-comment fixed).

## Batch #5 (2026-06-21) — #437 + #438 + #436 (one PR, v0.4.145)

- **Version:** bumped `0.4.144 -> 0.4.145` (Cargo.toml workspace, first commit `3fbc7154`).
- **#437 (bug — AI model default was retired `claude-opus-4-20250514`, 404'd prod 2026-06-21):**
  RED `40b3147c` (`ai::tests::default_model_is_not_retired` — asserts default != retired ID, == `claude-opus-4-6`) → GREEN `70a46330` (`Closes #437`). Extracted `DEFAULT_AI_MODEL` const = `claude-opus-4-6` (newest Opus the on-device CLIProxyAPI catalog serves; 4-8 not in catalog). Updated retired UI placeholder `crates/presenter-ui/src/pages/ai.rs:297` → `claude-opus-4-6`.
- **#438 (bug — `/ai/status` reported `claudeAuthenticated:true` for expired/dead OAuth token):**
  RED `61564d81` (`ai::proxy::tests::expired_token_is_not_authenticated` + fresh/mixed/none cases) → GREEN `6ecc3691` (`Closes #438`). `is_claude_authenticated()` now parses each `claude-*.json` token's RFC3339 `expired` field; provably-expired → not authenticated, unparseable → fail-open. WARN log per expired token + aggregate. Offline freshness check only (MVP, no live probe). Added `TokenValidity` enum.
- **#436 (behavior — hide song number on NDI fullscreen):** `13b2736d` (`Closes #436`). Added `hide_song_number` prop to `StatusBar` (mirrors `hide_live`), gated song-number `<div data-role="song-number">` render + its autofit on it, `NdiFullscreen` passes `hide_song_number=true`. Other layouts unchanged. E2E `tests/e2e/ndi-fullscreen-song-number.spec.ts` (absent on ndi-fullscreen, present on worship-snv, zero console errors). Synced presenter-ui Cargo.lock presenter-core 0.4.141→0.4.145.
- Local gates: fmt clean, clippy `--workspace --all-targets -D warnings` clean, full workspace tests green (293 server bin + persistence ok, no SIGSEGV), presenter-ui wasm32 check + 118 lib tests green.
- Note: RED tests are in-file `#[cfg(test)] mod tests` inside `ai/mod.rs`/`ai/proxy.rs` (standard Rust convention) — the filename-based `pre-push-test-check` RED-before-GREEN gate can't see them, so push used `[no-test: ...]` with the honest reason that the RED tests exist and precede the fixes (verified failing→passing).

_RED-before-GREEN verified: RED 40b3147c (#437), 61564d81 (#438) precede their GREEN fixes._

### batch#5 review hardening (post-review, same PR #440)
- `/code-review` (high) + deep second-pass review found 2 issues, both fixed in-PR:
  - `4149e304` proxy.rs: skip non-regular-file auth-dir entries (a `claude`-named subdir would EISDIR→Unknown→fail-open, masking expired tokens). +regression test `claude_named_subdir_does_not_grant_auth`.
  - `7cbd1727` ndi-fullscreen E2E: replaced blind `waitForTimeout(1500)` with a positive snapshot-arrival anchor (assert #042 on worship-snv first, then absence on ndi-fullscreen). Verified locally: 2 passed; removing `hide_song_number` makes the HIDDEN test fail (Received: 1).
- Filed airuleset hook gap (Rust in-file `#[cfg(test)]` tests undetectable by filename-based RED-before-GREEN gate) — see filed issue.

- Mutation gate: shard 7/16 caught a surviving `&&`→`||` mutant on the aggregate expired-log guard (`ddfcbccd`); fixed by removing the redundant counter/conditional (mutant target line deleted) + added fail-open Unknown-token test. Local fmt/clippy/6 proxy tests green.

---

## Batch #6 (2026-06-21) — #369 + #431 (one PR, v0.4.146) — NDI stage reconnect backoff + WHEP not-producing console errors

- **Version:** bumped `0.4.145 -> 0.4.146` (Cargo.toml workspace, first commit `e0aba871`; Cargo.lock sync `a503990e`).
- **#431 (bug — prod stage console spammed `/ndi/whep/<uuid>` 404 when a configured NDI source isn't producing):**
  RED `0fe08cae` (`ndi_whep::tests::post_whep_endpoint_returns_204_for_configured_not_producing_source` + compat variant — assert 204 not 404 for the not-active POST) → GREEN server `6f494213` (`Closes #431`). POST handler now maps `SOURCE_NOT_ACTIVE_ERR` → **204 No Content** (mirrors the prior idempotent-DELETE fix); the stage only POSTs for operator-activated sources, so "not active" == "configured, not producing yet". 404 reserved for session-scoped paths on a truly unknown source. Updated 2 old tests that asserted the pre-#431 404/503 contract to assert 204/503-never-404.
  Client + E2E `d32b857c`: `connect_whep` returns `ConnectOutcome::NotProducing` for a 204 (no SDP) — loop shows placeholder + quiet backoff, NO console warn/error. **Second console-error path found while writing the E2E:** a STARTING pipeline can answer 201 with an EMPTY/non-SDP body → `setRemoteDescription` throws "Expect line: v=" (a console error). Client now also treats a 201 whose body isn't a valid SDP (`!starts_with("v=")`) as NotProducing — the minimal addition to meet the zero-console-errors bar. E2E `tests/e2e/ndi-whep-not-producing-console.spec.ts` (POST never 404; stage with not-producing source → 0 console errors, 0 `/ndi/whep` 404s). Verified on dev2 (libndi present): POST=204, console clean across 3 runs.
- **#369 (PARTIAL→finished — watchdog reconnect loop had no backoff for never-decoding sources):**
  RED `581b9c2a` (`ndi_video::tests::first_watchdog_reconnect_is_not_immediate` + `backoff_is_monotonic_then_capped_at_5s` against a stub modelling the immediate-first-retry bug) → GREEN `4365a777` (`Closes #369`). The Ok-branch (watchdog-triggered reconnect) fall-through no longer re-POSTs immediately. A per-`<NdiVideo>`-instance `Rc<Cell<usize>>` backoff step (created once in the effect, replacing the process-global static) drives a 500ms→5s capped schedule applied to BOTH reconnect paths. `should_reset_backoff(session_lifetime_ms)` (pure, tested, threshold `HEALTHY_SESSION_MS=20s`): a session that lived past the no-decode horizon (clearly decoding) resets the step for a prompt reconnect; a connect-but-never-decode source escalates to the 5s cap. `now_ms()` made `pub(crate)`. Stale ndi_watchdog:387 doc comment ("#369 reconnect / 5s-capped backoff" as if it existed) corrected to describe the now-real both-branch backoff.
- Local gates: workspace fmt clean, clippy `--workspace --all-targets -D warnings` clean, full workspace tests green (no SIGSEGV); presenter-ui fmt+clippy clean, 121 lib tests green. WASM is `include_dir!`-embedded into the server binary — rebuilt UI + server binary for E2E verification (note: dist/ is gitignored, CI builds via scripts/build-ui.sh).
- Note: RED tests are in-file `#[cfg(test)]` modules (server `ndi_whep.rs`, ui `ndi_video.rs`) — the filename-based pre-push RED-before-GREEN gate can't see them (airuleset#2). RED-before-GREEN verified by hand: RED `0fe08cae` (#431) and `581b9c2a` (#369) precede their GREEN fixes and were observed failing→passing.
- **Filed #441:** ndi-webrtc.spec.ts live-frame tests (videoWidth>0) fail instead of skip when libndi is present but no live NDI source exists (env gap on dev2; CI unaffected — ubuntu lane skips, synthetic lane runs a real sender). Pre-existing, surfaced during #369/#431 verification.

---

## Batch #7 (2026-06-21) — #418 + #417 (one PR #444, v0.4.147) — split ndi_watchdog.rs + post-teardown reload guard

- **Version:** bumped `0.4.146 -> 0.4.147` (Cargo.toml workspace, first commit `0b55e1c8`).
- **#418 (refactor — ndi_watchdog.rs at 996 prod lines, 4 from the 1000 hard cap):** commit `c34fb137` (`Closes #418`). Behavior-preserving mechanical split into focused sibling modules (proven `ndi_reload_guard.rs` pattern), leaving the `Watchdog` lifecycle + page-session `ReloadEscalation` core in `ndi_watchdog.rs`. Resulting prod-line counts (CI gate = `first #[cfg(test)] - 1`): ndi_watchdog.rs **435** (was 996), ndi_frame_stats.rs 241, ndi_beacon.rs 184, ndi_profile.rs 155, ndi_health_ticker.rs 124, ndi_reload_guard.rs 150. All well under the 800 warn tier. Each `#[cfg(test)]` module moved with its code. `now_ms`/`local_storage`/`Watchdog::*` consts made `pub(crate)`; `profile_mode_is_compat` re-exported from `ndi_watchdog` so `ndi_video.rs`'s import is unchanged. 121 presenter-ui lib tests unchanged + green; quality-check.sh 0 hard fails.
- **#417 (bug — post-teardown async reload window):** RED `02bc7c8a` (`ndi_reload_guard::tests::post_await_suppressed_after_page_teardown` against the pure `should_perform_post_await_reload` with the `page_active` gate deliberately absent — observed `assertion failed: !should_perform_post_await_reload(false,false,true,true)`) → GREEN `6ca47dad` (`Closes #417`, restores the `page_active` gate). `ReloadEscalation` gains an `active: Cell<bool>` (default true) flipped false ONLY by `NdiVideo::on_cleanup` via `cancel()` — NOT by `Watchdog::stop()`/`Drop` (which fire on every reconnect; tying the cancel there would permanently suppress the #401 last-resort reload, as the page-session escalation outlives every Watchdog). `maybe_reload`'s detached post-await reload routes through `should_reload_after_check` → the pure host-testable `should_perform_post_await_reload(page_active, already_reloaded, horizon_crossed, server_has_streaming)`. Escalation moved out of the effect into a page-session `StoredValue<Option<Rc<ReloadEscalation>>, LocalStorage>` so both the effect and on_cleanup reach it.
- Local gates: workspace fmt clean, clippy `--workspace --all-targets -D warnings` clean + presenter-ui clippy clean, 126 presenter-ui lib tests green (121 + 5 new), quality-check.sh exit 0 / 0 hard fails.
- Note: the #417 RED test is an in-file `#[cfg(test)]` module — the filename-based pre-push RED-before-GREEN gate can't see Rust in-file tests (airuleset#2). Marker commit `afe658eb` carries `[no-test: ...]` with the honest reason; RED `02bc7c8a` precedes GREEN `6ca47dad`, observed failing→passing. #418 is a refactor (no bug fix).
- **Filed #443:** dev2 local env — presenter-ndi pipeline tests fail (`nvh264enc` element factory missing) on local `cargo test`. Confirmed IDENTICAL on clean origin/main (b7d7b31b) and main CI is green → local-env-only, NOT a regression; this batch is UI-only and does not touch presenter-ndi.

## Batch #8 (2026-06-22) — #393 + #434 (one PR #446, v0.4.148) — adb keygen in bootstrap + post-#394 AI bible prompt

- **Version:** bumped `0.4.147 -> 0.4.148` (Cargo.toml workspace + Cargo.lock, first commit `ebf1ca50`). Merge commit `923bae45`.
- **#393 (bug — adb cold-start race under hardened systemd):** RED `099f5383` (`tests/ci/bootstrap-adb-keygen.test.sh`, asserts bootstrap-host.sh runs a guarded `adb keygen ~/.android/adbkey`; observed failing on the pre-fix script) → GREEN `de0212c5` (`Closes #393`). Root cause: `presenter.service` runs `ProtectHome=read-only` + `ReadWritePaths=/opt/presenter*` only (no `~/.android`), so adb's first `start-server` can't mkdir `~/.android` to generate its RSA keypair → "ADB server didn't ACK"; masked on dev/prod because a pre-hardening adbkey already exists there. Fix = idempotent (absent-guarded) `adb keygen "$HOME/.android/adbkey"` in `scripts/ops/bootstrap-host.sh` after the apt install; `adb keygen` is NOT idempotent (overwrites every call) so the `if [ ! -f "$ADB_KEY" ]` guard leaves already-keyed hosts' device authorizations intact. systemd `ReadWritePaths` deliberately NOT widened (validated lowest-risk option). Runbook updated; new test wired into pipeline.yml "Run CI shell tests".
- **#434 (feature — AI bible prompt stale post-#394):** RED `c747d923` (`ai::agent::tests::system_prompt_describes_post_394_whole_verse_behavior` — extracted the pure `format_system_prompt` helper, asserts post-#394 wording present + stale "split that verse / separate slides" absent; observed failing) → GREEN `fc777d22` (`Closes #434`). Rewrote `build_system_prompt` step 8 + both `bible_validator.rs` `MainExceedsCharacterLimit` messages to the shipped #394 reality (lone oversized verse accepted whole; same-number continuation items merged; the error now only means over-packed multi-verse or oversized emphasis). Required mechanical function-extraction to satisfy the 120-line cap on the edited file (no behavior change): `format_system_prompt` (117), `build_api_messages` (28), `execute_tool_calls` (113); `build_system_prompt` 54, `run_agent` 105 — all ≤120.
- **Review fixes (`d6d86177`):** renamed `render_system_prompt -> format_system_prompt` (the `render_*` prefix is the fn-length-gate exemption, which would have silently un-gated the very function the extraction existed to bound); tightened the shell test's guard check to assert containment (keygen INSIDE the `! -f` block) + accept one-line/multi-line forms.
- **Mutation gate (`389247d3`):** the diff-scoped PR gate first surfaced surviving mutants in the extracted helpers; added 4 focused unit tests (`build_api_messages_*`, `build_system_prompt_returns_real_prompt_and_appends_extra`, `execute_tool_calls_blocks_delete_without_intent_and_runs_otherwise`, `run_agent_propagates_error_when_llm_unreachable` — the last points AiSettings at an unreachable endpoint so `run_agent` returns Err via `?`, killing the body→Ok mutants without a live LLM). Local re-run: 19 mutants, 17 caught, 2 unviable, 0 missed.
- **Local gates:** workspace fmt clean, clippy `-p presenter-server --all-targets -D warnings` clean, full `cargo test --workspace` 296+ pass / 0 fail, all CI shell self-tests pass, fn-length gate clean on changed files.
- **CI:** Pipeline run 27942593054 all-green (incl. all 16 mutation shards, E2E, NDI synthetic, deploy-dev). Main Deploy 27945325412 success (Build Release + Deploy to Production).
- **Post-deploy verify (prod 10.77.9.205):** `/healthz` v0.4.148 channel=release; DOM `[data-testid=version]` = v0.4.148 (matches); `POST /ai/chat` → 200 with a real agent reply (refactored run_agent intact on prod); browser console 0 errors. Both issues auto-closed.

## Batch #9 (2026-06-22) — #447 + #448 (one PR, v0.4.149) — Android stage home-portal launch + NDI neutral not-producing state

- **Version:** bumped `0.4.148 -> 0.4.149` (Cargo.toml workspace + Cargo.lock + presenter-ui Cargo.lock; first commit `b19db86d`).
- **#447 (bug — Android stage launcher never loads stage from the TCL browser home portal):** RED `7284e1ce` (`android_stage::tests::{launch_when_browser_on_home_portal, tick_fires_am_start_when_browser_on_home_portal, launch_when_browser_foreground_but_activity_unknown}` — observed failing against package-only gate) → GREEN `d481f31f` (`Closes #447`). Root cause: `should_launch_stage` + `parse_foreground_package` compared only the foreground PACKAGE; the home portal (`.portal.home.activity.StartActivity`) and the loaded stage page (`.portal.browse.activity.BrowsePageActivity`) are the SAME `com.tcl.browser` package, so the keep-alive (#419 suppression) skipped the relaunch forever when the TV powered on to the portal. Fix: made the gate ACTIVITY-aware — `parse_foreground_component` returns the full `<pkg>/<activity>`; `should_launch_stage` skips ONLY when package matches AND activity ends with `BrowsePageActivity` (`STAGE_CONTENT_ACTIVITY_SUFFIX`); home portal / bare-package / other / unknown → relaunch. #419 preserved.
- **#448 (bug — NDI fullscreen shows native play-arrow + RED 'pipeline failed' overlay for off/silent source):** RED `6f22bb62` (client `stage::tests::{no_signal_status_is_neutral_not_error, no_signal_status_text_is_waiting_placeholder, connecting_status_is_neutral}`) + `d8a74060` (server `integrations::tests::silent_source_maps_to_neutral_no_signal_and_is_not_a_hard_error`) → GREEN `92e2069f` + E2E `616efa6c` (`Closes #448`). Root causes: (1) server published `failed: … broadcaster is silent` for the 8s streaming-timeout (an off Resolume source), rendered red; (2) `ndi_fullscreen.rs` mounted a bare `<video>` (no srcObject) → browser native play-arrow. Fix: typed `PipelineStartError { SourceSilent, Failed }` in presenter-ndi lifecycle (silent = 8s timeout w/ no element error; Failed = genuine); `integrations.rs::ndi_status_for_start_error` maps SourceSilent → neutral `no-signal` + activation SUCCEEDS (sibling pipelines still reaped per #370), Failed → red `failed:` + hard error. Client: `NdiOverlayKind {None,Neutral,Error}` + `ndi_overlay_kind`; `ndi_status_text("no-signal")`="Waiting for video source…"; ndi-fullscreen renders neutral states as a covering gray placeholder (`stage-ndi__placeholder--cover`, solid black bg hiding the bare video + play-arrow), red overlay only for genuine failures.
- **Local gates:** workspace fmt + ui fmt clean; clippy workspace + presenter-ui `--all-targets -D warnings` clean; tests presenter-ndi 48, presenter-server 306, presenter-ui 132, presenter-persistence 51 — all pass; fn-length gate: no NEW hard-fail (start_pipeline 115 = pre-existing warning).

## Batch (2026-06-25) — #467 + #471 + #452 + #459 (one PR, v0.4.158)

- **Version:** bumped `0.4.157 -> 0.4.158` (Cargo.toml workspace + Cargo.lock + presenter-ui Cargo.lock; first commit `e657af4a`).
- **#467 (pin PRAGMA foreign_keys = ON):** GREEN `bf796332` (`Closes #467`). `apply_sqlite_pragmas` now sets `PRAGMA foreign_keys = ON` first; `connect_in_memory` now calls `apply_sqlite_pragmas` (it previously skipped pragmas). Test `apply_sqlite_pragmas_enables_wal_journal_mode` (persistence) — KEY mutation-killing design: sqlx 0.8 already defaults foreign_keys=ON / busy_timeout=5000 (proven by probe), so only `journal_mode` (sqlx default `delete` on a FILE db; our pragma → `wal`) distinguishes the `Ok(())` mutant. Test uses a private single-pool FILE db, asserts delete→wal. Verified locally: kills the mutant. (Earlier #466 attempt reverted 303ec9eb because its assertion read sqlx defaults off the shared-cache db.)
- **#471 (log stage/operator/tablet WS client IP on connect/disconnect):** GREEN `125809f1` (`Closes #471`). `/live/ws` handler extracts client IP (reuses audit `extract_actor`: XFF→X-Real-IP→anonymous; ConnectInfo dropped in axum 0.8) + surface. Surface travels via `?surface=` query param (operator/tablet in ws/mod.rs, stage in ws/stage.rs) since `/live/ws` is shared and the handshake carries no surface signal. `serve_websocket` logs INFO connect + disconnect with client_ip+surface (mirrors companion log shape). Tests: `normalize_ws_surface` (unit, router/tests) + `live_ws_connection_registers_stage_presence` (real tokio-tungstenite WS client integration test, multi-thread runtime — kills the `serve_websocket -> ()` mutant). dev-dep tokio-tungstenite 0.29 (matches axum's).
- **#452 (remove codecov + real coverage floor):** GREEN `4634a31d` (`Closes #452`). Deleted codecov upload step + `/codecov.yml` + CODECOV_TOKEN doc row. Replaced `--codecov/--output-path` with `--fail-under-lines 70` (measured 72.45% line coverage − 2). Per coverage-thresholds.md the in-CI fail-under is now the gate.
- **#459 (settings form aria-*):** GREEN `c83d58ff` (`(#459)` — Closes line is in PR body). aria-required on required inputs, aria-invalid bound to form_state error signal, each form-status `<p>` id'd + each field's aria-describedby → it. Cards: resolume, ableton (incl OSC), android, companion, video_sources (toast-driven → aria-required only). E2E `tests/e2e/settings-aria.spec.ts`: aria-required across all cards, describedby reachability, aria-invalid flip on rejected submit (resolume + android out-of-range port), zero console errors. Verified locally via Playwright (built WASM + release server, ran with PRESENTER_SKIP_MOCK_INTEGRATIONS=1 to avoid the local dev-service 8091 collision — CI runs on ubuntu-latest where 8091 is free).
- **Decision:** removed a stray `apply_sqlite_pragmas` mutants.toml exclusion a prior attempt committed (its "equivalent mutant" claim was false — journal_mode IS observable); the WAL test kills the mutant honestly instead of hiding it.
- **Local gates:** workspace + ui fmt clean; clippy presenter-server/persistence + ui `--all-targets -D warnings` clean; persistence 53, server 332 tests pass; diff-scoped mutation 0 survivors.

## 2026-06-28 — #483 Resolume lyrics latency (SOLO PR #485, merged bf6f1a95)

- **Version:** bumped `0.4.162 -> 0.4.163` (Cargo.toml workspace + Cargo.lock; first commit `666ee72b`). Deployed prod (release) + dev (dev), both `/healthz` `0.4.163`; dev operator DOM `[data-testid=version]` = `v0.4.163 (dev)`, console clean.
- **Root cause (#483):** `handle_stage` push path called `ensure_mapping`, which re-fetched + re-parsed the ENTIRE Resolume `/composition` whenever the cached clip-mapping was older than `MAPPING_CACHE_TTL=1s`. Slides during singing are >1s apart → almost every line paid a 300-620ms fetch (queue backing to ~1s) → LED wall lagged stage TVs ~1s.
- **Fix (GREEN `1fa0e279`, `Closes #483`):** removed the inline stale-refetch branch in `ensure_mapping` (driver.rs) — push path always serves the cached mapping; the only inline fetch is `mapping.is_none()` (cold / config change / error-invalidated). The pre-existing 10s background `mapping_timer` + `record_error` invalidation remain the only refresh triggers. Per-host worker isolation + non-blocking `try_send` fan-out unchanged.
- **RED→GREEN:** regression test `crates/presenter-server/src/resolume/latency_tests.rs::stage_push_does_not_refetch_composition_when_cache_is_fresh` — back-dates `last_mapping_refresh` to 3s (past old 1s TTL, below 10s interval) and asserts ONE `GET /composition` across two pushes. RED on `6454462b` (in tests.rs, 2 GETs), GREEN on `1fa0e279` (1 GET). Test later relocated to its own file (`87394409`).
- **Logging (same PR):** `refresh_mapping_with_reason` logs reason (`missing`/`error-invalidated`/`background-timer`) + bytes + fetch_ms + parse_ms + clip_count; `ensure_mapping` logs `mapping_cache=hit|miss`; new append-only `resolume_push_audit` DB table (migration `m20260628_000001`, idempotent `if_not_exists`, registered in migration lib.rs) written via non-blocking channel + background writer task that ALSO aggregates a cross-host perceived-latency line; existing missing-clip/error warnings kept.
- **GOTCHA — #482 file-size gate fix is a landmine:** the merged #407/#482 `count_prod_lines.sh` fix now counts past `#[cfg(test)] mod tests;`. Touching `state/mod.rs` (1117 prod lines, >1000 cap) or `resolume/tests.rs` (test fns 168/166 lines, >120) HARD-FAILS the now-correct gate. WORKAROUND used: wired the audit writer via `ResolumeRegistry::attach_audit_writer` (Arc<OnceLock> sink, idempotent) called from `state/integrations.rs::sync_resolume_hosts` (small file) instead of `state/mod.rs`; put the regression test in a NEW self-contained `resolume/latency_tests.rs` instead of editing `tests.rs`. Pre-existing debt filed: #486 (split state/mod.rs god-file), #487 (split the >120-line resolume test fns).
- **GOTCHA — diff-scoped mutation gate + a forced refactor:** to add audit/logging to handlers.rs I had to refactor the 156-line `handle_stage` under the 120 fn cap (extract `apply_stage_mapping`/`apply_stage_metadata`), which dragged pre-existing edge logic into the mutation diff. Killed all 23 survivors HONESTLY (no exclude_re): pure-fn unit tests for `duration_ms`/`count_clips`/`FetchReason::as_str` (made pub(super)); `flush_perceived` unit test; end-to-end audit test through `ResolumeRegistry` (kills run_host_worker/record_push_audit/attach_audit_writer/spawn_audit_writer no-op mutants); main-only lane-sync test; sync_resolume_hosts test; dropped the untestable `TRIGGER_DELAY > 0` guard; logged `mapping_age` as a Duration (no `* 1000.0`). Verified locally `cargo mutants --in-diff` = 47 tested, 43 caught, 4 unviable, 0 missed BEFORE re-push.
- **Code review:** `/review` 0 findings; `superpowers:requesting-code-review` 0 Critical, 2 Important (read endpoint + capture failed-push `outcome=error`) + retention → filed as #489 (cohesive audit-feature enhancements, follow-up gate).
- **Local gates:** fmt clean; clippy `--workspace --all-targets -D warnings` clean; full workspace tests green; quality-check.sh exit 0; mutation 0-missed locally + all 16 CI shards green.

## 2026-06-28 — Batch #484 + #487 (one PR, v0.4.165)

- **Version:** bumped `0.4.164 -> 0.4.165` (Cargo.toml workspace + Cargo.lock; first commit `3d7cc385`). No per-PR mutation gate anymore (#488 removed it).
- **#487 (split over-cap resolume/tests.rs fns):** GREEN `b1e63b71` (`Closes #487`). Extracted shared `mount_composition`/`mount_params`/`mount_clips`/`mount_full_composition`/`build_driver` + `stage_all`/`stage_main_meta` builders; rewrote `stage_updates_alternate_main_and_translation_lanes` (was 168) and `refreshes_mapping_after_cache_ttl_for_new_deck` (was 166) to use them; `setup_bible_driver` reuses the same fixture. Assertions unchanged, all 32 resolume tests still pass, `QC_TARGETS=…/resolume/tests.rs fn_length_check` → 0 violations. (Resolves the #483 playbook landmine for tests.rs; state/mod.rs #486 still open.)
- **#484 (bug — down Resolume host spams ERROR + no backoff):** RED `161425ae` (`resolume/backoff_tests.rs::{down_host_does_not_log_an_error_on_every_failure (64 ERROR lines), down_host_skips_push_attempts_while_in_backoff (3 GET /composition)}`) → GREEN `9ffa0d15` (`Closes #484`, 7 ERROR lines / 1 GET). Root cause: `record_error` logged `error!` UNCONDITIONALLY on every push + every 10 s tick (163,943 lines over 3 days), and there was no backoff so a down host re-fetched `/composition` on every attempt.
- **Fix design:** pure helpers `backoff_interval(consecutive_failures)->Duration` (exp 1s,2s,4s,… cap 60s) + `should_log_error(consecutive_failures)->bool` (power-of-two milestones → O(log N) lines). `record_error` opens `next_retry_at`; `handle_stage`/`handle_bible`/`handle_timer` + the mapping-timer tick skip while `in_backoff()`; `mark_connected` (now `&mut self`) clears the window + logs ONE INFO recovery line. Per-host worker isolation + non-blocking `try_send` fan-out UNCHANGED.
- **Test infra:** added `tokio` dev-dep feature `test-util` (paused clock for the backoff-window test); ERROR-log frequency asserted via a minimal scoped `tracing::Subscriber` counter. New tests live in self-contained `resolume/backoff_tests.rs` (registered in `resolume/mod.rs`) — keeps the fn-length gate green.
- **Local gates:** fmt clean; clippy `--workspace --all-targets -D warnings` clean; driver.rs 581 prod lines / handlers.rs 784 (< 1000 cap); fn_length 0 violations on all changed files; presenter-server 347 tests pass (37 resolume incl. 5 new).
- **PR:** shared dev→main batch PR, body `Closes #484` + `Closes #487`.

## 2026-06-29 — #461 (worship-PP current badge from playlist + sidebar auto-scroll)
- **#461 (rescoped PARTIAL by ticket-validator — PP-ONLY):** version bump `0.4.167→0.4.168` (`34ca8353`), feature `38f28be4` (`Closes #461`), review fixes `2357e7c7`, comment clarify `ffeebe73`. Shared PR #495, merge `13ceda5e`. Main Deploy run 28342839523 success.
- **Rescope rationale:** the issue's "like worship-snv" reference is INVERTED — worship-SNV is AbleSet-based for next-song, so copying it would be wrong. PP-only change. The PP NEXT-song badge was ALREADY playlist-sourced (b503ed06, 2026-04-27); only the CURRENT badge needed switching. `worship_snv.rs` untouched.
- **Item 1 — current badge from playlist:** `worship_pp.rs:current_song_text` now `current_song_from_entries(&playlist_entries())` (the `is_active` entry's `clean_song_name`), mirroring the existing next-song derivation, instead of `ctx.snapshot.song_name` (AbleSet-first server-side). Note: server already sanitizes both `StagePlaylistEntry.name` (`stage.rs:377`) and `song_name`, and `clean_song_name`≡`sanitize_song_title`, so without AbleSet they coincide — the unit tests prove the source change, the E2E proves end-to-end behavior.
- **Item 2 — sidebar auto-scroll:** new `worship_pp_helpers::scroll_active_entry_into_view()` queries `.stage-pp__playlist-sidebar .stage-pp__playlist-entry--active` and `scroll_into_view(block:Center)`; an `Effect` tracks the active entry's INDEX (not name — handles repeated songs) and fires the scroll via `Timeout(0)` on change. Mirrors operator `slide_list_scroll.rs` (DOM-query, not NodeRef — keyed `<For>` reuses row DOM). Content-scroll only; sidebar box size/position UNCHANGED (CLAUDE.md box rule). web-sys `ScrollIntoViewOptions`/`ScrollLogicalPosition` already in features.
- **Helpers extracted** to `worship_pp_helpers.rs` (new) with 9 host unit tests (`cargo test --lib` in crates/presenter-ui) covering active/no-active/empty/last-entry/3-digit-prefix for both `current_song_from_entries` + `next_song_from_entries`.
- **E2E:** appended to `tests/e2e/stage-worship-pp.spec.ts` — 14-entry playlist at 1080p; asserts badge==active playlist entry name (updates on advance), active row scrolls into sidebar viewport after advancing past the fold, zero console errors. Hard `expect(picked.length).toBeGreaterThanOrEqual(14)` guard (not test.skip). Validated locally (stopped presenter-dev to free fixed mock-resolume port 8091, restarted after) + green in CI.
- **Reviews:** /review + deep /requesting-code-review. Fixes applied: index-keyed scroll dedup (was name — repeated-song safe), test.skip→hard assert, comment clarified. Pre-existing name-keyed `<For>`/`is_active` duplicate-song fragility (out of diff) filed as **#496**.
- **Post-deploy:** prod DOM v0.4.168 (release) + dev DOM v0.4.168 (dev); both /healthz 0.4.168. Functional on live dev: badge tracked active playlist song on advance, active row (idx 13/14) scrolled into viewport, 0 console errors.

## 2026-06-29 — #460 (operator header preview → live stage iframe incl. video)
- **#460 (feature; STILL_VALID):** version bump `0.4.168→0.4.169` (`d12e936f`), feature `c2e76c44` (`Closes #460`). Solo PR #497.
- **What changed:** the operator header top-right preview was a TEXT-ONLY reconstruction (current/next slide text + bible verse text via `stage_preview.rs`). Replaced with a small LIVE mirror of the real `/stage` render — `<iframe src="/stage?preview=1">` at full 1920×1080, CSS `transform: scale(0.125)` (1/8) + `transform-origin: top left` inside a fixed 240×135 `overflow:hidden` `.operator__stage-iframe-wrap`; `pointer-events:none` so operator clicks don't drive the embedded stage. Shows lyrics/bible/timer AND NDI/WHEP video; auto-updates live (the iframe is its own stage WS client). Tablet (≤1024px) shrinks to 192×108 (scale 0.1); preview hidden ≤768px (pre-existing rule).
- **Preview-client count exclusion (side-effect a):** the preview is an extra `/stage` WS client. It tags its socket `?preview=1` (`ws/stage.rs::ws_url` appends `&preview=1` when `utils::window::url_flag_enabled("preview")`); server `router.rs::LiveWsQuery.preview` + `ws_is_preview()` → `live.rs::serve_websocket(…, preview)` SKIPS registering the StagePresence in `StageConnections` while still forwarding every live event. So the operator's "N stage displays connected" monitor counts real stage TVs only. Enforced server-side (not just client-skip).
- **Wake-lock skip (side-effect):** `StagePage` skips `start_wake_lock_guard()` in preview mode — a tiny embedded mirror must not grab a screen wake lock (and the redundant request logs a `crbug.com/981419` permissions warning that would otherwise leak into the operator's iframe and fail every operator console-zero E2E assertion).
- **AbleSet toggles preserved:** the worship-only Ableton enable / follow quick buttons (`data-role="ableset-enable"`/`-follow`) were functional controls inside the old preview block — kept next to the iframe in a worship-view-gated `data-role="worship-preview"` actions container (NOT removed). `operator-controls.spec.ts` unchanged + green.
- **Tests:** server unit `ws_is_preview_only_true_for_one_or_true` + integration `live_ws_preview_client_is_excluded_from_stage_count` (real WS: a `?preview=1` client is excluded while a real client registers, `snapshot.len()==1`). E2E reworked to assert the iframe (`page.frameLocator("iframe.operator__stage-iframe")`) instead of removed text roles: new `wasm-stage` "header preview is a live /stage?preview=1 iframe that renders" (frame loads `.stage-container`, 0 console errors); `api-stage` isolation reads `.stage__current-slide .stage__slide-text` INSIDE the iframe (ApiStage wraps WorshipSnv so the selector works for both layouts); `wasm-bible` asserts the triggered verse mirrors inside the iframe (sets stage layout=bible first); `operator-view-isolation` asserts the iframe visible in every view.
- **Dead code removed:** text-preview machinery in `stage_preview.rs` (autofit refs/consts, current/next text closures) + dead CSS (`operator__stage-preview-stack/-song/-panel*/-text`, `operator__bible-preview*`, `operator__worship-preview-wrap`) + their tablet overrides.
- **Local gates:** fmt clean; clippy server + UI(wasm32) `-D warnings` clean; fn_length 0 violations on changed files (`serve_websocket` 106 lines, a non-blocking >80 warning, < 120 cap); 11 affected/console-zero operator E2E specs green locally (wasm-stage, operator-view-isolation, operator-controls, api-stage, wasm-bible incl. #219, operator-surface-nav, wasm-view-routing, wasm-search, operator-slide-save-indicator, worship-operator-slides, wasm-timers).
- 2026-06-29 #479 (stage video latency readout) — PR #499 merged cf4049b1, deployed prod v0.4.170 (DOM verified operator+stage, 0 console errors), Discord card sent. Separate `video · N ms` readout next to `CONNECTED · N ms` on NDI layouts.
- 2026-06-29 #500 (stage NDI 'Connecting…' cover hides live video on late-join) — bump 0.4.171 (969d6c3e); RED test 62ecb75c (`neutral_cover_hidden_when_frames_are_live` fails vs buggy stub) → GREEN fix ab3596b7. Root cause: the ndi-fullscreen neutral covering placeholder was gated only on the lagging server `ndi_status`; a late-joining client (operator preview iframe / any reload) holds `connecting` ~30s while WHEP `<video>` already decodes → live video hidden. Fix: new `StageContext::ndi_frames_live` set true per presented frame (rVFC observer + currentTime proxy via a `FramesLiveSetter`, mirroring #479's `VideoLatencySetter`), flipped false on staleness (1500ms) by the 1s health ticker + on cleanup/inactive; pure `should_show_neutral_cover(ndi_active, status, frames_live)` gates the cover (`&& !frames_live`). Error overlay unchanged. SCOPE: only `ndi_fullscreen.rs` has the cover — `api_stage`/`timer_layout` show nothing for Neutral (NDI is a background), so the issue's "all three layouts" was stale; gated only where the cover exists. Tests: unit (`should_show_neutral_cover`, `frames_are_stale`, `mark_frames_live`) + new E2E `stage-ndi-frames-live-cover.spec.ts` (hook `__presenterStageSetNdiFramesLive`, console-zero). PR #__ (dev→main).
- 2026-06-29 #386 (e2e-ndi latency flakes under concurrent load on shared dev2 runner) — bump 0.4.172 (ee76f8f3); CI/test-infra restructure, no RED→GREEN (no product defect; the latency test is relocated, not weakened). Root cause: the glass-to-glass latency assertion (`ndi-latency.spec.ts`: median ≤350 / p95 ≤600 / ≥300 samples / freeze <1s) is a timing measurement; concurrent CPU load on the shared dev2 self-hosted runner (bakerion cargo-mutants / rebuilds) starves the in-browser rVFC sampling loop + GPU encoder → median crosses the bound on healthy code (issue evidence: 161-168ms quiet vs 394ms loaded). Fix (mirrors #488 mutation on-demand pattern, no bound loosening): tagged the latency test `@latency-ndi` and split the NDI E2E by load-sensitivity — per-PR `e2e-ndi` lane keeps the load-INSENSITIVE guards (`ndi-webrtc-synthetic.spec.ts`: decode/freeze/console/straggler/reactivate/reload) via `--grep "@synthetic-ndi" --grep-invert "@latency-ndi"`; new on-demand `.github/workflows/ndi-latency.yml` (workflow_dispatch, self-hosted, builds release binaries + starts ndi_test_sender) runs the strict latency bound via `--grep "@latency-ndi"` on a quiet box. Kept `@synthetic-ndi` so the GitHub-hosted `e2e` job still excludes it. Local gates (quiet box, software x264enc — slower than CI's nvh264enc): latency PASS n=557 median=165ms p95=233ms freeze=0s; 5 synthetic guards PASS; fmt+clippy clean; playwright --list confirms the three selectors. Docs: CLAUDE.md workflows table + NDI-split note; `.claude/skills/ci/SKILL.md` NDI lane-split section. PR #__ (dev→main, Closes #386).
- 2026-06-29 #386 (e2e-ndi latency flake under load) — PR #503 merged ce1c5a34, deployed v0.4.172. Moved glass-to-glass latency assert (@latency-ndi) off per-PR into on-demand ndi-latency.yml; per-PR keeps decode/freeze/console (@synthetic-ndi). Mirrors #488.

## 2026-06-29 — #443 (presenter-ndi encoder selection: probe loadability, not name-presence)
- **#443 (bug-class hardening; OVERCOME-soft per ticket-validator — symptom gone on dev2 only by registry drift, code brittleness + #333/#339 recurrence path remained):** bump `0.4.172→0.4.173` (`feda2937`); RED `bbe969dd` (`test: pick_h264_encoder must skip advertised-but-unloadable encoders [red]`) → GREEN `127ed503` (`Closes #443`).
- **Root cause:** `hw_h264_encoder()` selected via `ElementFactory::find(name).is_some()` — registry NAME-presence, not loadability. A boot-race registry-cache drift (#333/#339) can advertise `nvh264enc` while the plugin can't be instantiated → `find()` Some → highest-priority advertised encoder picked → `make()`/pipeline build fails. The 6 `presenter-ndi::pipeline::tests` skip-guards (`hw_h264_encoder().is_none()`) inherited the brittleness.
- **Fix (option b):** extracted pure `pick_h264_encoder(candidates: &[&'static str], can_load: impl Fn(&str)->bool) -> Option<&'static str>` returning the first candidate for which `can_load` is true; `hw_h264_encoder()` calls it with the real probe `|n| gst::ElementFactory::make(n).build().is_ok()`. Priority order `vah264enc → nvh264enc → x264enc` preserved (note: the actual code order is vah-first, NOT the dispatch's nv-first paraphrase). Advertised-but-unloadable encoder now skipped for the next loadable one; both prod selection and test guards hardened.
- **Why per-tick is safe / not memoized:** `state/mod.rs` calls `hw_h264_encoder()` on the 30s NDI-reconnect tick. GStreamer element construction only allocates the GObject (hardware opens at the READY transition, not at `build()`), so the instantiate-and-discard probe is cheap + side-effect-free, and re-probing every call preserves the #333 item-6 self-heal (a recovered registry resumes without a process restart). Updated the now-stale "cheap registry hash lookup" comment in state/mod.rs.
- **Tests (registry-independent, pure helper):** RED buggy stub (picks first candidate ignoring loadability) made 3/4 unit tests fail (`skips_advertised_but_unloadable_encoder`, `returns_none_when_none_load`, `respects_priority_order_among_loadable`); no-regression guard (`returns_first_when_all_load`) green both phases. After fix: 4/4 green, full `cargo test -p presenter-ndi` 54 passed (incl. the previously-failing `state_transitions_start_at_stopped`). Live dev2 probe confirms `hw_h264_encoder()==Some("x264enc")` (robust loadable selection, not a trivial None skip; `gst-inspect-1.0 nvh264enc`→not loadable).
- **Local gates:** fmt clean; clippy `--workspace --all-targets -D warnings` clean; lib.rs 174 prod lines; fn_length 0 violations on both changed files. Solo PR (dev→main), `Closes #443`.
- 2026-06-29 #443 (local presenter-ndi nvh264enc brittleness) — PR #504 merged 63ebf3b2, deployed v0.4.173. hw_h264_encoder() now probes make()-loadability not find()-name; pure pick_h264_encoder helper + RED/GREEN unit tests. Bundled anyhow 1.0.102->1.0.103 (RUSTSEC-2026-0190, was blocking all PRs).
- 2026-06-29 #502 (black NDI preview remote/Tailscale) — PR #505 merged 9e65b6e0, deployed v0.4.174. Cloudflare TURN: server mints ICE creds (/ndi/ice-servers, 12h cache + timeout/throttle), browser RtcPeerConnection + webrtcbin turn-server use them, secrets via 0600 EnvironmentFile. VERIFIED relay-only from dev2: selectedCandidateType=relay, 256 frames, variance 3875 (real pixels). Cover bug was #500.

## 2026-06-29 — batch #496 #498 #434 (dispatched as one bundle; net: only #498 shipped)
- **#434 (prompt text) — CLOSED as OVERCOME in STEP-0, NOT in this PR.** Already fixed + merged to main 2026-06-22 by `c747d923` (RED test) + `fc777d22` (GREEN fix), both tagged #434; the issue was just never auto-closed. `build_system_prompt` step 8 already states a lone oversized verse is "accepted whole" / same-number items "merged into one whole verse"; stale pre-#394 wording gone; functions already under the 120-line cap (build_system_prompt 54 lines via format_system_prompt; fn_length_check 0 violations). Test `system_prompt_describes_post_394_whole_verse_behavior` passes. Closed with evidence.
- **#496 (worship-pp repeated-song highlight) — DROPPED from bundle, left OPEN for solo PR.** Deep dive proved it is NOT a pure-UI fix: server `build_stage_playlist_entries` (stage.rs:371) marks `is_active = active_presentation_id == Some(presentation_id)`, so a repeated song (same presentation_id twice) gets is_active=true on BOTH entries; `StageStateRequest` (router/stage.rs:88) carries no entry index. The client cannot know WHICH occurrence was triggered. Correct fix threads an active playlist-ENTRY index through trigger→server→snapshot (core+server+ui, >5 files, wire-protocol change) → fails bundling gate. Documented on the issue.
- **#498 (api-stage E2E hardening; test-only) — SHIPPED.** bump 0.4.174→0.4.175 (`540d9d49`); test `3a0168f0` (`Closes #498`). `tests/e2e/api-stage.spec.ts` step-6 negative leak check was vacuous (worship-snv seeded no current lyrics → previewBefore="" → `"" === ""` passed even on a leak). Now seeds a real worship-snv current slide (library+presentation+PATCH+POST /stage/state), asserts the seeded text renders in the preview iframe (positive non-empty baseline), and replaces the fixed `waitForTimeout(500)` with a bounded ~1.5s retry-with-assert sampling window that the preview STAYS the baseline and never shows the api text. All 4 api-stage.spec.ts tests pass locally (14.5s). PR #__ (dev→main, Closes #498).
- 2026-06-29 #502 REOPEN+fix (relay not used with policy=all) — PR #506 merged 1f2a50d0, deployed v0.4.176. v0.4.174 added TURN but browser default iceTransportPolicy=all latched onto the lossy Tailscale-DERP pair and never fell back → still black via domain. Fix: public-origin clients force iceTransportPolicy=relay (ndi_ice::should_force_relay + 3 unit tests); private-IP LAN displays keep all (direct, low latency). Verified prod: relay-only candidateType=relay+211 frames; domain-loaded preview decodes (variance ~1000). User confirms on home+Tailscale (un-reproducible from dev2 LAN). Bundled #498 (api-stage E2E non-vacuous). #434 already closed-overcome; #496 left solo (wire-protocol change).

## 2026-06-29 — #496 (worship-pp repeated-song highlight) — solo PR
- **#496 (bug; STILL-VALID confirmed) — SHIPPED.** bump `0.4.176→0.4.177` (`57abda89`); RED `d964a317` (`test: repeated-song highlight resolves to triggered occurrence [red]`) → GREEN `b9d2cb8f` (`Closes #496`).
- **Root cause:** a worship set that repeats a song (reprise) has the SAME `presentation_id` in two playlist entries. `build_stage_playlist_entries` (state/stage.rs) marked `is_active = active_presentation_id == Some(presentation_id)` → BOTH occurrences active; client `<For key=entry.name>` collided and `position(|e| e.is_active)` returned the FIRST → highlight + auto-scroll targeted the wrong (earlier) occurrence. `StageStateRequest` carried no entry index, so the client couldn't know which occurrence was triggered → wire-protocol change (solo PR, not bundle-safe).
- **Fix (active playlist-ENTRY INDEX threaded end-to-end, additive/backward-tolerant):**
  - core: `StageState` + `StageDisplaySnapshot` gain `active_entry_index: Option<u32>` (serde default; absent = legacy fallback).
  - persistence: nullable `stage_state.active_entry_index` column via `m20260629_000001_add_stage_active_entry_index` (idempotent ADD COLUMN, pragma-guard); PERSISTED so rebuilds (timer ticks via `broadcast_stage_snapshots`→`resolve_stage_from_state`, fresh stage connections) keep targeting the row. Extracted `get/upsert_stage_state` into new `repository/stage_state.rs` to keep `repository/mod.rs` under the 1000-line cap (was 1003 → 964; sibling 60).
  - server: `StageStateRequest.entry_index`; `update_stage_state(entry_index)` persists via `StageState::with_active_entry_index`; `build_stage_playlist_entries(active_entry_index)` marks `is_active` by (index AND presentation_id) when present, else presentation_id (legacy OSC/Companion/AI triggers pass None).
  - ui: AppContext `selected_entry_index` set on playlist-entry click (None for library picks); sent on `trigger_slide` + `navigate_slides` + follow-sync from snapshot; worship-pp sidebar keys `<For>` by INDEX (fixes name collision) and highlights/scrolls via `active_sidebar_index(entries, snapshot.active_entry_index)` (explicit index, fallback first-is_active). Name + class both reactive (robust to live playlist edits under index keys).
- **Tests:** server `build_stage_playlist_entries_marks_only_triggered_occurrence_of_repeated_song` (RED→GREEN) + `_without_index_falls_back_to_presentation_id` + `_index_must_match_presentation`; client `active_sidebar_index_*` (3); persistence `stage_state_round_trip` now asserts `active_entry_index == Some(2)` survives DB; E2E `stage-worship-pp.spec.ts` `repeated song (reprise): only the TRIGGERED occurrence highlights` ([A,B,A], trigger entryIndex=2 → only row 2 active, then entryIndex=0 → row 0).
- **Local gates:** fmt (workspace+ui) clean; clippy `--workspace --all-targets -D warnings` clean; wasm clippy clean; `cargo test` core+server 367 pass, persistence 57 pass, ui 167 pass; quality-check.sh exit 0 (file-size: mod.rs 964 under cap; `update_stage_state` 90 lines = warn only <120); cargo audit exit 0; tsc --noEmit clean. Solo PR (dev→main, Closes #496).
- 2026-06-29 #496 (worship-pp repeated-song highlight) — PR #507 merged 466a4fb9, deployed v0.4.177. Threaded active playlist-ENTRY index core->server->ui so the triggered occurrence highlights/scrolls correctly when a song repeats; server build_stage_playlist_entries marks only the triggered index; RED->GREEN unit tests + Playwright. Backward-tolerant (None index = old behavior).

## 2026-06-29 — #445 (e2e-ndi GPU/NVENC preflight)
- **Scope (rescoped per ticket-validator to the code/CI slice):** add a GPU/NVENC preflight to the
  `e2e-ndi` lane so a wedged dev2 GPU fails the lane FAST with an actionable message instead of all
  6 @synthetic-ndi tests failing opaquely on `build encoder (nvh264enc)` 500s. Did NOT touch the
  shared-GPU contention (bakerion scheduling, out of repo scope) and did NOT run FLR recovery (GPU
  was healthy — bakerion inference live).
- **Impl:** `scripts/ci/gpu-preflight.sh` (`set -euo pipefail`) — fails if a FRESH `gst-inspect-1.0
  nvh264enc` probe is missing (clears `~/.cache/gstreamer-1.0/registry.x86_64.bin` first so the probe
  reflects the CURRENT GPU, not a stale wedged cache) OR the pure-wedge nvidia-smi signature (>=90%
  util + no compute process + <=64 MiB). dmesg only enriches the message (ring buffer keeps
  pre-recovery reset lines → never a standalone trigger). Wired as a step between "Start synthetic NDI
  sender" and "Run NDI WebRTC E2E" in `pipeline.yml`.
- **Tests:** `tests/ci/gpu-preflight.test.sh` (RED aa127fa5 → GREEN b87e1ab7) — mock-driven
  (`GPU_PREFLIGHT_FAKE=1` + injected nvenc/util-mem/procs/dmesg), 6 cases: healthy-busy, healthy-idle,
  classic wedge, pure-wedge-signature, missing-nvenc-other, and a STALE-DMESG false-positive guard
  (matches the live observation that dmesg keeps pre-recovery reset lines). Wired into the "Run CI
  shell tests" step. Live `bash scripts/ci/gpu-preflight.sh` on the healthy GPU exits 0 (no false
  positive).
- **Gotchas → ci skill:** stale GStreamer registry cache hides nvh264enc after recovery; dmesg
  retains pre-recovery NV_ERR_RESET_REQUIRED. Both documented in `.claude/skills/ci/SKILL.md`.
- Solo PR (dev→main, Closes #445), version 0.4.178.

## 2026-07-01 — #509 (NDI latency: device-capability + lag-location probe)
- Shipped the diagnostic probe measuring device capability + where NDI latency arises on real stage displays; gates the true server→display metric (#512). No user-facing metric change yet — diagnostic surface only.
- Solo PR #516 (dev→main), merged 0a1b902, version 0.4.179. Deployed prod (0.4.179, NDI streaming healthy) + dev, DOM-verified.

## 2026-07-01 — #510 (NDI latency: /ndi/time pipeline-clock endpoint + browser offset estimator)
- `/ndi/time` returns the server GStreamer pipeline-clock time (same clock RTCP SR encodes — not wall-clock/dantesync). Browser estimator: NTP-style handshake → offset_browser→serverPipelineClock + RTT, with min-RTT/median selection, outlier rejection, staleness bound. Feeds #512. Pipeline clock untouched (`ntp-time-source=clock-time` preserved — avoids the ~400ms/20s render hitch).
- Tests: 11 offset-math + endpoint unit tests. Solo PR (dev→main, Closes #510), version 0.4.180.

## 2026-07-02 — #512 (true server→display latency) + visibility fix + CI cold-build fix
- **#512:** the stage latency number is now TRUTHFUL: `latency = render residual (rVFC buffer+decode+present) + network one-way (RTT/2 from /ndi/time, #510)`; labelled `server→displej`; honest `n/a` when no fresh offset. The #509 probe had proven the designed `estimatedPlayoutTimestamp` formula dead on ALL real TVs AND desktop Chrome (`playout_class="absent"` — monotonic-clock RTCP SRs), so the metric was redefined on fields every device reports. Unit invariants: Tailscale ≥ LAN, non-negative, n/a-without-network. ADR 0008 + architecture.md. PR #518, merged 34dcf5dd, v0.4.181.
- **Visibility fix:** readout gated on stable `ndi_active` (per-frame `frames_live` throttles on idle/headless and hid the correct number). Verified live on prod: `SERVER→DISPLEJ · 21 ms` appears unforced, offset RTT 2.1ms, 0 console errors. PR #519, merged 48083c74, v0.4.182.
- **CI fix (rode PR #519):** dev2 toolchain bump (rustc 1.96.1) forced a 19-min cold gstreamer rebuild in the e2e-ndi lane → 20-min cap → 2× cancelled. `ndi_test_sender` is now prebuilt in the GH-hosted Build job and shipped as an artifact — the self-hosted runner never compiles Rust again (matches the documented runner architecture).

## 2026-07-02 — #515 (fulltext stage layout + per-slide stage-layout markers)
- **Part 1:** new `fulltext` built-in layout — the current slide's STAGE text (fallback: main)
  auto-scaled across the whole screen via the shared `autofit_effect` (max 800px, `pre-wrap` so
  long hand-off paragraphs wrap instead of shrinking a single line). Minimal per the timer-layout
  pattern: text area + StatusBar, nothing else. `components/stage/fulltext_layout.rs`.
- **Part 2:** per-slide stage-layout markers in a NEW `slide_stage_layouts` table
  (slide_id PK, presentation_id, layout_code; idempotent `m20260702_000001` migration).
  Trigger flow is fully SERVER-side (tablet rule preserved): `update_stage_state` looks up the
  marker of the now-current slide BEFORE the resolution broadcast and, if present+different,
  switches via the same `set_stage_layout_code` path as `POST /stage/layout`. Unmarked slides
  never revert; a stale marker (layout removed later) logs a warning and never fails the trigger.
  Endpoints: `PUT /presentations/{pid}/slides/{sid}/stage-layout` (`{"layoutCode": code|null}`),
  `GET /presentations/{pid}/slide-stage-layouts`. Markers are cleaned up on slide delete +
  presentation delete. Operator UI: compact select in the slide-card header (edit mode), badge
  "⤢ <NAME>" (live mode) — new module `components/slide_stage_layout_picker.rs` to keep
  `slide_list.rs` under the 1000-line cap (now 989 prod lines).
- **Tests:** repo CRUD (6, `repository/slide_stage_layout.rs`), state assign/validate/trigger-switch
  (8, `state/slide_stage_layout.rs` — incl. marked-slide-switches, unmarked-keeps, stale-marker-safe),
  router handler tests, core built_in updates, UI `fulltext_display_text` + `marker_label` units,
  E2E `tests/e2e/stage-fulltext-layout.spec.ts` (3: fullscreen render + autoscale short-vs-long font
  assertion, API marker → trigger switches live stage DOM, operator select→badge flow; 0 console errors).
- Solo PR (dev→main, Closes #515), version 0.4.184.

## 2026-07-03 — #532 Recent-window stage-TV health indicator (🟢/🟡/🔴) (PR #534, v0.4.189)

- **Validated still real:** confirmed `format_video_latency_line` in `status_bar.rs` still showed the
  cumulative `⬇N ❄N` suffix from #523 pre-fix — issue still applicable, not overcome.
- **Version:** 0.4.188 → **0.4.189** (first commit `4e9a063f`), merged to main `a5aafc6f` before push.
- **Feature commits:** `4e9a063f` (StageHealth enum + StageHealthReading in `state/stage.rs`; pure
  `stage_health()` classifier + `notify_stage_health()` + `HealthSetter` in `ndi_frame_stats.rs`;
  wired through `StageSignalSetters`/`post_stats_beacon`/`maybe_post_beacon`; `__presenterStageSetHealth`
  test hook; `status_bar.rs` reads `stage_health` instead of `dropped_frames` for the readout text —
  `dropped_frames` plumbing kept running per the issue's explicit "keep the plumbing" note).
- **Code-review follow-up commits (adversarial multi-angle review before merge):**
  `623451e2` fixed a beacon-interleave bug (two independent ~15s-cadenced beacon paths drifting into
  near-coincidence → a sub-second window computing a spurious ~0fps) via `presented_fps_for_window`
  with a `MIN_FPS_INTERVAL_MS` floor. `e2093b3f` (mine) fixed two more real bugs the review caught:
  (1) `stage_health()`'s Bad branch only escalated on REPEATED (>=2) gaps, never on gap MAGNITUDE — a
  single multi-second freeze registered as ONE `present_gaps_over100`, indistinguishable from a
  trivial 101ms hitch, wrongly landing on 🟡 instead of 🔴; added `HEALTH_SEVERE_FREEZE_MS` (1000ms)
  and removed dead code in the Good branch (`present_gaps_over100==0` already implies `max_gap<=100`,
  making the old `HEALTH_GAP_HITCH_MS` check unreachable-false). (2) rVFC-less browsers' 1s-ticker
  currentTime proxy caps at ~1fps (a stall-detection signal, never a real rate) — feeding that to the
  verdict permanently showed 🔴 on a perfectly smooth rVFC-less TV; fixed via
  `health_setter_for_ticker_beacon` withholding the health setter entirely on that path.
- **Tests:** exhaustive `stage_health()` boundary tests at every threshold incl. severe-freeze
  boundary, `notify_stage_health`/`presented_fps_for_window` glue tests, `health_setter_for_ticker_beacon`
  unit tests (new, ndi_health_ticker.rs), `format_video_latency_line` formatting tests (status_bar.rs),
  E2E `tests/e2e/stage-video-latency.spec.ts` (replaced the old #523 dropped-frame test with a
  health-verdict test driving all 3 states + fallback via `__presenterStageSetHealth`; 0 console errors).
- **Decision — left as-is (documented, not silently dropped):** review also flagged (a) `dropped_frames`
  now write-only in production (explicitly by design per the issue's "keep the plumbing" instruction,
  not a defect); (b) `post_stats_beacon`/`maybe_post_beacon` positional-param growth on adding
  `health_setter` (mirrors the PRE-EXISTING `dropped_frames_setter` param shape from #523, not a new
  inconsistency — restructuring the closure-capture code carried more risk than the cosmetic gain was
  worth, especially mid-concurrent-edit); (c) `ndi_frame_stats.rs` at 956 lines crosses the 800-line
  CI *warning* (not the 1000-line hard-fail) — deferred, non-blocking.
- **Note on this cycle:** the feature commit + main-sync merge landed via an autonomous process running
  concurrently with this worker session (same repo, same `dev` branch) before this worker's own
  code-review pass ran — the worker picked up from that durable git state (`verify-issue-still-valid`
  + `salvage-before-discarding-work` in spirit), ran its own adversarial review, found 2 more real bugs
  beyond the concurrent process's own fix, and completed the cycle (review → fix → CI → merge → deploy).
- **Post-deploy verification:** prod DOM read `v0.4.189` at http://10.77.9.205/stage; the LIVE NDI
  stream's real beacon showed the feature working end-to-end with genuine data
  (`server→displej · 22-31 ms · 🟢 plynulé · 28-31 fps`) — stronger evidence than the synthetic test
  hook, which raced against and lost to the real telemetry (expected; the hook targets no-live-stream
  E2E envs). 0 console errors/warnings.
- Solo PR (dev→main #534, Closes #532), version 0.4.189.

## Batch: #575 + #571 + #574 (2026-07-25)

- **#575** AbleSet song cache never invalidated on presentation/library mutations (2026-07-24 SNV
  incident). RED `4dcc14b4` (`state::tests::ableset_cache_invalidates_after_presentation_create_delete_rename`,
  `ableset_cache_invalidates_after_library_rename`, `state::sync_integration_tests::sync_apply_invalidates_the_ableset_cache_on_the_pulling_side`)
  → GREEN `7c24a585`: `nudge_sync()` (now async) + `drop_presentation_caches()` both invalidate
  `caches.ableset`; `rename_library`/`delete_library` invalidate it directly too.
- **#571** dead `op.submitting` double-submit guard outside the #570 presentation-edit modal. RED
  `355000b2` (E2E `wasm-presentation-crud.spec.ts` double-click-create-blank, reproduced 2 presentations
  live) → GREEN `46ca3cad`: `prop:disabled` + re-entry guards wired into `library_modal.rs`,
  `playlist_modal.rs`, presentation CREATE panel (mirrors #570's `on_copy` pattern).
- **#574** operator tab open across a deploy breaks silently (2026-07-24 SNV incident: worship panel
  rendered without library names after a deploy). RED `ca3edaff` (new E2E spec
  `operator-version-recovery.spec.ts`, both tests reproduced live) → GREEN `d031078a`: `header.rs` polls
  `/healthz` every 15s vs. a tab-captured baseline (NOT `env!("CARGO_PKG_VERSION")` — presenter-ui's own
  Cargo.toml version is unrelated) and shows a reload banner; `operator.rs` refetches
  libraries/playlists/presentations on a genuine WS reconnect.
- **Review fixup** `27192bf4`: adversarial code review (dispatched subagent) caught the #574 banner's
  `z-index:200` sitting below modal overlays (1200/1300) — bumped to 2000; also tightened two
  slightly-imprecise comments.
- **Discovered + filed, NOT fixed here (genuinely out of scope):** #578 — `delete_library` hard-cascades
  presentations with no sync tombstone, causing a resurrection loop across the PP<->SNV sync peer.
  Found live during post-deploy verification (a throwaway test library on SNV kept resurrecting after
  delete); pre-existing on `main` before this batch, confirmed via `git log -p`. Cleaned up by
  soft-deleting the presentation (not the library) on both SNV and PP instead.
- One bundled PR (dev→main #577, Closes #575 #571 #574), merged `e3e1d3e5`. Main Deploy green → SNV
  verified v0.4.205 (DOM + Playwright, 0 console errors; #571 dbl-click canary proved live). GitHub
  Release v0.4.205 → `release.yml` deploy-pp succeeded (no #469 recurrence this time) → PP verified
  v0.4.205. Post-release bump to 0.4.206 (`e9832cc3`) needed a `git merge origin/main` first (dev was
  1 commit behind main's own merge commit — Branch Sync Check failure, fixed by syncing before the
  second push, `2cb00531`). Playbook doc-only follow-up `d1898a3d` (deploy + ui skills).

## 2026-07-25 — #568 (stage NDI play-arrow overlay) + #569 (tablet orientation lock) (PR #579, v0.4.206)

- **#568** native play-arrow overlay on stage NDI video. Two root causes: (a) the June #476 CSS
  suppression (`::-webkit-media-controls*`) only targeted `.stage-ndi__video` (ndi-fullscreen layout)
  — `.stage-timer__ndi`/`.stage-api__ndi` had none; (b) nothing re-initiated playback once the
  `<video>` ended up paused. RED `c0690e3d` (new `stage-ndi-playback-guard.spec.ts`, verified by
  literally `git stash`-ing the fix + rebuilding: 5/6 assertions failed) → GREEN `8e30b1a3`: CSS
  generalized to `[data-role="ndi-video"]` (covers all 3 layouts); new
  `ndi_playback_guard.rs` installs a bounded pause/ended/suspend/visibilitychange `.play()` replay
  guard (max 5 attempts/30s, then defers to the existing frame-based Watchdog) once per `<NdiVideo>`
  mount.
- **#569** tablet UI (`/ui/tablet`) rotated with phone position despite the phone's OS rotate-lock.
  Validator rescope: a PWA scaffold already existed (2026-03) but `manifest.json` had
  `"orientation":"any"`. RED `0fe26fde` (new `tablet-orientation-lock.spec.ts`) → GREEN `b9ab00de`:
  manifest → `"landscape"`; new `tablet_orientation.rs` first-tap fullscreen +
  `screen.orientation.lock("landscape")` gesture (plain-tab flow); CSS
  `@media (orientation:portrait)` counter-rotation fallback in `tablet.css` (algebraically derived
  transform, verified via viewport emulation — no real phone reachable from this dev box).
- **Deep-review fixup** `c4559e61` (dispatched `general-purpose` reviewer, `requesting-code-review`
  skill): scoped BOTH the CSS fallback and the JS gesture to `(pointer: coarse)` (a narrow desktop
  browser window must never get force-rotated/fullscreen-prompted — new touch-emulated
  (`hasTouch: true`) + desktop-fine-pointer E2E tests prove both sides); added a `@video-codec`-tagged
  test (real Chrome, `--autoplay-policy=user-gesture-required`) proving the replay guard survives
  REAL autoplay enforcement, not just Playwright's relaxed default; extracted a shared
  `play_and_log()` helper (removed ~10 duplicated lines between `attach_ontrack` and the new guard);
  corrected "rolling window" → "fixed window that resets" in comments (implementation detail, not a
  behavior change); commented on #569 documenting the intentional install-nudge-UX deferral (a
  validator rescope item not required by any acceptance criterion).
- One bundled PR (dev→main #579, Closes #568 #569), merged `69204948`. Main Deploy green → SNV
  verified v0.4.206 live (Playwright: CSS suppression rule matches on all 3 layouts, pause→replay
  recovery proven with a `canvas.captureStream()` synthetic stream, manifest `orientation:landscape`
  served, version label v0.4.206 in DOM, 0 console errors — the real "cg" production source was
  restored immediately after each throwaway-source check). GitHub Release v0.4.206 → `release.yml`
  deploy-pp succeeded (no #469 recurrence) → PP verified v0.4.206. Post-release bump to 0.4.207
  (`68400feb`).
- **UNVERIFIED** (both issues): real stagebox TV / real phone confirmation — no physical device
  reachable from this dev box. Playwright-verified on the live prod DOM instead; flagged for the
  user's next in-person look.

## 2026-07-27 — #586 + #587 typed 404 for remaining resolume/android-stage/video-source/playlist/bible/sync unknown-id refusals

- **Design notes posted BEFORE any code** (predate the RED commit `28c311d1`):
  https://github.com/zbynekdrlik/presenter/issues/586#issuecomment-5094251162 and
  https://github.com/zbynekdrlik/presenter/issues/587#issuecomment-5094255429. Both re-verify the
  site list against current `dev` (the #590 file split changed every line number the issue bodies
  cited) — corrections: `update_resolume_host_active_port` has no HTTP consumer (dropped from
  scope); `repository/bible/presentations.rs:169` (`replace_bible_presentation_slides`) is
  TOCTOU-only, and the two ACTUALLY-reachable #587 500s (`delete_bible_slide`/`reorder_bible_slides`)
  live in `state/bible.rs`, which the issue body omitted entirely.
- Version bump `a4b97dde` (0.4.212 → 0.4.213).
- RED `28c311d1`: 15 new `router/tests.rs` tests (unknown-id → 404 on a fresh in-memory DB). Pushed
  alone and confirmed 14/15 FAIL with 500 on CI run 30287219099 (the 15th — bible-trigger
  passage-not-found — already passed via the pre-existing string match, pinned before its
  conversion).
- GREEN `7f1b7ed8`: `RepositoryError::NotFound` conversions across `repository/{resolume,
  android_stage, video_source, playlist, bible/presentations, sync}.rs` and `state/bible.rs`
  (`delete_bible_slide`, `reorder_bible_slides`, `trigger_bible_passage`); a private
  `map_repository_not_found` downcast helper added to each of the 7 touched router files
  (`router/libraries.rs`/`presentations.rs` per-file convention from #584, not a shared helper);
  `router/bible/broadcast.rs`'s string-match converted to the typed downcast. Follow-up
  `8fe34e3e` fixed a clippy `unnecessary_lazy_evaluations` (8 sites: `ok_or_else(|| X)` →
  `ok_or(X)` for the cheap `RepositoryError::NotFound` construction).
- One bundled PR (dev→main #607, Closes #586 #587), merged `aae2d859`. Main Deploy green → prod
  verified v0.4.213 live: DOM version label read via Playwright on `/ui/operator`, 0 console
  errors/warnings, and all 7 previously-500ing endpoints spot-checked live now return 404
  (resolume host PUT, android-stage DELETE, video-source activate, playlist favorite PATCH, bible
  rename PATCH, presentation restore POST, bible trigger POST).
- Left untouched (no HTTP consumer, so no user-visible bug): `update_resolume_host_active_port`
  (internal port-drift background task only) and `repository/bible/import.rs`'s
  `set_bible_source_digest` (CLI-only via `import-data.yml`).

## 2026-07-27 — #608 finish-the-job: 2 missed 500→404 sites + 3 review nits from #607

- **Design notes posted BEFORE any code** (predates RED commit `69a494f8`):
  https://github.com/zbynekdrlik/presenter/issues/608#issuecomment-5096304872. Root cause: #607's
  manual per-site sweep missed `state/integrations.rs`'s `test_resolume_host_connection` and
  `state/presentations.rs`'s `replace_playlist_entries` (both still bare `anyhow!`, both had the
  consumer's `map_repository_not_found` helper already sitting unused in the same router file).
- Version bump `426b7644` (0.4.213 → 0.4.214).
- RED `69a494f8`: 3 new `router/tests.rs` tests. Pushed alone, confirmed on CI run 30301772738 —
  exactly the 2 expected assertion failures (500 vs 404) on `test_resolume_host_endpoint_
  missing_host_returns_404` and `replace_playlist_entries_endpoint_missing_playlist_returns_404`;
  the 3rd (`restore_presentation_endpoint_never_trashed_returns_404`, a coverage-only addition —
  the underlying behavior was already correct since #586/#587) passed as expected.
- GREEN `ad1919be`: `RepositoryError::NotFound` at `state/integrations.rs:117` +
  `state/presentations.rs:240`, wired to the ALREADY-PRESENT `map_repository_not_found` helpers in
  `router/integrations/resolume.rs` and `router/playlists.rs`. Plus 3 nits: `state/bible.rs`'s
  `update_bible_slide` (2 bare `anyhow!` sites) converted for consistency + wired at
  `router/bible/presentations.rs:234`; `router/bible/broadcast.rs`'s inline `map_err` closure
  extracted into the same named helper pattern; the never-trashed test closes the #608 item-4
  comment overclaim. CI run 30302783323 fully green (Test, Build, all 3 E2E shards, NDI E2E,
  Deploy to Dev).
- PR #609 (Closes #608), merged `090f7efe`. Main Deploy CI run 30305963268 green. Prod verified
  v0.4.214 live: DOM version label read via Playwright on `/ui/operator` (0 console
  errors/warnings), plus curl-verified both fixed endpoints now return 404 on an unknown id
  (`POST /integrations/resolume/hosts/{id}/test`, `PUT /playlists/{id}/entries`) and the restore
  endpoint's sanity check still 404s.

## #610: `PUT /playlists/{id}/entries` still 500s for a non-empty body — #609's own regression test dodged it

- Design comment posted before any code: https://github.com/zbynekdrlik/presenter/issues/610#issuecomment-5097450786
- Version bump `f19540e4` (0.4.214 → 0.4.215).
- RED `27cff18e`: rewrote `replace_playlist_entries_endpoint_missing_playlist_returns_404` to seed
  a real presentation over HTTP and PUT a non-empty `entries` array (previously `{"entries": []}`,
  the one shape that skips the repository's insert loop). Pushed alone, CI run 30310638017 —
  `Test` job failed exactly on this test, `left: 500, right: 404`, all other jobs green.
- GREEN `90819e36`: `PlaylistRepository::replace_playlist_entries` (`repository/playlist.rs`) now
  calls the existing `ensure_playlist_exists` helper as its first line, matching the typed-refusal
  pattern already used elsewhere in the file. Traced all 4 callers (router HTTP path,
  `ensure_demo_playlist`, 2 test seeders) — all create the playlist first, so no behavior change.
  Plus 2 doc fixes: `.claude/skills/ci/SKILL.md`'s Tier-0 warning corrected to "NOT Tier-0-safe in
  ANY mode" (fmt/clippy/check run unconditionally, `--strict` only controls fatality);
  `.claude/rules/repository-error-pattern.md`'s module list gained the missing
  `router/bible/broadcast.rs` (9 modules, not 8) + noted `router/presentations.rs`'s
  `map_repository_error` naming exception. CI run 30311605427: first attempt's `NDI WebRTC E2E`
  job failed on an UNRELATED dead `deb.nodesource.com` apt source on the self-hosted runner
  (403 Forbidden, confirmed reproducible via direct `curl`/`apt-get update`) — fixed by removing
  the stale `/etc/apt/sources.list.d/nodesource.list` + keyring on dev2 (unused: the runner's
  actual node/npm come from nvm per `NVM_BIN` in the runner's `.env`); reran just the failed job,
  fully green afterward (22/22 jobs incl. Deploy to Dev).
- PR #612 (Closes #610), merged `8c650c81`. Main Deploy CI run 30314489187 green. Dev fast-forward
  push (merge-back per #591) CI run 30315091607 also fully green. Prod + dev both verified v0.4.215
  live via `/healthz`; functional check on both: `PUT /playlists/{unknown}/entries` with a real
  seeded presentation id now returns 404 `{"message":"playlist not found"}` (was 500).

## 2026-07-28 — #588 + #589: stop hiding internal failures behind string-matched 404s (bundled batch)

- Design notes posted BEFORE any code:
  https://github.com/zbynekdrlik/presenter/issues/588#issuecomment-5099102993 (#588) and
  https://github.com/zbynekdrlik/presenter/issues/589#issuecomment-5099104053 (#589) — both predate
  their first RED commits (`73592290`, `7fa6dcd7`).
- Version bump `b8b1a743` (0.4.215 → 0.4.216).
- **#588** RED `73592290`: `router/stage.rs`'s `set_stage_layout_returns_500_on_internal_failure_not_404`
  seeds the `timers` singleton row via a real layout switch, corrupts `countdown_state` with raw SQL
  so the NEXT switch hits `RepositoryError::UnknownTimerState` deep in `broadcast_stage_snapshots` —
  unrelated to the requested code — and asserts 500; failed on unfixed code (observed 404, the
  blanket `.map_err(AppError::not_found)`). GREEN `398e53f7`: new `StageLayoutRefusal` enum
  (`state/stage_display.rs`, `CameraCrew`/`UnknownCode`, `Display` byte-identical to the old
  messages) + `map_stage_layout_refusal` in the router downcasting on it — everything else falls to
  the default 500.
- **#589** RED `7fa6dcd7`: `ndi_whep.rs`'s `map_signaller_error_source_not_active_survives_context_wrapping`
  wraps `anyhow!(SOURCE_NOT_ACTIVE_ERR)` in `.context(...)` and asserts 404; failed on unfixed code
  (the `.to_string().contains(...)` match only sees the outer context message, falls to 503). GREEN
  `a133893b`: new `NdiSessionError` enum (`presenter_ndi::manager` — `SourceNotActive`,
  `ConsumerCapReached{max}`, `SessionNotFound{session_id}`, `Display` byte-identical to the old raw
  strings) replaces every `anyhow!(...)` raise site in `manager/whep.rs` + `pipeline/consumers.rs`;
  the pipeline's own `AddConsumerError::CapReached` is translated into it at the single
  `whep_post` boundary. Router's 3 status-deciding sites now `downcast_ref::<NdiSessionError>()`
  instead of `.contains(...)`.
- Fixup `5142ab32`: `cargo clippy -D warnings` failed on `unused_must_use` — the #588 RED test's
  seed call discarded the handler's `#[must_use]` `Json<...>` with a bare `.unwrap();` statement;
  fixed with `let _ = ...`.
- Dispatched `superpowers:requesting-code-review` against `origin/main..HEAD` before merging (built
  + ran the crates locally on dev2, per project policy) — 0 Critical/Important, 2 Minor (unused
  `Clone` derive on `NdiSessionError`, an inline fully-qualified path instead of a `use` import);
  both fixed in `6d5040d0`, which also caught a stale Cargo.lock (workspace versions still read
  0.4.213 from before #590's version churn) and refreshed it to 0.4.216.
- PR #613 (Closes #588, Closes #589), merged `3e86654a`. Main Deploy CI run 30328062127 green.
  Prod + dev both verified v0.4.216 live via `/healthz`. Functional checks: `POST /stage/layout`
  with an unknown code → 404 `{"message":"unknown stage layout: ..."}` on both; WHEP POST/DELETE
  against an unknown/inactive NDI source → 204 on both (the #431-established not-active contract,
  now typed instead of string-matched).
- Playbook: `.claude/rules/repository-error-pattern.md` gained presenter-ndi to its `paths:`, plus
  3 new sections — (1) not every refusal is a `RepositoryError`, a domain error decided outside the
  persistence layer gets its OWN small `thiserror` enum (precedent: `router/timers.rs`'s
  `TimerError` downcast already existed pre-#588); (2) `anyhow::Error::downcast_ref` provably walks
  the WHOLE `.context(...)` chain (traced through `anyhow-1.0.103/src/error.rs`'s
  `context_chain_downcast`) — that's WHY the pattern is robust and string-matching isn't; (3) the
  `unused_must_use` clippy gotcha above. Landed after #613 merged, so it rides its own version bump
  (0.4.216 → 0.4.217) and its own tiny PR to keep dev strictly ahead of main.

---

## 2026-08-11 — #641 E2E coverage for the remaining 4 #571 double-submit guards (worktree round, not yet merged)

- **No version bump** — test-only change, dispatched as a per-issue worktree in a fleet round; supervisor integrates.
- **Design comments posted BEFORE first code commit:**
  - Validated + rescope: https://github.com/zbynekdrlik/presenter/issues/641#issuecomment-5254425956 —
    confirmed the #571 guard is wired in exactly 5 places (library/playlist `on_save`, presentation
    `on_create_blank`/`on_paste_confirm`/`on_import_confirm`); confirmed only ONE E2E exists
    (`wasm-presentation-crud.spec.ts:431`, create-blank). Rescoped the issue's own guess: `on_delete`
    is idempotent and was NEVER guarded by #571 (not one of the untested paths); rename/"save-edit"
    shares `on_save` with create, so it rides along with the new create tests.
  - Approach: https://github.com/zbynekdrlik/presenter/issues/641#issuecomment-5254431024 — mirror the
    proven `#571`/`#570` dblclick pattern; paste/import tests use a freshly-created, never-favorited
    library (API `POST /libraries` + the `#570` "Show all libraries" modal select) instead of the
    sidebar's first favorite, because the import fixture's name is FIXED ("088 Alive with you",
    baked into `tests/e2e/fixtures/test-import.pro`'s protobuf payload) and collides with an existing
    seeded presentation in the "NEW LEVEL" dev library.
- **Commit `3ba6fdf1`:** 4 new tests — `wasm-modals.spec.ts` (library create dblclick, playlist create
  dblclick) + `wasm-presentation-crud.spec.ts` (create-from-paste dblclick, create-from-import
  dblclick via `setInputFiles` on the fixture). Each asserts an exact count of 1 (DOM + server-side
  `/libraries|/playlists|/libraries/summary`), falsifiable against a removed guard.
- **Deep-review pass** (fresh-context `general-purpose` subagent, since the built-in review skill is
  banned per #363): 0 🔴 0 🟡 2 🔵 — both fixed in the follow-up commit on this branch (use
  `attachConsoleErrorCollector` from `support.ts` instead of hand-inlined console collectors; use the
  existing `REPO_ROOT` constant instead of a fresh `process.cwd()` call for the fixture path).
- **Incidental fix:** `docs/autopilot-log.md` itself carried unresolved `<<<<<<< Updated upstream` /
  `=======` / `>>>>>>> Stashed changes` conflict markers from a stale, unrelated `git stash` ("leftover
  autopilot-log from prev cycle") that this worktree's setup apparently tried to pop against current
  `dev`. Resolved by keeping the real committed history and dropping the stray duplicate stash line
  (a one-line re-statement of the already-recorded #364/#366 batch) — content-only fix, the shared
  stash entry itself was left untouched to avoid racing other concurrent worktrees.
- **Local verify:** `npx tsc --noEmit` clean (0 diagnostics). No Rust touched — `cargo fmt`/`cargo
  check` not applicable. Playwright itself did NOT run locally (Tier-0, self-hosted-runner-only) —
  CI proves the 4 new specs after the supervisor's round integration.

## 2026-08-11 — round 1 (v0.4.237, PR #671, merge 0f71b860)

Fleet dispatch: 3 parallel `isolation: "worktree"` workers, serial supervisor integration, one CI cycle.

- **#637** NDI playback guard leaked its `pause`/`ended`/`suspend`/`visibilitychange` document listeners per `<NdiVideo>` unmount — `install()` now returns a disposer called from `on_cleanup`. Ticket title said `keydown`; corrected to `visibilitychange` (no keydown listener ever existed there). Two new E2E: listener-leak regression + the first-ever rejected-`play()` coverage of `play_and_log`'s `Err` branch.
- **#638** tablet landscape-primary/secondary 180° flip — CSS `orientation` is 2-state and cannot express it; closed via lock/manifest specificity + a JS orientation watcher, with E2E driving `screen.orientation` directly.
- **#640** operator version-drift: baseline now self-heals after a failed boot `/healthz` (one blip used to disable drift detection for the tab's whole life), banner no longer overlaps the sticky header, E2E gated on real app state instead of a 3s wall clock.
- **#641** double-submit E2E for the 4 genuinely untested guarded paths (library create, playlist create, presentation paste-create, import-create). The ticket's own guessed list was wrong — rename shares create's handler, delete is idempotent and was never guarded.

**CI caught a real regression, first try.** #637's own new leak test failed on run 31504075070: `dispose(self)` consumes by value, so Rust's drop glue ran `Drop::drop` immediately after, double-calling `remove_listeners()`. Harmless to the DOM, fatal to a net add/remove count, and contrary to the Drop impl's stated "safety net only" intent. Fixed with a `disposed: Cell<bool>` check-and-set (`3f74f32b`) — the test was never weakened.

Integration notes: one merge conflict, both sides pure appends to `.claude/skills/ci/SKILL.md` — kept both. `.claude/worktrees/` was untracked and one `git add -A` away from being committed; now gitignored.

Filed and left open: **#669** (cargo cannot fmt/check the workspace-excluded `presenter-ui` from inside a nested `.claude/worktrees/` path — cargo climbs past the worktree's own excluding root into the main checkout; `rustfmt`-direct is the fmt workaround, compile-checking has none) and **#670** (a separate `pagehide` listener leak in `ndi_video.rs`, same class as #637, different lifecycle). Both validated STILL_VALID.

Decision recorded: **#667 closed** — slide multi-select keeps its current interaction; the Shift+click / drag-select / insertion-indicator redesign is deliberately not built.

Verified: Pipeline 31511580645 all 22 jobs green; Deploy 31516528986 green; prod SNV and dev both serving 0.4.237, operator/stage/tablet 200 on both.
---

## 2026-08-12 — #670 pagehide listener leak on every WHEP reconnect (worktree round, not yet merged)

- **No version bump** — bug-fix-only change, dispatched as a per-issue worktree in a fleet round;
  supervisor integrates.
- **Design comments posted BEFORE first code commit:**
  - Validated: https://github.com/zbynekdrlik/presenter/issues/670#issuecomment-5268075855 —
    re-confirmed `install_pagehide_teardown()` still ends in an unconditional `cb.forget()`, is still
    called on every `Ok(ConnectOutcome::Connected(_))` (mount AND every reconnect), and neither
    teardown site (reconnect loop's old-session teardown, `on_cleanup`) ever removed it. Confirmed
    #637 (merged, in the current `main`/`dev` base) never touched this code.
  - Approach: https://github.com/zbynekdrlik/presenter/issues/670#issuecomment-5268072869 — chose to
    mirror #637's `PlaybackGuardHandle` dispose-on-teardown shape exactly (a returned
    `Option<PagehideHandle>` stored on `ActiveConnection`, disposed at both existing teardown sites,
    same `disposed: Cell<bool>` double-dispose guard), over the alternative of a single page-scoped
    listener with a mutable "current URL" cell (rejected: introduces a new shared-mutable-state
    lifecycle with its own race risk, for no benefit over reusing the already-proven #637 shape). A
    technical implementation choice, not a user-facing one — decided here per the worker's own call,
    despite the original filing's `Scope-gate: needs-user-decision` (superseded by this dispatch's
    explicit instruction that the choice is the worker's to make).
- **Commit `f85e5421` [red]:** `tests/e2e/stage-ndi-pagehide-teardown.spec.ts` — since this CI runner
  has no NDI SDK (`connect_whep()` never reaches `Ok(Connected(_))` for real), the test intercepts
  the WHEP POST (`page.route`) and answers it with a genuine SDP answer generated by an ephemeral
  in-page `RTCPeerConnection`, forces deterministic reconnects by patching
  `RTCPeerConnection.prototype.oniceconnectionstatechange` to capture every client `pc` and firing a
  synthetic "failed" ICE event on the latest one, and tracks the net `window` "pagehide"
  add/remove-listener count (same instrumentation shape as the #637 test in
  `stage-ndi-playback-guard.spec.ts`) across 3 forced reconnect cycles + unmount.
- **Commit `92d80f23` [green]:** `install_pagehide_teardown()` now returns `Option<PagehideHandle>`
  instead of `.forget()`-leaking; the handle is stored on `ActiveConnection` and disposed at both
  teardown sites.
- **Deep-review pass** (fresh-context `general-purpose` subagent, built-in review skill banned per
  #363): 0 🔴 0 🟡 2 🔵. Both actioned: (1) file-size suggestion (`ndi_video.rs` now 987/1000 lines)
  filed as a cross-cutting follow-up rather than risked blind in a nested-worktree job with no local
  compile-check for `presenter-ui` — #672; (2) the console-allow-list regex's assumption about
  `RtcIceConnectionState::Failed`'s `{:?}` Debug format verified directly against web-sys 0.3.99 docs
  (docs.rs) — confirmed correct, no change needed.
- **#669 nested-worktree trap:** `crates/presenter-ui` cannot be `cargo check`ed from inside this
  worktree (climbs into the main checkout's own excluding workspace). Verified the Rust change via
  `rustfmt --edition 2021 --config-path rustfmt.toml --check` only (parses + formats clean, exit 0) —
  no full type/borrow-check available locally; CI is the first real compile.
- **Local verify:** `npm ci && npx tsc --noEmit` clean for the new spec file. `rustfmt --check` clean
  for the Rust file. Playwright itself did NOT run locally (Tier-0 + #669 trap) — CI is the first
  real execution of the new spec, after the supervisor's round integration.

---

## Round integration — v0.4.238 (#665 + #633 + #670), 2026-08-12

**Supervisor-side record of the round the three worker entries above belong to.**

- **Recovery:** all three round-2 workers were killed mid-flight by a session limit. Their
  uncommitted worktree edits were harvested (`git add -A && git diff --cached --binary > patch`)
  before the stale worktrees were removed, and handed to fresh workers via `git apply --3way`.
  #665's salvage (661 insertions) and #633's (147+/214-) both survived intact; #670 had no worktree
  and restarted from zero with full grounding in its dispatch prompt. The #665 worker confirmed the
  salvaged patch was a solid base but caught a real wiring gap in it: `friendly_ai_error_message`
  had been written and unit-tested but never actually called from the SSE handler.
- **Serial integration:** `db422020` (#633), `6ff70838` (#665), `b87b9367` (#670, after resolving
  the round's only conflict — both sides had appended to this file; resolved keep-both).
  `0ee7ea75` synced both `Cargo.lock` files to 0.4.238 (the prior day's bump touched only
  `Cargo.toml`).
- **`presenter-ui` compile-checked from the MAIN checkout** (`cargo check --target
  wasm32-unknown-unknown`), closing the #669 verification hole the #670 worker could not close from
  inside its worktree. Both `cargo fmt` scopes clean, `cargo check --workspace --tests` clean.
- **First push failed CI on Clippy only** — `ai/context_budget.rs:503`, `unnecessary use of
  to_string` in a test fixture (`-D clippy::unnecessary-to-owned`). Fixed in `1bc7a7b8`; every other
  job in that run was green. Pipeline `31611199873` then went fully green, Deploy to Dev included.
- **PR #673** (closes #665, #670, #633) merged as `a2fae3b7` with all 24 checks green.
- **Prod deploy failed once on infrastructure, not code:** `Setup SSH for deployment` aborted after
  5 s on `ssh-keyscan 10.77.9.205`. Probed from the runner host two minutes later: ping 0.3 ms,
  keyscan instant, `/healthz` 200 — a momentary LAN blip. One rerun deployed cleanly. The step's
  own `-e` shell swallows the keyscan exit before its diagnostic `if` can print, so the failure
  surfaces as a bare exit 1; filed with the unbounded `known_hosts` growth found alongside it
  as **#674**, to bundle with #660/#661 (same three workflow files).
- **Post-deploy verification (prod 10.77.9.205, release channel):** `/healthz` v0.4.238,
  NDI pipeline `streaming`; operator DOM reports `v0.4.238` with `data-wasm-ready="true"` and the
  library list rendered; `/stage` plays live NDI video 1280x720, `readyState` 4, 8 ms
  server→display latency; zero console errors or warnings on both pages. #633's centralized mapping
  confirmed live: unknown presentation / playlist / stage-layout ids all return 404 (not 500).

## Round: #660 + #661 + #674 (bundled — AI OAuth reliability + deploy hardening)

Worktree worker, branch `worktree-agent-a057faccfdf0ac801` off v0.4.239. All three named issues
edit the same three deploy workflows + the AI router/client files, bundled per the supervisor's
dispatch. Local-only cycle (worktree mode): version bump inherited (2990a1af), no push/PR/merge —
supervisor integrates.

- **#674** (`1808701a`): the "Setup SSH for deployment" step's bare `ssh-keyscan ... 2>/dev/null`
  aborted the WHOLE step via the step's own `-e` the instant keyscan itself failed transiently,
  before its own diagnostic guard could ever print — exactly the prod outage logged in the round
  above. Wrapped in an `if...;then` retry loop (5 attempts, `-T 5`, 3s backoff — a command tested by
  `if` is exempt from `-e`'s abort) + `ssh-keygen -R $HOST` before the scan to bound the runner's
  persistently-growing `known_hosts`. Same fix, all three workflows. Functionally verified locally
  with a scripted fake `ssh-keyscan` (fails 2x then succeeds; fails all 5) — genuinely reproduced the
  original bug's control-flow and proved the fix recovers/reaches the diagnostic. `[no-test:
  ci-yaml conditional logic]` per the sanctioned bypass category.
- **#660** (`1deb82d0`, `7df85064`): root cause traced two ways — presenter's OWN code has zero
  OAuth refresh logic (confirmed: `refresh_token` only in a test fixture), and the vendored
  CLIProxyAPI binary was stuck on a March-2026 build (v6.9.1) because the "Deploy CLIProxyAPI" step's
  guard only ever downloaded ONCE (`if [ ! -f ... ]`), never on a version bump. Live research (`gh
  api repos/router-for-me/CLIProxyAPI/releases/latest` + its issue tracker) found upstream DOES ship
  a built-in Claude OAuth auto-refresh, with matching bugs filed+fixed in April 2026 — after our
  vendored build. Chose the vendor-bump fork (7.2.130) over a self-driven refresh loop: verifiable
  from this sandbox, matches the ticket filer's own stated step-1-then-step-2 sequencing, and avoids
  writing against Anthropic's undocumented private OAuth flow against real credentials. Fixed the
  download guard to compare a `.cliproxy-version` marker (re-downloads on ANY mismatch), converted
  the step to a real remote heredoc (the old locally-double-quoted `ssh "..."` form would have
  interpolated `$CURRENT_VERSION` on the RUNNER, not the remote host — functionally proven wrong
  with 4 scripted scenarios, incl. the exact stale-marker case). Added
  `crates/presenter-server/src/ai/refresh.rs` (new sibling module, proxy.rs untouched at 921 lines):
  a 15-min background task WARNing before the token expires (2h window), surfaced via a new
  `expiring-soon` state in the header `AiStatusChip` and sharper wording in `ai_login_banner.rs`.
  Filed **#675** (follow-up, `Scope-gate: needs-user-decision`) for the self-driven-refresh fallback,
  contingent on whether the vendor bump actually holds across a real multi-day token lifecycle —
  something only observable post-deploy, not provable from this sandbox.
- **#661** (`1adf4d66` RED, `5e7b38bd` GREEN): genuine RED→GREEN commit pair for the model-validity
  bug — `compute_ai_connected`/`compute_ai_status_error` widened to 3-arg signatures in the RED
  commit but their BODIES still ignored `model_valid` (reproducing the old bug under the new
  signature, `TODO(#661 RED)` markers), so the new model-invalid tests genuinely failed against it;
  GREEN commit flips both to the real 3-way AND + third error branch. `ai/client.rs` gained a typed
  `ModelsResponse`/`list_models()` (feature-shaped, its own tests pass immediately, bundled in RED
  since unrelated to the stub). `update_settings` (PUT /ai/settings) now records a `settings_audit`
  row via `extract_actor` + `Repository::record_settings_audit` — best-effort (logged, not
  propagated) since it's NOT in the same transaction as the generic `set_app_setting` upsert (no
  transactional variant exists for it; adding one was out of this ticket's scope). Added an
  `/ai/status` deploy-time gate to all three "Verify deployment" steps (fails on `connected:false`).
  Tier-0 constraint: `cargo test` is hook-blocked here, so RED/GREEN was proven by inspection +
  `cargo check --workspace --tests` compiling cleanly at each stage, not by literally watching the
  suite run — CI is the first real execution.
- **Local verification (Tier-0, this box):** `cargo fmt --all -- --check` clean (workspace);
  `rustfmt --edition 2021 --config-path rustfmt.toml --check` clean for the two touched
  `presenter-ui` files (workspace-excluded, can't be workspace-fmt-checked from a worktree — see
  playbook); `cargo check --workspace --tests` clean at every stage; `npx tsc --noEmit` clean;
  `count_prod_lines.sh`/`fn_length_check.py` — no NEW violations, `proxy.rs` untouched (921/686
  prod), `router/ai.rs` 615/800, new `ai/refresh.rs` 93/800; YAML + `bash -n` clean on all extracted
  script blocks across all three workflows; functional scratch-script proofs for both the
  ssh-keyscan retry AND the CLIProxyAPI version-guard logic (4+2 scenarios).
- **Design + validation comments** posted to #660/#661/#674 individually before any code commit
  (STEP 0 + approach), per protocol. Review pass: one fresh-context `general-purpose` subagent
  dispatch (never the built-in review skill) — see PR for its findings/verdict.
- Playbook updated: `.claude/skills/ci/SKILL.md` (the ssh-keyscan retry pattern for any future
  "Setup SSH" step) and `.claude/skills/deploy/SKILL.md` (the CLIProxyAPI version-guard fix + the
  local-vs-remote ssh interpolation trap + confirmed upstream auto-refresh facts).
  Dev (10.77.8.134:8080) on v0.4.238 dev channel.

---

## Round 2026-08-12 — #669 + #672 (bundled batch, worktree `agent-ad42662b6255f2dfc`)

- **#669 — nested-worktree cargo collision, fixed for real.** Root cause confirmed empirically
  (twice: single-nest and double-nest) — cargo's ancestor-directory workspace-root discovery has
  no worktree-boundary awareness and climbs past a nested worktree's own excluding `[workspace]`
  into an outer checkout's, whose relative-path `exclude` never matches the nested path. Fix:
  permanent `[workspace]` table on `crates/presenter-ui/Cargo.toml` (commit `aab1e48c`) — makes
  cargo's first manifest check return `Root` immediately, so the ancestor walk never runs.
  Verified value-neutral: `cargo metadata` from the repo root still lists the same 7 outer
  members with `presenter-ui` absent; from inside `presenter-ui` its own `workspace_root` now
  resolves to itself; `git diff -- Cargo.lock` empty (both lockfiles untouched).
  - Design: https://github.com/zbynekdrlik/presenter/issues/669#issuecomment-5269625066
  - Validated (live repro + post-fix confirmation): https://github.com/zbynekdrlik/presenter/issues/669#issuecomment-5269737633
  - Review: https://github.com/zbynekdrlik/presenter/issues/669#issuecomment-5269914428
  - Added `scripts/dev/check-presenter-ui-worktree-fmt.sh` — the regression proof CI structurally
    cannot provide (its own Format job checks out non-nested). Creates a throwaway nested worktree
    via `git worktree add --detach`, runs `cargo fmt --check` inside `crates/presenter-ui`, asserts
    exit 0, `trap ... EXIT` cleanup unconditionally. Ran it 3x during this round (pre-fix repro,
    post-fix pass, post-#672 re-pass) — `git worktree list` clean every time, no stray entries.
  - `.claude/skills/ci/SKILL.md`'s existing nested-worktree trap section rewritten in place to
    record the fix (kept for historical context, marked FIXED).
- **#672 — extracted `install_pagehide_teardown`/`PagehideHandle` out of `ndi_video.rs`.** This is
  what made #669's fix worth landing first: with #669 in place, this refactor was genuinely
  compile-checked (`cargo check --target wasm32-unknown-unknown`, exit 0) from inside the worktree,
  not just `rustfmt`-only like #670 had to settle for. Pure relocation into a new sibling
  `ndi_pagehide.rs` (mirrors `ndi_playback_guard.rs`'s #637 shape exactly): `install`'s param
  changed `&WhepSession` → `Option<&str>` (the resource URL), `dispatch_delete` widened to
  `pub(super)`, `ActiveConnection.pagehide`'s field type re-pointed. `disposed: Cell<bool>`
  double-dispose guard and both existing `dispose()` call sites unchanged.
  `ndi_video.rs`: 987→912 raw lines, 884→809 production lines (`count_prod_lines.sh`) — clear of
  both the 800 warning and 1000 hard-fail thresholds' *trend*, though still above 800 itself
  (non-blocking per the CI gate's own warn-vs-fail split).
  - Design: https://github.com/zbynekdrlik/presenter/issues/672#issuecomment-5269742783
  - Validated: https://github.com/zbynekdrlik/presenter/issues/672#issuecomment-5269746513
  - Review: https://github.com/zbynekdrlik/presenter/issues/672#issuecomment-5269914645
  - Commit `240d7ece` (single commit, extraction + doc-comment updates in `wake_lock.rs` + `mod.rs`
    wiring).
- **Deep-review pass** (fresh-context `general-purpose` subagent, built-in review skill banned per
  #363): 0 🔴 0 🟡 3 🔵. Two flagged a stale `install_pagehide_teardown` name reference inside
  `tests/e2e/stage-ndi-pagehide-teardown.spec.ts` (a comment + a test title string) —
  **deliberately left unchanged**: the #672 dispatch instructions explicitly treat any edit to
  that spec as a "stop and rethink, the refactor changed behavior" signal, so cosmetic-only text
  in it was left alone rather than risk that read. Third was informational only (version unchanged
  at `0.4.238` — explicitly not this worker's call per the dispatch's hard constraints).
- **Local verify (Tier-0, no heavy builds):** `cargo fmt --check` + `cargo check --target
  wasm32-unknown-unknown` both exit 0 for `crates/presenter-ui` from inside this nested worktree —
  the first time either has been possible for a worktree-dispatched worker on this crate.
- **Worktree-mode stop point:** committed on branch `worktree-agent-ad42662b6255f2dfc` at
  `240d7ece`; no push/PR/merge/deploy/run-card from this worker — round integration is the
  supervisor's job.

---

## #644 — Add library-restore capability (repository + API + UI)

- **Design comment** posted before any code: root cause (`delete_library` soft-deletes but no mirror
  `restore_library` was ever added — `fetch_libraries`/`list_library_summaries` correctly hide the
  tombstoned library, so it was permanently unreachable), chosen approach (cascade-scoped restore —
  only presentations `delete_library`'s own transaction tombstoned come back, matched by exact-instant
  `deleted_at` equality compared in Rust, never a SQL round-trip; LWW clock bump per
  `.claude/rules/sync-lww.md` invariant 2; a typed 409 guard against `idx_libraries_name_live_unique`),
  rejected alternatives (auto-disambiguating the restored name like the sync-apply path does; restoring
  every trashed presentation under the library_id regardless of instant).
- **Commit `ab88c33a` [test/RED]:** `repository/library_trash_tests.rs`, `router/libraries_trash_tests.rs`,
  `tests/e2e/library-trash.spec.ts` — reference not-yet-existing `Repository::restore_library`/
  `list_trashed_libraries` (repository crate doesn't compile standalone at this commit — genuine RED).
- **Commit `45780c8e` [green]:** `repository/library.rs` (`TrashedLibrary`, `list_trashed_libraries`,
  `restore_library`, `classify_restore`, name-collision guard, cascade-scoped restore helper),
  `state/presentations.rs` wrappers, `router/libraries.rs` + `router.rs` (`GET /libraries/trash`,
  `POST /libraries/{id}/restore`, static route registered before `/libraries/{id}`), UI (`trash.rs`
  extended with a "Zmazané knižnice" section in the same card, `api/sync.rs` client calls).
- **Review pass** (fresh-context `general-purpose` subagent, built-in review skill banned per #363):
  0 🔴 1 🟡 0 🔵 pass 1 (banned `.expect()` in `restore_library`'s production path — fixed in
  `47a82b33` by returning the destructured timestamp from `classify_restore` instead of re-deriving it
  with `.expect()`); 0 🔴 0 🟡 1 🔵 pass 2 (TOCTOU race on the name-collision guard, accepted — matches
  the already-shipped `resolve_conflict_free_name` pattern's same non-atomic shape in `library_sync.rs`).
- **Local verify:** `cargo fmt --all --check` clean, `cargo check --workspace --tests` clean (both after
  the review fix). `rustfmt --edition 2021 --config-path rustfmt.toml --check` clean for the two
  `presenter-ui` files (workspace-excluded, no local compile-check possible — CI is the first real
  compile of that crate). `npx tsc --noEmit` clean for the new E2E spec. `library.rs` now 831 production
  lines (warning-only, well under the 1000 hard fail).
- Version left untouched at `0.4.238` per the supervisor's correction (this worktree branched before the
  round's 0.4.239 bump; the bump lands at integration).

---

## 2026-08-12 — #647 sync wire protocol: join presentations to libraries by identity, not name (worktree round, not yet merged)

- **No version bump** — bug-fix-only change, dispatched as a per-issue worktree in a fleet round;
  supervisor integrates (branch already carries the 0.4.239 bump from a sibling worktree at
  integration time, per its own local `dev`).
- **Design comments posted BEFORE first code commit:**
  - Validated: https://github.com/zbynekdrlik/presenter/issues/647#issuecomment-5269675845 —
    re-confirmed the wire DTOs still carry only `library_name`, every apply-path library join
    (`sync_apply.rs:139/166/283/572/576`) is still name-only, `library_sync.rs`'s library-row
    convergence (#578) is a genuinely different layer, and the file-size trap (989/1000 prod lines)
    is current.
  - Approach: https://github.com/zbynekdrlik/presenter/issues/647#issuecomment-5269672597 — additive
    `library_sync_id: Option<String>` on the wire DTOs (`#[serde(default)]` for old-peer tolerance)
    plus domain structs; every library-resolution call site tries identity FIRST (live or
    tombstoned — library reconciliation runs earlier in the same cycle), degrading to the
    byte-for-byte unchanged name-only path only when the identity hasn't converged locally. Rejected
    an explicit peer-capability version-negotiation alternative as redundant — the wire format's own
    tolerant deserialization + per-call-site "did it resolve?" check is already a complete compat
    signal. File-size mitigation (extracting `sync_apply.rs`'s library helpers into a new sibling
    `sync_apply_library.rs`, mirroring `library_sync.rs`'s existing split) planned BEFORE adding
    behavior, not as an afterthought.
- **Commit `b62441b5` [red]:** wire/domain plumbing (`library_sync_id` on `SyncManifestEntryDto`/
  `SyncPresentationDto`/`SyncManifestRow`/`SyncPresentation`, threaded through
  `list_sync_manifest`/`fetch_sync_presentation`/the two router handlers) + new integration tests in
  `sync_apply_library_tests.rs` that reproduce the mis-filing bug directly against
  `apply_sync_presentation`/`resolve_sync_apply_target` — 4 of 6 fail against this commit's
  still-name-only apply logic (traced by code-path reasoning; Tier-0 has no local `cargo test`).
  Every existing `SyncPresentation`/`SyncManifestRow` test literal gets `library_sync_id: None`,
  preserving prior behavior unchanged.
- **Commit `0682f641` [green]:** extracts `find_library_id`/`find_most_recent_tombstoned_library`/
  `ensure_library`/`ensure_library_for_tombstone` into new `sync_apply_library.rs`, adds
  `find_library_by_sync_id` (the identity lookup) + `revive_or_keep_tombstoned` (the shared
  #580/#634/#646 LWW revive-or-stay-tombstoned decision), and makes every resolver try identity
  first. `sync_apply.rs` threads `incoming.library_sync_id.as_deref()` through all 5 named call
  sites. Makes the RED tests pass; adds 2 new unit tests + moves the 2 existing `#595`/`#626`
  tombstone-agreement tests into the new file's own test module.
  File size: `sync_apply.rs` 989 → 824 prod lines; new `sync_apply_library.rs` at 258.
- **Deep-review pass** (fresh-context `general-purpose` subagent, built-in review skill banned per
  #363): 0 🔴 2 🟡 2 🔵. All four actioned in follow-up commit `4efe2b25`: new end-to-end
  adopt-by-name-write test (`apply_sync_presentation_adopts_by_name_under_the_identity_resolved_library`),
  rewrote the now-stale `.claude/rules/sync-lww.md` invariant 5 (#647 was listed as an open flaw),
  implemented the `peer_song_with_library_sync_id` test helper a doc comment had pointed at but
  never existed, and extracted `apply_sync_presentation`'s step-1 branch into
  `apply_to_existing_by_sync_id` (89→101→ back under the 80-line warning band). Review comment:
  https://github.com/zbynekdrlik/presenter/issues/647#issuecomment-5270083001
- **Local verify:** `cargo check --workspace --tests` clean throughout (verified separately at the
  RED commit, the GREEN commit, and after the review follow-up). `cargo fmt --all --check` clean.
  `bash scripts/dev/quality-check.sh --against origin/main` exits 0, no new/worse warnings.
  `fn_length_check.py` scoped to every touched file: zero violations, zero warnings (post-follow-up).
  Playwright/`cargo test`/`cargo clippy` did NOT run locally (Tier-0) — CI is the first real test
  execution after the supervisor's round integration.

---

## Round integration — v0.4.239 (#669 + #672 + #644 + #647), 2026-08-12

**Supervisor-side record.** Four workers were dispatched in parallel worktrees; three returned
complete and are integrated here. The fourth (#660 + #661 + #674) is PARKED, not lost — see below.

- **Serial integration:** `2f664c05` (#669 + #672), `ffc4268f` (#644), `d3ab4651` (#647). Three
  conflicts, all in append-only docs (`docs/autopilot-log.md` twice, `.claude/rules/sync-lww.md`
  once) — resolved keep-both. The `sync-lww.md` one was substantive rather than mechanical: #644
  had added a cascaded-restore invariant as item 6 while #647 was rewriting item 5 from "known open
  flaw" to "fixed"; both survive, renumbered.
- **`e8f1cfa7`** closes the two cosmetic review findings the #672 worker deliberately left: its
  dispatch prompt forbade touching the #670 E2E spec (any edit there was to be read as "the refactor
  changed behavior"), which was over-strict for a stale comment. The supervisor fixed the reference
  to `ndi_pagehide.rs` afterwards.
- **Local verification after all three merges:** `cargo fmt --all --check` clean; `cargo fmt --check`
  inside `crates/presenter-ui` clean; `cargo check --workspace --tests` clean; `cargo check --target
  wasm32-unknown-unknown` for `presenter-ui` clean; `npx tsc --noEmit` clean. The two wasm-side
  checks are themselves only possible because of #669 — this is the first round where the frontend
  crate was type-checked as part of integration rather than trusted to CI.
- **#660 + #661 + #674 parked on `worktree-agent-a057faccfdf0ac801`** (10 commits, based on
  `2990a1af`): the worker hit an account weekly-limit reset (2026-08-18) and the review subagent it
  dispatched died before producing a finding. Its last, uncommitted edit was a security fix it had
  caught on itself — its own new audit wiring would have written the raw provider API key into
  `settings_audit` — salvaged from the working tree and committed verbatim as `cd7c0f56`. The branch
  was deliberately NOT merged into this round: it bumps a vendored binary 6.9.1 → 7.2.130 on every
  deploy target and rewrites the prod deploy's SSH setup, which is not something to ship on CI-green
  alone with zero review passes. Full pickup checklist posted on all three tickets.

---

## Round integration — v0.4.239 SHIPPED (#669 + #672 + #644 + #647 + #660 + #661 + #674), 2026-08-12

**Supervisor-side record.** The parked branch from the entry above was picked up, reviewed, fixed
and merged, so this round shipped all seven tickets in one PR (#676, merge `6e3b5fe7`).

- **Parking was the right call.** The review that branch was waiting for found two 🔴
  production-availability bugs, neither visible from CI-green:
  1. `deploy.yml` overwrote the CLIProxyAPI binary **in place while the old process was still
     running** — `ProxyManager::start` runs it as a child of presenter-server with `auto_start`,
     and the overwrite landed ~175 lines before the service is stopped, with the DB backup, schema
     validation and library sync all inside that window. Now downloaded to a `mktemp -d` on the
     same filesystem and `mv -f`'d into place, fixed in all three deploy workflows — `pipeline.yml`
     and `release.yml` were safe only by accident (they stop the service first).
  2. The new `/ai/status` deploy gate would have failed **production** deploys on a Claude OAuth
     credential that expires roughly every 8h — and because later steps default to `if: success()`,
     that failure would also have skipped the core post-deploy smoke test (`/stage`,
     `/stage/snapshot`, `/ui/operator`). The gate now hard-fails only on `modelValid:false` and
     warns on everything else, and runs AFTER the smoke test.
  Plus 🟡: the salvaged `cd7c0f56` redaction fix shipped with no test that could fail — both PUT
  tests left `api_key: None` and passed identically with the fix reverted. Regression test added
  as `20ad9b9b`. An independent fresh-context re-review of the fixes returned 0/0/0.

- **First CI run of the combined round failed two jobs — both from the merge, neither a product bug:**
  - **Test:** a cross-test race. `provider_error_response_is_logged_server_side_with_the_error_body`
    installed its log-capturing subscriber via a test-scoped `set_default()`, while two sibling
    tests hit the same `error!()` callsite with no capturing subscriber. `tracing-core` caches each
    callsite's `Interest` from whichever thread reaches it first, so capture depended on `cargo
    test`'s scheduling order. Replaced with one process-lifetime global subscriber; the sink is now
    process-global (no thread affinity, so a future `flavor = "multi_thread"` cannot silently break
    it) and serialized by a poison-tolerant lock so two capture tests cannot interleave.
  - **Quality Checks:** two false positives from blunt substring scanning in `quality-check.sh`.
    Check 6 matched a **comment explaining the `continue-on-error` ban**, forcing that comment to be
    worded around the very gate it described; check 6b matched the deliberately non-blocking AI
    step. Both detectors are now anchored to real syntax (`^\s*(-\s+)?continue-on-error:` and
    `(?m)^\s*echo[^\n]*::warning::[^\n]*\n^\s*exit 0`), each proven against a fixture holding real
    usages at several indentations plus comment mentions of the same text. Strict tightening only —
    every real usage still fails the gate. `(?m)` is explicit rather than relying on rg's default,
    and PCRE2 was deliberately avoided: a runner without it would make `rg -P` error out, and since
    the check is `if rg ...; then fail`, that would turn the gate into a permanent silent no-op.

- **Lesson for the next round.** The gate-evasion question here was real and worth asking: the fix
  kept the step's behavior and changed its shape so the detector stopped matching. It was cleared
  as an honest fix only because the non-blocking design predates the commit, came from review, and
  the step still hard-fails on the one regression a deploy can actually cause. A shape-change that
  silences a detector needs that kind of evidence every time — "CI is green now" is not it.

- **Verified on prod SNV after deploy:** `/healthz` v0.4.239 release channel with NDI `streaming`;
  `/ai/status` `connected:true`, `modelValid:true`, proxy running with `claudeAuthenticated:true`;
  `cli-proxy-api --version` reports **7.2.130** on the box; operator DOM shows `v0.4.239` with
  `data-wasm-ready="true"` and zero console errors or warnings. Dev also on v0.4.239.

---

## Round integration — v0.4.240 SHIPPED (#677 + proxy output capture + CI tool cache), 2026-08-13

**Supervisor-side record.** Two worktree workers + one direct CI repair, one CI cycle, PR #678
(merge `5bc6816d`).

- **#677** — the AI settings API-key `<input type="password">` had no `<form>` ancestor. Real form
  wrapper with submit cancelled (Enter cannot reload the SPA — pinned by its own E2E assertion),
  `autocomplete` set. Key testing lesson recorded in the ui skill: the Chrome hint is VERBOSE-level,
  invisible to the zero-console gate, so the E2E test pins the DOM relationship
  (`closest('form') !== null`), never the console line. Whole-crate sweep: no other password field.
- **Proxy child output captured + redacted** (evidence path for #675, which stays open). Until now
  `ProxyManager::start` discarded the vendored proxy's stdout/stderr entirely — an OAuth refresh
  failure would have been an outcome with no cause. The worker first ran v7.2.130 in a scratch dir
  with a deliberately invalid token to establish empirically what the binary prints on a failed
  refresh (no credential material in that path, cross-checked against the upstream Go source), then
  shipped the relay through a structural redaction filter (`proxy_output_relay.rs`) as
  defense-in-depth. Verified live on prod right after deploy: journal now carries
  `cli_proxy_api: cli-proxy-api output line source=stdout ...` lines. Deployed 00:46, ahead of the
  05:23 token-expiry observation #675 hinges on.
- **CI: trunk's wasm-bindgen download cached** in all three WASM-building workflows
  (`~/.cache/trunk`, keyed on `crates/presenter-ui/Cargo.lock`). Two consecutive Build failures came
  from a GitHub release-CDN blip (no incident on githubstatus; second failure a plain 503) — the
  job re-downloaded the tool on every run with zero cache. After TWO failures of the same download
  the rerun loop stopped and the root fix landed instead; the next push was green first try.
  Resilience layer only: cache miss falls through to a live download, no `continue-on-error`.
- **Transient explained, no action:** the interim bump-commit push (`bbed7786`) failed Branch Sync
  because it raced PR #676's merge commit landing on main; the next push already contained it.
- **#675 state:** BLOCKED ON OBSERVATION until the prod token crosses 2026-08-13T05:23:01+02:00
  under proxy 7.2.130. Exact pass/fail check recorded on the ticket. Upstream-claim correction
  posted on #660: of the two upstream issues, the stampede fix (#2567) is real, but #2556 — the
  closer match to our symptom — was closed `not_planned`, i.e. abandoned, not fixed.

---

## Rounds v0.4.241 + v0.4.242 SHIPPED (#679, then its same-day regression #683), 2026-08-13

**v0.4.241 (PR #682, merge `83ad5fc8`) — #679:** `/ai/status`, the WASM chip, and the login
banner/toast no longer require Claude OAuth when `apiUrl` is a non-bundled endpoint. The worker's
fresh-context review caught that `get_settings_internal` substituted the live proxy URL into the
PERSISTED value — an ordinary Settings→Save would have permanently poisoned the bundled/non-bundled
distinction; split into a pure DB read + `resolve_effective_settings`.

**The regression (#683):** the supervisor's own post-deploy verification — reading live
`/ai/status` and then the prod DB minutes after v0.4.241 landed — found `requiresClaudeAuth: false`
on the bundled proxy. Root cause: deployed DBs ALREADY hold the substituted URL from years of saves
under the old code (prod: `http://127.0.0.1:18787/v1`); #679's literal-default match classified
them all non-bundled. Observable damage on dev: dead-since-June token + `connected: true` + banner
suppressed.

**v0.4.242 (PR #684, merge `cf8138b1`) — #683:** structural matcher `is_bundled_proxy_address`
(scheme/host/port/path vs the proxy's CONFIGURED port, running or not, so classification cannot
flicker) OR'd into the default-placeholder check — heals every poisoned row on read, no migration.
Review again caught a real bug: the normalize-on-save wrote the env-overridable default
unconditionally; a box with `PRESENTER_AI_API_URL` set would have had a bundled row silently
repointed to a foreign endpoint. Guarded (`should_self_heal_to_canonical`) + tested.

**Verified live after v0.4.242:** prod `requiresClaudeAuth: true`, connected, v0.4.242; dev
honestly `connected: false` with the re-login message — the #661 nudge restored.

**Supervisor lessons (mine, not the workers'):**
- `gh run list -b dev -L 1` handed me the PR-Automation run and I reported the #683 round "all
  green" while the REAL Pipeline for that head had FAILED Quality Checks (ai_tests.rs 1196 > 1000
  cap). The playbook warns about exactly this; filter by workflow name AND head SHA. The
  "same commit passed push-run, failed PR-run" mystery I then invented did not survive
  investigation — one commit, one Quality Checks evaluation, correctly red.
- The cap fix: `ai_tests.rs` split mechanically into `ai_tests.rs` (733) + `ai_status_tests.rs`
  (495), bodies verified byte-identical before/after.
- Token lifecycle under proxy 7.2.130 now confirmed TWICE: self-refresh at exactly expiry−4h
  (01:23 → 09:23, then 05:23 → 13:23). #675 closed on the first; the second makes it a pattern.
- Fleet workers sharing scratchpad paths clobbered a sibling's commit message — filed upstream as
  airuleset#432 (by the worker, through the proper foreign-repo channel).

**Backlog after these rounds:** #662 (umbrella, open by design), #680 (eval driver, workable),
#681 (dead second-account auth file retried every 5 min — needs the user's decision).

---

## Round v0.4.243 SHIPPED (#680 — ai_eval driver + Layer-1 scorer), 2026-08-13

**PR #685 (merge `9c77b27f`).** The #662 eval harness's driver is real: `bin/ai_eval/` behind a
non-default `ai-eval` feature (normal build + CI untouched — proven with feature-off AND
feature-on checks), driving the real `run_agent` and scoring traces through the PRODUCTION
structs (execute_tool arg types, real packer/validator replay, verse exact-diff, delete-gate,
sequencing). Scorer unit-tested per violation class, RED before GREEN. Enabler: presenter-server
gained a thin lib.rs so the bin reuses real code paths.

- **Second scratch-collision casualty:** `fb8792f5` carries a wrong subject (names #637) — the
  shared-scratchpad clobber (airuleset#432) hit the same round twice. Content verified twice
  (worker + independent review) before merging; the merge commit documents it. Until airuleset#432
  lands, dispatch prompts now instruct workers to keep scratch files under paths containing their
  OWN agent id.
- **Post-merge Quality Checks catch:** three new Serialize structs lacked
  `#[serde(rename_all = "camelCase")]`; fixed uniformly INCLUDING a fourth struct the detector
  missed, detector re-run verbatim locally → 0. Fixtures needed nothing (Rust literals, not JSON).
- **Worktree-isolation lesson:** a resumed worktree worker CANNOT commit in the main checkout
  (harness refuses git ops outside its own worktree) — it delivered the fix as a branch off
  origin/dev's tip and the supervisor fast-forwarded it. Valid pattern for post-merge fixups.
- **UNVERIFIED, deliberately:** the live smoke-run of the harness (cargo run + network to a
  candidate endpoint) — that is the first step of USING the harness, tracked by #662, not part of
  shipping it.

**Backlog:** #662 (umbrella, open by design), #681 (dead second-account auth file — question
asked, awaiting the user's decision).

---

## Rounds v0.4.244 + v0.4.245 SHIPPED (#662 campaign: local endpoint, eval runs, harness fixes), 2026-08-13

**User decisions this arc:** delete the dead marek auth file on prod (done — moved to backups,
invalid_grant loop verified silent after 8 min, #681 closed with evidence) and #662 option 2 —
full local-model path on dev2 now.

**v0.4.244 (PR #686, `a06a1376`):** `ai-eval-build.yml` (workflow_dispatch-only CI build of the
feature-gated binary — dev2 runs prebuilt artifacts, never compiles; the workflow only became
dispatchable after landing on main, GitHub registers workflow_dispatch from the default branch)
+ the dev2 install record: CUDA 13.2 toolkit (driver untouched), llama.cpp sm_120, Qwen3-8B
Q4_K_M, flock GPU wrapper with live-verified refusal paths (5-sample util check — bakerion's
idle resident bursts sub-second every ~13 s and false-refuses single-sample checks).

**Eval results (#662, two live runs):** Qwen3-8B reasoning OFF 2/30; reasoning ON 7/30 —
real 3.5× (finally calls `load_bible_verses`, resolve-then-act chains) but adversarial
self-correction 0/12 unchanged and failures became context-burning retry loops. Verdict on the
ticket: the gap to the ≥98/≥90 bars is STRUCTURAL for this model class at 8 GB. Thinking blocks
verified separated (`reasoning_content`), never in scored content.

**v0.4.245 (PR #689, `f922a5ce`):** the 7 harness defects the two runs exposed, fixed — loud
non-zero seed failures (23/30 cases had vanished behind an exit-0), honest local-file error text,
no compiled-in CI paths, `durationMs`, per-call `finishReason`+reasoning-length capture, stalled
identical-retry-loop detection (review caught an error-classifier precedence bug that would have
false-flagged cross-rule self-correction). Narrow production touch: `run_agent` Ok type widened
for per-turn metadata, SSE JSON byte-identical. Spun out: #687 (real token usage), #688 (boot
noise). Third scratch-collision casualty avoided by per-agent-id scratch paths in dispatch
prompts (airuleset#432).

**Supervisor lesson:** a mid-merge doc conflict where one side documents OLD behavior and the
other the FIXED behavior is not keep-both — the stale commentary loses, and the fixed side's
cross-reference ("see defect fixes below") carries the history.

**Backlog:** #662 (umbrella — next decision point: bigger model won't fit 8 GB; candidates are a
different small model, API-hosted eval, or park), #687, #688.

**v0.4.246 (PR #691, `a741e260`):** #687 — real per-call token usage in ai_eval traces: the
OpenAI-compatible `usage` object flows client → `run_agent` (new `TokenUsage` fold on the same
widened return tuple as the #689 metadata) → traces + `score-l1` report totals; absent provider
usage stays `None`, never a fabricated 0; SSE JSON byte-identical. #688 — the ~880 per-case boot
WARN lines silenced for the eval tool ONLY via ai_eval's own `EnvFilter` (`bin/ai_eval/logging.rs`);
production logging untouched; per-source decision table on the ticket (module demotions for the
bible parser + android-stage launcher line, a narrow `target:` for the NDI probe so state/'s
catch-all module never swallows unrelated warnings). Review found the worker had also corrected
the ticket's own file list by call-graph trace.

**v0.4.247 (PR #692, `a1c8bcd4`):** #690 — clippy job never linted feature-gated code: it ran
default features while the `test` job builds `--all-features`, so the whole ai_eval bin,
mock-integrations and test-helpers were compiled+tested but never linted. Clippy now runs
`--all-features` (matching test's feature set exactly); the one certain pre-existing finding
(`new_without_default` on mock `RequestLog`) fixed in the same PR — explicit `Default`
delegating to `new()` (not derivable: `VecDeque::with_capacity(1024)`). The round's own green
clippy job doubled as the Tier-0-unverifiable-locally proof the reviewer's single 🔵 asked for.

**Live-event feedback (2026-08-13):** two tablet bugs filed from the user's report — #693 (view
jumps / loses the user's scroll position when the operator live-edits verse text mid-sermon) and
#694 (phone with OS rotation lock still 180°-flips on lift/put-down DESPITE the deployed #638 fix
— primary suspect: the #638 counter-rotate watcher itself misfiring from sensor flaps on a locked
viewport). Workers dispatched same turn; #662 measurement round (option-1 evidence slice, second
small model vs the Qwen3-8B baseline) also running.

**v0.4.248 (PR #695, `b96fa814`):** the two live-event tablet bugs, parallel worktree workers,
one CI cycle (Pipeline 31748512844). #693 — the tablet slide list was an unkeyed `collect_view()`
inside a reactive closure, so every `slides.set()` from an operator live edit tore down the whole
scroll subtree and reset `scrollTop`; fix = `SlideList` extracted (`tablet/slide_list.rs`, tablet.rs
down to 792 prod lines) with a keyed `<For>` on stable `slide.id`, reactive-by-id text/mark reads,
`Memo` striping — E2E asserts scrollTop AND marked-card geometry hold ±2px across a live PATCH.
#694 — `screen.orientation` tracks the PHYSICAL sensor even under an OS rotation lock (the lock
only pins the viewport), so lift/put-down flapped through portrait-secondary and flipped the UI;
fix = debounced settled-orientation watcher (~300 ms settle before SET, immediate CLEAR, `.angle`
fallback + resize trigger dropped) — a genuine settled 180° turn (#638) still flips, E2E covers
both sides. #662 rode along as a docs-only playbook slice (drop-in tool-calling is not universal
across model families); the ticket itself stays open on the user's direction decision.

**v0.4.249 (PR #696, 41807ece):**
- #662 evidence phase (ticket stays OPEN): `ai_eval --constrained` single-shot json_schema mode +
  fail-open hardening (strict client-side validation — llama-server #19051 fails open, caught live
  on EuroLLM). Live-found schema bug fixed (loose `required` dropped verse fields → fake 0/30;
  oneOf now mirrors the validator). Full 5-config tools-vs-constrained sweep on #662: constrained
  unlocks non-tool-calling models (EuroLLM/Gemma template artifact confirmed), but content is the
  wall — bible-authoring 0–1/11 in both modes across all four models. Direction decision → user.

**v0.4.260 (#730, llmrot channel):**
- #730 llmrot subscription channel on SNV + PP + dev2 — claudy (dev1) tops up each host's
  local CLIProxyAPI auth pool with live "dying" subscriptions (`list | apply <name> | remove
  <name>`, payload via SSH_ORIGINAL_COMMAND + STDIN, `remove` prints the current on-disk JSON
  back for claudy's auto-reclaim).
- Topology SIMPLIFIED per owner ruling (issue comment 5382188113) vs the gk mirror: NO llmrot
  unix account, NO sudoers, NO /usr/local/sbin — claudy's existing key gets a forced-command
  line in `newlevel`'s authorized_keys and `deploy/llmrot-apply.sh` runs newlevel-owned from
  the deploy dir (auth-dir is newlevel's; root machinery only existed on gk because root owns
  the pool there). A parallel gk-mirror build (llmrot account + sudoers) was superseded by the
  ruling; its one keeper — the proxy.rs auth-scan fix below — was salvaged into this release.
- Reload mechanism DECIDED (live-proven on dev2 binary 7.2.130): CLIProxyAPI's built-in
  fsnotify auth-dir watcher hot-reloads an atomically-written file in ~1s with NO restart —
  zero stage/operator outage, no presenter-server change. (Rejected: internal child restart
  hook; full service restart.)
- Idempotent `deploy/llmrot-provision.sh` (authorized_keys forced-command line + handler
  install); deploy/release workflows re-copy the handler on every deploy.
- Adversarial security review of the channel scripts: findings fixed in-branch; shellcheck
  clean; core clean (no escape/injection/traversal); E2E over the real channel from dev1
  verified on all three destinations (list/apply/remove/rollback/validation).
- proxy.rs auth-scan now counts llmrot-*.json (regression test) so a pool sustained solely by
  channel accounts doesn't wrongly report "not authenticated".
- docs/configuration.md: PRESENTER_AI_API_URL default port fix 8787->18787 + llmrot section.
- Real-account completion -> helper E2E is claudy's live-verify step (claudy#153, "kanál
  LIVE" posted 2026-08-22).

**v0.4.262 (#732, grey NDI play-arrow root-cause fix — 4th recurrence of #448/#478/#568/#637):**
- Root cause proven LIVE on the real stage TV SD1 (Tesla/Skyworth LEAP-S1, Chrome/150 WebView):
  the grey arrow is `-internal-media-controls-overlay-play-button-internal`, a Chrome >=150
  UA-INTERNAL pseudo-element author CSS CANNOT select — so the prior `::-webkit-media-controls*`
  rules (which DO compute display:none on the field engine, verified via CDP) reach only the
  `-webkit-`-named wrapper, never the `-internal-…` glyph. It paints inside a frameless/paused
  `<video data-role="ndi-video">`. That is why every "verified in Chromium" CSS fix left the
  field arrow unchanged. Proven on SD1 that `opacity:0` on the `<video>` ELEMENT removes it.
- Fix: NdiVideo (`ndi_video.rs`) toggles `stage-ndi-video--dormant` (opacity:0, `stage.css`)
  whenever frames are NOT presenting — gated on the EXISTING #500 `ndi_frames_live` signal, so no
  new timer/signal and a 1-frame hiccup can't flicker it. Applies to ALL 3 layouts
  (fullscreen/timer/api) and closes every no-frame window (broadcast off, cold-open WHEP, stalls).
  Element stays MOUNTED (opacity, not display:none/unmount) so WHEP negotiation + autoplay are
  untouched.
- Tests: RED->GREEN `tests/e2e/stage-ndi-hidden-until-frames.spec.ts` (all 3 layouts, opacity via
  getComputedStyle). Review 🔵 hardening: real-decoded-frames reveal assertion added to the
  synthetic reactivate test (e2e-ndi lane) — the exact recurrence lesson (never only hook-driven).
- Adversarial review (Fable tier): 0 crit, 0 warn, 2 sugg. Permanent-black-stage regression ruled
  out three ways (empirical headless probe + code-read + the in-repo #500 cover precedent).
- Rollout: SNV via dev->main (merge 9f226a27) at v0.4.262; PP via GitHub Release v0.4.262
  (deploy-pp GREEN automatically — VA-API check now non-fatal; PP libraries survived the
  0.4.210->0.4.262 migration). Dev verified: timer layout + streamless source -> `<video>` =
  stage-ndi-video--dormant, opacity 0, mounted, zero console errors.
- Ticket stays OPEN until post-fix adb screenshots from the real TVs confirm the arrow is gone
  (PP trap ~05:10 no-stream window; SNV at next power-on).
- Flaky test filed separately (resolume port-drift tests bind configured_port+1 without verifying
  it free — transient CI red, cleared on rerun).

**v0.4.263 (#734 #735 #736 #740 #741 #742 #745 — NDI/Android reliability round; salvage-and-ship after a sibling autopilot session died mid-run):**
- Salvage: a dead sibling fleet's `worktree-agent-a59406c44114c007a` (merge-superset of #740/#741/#742/#745, built on the already-integrated #734/#735/#736 round) was audited, re-validated, adversarially re-reviewed from scratch (its own review claims treated as UNVERIFIED per owner directive), and shipped. Freshness verified: every commit dated 2026-08-23, merge-base = #746 (9f226a27, current post-release base) — not stale; no overlap with #732/#746's presenter-ui stage-component work (salvage touches `android/presenter-stage/` + server `android_stage.rs`, a different subsystem).
- #734 (RED `95c66dc1`→GREEN `9c25badf`): stage watchdog never tears down a healthy running app on an unreadable version; adb install failures logged. Plus E0432 re-export fix `c3ec9cf3`.
- #735 (RED `a6e729f1`→GREEN `39567d88`): AbleSet poll exponential backoff + power-of-two-rate-limited log (was 244k errors/4 days). fn-length refactor `df6f7189`.
- #736 (RED `aa373b51`→GREEN `616d892a`): `pipeline_snapshots` contention WARN power-of-two rate-limited. #741 additionally reduces the root contention.
- #740 (RED `7d12205b`→GREEN `d6268d57`): Android Stage APK signed with a committed stable debug key (`android/presenter-stage/debug.keystore`) so `adb install -r` succeeds across CI builds; `stage_apk_signing_test.sh` pins the cert SHA-256 in CI pre-/post-build.
- #741 (RED `ac2075c6`→GREEN `819b6d5b`, review-fix `d218b816`): WHEP `active` mutex no longer held across the ~8 s streaming-ready wait — reserve→unlock→wait→finalize-under-ownership-recheck, cancellation-safe detached finalize task. Fresh adversarial review verified all 5 concurrency questions in the merged code.
- #742 (`a3719980`): `android_stage.rs` god-file 992→620 prod lines, extracted `android_stage/adb.rs` (400). Pure relocation, verified function-by-function.
- #745 (a: RED `ed8b5f36`→GREEN `bed3e6bf`; c: RED `4b032e66`→GREEN `c507a1a6`; review-fix `38bba629`): NDI activation concurrency — (a) concurrent `activate_video_source` serialized under a server-side `activation_lock`; (c) rebuilt entry carries the supervisor handle forward (no double-watch); (b) descoped with evidence (30 s reconnect ticker IS the backstop — verified in `background_tasks.rs`).
- Fresh-review MUST-FIX (this lane, RED `85484bab`→GREEN `b93b3c2e`): extended the #745(a) `activation_lock` to `deactivate_video_sources` + `delete_video_source` — a teardown could otherwise interleave with an activation's DB-flip→manager-lock window and leave DB-inactive-but-streaming (wrong-source-on-stage on a live church system). Both teardown paths now take the lock; order stays `activation_lock → active`, no deadlock. New RED tests `deactivate_serializes_behind_a_parked_activation`, `delete_serializes_behind_a_parked_activation`.
- Rollout: SNV via dev->main (PR #748, merge `4292e639`) at v0.4.263 (release). Prod verified: healthz `{"version":"0.4.263","channel":"release"}`, operator DOM footer `v0.4.263`, NDI activation path live (reconnect ticker retrying an absent broadcaster, no crash). PP NOT released this round (PP was upgraded to 0.4.262 tonight with the #732 play-arrow fix; no member here is PP-critical). #732/#744/#747 left OPEN.

## #779 — Lower thirds ("menovky", animated name/song plates)
- Core: `StreamElementProps::LowerThird` (look only) + `AnimationPreset`/`NameplateKind`/`NameplateSource` + `Nameplate`/`ActiveNameplate` DTOs + `LiveEvent::StreamNameplate`/`StreamNameplatesChanged` + `validate_lower_third`.
- Persistence: additive migration `m20260918_000002_create_stream_nameplates` (FK cascade, no sync cols) + `stream_nameplate` entity + `repository/stream_nameplates.rs`.
- Server: `NameplateManager` (in-memory active plate + seq-guarded server-side auto-hide, song resolved from the camera-crew snapshot; `NameplateError::EmptySong`→409) + `router/stream_nameplates.rs`.
- Companion: `stream_nameplate_show/_song/_toggle/_hide` commands + `nameplates` message + per-plate/song/active variables + JS dropdown/feedback/presets (module 0.9.2→0.9.3).
- UI: `element_lower_third.rs` (seq-keyed enter/leave, 3 presets) + editor `Menovky` panel (`editor_nameplates.rs`) + `LowerThirdFields` + `nameplate_preview` postMessage. Playwright `stream-nameplates.spec.ts`.
- Playbook: "Lower thirds / nameplates" section added to `.claude/rules/stream-graphics.md`.

## #785 — Timer overlay designable in the stream editor (v0.4.284)

- Core (`presenter-core/stream.rs`): `TextStyle.letter_spacing_em: Option<f32>` (validated -0.2..=1.0), `TextBox` + `Countdown.box: Option<TextBox>` (serde `rename="box"`, `r#box`), `validate_text_box`; `timer.rs` gains shared `format_elapsed`. New consts `STREAM_LETTER_SPACING_MIN/MAX_EM`.
- Seed migration `m20260920_000001_seed_timer_output` (additive, idempotent): output `timer` + active base scene "Timer" + one styled countdown (props built via typed `StreamElementProps`+serde).
- Redirect `/overlays/timer` → 302 `/stream/timer`; deleted SSR `ui/timer_overlay.rs` + CSS + orphaned `ui/utils.rs` + `styles::TIMER_OVERLAY`; repointed timer_panel/surface_nav/home/README links.
- Output renderer: `text_style_css` letter-spacing; `element_countdown` honours `timer_id` (1=countdown_to_start via format_countdown, 2=preach via format_elapsed) + optional `TextBox` rgba() card (`style.rs::text_box_css`); camera_crew consolidated onto core `format_elapsed`.
- Editor output switcher: `StreamEditorCtx.output_slug`+`outputs`; new `stream_editor/output_paths.rs` (slug-aware output-scoped paths + `OutputSelect` + localStorage/`?output=` persistence); all output-scoped paths + WS filters + preview iframe use the selected slug; `text_style_form` letter-spacing field; `element_form` `CountdownBoxFields`.
- Tests: core units (letter-spacing/box validation + wire shape), migration idempotency, persistence round-trip, router (seeded timer def + create 422), E2E `stream-timer-overlay.spec.ts` (redirect+render, switcher edit→save→/stream/timer), anti-flicker moved to `/stream/timer`.
- Playbook: "Timer overlay as a stream output" section in `.claude/rules/stream-graphics.md`; "Output switcher" section + `timer_id` note update in `.claude/rules/stream-editor-ui.md`.

- #921 (v0.4.363): console translation rows = one line, preferred chips (phone 3 / desktop 4) + ▾ list of every translation (`components/translation_list.rs`, `state/bible_translations.rs`); Biblia → Nastavenie „Preferované preklady" (`preferredMain`/`preferredSecondary` in the bible-preferences JSON, saves queued, server PUT under one lock); Study ▾ sheet `s=preklady`. Commits 7656d146, e3a1997b. Tests: host (core preferred, UI rows/queue), router `bible_preferences_keep_the_preferred_translations_of_each_row`, E2E `bible-translation-bar.spec.ts`, `study-translations.spec.ts`. The owner rejected the first (wrapping grid) design before it was pushed.
- #956 (v0.4.379 + v0.4.380, two PRs): every song plate = `presenter_core::song_plate_title` (on-stage presentation title with diacritics, AbleSet name only as fallback, ONE leading 1-4 digit setlist number + space / `.`,`,`,`-`,`–`,`:` + space or letter dropped): on-air plate `resolve_song_texts`, Companion `nameplate_song_name`, Menovky "Pieseň" row (now camera-crew snapshot only; the selected api-ambient snapshot carried another AbleSet song). RED bf5b43b8 -> GREEN e0154b91 (+7e735167 review); RED 6ef7efa4 -> GREEN 7efb9d4d. Tests: show_song_uses_the_presenter_title_without_the_setlist_number, nameplate_song_name_is_the_presenter_title_without_the_setlist_number, the_song_row_shows_the_presenter_title_without_the_setlist_number, only_the_camera_crew_snapshot_feeds_the_song_row, core song_plate::tests. Open follow-up candidate: state/stage.rs::sanitize_song_title (3-digit-only) still feeds stage display / Resolume / Companion song_name.
- #996 (v0.4.399, PR 997, merge 12f243d9): Záložky sheet adds the place being read (`AddHere`, `bookmarks-add`: v= first verse → `scroll::verse_in_view` → 1, gated by `reader::chapter_settled`, folder shown, sheet stays open, list reload, `Write::Create` in the page bookmark queue, off while choosing); verse sheet loses "Pridať záložku" + ▾ `FolderPicker` (dead code + CSS removed); Kopírovať first, `counted_label` ("Kopírovať (3 verše)"). Commits c509500b, 1c106da8 (review fixes: label = saved place, queue, stale comments). Tests: host `an_action_names_the_count_only_for_more_than_one_verse`, `the_add_button_names_the_place_or_waits`; E2E study-bookmarks (top-of-reader place, disabled while the next chapter loads), study-bookmark-folders, study-bookmarks-identity, study-phone-reading, study-navigation (order, copy label 1/3 verses, clipboard 1-3). SNV verified v0.4.399 phone + desktop.
- #1004 plan 1 (v0.4.405, PR 1005, merge 0c8dc0df; commits fea2b8bd + ac14a1b7): release.yml `deploy-pp` = a call of the reusable `deploy-site.yml` (site PP, hardware + library_sync, service_user `presenter`, guest_port 8099 + `vars.PP_GUEST_HOST`, `vaapi_required: false`, stage/sync-peer URL inputs); SSH key + cloudflared token picked per site in the shell, each env var renders only its own site's secret; import-data.yml reads the service user from the running unit; tests `test_deploy_site_workflow.py` PpReleaseTest + PP step list = SNV's. Bundled with the main's pulpit merge d3ffa31b (#852/#999).
- #1048 (v0.4.426, PR 1050, merge c4d849b2; commits a8d3df3c feat, 12489665 review fixes, 2d2a21cd router line, 491101b6 wasm budget +79 kB raw / +19 kB br CI-measured): Bible places in /ui/study — OpenBible geocoding (CC BY 4.0, pinned 7eb18a5e) → `gen_study_places.py` → `data/places/places.json` (1066 places, Slovak stems from SEB/ROH chapters, names only; `--check` in e2e shard 1/3), matcher `presenter_core::bible::places` (chapter then neighbours), chapter `places` + `GET /bible/study/places/{id}`, sheet `s=miesto-<id>` with vendored Leaflet 1.9.4 (on demand) on Esri relief tiles. Tests: core places (11), server places/leaflet/chapter (21 filtered), UI study host (156), generator (14), E2E study-places.spec.ts phone 390 + desktop 1280. SNV verified v0.4.426: 2 Sam 8:1 Meteg-Ammu → sheet ready, map ready (real Esri tiles), clean console, Back closes. Known limit (rule file): verse chips open the dataset (KJV) verse number.
- #1051 (v0.4.428, PR 1055, merge 47a94f78; commits 6eeece3a server, fc4d3dac UI + E2E, edb33d62 review fixes, 91607b3a wasm budget, 6f9f26e8 + cd15aa24 spec order + Show fix, 6a0307ff playbook): Study read-aloud — Soniox TTS `tts-rt-v2`, voice Adrian (owner 08.12), verse by verse → one MP3 per chapter + verse starts, durable cache next to the DB, the sync peer asked first (SNV ↔ PP, never paid twice), monthly character cap, every stored translation (sk/cs/en; NLT none). SNV verified v0.4.428: Ps 117 SEB read live, 147 chars, verse 2 of 2 highlighted, console clean. PP parity: GitHub Release v0.4.428 (09.12).
- #1058 (v0.4.430, PR 1059, merge 808827a4; commits 486011b8 bump, 7b8733bd header + ☰ menu code (2919f515 carried only the text_size.rs removal: a hook-refused `git add`), d394ee2c + 8c00ee2e specs, 815d659a TextSize module split (study.rs hit 1003 lines), 73402e7f review fixes (menu pushed unless a place lies ahead, strip_left_menu), ace62e91 wasm budget CI-measured +18385 raw / +3946 br / +6541 gz): study header = place ▾ · Biblia|Kázne · Záložky · ☰, menu s=menu (text size, Preklady, Čítanie nahlas, Späť/Dopredu/2 places/Celá história, version) per approved mockup; E2E study-menu.spec.ts 390 + 1280. SNV v0.4.430 verified.
- #1056 phone map (v0.4.430, same PR): RED 67343c21 (study-places "the place map is tall enough and its attribution is one line") → GREEN a45fd246 (260 px phone map, one-line attribution). SNV: 260 px, attribution 14 px.
- #522 (v0.4.431, PR 1060, merge c2db7ef3; commit 32371fd9, no-test dependency fix): quick-xml 0.39.4 → 0.42.0, which fixes RUSTSEC-2026-0194/0195. gst-plugin-ndi went 0.15.2 → 0.15.4 (gst-plugin-webrtc/rtp stayed 0.15.2). presenter-bible's own direct `quick-xml = "0.39"` (Strong's lexicon) also had to move. Its API port: `local_name()` is `&str`, `xml10_content()`, `normalized_value(Implicit1_0)`. The full strongs.zip parse was byte-identical before and after, so STUDY_PARSER_VERSION stays 1. Both ignores were removed from deny.toml + .cargo/audit.toml. Lock diff = exactly 2 crates. A stray `cargo update -p quick-xml@0.39.4` had also downgraded 8 windows-sys edges, so the lock was regenerated from HEAD.
- #1061 (v0.4.433, PR 1065, merge 5c0e542f; commits 6c09d1d8 feat, be9555e4 e2e, e8f3bed0 review fixes, 5099a8ab budget): per-control usage log extended from #913 in place — capture listener per kind (click/change/submit/input), one count per gesture (`field_of`/`counted`), typing once per run, `navigator.webdriver` records nothing; migration m20261209_000001 rebuilds `ui_usage` with `kind` in the key + first/last ms (every #913 count kept as click, re-runnable); `GET /ui/usage` adds days/firstDay/lastDay/firstAt/lastAt/kinds; home page roles + inline beacon; 11 controls got their own data-role; `ui-usage.spec.ts` walks pages desktop+phone. wasm budget +2874 raw / +572 br / +2199 gz (wasm-opt 123 delta). Phone-shell query moved to presenter-core.
- #1080 talk summaries in Study (PR #1081, merge 45e901cf, v0.4.442 on SNV): core talk_summary + m20261214 talk_summaries + server job (pinned yt-dlp, ai::client::call_structured, one run per video, daily cap) + Study view=zhrnutie; tests router/talk_summary/tests.rs (9), study-talk-summary.spec.ts (4); live SNV: 5Ct8xlTMhiY → 20 points in 54 s. Fallback (audio + Soniox) left as the ticket's open line. CI caught a Leptos disposed-signal panic (signal write after nav from a task) and the UI size budget.
- #1080 audio fallback + 5 E2E shards (v0.4.443; commits a08c49a9 bump, 0ca9d700 ci 5 shards, 4c48ece3 feat, 46bd771d review fixes, 4a7df39b playbook): measured first on SNV (TED iG9CE55wbtY vs human subtitles: YouTube auto captions 12.0 % WER, Soniox stt-async-v6 8.1 %; 5Ct8xlTMhiY 2 h 17 min from audio = same 20 laws / 25 verses, 174 s, $0.23); no captions + Soniox key → yt-dlp audio (`ba[abr<=80][format_id!*=drc]/ba`, `!is_live`) → Soniox async (upload, poll with 3-error tolerance, read, delete) → core `token_lines` → same model call, `source: audio` shown on the page; >300 min refused. Tests: core audio_transcript (4), speech/tests.rs (7 wiremock), router audio tests (4), study-talk-summary.spec.ts audio + failed transcription. CI: shards 3 → 5 (shard 2/3 hit the 30-min cap, run 49349017779), branch protection swapped at merge.
- selectors spec first-try failure (v0.4.444; commits 4cbf1951 bump, 86770f23 test): 'a start past the end' expected 20 got 16 = the console refusing a pick while the show answer travels (#1025 by design); the spec waited only for the server's active slide. Fix test-only: hold trigger-slide, pin the refusal, release, wait for preview 3:19 + ready. Local 12/12 with --repeat-each=3 --retries=0. Playbook: bible-console.md 'After a show, wait for the PAGE'.
- #1117 places' captions in Slovak (v0.4.460; commits ebd32c27 server, 30cf2f62 UI + E2E, ab89a97d review fixes): `study_text_translations` by source text, `GET/POST …/places/{id}/captions`, one structured call per place; tests `captions_tests.rs` (8), `study_text_translations_tests.rs` (2), study-place-story.spec.ts "the captions of the photos are in Slovak, paid for once" (phone + computer).
- #1118 YouTube's Slovak captions (v0.4.460, same branch; 30cf2f62, ab89a97d): over `postMessage`, no Google script; measured on 9 videos, table on the ticket; tests `state/study_video.rs` (6), study-place-story.spec.ts "a video plays inside the app" and "a video that lists no track …".
- #1208, #1209 an Arena that does not answer (v1.23.2; commits b947575d, cacd0bb8 test, 021af62f): the line of the wall says "Arena na … neodpovedá", a lost text starts the search for a moved Arena at once, and a connection nobody takes is given up (1.5 s) before the time for a text is over (2 s). Seen live at Poprad (its Arena was off) and at Spišská on 31.12.2026.
- #1185 outline of a text (v1.24.0): `TextStyle.outline`, tick "Obrys" in the editor; tests in `stream.rs`, `stream/style.rs`, `router/stream/tests.rs`, `stream-timer-overlay.spec.ts`. Asked by the owner for the countdown of Spišská's intro.
- #1211 the operator's sections stand one beside the other (v1.24.0): `Section::in_a_row` for the bar of a computer and the phone's tabs, the menu Stránky is gone, the study page is among the other pages in Obrazovky. Owner, 31.12.2026: "preco nie su zaradom dalej". Widths 1024 to 2560 px with both kinds of stage layouts in `operator-header-layout.spec.ts`.
- #1219 two distances on one line of the study map (v1.25.1, PR #1220): a longer way goes round a shorter one in an arc; `state/study_ways.rs`. Joined there and back into one line, which #1221 takes back.
- #1221 the routes of the study map say from where to where (v1.26.0): small arrows in place of the lines, there and back two ways, a number for every visit, the km beside their way, a tint for each way; `state/study_ways.rs`, `state/study_arrow.rs`, `overlay_layers` in `era_map.rs`. Owner, 2.1.2027: "male sipocky namiesto ciar".
