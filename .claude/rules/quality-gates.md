---
paths:
  - "crates/**/*.rs"
  - "crates/**/Cargo.toml"
---

# Local quality-gate gotchas (#407 file-size gate, function-length gate)

## `fn_length_check.py` counts EVERY line between a function's `fn` line and its closing
## `}` — INCLUDING a rustfmt-wrapped multi-line signature that carries no braces at all

Widening a function's return type (e.g. a tuple growing a new member) can push rustfmt to
wrap the return type across several lines:

```rust
) -> anyhow::Result<(
    String,
    Vec<ToolAction>,
    Vec<TurnMetadata>,
    Option<TokenUsage>,
)> {
```

None of those wrapped lines contain a `{`/`}`, so they don't affect the checker's BRACE
COUNTING — but the checker's `length = <closing-brace-line> - <fn-line> + 1` still counts
every line in between regardless of content. A 5-line return-type wrap silently costs the
function 5 lines of its budget. This is invisible to `cargo check`/`cargo fmt` — the ONLY
way to catch it before pushing is to actually re-run the checker, scoped to the file you
touched:

```bash
QC_TARGETS="crates/presenter-server/src/ai/agent.rs" python3 scripts/dev/fn_length_check.py .
```

(`QC_TARGETS` is newline-separated relative paths — a single path works fine as shown.) A
function already sitting in the 80-120 "warning" band before your change has NO headroom
left for this — a real incident (#687) pushed `run_agent` from 108 lines (warning) to 128
lines (>120 = HARD FAIL) purely from widening its return tuple + the accumulation logic,
with `cargo fmt --all --check` and `cargo check --workspace --tests` both staying clean the
whole time (neither of them enforces this cap at all).

**Fix pattern (cheap, low-risk, ~14 lines of margin gained in the #687 case):**
1. Extract the new logic into a small, separate, pure helper function — moves those lines
   entirely off the growing function's own budget.
2. Introduce a `pub type FooResult = anyhow::Result<(...)>;` alias for the widened tuple and
   use `-> FooResult` in the signature instead of the tuple written out inline. Collapses
   rustfmt's multi-line wrap down to a single `-> FooResult {` line at the actual function
   signature (the alias declaration itself may still wrap, but `fn_length_check.py`'s regex
   only matches `fn`, never `type`, so an alias's own line count never counts against
   anything).

Re-run `QC_TARGETS=<file> python3 scripts/dev/fn_length_check.py .` after either fix to
confirm the function dropped back under 120 (ideally with real margin, not landing exactly
at 119/120 — a function sitting on the edge has zero room for the next small change).

Same idea applies to the FILE-size gate (`scripts/dev/count_prod_lines.sh`, warn >800, fail
>1000) — check it too when a file was already close to a threshold before your change:

```bash
bash scripts/dev/count_prod_lines.sh crates/presenter-server/src/ai/agent.rs
```

## Run BOTH gates on EVERY touched file — not just the one you think grew (#735)

A change that adds a `match` arm, a loop body, or an `if/else` branch to an *existing* function
grows THAT enclosing function silently — even in a file you were not focused on. #735 restructured
`ableset.rs`'s `run_tracker` poll loop (added a backoff arm + recovery/failure logging) and pushed
it **108 → 142 lines** (> the 120 hard-fail), while attention was on `android_stage.rs`'s file-size
in the SAME batch. `cargo fmt`/`cargo check` never flag it, and it was caught only in code review —
one wasted round-trip that a local check would have prevented. So before pushing, feed **every**
`.rs` file the change touched to `fn_length_check.py` (newline-separated `QC_TARGETS`), not only the
biggest one:

```bash
QC_TARGETS="crates/presenter-server/src/ableset.rs" python3 scripts/dev/fn_length_check.py .
```

Fix by extracting the arm/loop body into a small helper (the same #687 fix pattern above) — e.g.
`run_tracker` dropped back to 89 lines by extracting `log_ableset_recovery` +
`update_active_song_status`.

## A new `pub` item in a `presenter-core` submodule needs an explicit `pub use` in `lib.rs` (E0432)

`presenter-core/src/lib.rs` re-exports each submodule's public API through **explicit `pub use`
lists** (e.g. `pub use android_stage_display::{ AndroidStageDisplay, DEFAULT_LAUNCH_PACKAGE, … };`),
NOT a glob. So a new `pub fn`/`pub enum`/`pub const` you add inside a submodule is reachable as
`crate::submodule::Name` but NOT as `presenter_core::Name` until you ADD it to that `pub use` list.
A downstream `use presenter_core::Name;` then fails `E0432: no `Name` in the root` (#734: `stage_app_install_action`
+ `StageAppInstallAction` added to `android_stage_display.rs` but not re-exported). When you add a
`pub` item to a core submodule that another crate imports, grep the re-export first:

```bash
grep -n 'pub use <submodule>::' crates/presenter-core/src/lib.rs
```

## Shared `dev` under a multi-worker fleet: concurrency cancels in-progress pipelines

`pipeline.yml` has a concurrency group that CANCELS an in-progress `dev` run when a newer push lands.
During active fleet integration (several worktree workers merging different tickets into `dev` within
minutes), a given worker's run is repeatedly `cancelled` (NOT failed) before Test/E2E/deploy-dev run —
so its code never deploys to dev and its E2E never executes, through no fault of the code. Your commits
staying an ancestor of `origin/dev` (`git merge-base --is-ancestor <sha> origin/dev`) confirms the work
is safely integrated; the compile/lint/quality jobs (Clippy/Format/Quality/TypeScript) that DID run
green before the cancel are the real validation of your slice. Do NOT open a `dev→main` PR to force
your slice through — that promotes the whole fleet's in-flight work to prod; the `dev→main` release is
the supervisor's integration decision once `dev` quiesces.

## Widening an enum that some site matches with `if let OneVariant = …` → the payload is SILENTLY dropped (#745)

Adding a variant (or a payload to an existing variant) of an enum is a compile-checked change
ONLY at `match` sites — but an `if let SingleVariant = expr { … }` site COMPILES UNCHANGED and
silently ignores every OTHER variant, so a newly-carried payload is dropped with no error and no
warning. Nothing catches this until a behavioral test
fails — or worse, never, if the dropped payload only matters on a rare path. Real case #745:
`StateCheckOutcome` grew from `Idempotent|Rebuild` to `Idempotent|RebuildDead(Option<JoinHandle>)|
Vacant`; the two production consumers were `if let StateCheckOutcome::Idempotent = check_active_entry(..)`
— both compiled fine and would have dropped the carried supervisor handle, making the whole fix
inert with green tests.

Before widening ANY enum, grep every consumer and convert the relevant `if let <Enum>::` sites to a
TOTAL `match` so the compiler forces you to handle the new/changed variant:

```bash
git grep -nE '(if let|while let|matches!)\s+[A-Za-z0-9_]*::' crates/ | grep <EnumName>
git grep -n '<EnumName>::' crates/ tests/   # every match/construct/consume site
```

## Re-pointing a caller ORPHANS a `pub(crate)` forward → `dead_code` fails `-D warnings` (#768)

When you switch a handler from method A to a new method B (e.g. `/healthz` moved from
`NdiManagerHandle::pipeline_snapshots` to `pipeline_health_snapshots`), the OLD forward method
can lose its last caller and become dead code. A `pub(crate)` (or private) inherent method with
no caller triggers `dead_code`, which `cargo clippy --workspace --all-targets -- -D warnings`
(pipeline.yml) turns into a HARD FAIL. A `pub` method
on a `pub` lib struct is NOT flagged (it's public API), so only the crate-private / `pub(crate)`
forwards bite. After re-pointing ANY caller, grep the old method for remaining callers and DELETE
the forward if it's orphaned:

```bash
grep -rn '\.old_method_name(' crates/    # every remaining call site (exclude the def + internal m./f. forwards)
```

## Over-cap FILE → split via a `foo.rs` + `foo/sub.rs` submodule (#742)

When a `.rs` file nears the >1000-line hard-fail (`count_prod_lines.sh`), extract a cohesive
submodule: keep `foo.rs` and add `mod sub;` + `use sub::*;`, with the moved items at
`foo/sub.rs` (Rust-2021 sibling-dir layout). Make the moved items `pub(super)`; the parent's
`use sub::*;` re-flattens them so EVERY existing call site AND the parent's `#[cfg(test)] mod
tests { use super::*; }` resolve unchanged — a pure relocation with zero behavior change and
no test edits (tests are cap-exempt, so leave them in the parent). `clippy::wildcard_imports`
is already crate-allowed (presenter-server `lib.rs`, `#![allow(...)]`), so `use sub::*;` is
fine. Two traps: (1) recompute the parent's top-level `use` block —
imports only the MOVED code used (e.g. `OsString`, `async_trait`, `Output`, `Command`) become
unused → `-D warnings`; move a test-only one INTO the `#[cfg(test)]` block. (2) a `super::CONST`
back-reference from the submodule works because a child module sees ancestor-private items.
Verify with `count_prod_lines.sh` (both files) + `fn_length_check.py` + `cargo fmt --all --check`.
Real case #742: `android_stage.rs` 992 → 620 by extracting
`android_stage/adb.rs` (397).

## `doc_lazy_continuation`: a wrapped `///` list item MUST indent its continuation lines (#761, #768)

Clippy under `-D warnings` fails on a `///` Markdown list item (`- …`, `* …`, `1. …`) whose wrapped
continuation line is not indented, and also on a prose line that happens to START with `+`/`-`/`*`
after a wrap (reads as a new list item). Two CI cycles were lost this way (ai/mod.rs #761, health.rs
#768). Rule: indent continuation lines of a doc list item by two extra spaces (`///   text`), never
start a wrapped prose line with `+`, `-`, `*` or `N.` — rustfmt does not reflow doc comments.

Same family: a `///` Markdown blockquote (`> …`) must repeat `> ` on EVERY continuation line (clippy
`doc quote line without > marker`), and a `for x in iter { if let Some(y) = x { … } }` loop fails
`manual_flatten` — write `for y in iter.flatten()`. Both surfaced on #768 D3 (run 34769900594).

## `fn_length_check.py` measures code only — generic fns included (#768, fixed 2026-10-14)

Until 2026-10-14 the checker counted `{` / `}` on RAW lines and its `fn_start` regex needed `(`
right after the name. So a brace inside a string, raw string, char literal or comment moved the
count (`"}"` ended a function early and hid a hard fail; `"{oops"` merged it into the next function
for a false >120), and every generic fn (`fn install<F: Fn()>(…)`) was invisible to both gates.
Now it blanks literals and comments with the no-panic gate's lexer (`no_panic_check.mask_source`)
before counting, and `fn_start` accepts `<` or `(` after the name. `test_fn_length_check.py` pins it
(CI Quality step "Test fn-length gate"). The switch surfaced four generic fns as warnings (80–120:
`remap_markers`, `resolve_slide_positions`, `start_health_ticker`, `ndi_watchdog::install`) and no new
hard fails. A file the lexer cannot read falls back to the raw text.

## `cargo fmt --all` at the workspace root does NOT format `crates/presenter-ui` (#768 lane 2)

`crates/presenter-ui` is workspace-EXCLUDED (it is a WASM crate with its own `Cargo.lock`), so
`cargo fmt --all` run at the workspace root never touches it — but CI's **Format** job DOES check
it. A mis-formatted `presenter-ui` file therefore passes every root-run local check and only reds
at CI ~min in, costing a whole cycle (#768 lane 2 lost one exactly this way). Before pushing any
`presenter-ui` change, format + verify it in its OWN directory:

```bash
cd crates/presenter-ui && cargo fmt --check   # run `cargo fmt` first if it reports diffs
```

Run the root `cargo fmt --all --check` too — the two cover disjoint file sets.

## A new method on `presenter_ndi::NdiManager` used by a router handler needs its forward on the seam (#768)

A router handler never calls the real `NdiManager` directly — it goes through the
`NdiManagerHandle` seam in `crates/presenter-server/src/state/ndi_control.rs` (`ndi_manager()`
returns `Option<&NdiManagerHandle>`). So a new `pub async fn` you add to `NdiManager` and call
from a handler needs a matching `pub(crate)` forward on `NdiManagerHandle` covering BOTH arms —
`Real(m)` calls through; `#[cfg(test)] Fake(f)` returns a coherent stand-in (for a typed-error
method, the same error variant the router maps, e.g. `NdiSessionError::SessionNotFound`). Without
the forward you get `E0599: no method named <name> found for &NdiManagerHandle`.

## `clippy.toml` pins `msrv = "1.85.0"` — a std API stabilised AFTER 1.85 fails `incompatible_msrv` (#778)

CI builds with the latest stable toolchain, so a newer std method COMPILES — but clippy's
`incompatible_msrv` (warn, in `clippy::all`) flags any API whose "stable since" is newer than the
pinned msrv, and `-D warnings` turns that into a hard Clippy-job failure.
Real case #778: `usize::is_multiple_of` (stable 1.87) in the font browser-check — caught only by
review. Before using a recently added std method, check its `Stable since` on doc.rust-lang.org
against 1.85; use the older spelling instead (`x % 4 != 0`). The reverse lint
`manual_is_multiple_of` respects the msrv, so the `%` form stays clean. Do not raise the msrv
inside a feature PR.

## E2E TypeScript type check from a worktree

CI job "TypeScript Type Check" runs locally too. A `.claude/worktrees/agent-*` checkout has no `node_modules`; use the main checkout's:
`node ../../../node_modules/typescript/bin/tsc --noEmit -p tsconfig.json` from the worktree root.

## Dropping a dependency: refresh the lockfile with `cargo metadata --offline` (#832)

When a change leaves a crate dependency unused (e.g. `gloo-storage` in `presenter-ui` after
`state/session.rs` moved to `web_sys::Storage`), remove it from `Cargo.toml` in the same PR and
refresh that crate's `Cargo.lock` WITHOUT compiling:

```bash
cd crates/presenter-ui && cargo metadata --format-version 1 --offline > /dev/null
```

It rewrites the lock (the removed package, its now-orphaned entries, and the current
`presenter-core` path version — the UI lock lags it) and needs no network. CI builds the UI
without `--locked`, so a stale lock would not fail it, but leave no dead dependency behind.

## Only `tests.rs` / `tests/*.rs` are file-size exempt — a sibling `foo_tests.rs` is NOT (#830)

`quality-check.sh`'s `EXEMPT_FILESIZE_PATTERNS` are `*/presenter-migration/src/*.rs`,
`**/tests.rs` and `**/tests/*.rs`. A sibling test file declared `#[cfg(test)] mod foo_tests;`
(e.g. `repository/stream_tests.rs`) has no INLINE `#[cfg(test)] mod … {` boundary, so
`count_prod_lines.sh` counts EVERY line as production and the 1000-line hard-fail applies.
`stream_tests.rs` reached 1003 lines with two #830 tests and would have failed the Quality job.
Before adding tests to a `*_tests.rs` file, run `bash scripts/dev/count_prod_lines.sh <file>`.
Near the cap, put the new tests in their own `<area>_tests.rs`: import the shared helpers via
`use super::<sibling>_tests::{repo, …};` after making them `pub(super)`, and register it with
`#[cfg(test)] mod <area>_tests;` in the parent.

## `state::ndi_control` is a PRIVATE module — Fake-NDI tests live under `state/` (E0603)

`state/mod.rs` declares `mod ndi_control;` (not `pub(crate)`), so `FakeNdiControl`,
`NdiManagerHandle` and `StartOutcome` are `pub(crate)` items inside a module only `state` and its
descendants can name. A test in `router/tests.rs` that writes `use crate::state::ndi_control::…`
fails `E0603: module ndi_control is private`. Put a
Fake-backed test (e.g. a `/healthz` assertion that needs `set_snapshots_unreadable`) in
`state/tests.rs` or a `state/*` test module (`use super::ndi_control::…`) and drive the router
from there with `crate::router::build_router(state.clone())` — the existing validate-mode
`/healthz` test does exactly this.

## `FuturesUnordered::push` takes `&self`: drop the `mut` when the loop stops polling (#841)

`let mut futures = FuturesUnordered::new();` needs `mut` only for `futures.next().await`
(`StreamExt::next` takes `&mut self`); `push` takes `&self`. Replacing the `while let Some(..) =
futures.next().await` loop with `futures.collect()` / a helper that takes the stream by value
leaves the `mut` unused, and `-D warnings` fails Clippy on `unused_mut` (#841 lost a cycle on five
such bindings). Also drop the now-unused `StreamExt` import from that file.

## No `unwrap()` / `expect()` / `panic!` in PRODUCTION code is a real CI gate (quality-check.sh section 10)

CLAUDE.md "Banned Patterns" was unenforced for months: section 10's `rg` pattern did not parse
(unclosed group), `rg` exited 2 and the `if` was false. It is now `scripts/dev/no_panic_check.py`
(a lexer + module-tree walk — a flat regex would flag every inline `#[cfg(test)] mod tests`), with
a seeded self-test `scripts/dev/test_no_panic_check.py` run by the CI Quality job. Run both locally
(no compile needed): `python3 scripts/dev/no_panic_check.py .` and
`python3 -m unittest discover -s scripts/dev -p 'test_no_panic_check.py'`.

- **Exempt (documented in the script header):** `crates/presenter-ui` (WASM), `tests/` `benches/`
  `examples/` dirs, `tests.rs`, `src/bin/**`, files declared by a parent's `#[cfg(test)] mod x;`
  (also every `*_tests.rs` sibling and everything below that module's dir), `mock_integrations/`
  and `feature = "test-helpers"` / `"mock-integrations"` items, `#[test]` fns, everything after a
  top-level inline `#[cfg(test)] mod x { .. }`, and any other `#[cfg(test)]` item (fn / impl / use /
  field / match arm). `#[cfg(not(test))]` and `#[cfg(any(test, feature = "x"))]` are production.
- **Only `.unwrap()`, `.expect(` and `panic!(`** are matched; `unwrap_or*`, `unwrap_err`,
  `expect_err`, comments and string literals never are.
- **Fix, don't escape:** return the error (`?`, `map_err` into the handler's error type) or log +
  degrade (the NDI finder thread: a refused spawn leaves the list never-scanned = the #546 "blind"
  state). A truly infallible site may carry a trailing `// allow-panic: <non-empty reason>` on the
  SAME line; reviewers should challenge every one. A `SlideText::new("").unwrap()`-style
  "can't fail" fallback is the cue to use the infallible constructor
  (`SlideText::from_stored_unchecked("")`) instead.
- **Changing a fn that returns `Response` to `Result<Response, AppError>`** (as `ndi_whep.rs`
  `into_response` did) means every caller's `Ok(f(..))` tail becomes `f(..)`.


## Run `quality-check.sh` with `< /dev/null` from a non-terminal shell

Section "playwright show-report" runs `rg` with only `-g` globs and no path. With no terminal on
stdin, `rg` searches stdin instead of the tree and waits forever (a background agent shell hung
10+ minutes on it, 2026-11-05). CI has a closed stdin, so it never hangs there:
`./scripts/dev/quality-check.sh --strict --against origin/main < /dev/null`.

## `ld.lld` crashes linking a gst plugin cdylib after a killed build (#939)

Killing a `cargo test` mid-build (e.g. to restart with new sources) can leave the
`gst-plugin-rtp` / `gst-plugin-webrtc` cdylib inputs broken: the next build fails with
`linking with clang failed` — `version script assignment ... symbol not defined` or an
`ld.lld` stack dump in `MergeInputSection::splitNonStrings`. It is not your change. Fix:
`cargo clean -p gst-plugin-rtp -p gst-plugin-webrtc`, then rebuild (on a loaded shared box
add `-j 4`). Prefer letting a stale build finish over killing it.

## The Quality job's test-integrity gate counts assertions IN the `#[test]` fn (#852 C3-1)

`quality-check.sh` fails a test fn with NO `assert*!` of its own — asserts inside a shared helper
(`fn round_trip(..) { assert_eq!(..) }` called from the test) do not count, and fewer than ~1 assert
per 20 lines is a warning. Run 44702639646 lost a cycle on four wire tests written that way. Keep
helpers pure (`encode` / `decode` returning values) and assert in the test itself; run
`./scripts/dev/quality-check.sh --strict --against origin/main < /dev/null` before the push — the
Tier-0 scripts alone (fn-length, line count, no-panic) do not run this check.

## An `rg` without a path reads an inherited stdin

When stdin is a pipe or socket (as under an agent's shell), `rg` without a path searches it and waits
forever if it never closes: on 30.11.2026 `quality-check.sh` hung for 10 min with an empty log. The
script now starts with `exec </dev/null` (`test_quality_check_stdin.py`). In any other script give `rg`
a path. The gate takes about 10 s: a run much longer than that is stuck, so look at its child
processes. Never chain `git push` behind it with `;`: a failed gate must stop the push.

## `quality-check.sh --against` checks COMMITTED files only (#1058)

Its file list is `git diff --name-only "$BASE_REF"...HEAD`: a change still in the working tree is
not checked at all, and the gate says exit 0. #1058 pushed `state/study.rs` at 1003 lines (hard
cap 1000) after a green local run made before the code was committed, and lost a CI cycle.
Commit first, then run the gate, then push. Also check `git show --stat HEAD` after a commit
whose command was refused by a hook: the `git add` in the refused command never ran, so a retry
of `git commit` alone commits only what was staged before.

## Server lib tests on dev2: the low-memory profile (#1089)

`cargo test -p presenter-server --lib` is SIGKILLed on dev2 (the 15 GB cgroup it shares with the
GitHub runners) while rustc builds the test crate with `debuginfo=2` (`[profile.test]`). This one
fits (~20 min cold, a filter after `--`):

```bash
CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_OPT_LEVEL=0 CARGO_TARGET_DIR=target/lowmem \
  cargo test -p presenter-server --lib -j 2 -- place_story story_tests
```

Its own target dir keeps the normal one untouched; `rm -rf target/lowmem` afterwards (~4 GB).
`CARGO_PROFILE_DEV_DEBUG` does NOT reach the test build (the test profile has its own `debug`).


## Server tests on dev2: one capped build at a time (#1095)

dev2 is shared and the whole user slice has ~6.6 GB. An uncapped `cargo test -p presenter-server`
made the kernel kill another project's CI runner (19.12.2026). Run it in a capped scope with the
low-memory profile, in a target dir of its own, and never two heavy builds at once:

```bash
CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_TEST_OPT_LEVEL=0 CARGO_TARGET_DIR=<scratchpad>/lowmem \
  systemd-run --user --scope -q -p MemoryMax=4500M -p MemorySwapMax=1G \
  cargo test -p presenter-server --lib -j 4 -- <filter>
```

Two worktrees (a RED one and the checkout) sharing that target dir reuse each other's path crates:
`E0560 … has no field` on code that is right. `touch` the changed sources before the second build.
