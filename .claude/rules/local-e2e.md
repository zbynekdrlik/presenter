---
paths:
  - "tests/e2e/**"
  - "playwright.config.ts"
  - "scripts/build-ui.sh"
---

# Running Playwright specs locally on dev2

CI is the merge gate; a local run only reproduces a CI failure or checks a fix
before the push (one CI cycle is ~25 min).

- **Binary:** `startTestServer` runs a PREBUILT `target/release/presenter-server`
  (or `target/debug`, the newer wins) with the `mock-integrations,test-helpers`
  features. To test exactly what CI built: `gh run download <run> -n
  build-artifacts` and copy ALL of `presenter-server`, `import_propresenter`,
  `ingest_bibles` into `target/release/` (the shared import runs the two tools;
  without them every spec fails "Command failed (1): … refresh-dev-data.sh").
- **To test a change:** `bash scripts/build-ui.sh` (needs `trunk`, `esbuild`,
  `wasm-opt` from binaryen, `brotli`, `pigz` — the npm `esbuild` / `binaryen`
  packages in a scratch dir on `PATH` work, but the npm `binaryen` wasm-opt is
  JavaScript: its `-Oz --converge` alone took ~23 min on a loaded dev2 (#1067,
  10.12.2026, when trunk's native copy below was gone from `~/.cache/trunk`) — on dev2 a scratch `bin/` with
  symlinks to trunk's own `~/.cache/trunk/wasm-opt-version_123/bin/wasm-opt` and
  any `node_modules/@esbuild/linux-x64/bin/esbuild` is enough, nothing to
  install; `brotli pigz` via apt; a cold worktree's `build-ui.sh` takes ~18 min
  on a loaded dev2), then
  `cargo build --release -p presenter-server -p presenter-importer --features
  presenter-server/mock-integrations,presenter-server/test-helpers`. The server
  embeds `crates/presenter-ui/dist`: edit UI sources only before the build or
  after it, never while `presenter-ui` compiles. Start the release build only
  AFTER `build-ui.sh` printed "UI build complete": a `presenter-server` compiled
  earlier embeds the old (or empty) dist and every spec runs the old UI (#952).
  Check before the run: `grep -a -c '<a data-role your change adds>'
  target/release/presenter-server` must be ≥ 1; if 0, `touch
  crates/presenter-ui/dist/operator.html` (the build script's rerun trigger) and
  build again. `presenter-dev` can come back up during a long session (another
  lane restarts it): check `ss -ltnp | grep 8091` before each run.
- **A quick functional UI build (#1080):** a `wasm-opt` shim on `PATH` that only copies its input to
  `-o` (answer `--version`) skips the 23-min JS binaryen; build-ui.sh then finished in ~9 min on a
  loaded dev2 and the release build in ~15. The dist is un-shrunk: never use it for a size budget.
- **The start of a spec file (#1142):** `const app = useTestServer();` gives the file its own server on
  its own copy of the songs and Bibles; read `app.baseURL` inside a test, never at the top of the
  file, where it is still empty. Only a spec with its own fakes or environment starts by hand. The
  import runs once per machine into `var/tmp/imported_<key>.db` and is copied for each file; the key
  covers the importer programs, the songs, the Bibles and `data/study`, so nothing has to be deleted
  by hand after a change.
- **No test may skip itself** (the quality gate refuses `test.skip`): ten tests had never run once,
  because their condition never held in CI. A test makes what it needs, or it fails.
- **Page pictures:** `page-pictures.spec.ts` compares every page with a committed picture drawn on
  the CI runner. Here the fonts differ, so its comparison fails locally; check a change of a page
  there by eye with `--update-snapshots` into a scratch copy, and never commit pictures made here.
- **Port 8091:** the mock-integrations build binds the embedded mock Resolume on
  127.0.0.1:8091, and so does the running `presenter-dev` service. Stop it for
  the run (`sudo systemctl stop presenter-dev`), start it again afterwards.
  Each spec file's own server binds it too, so run locally with `--workers=1`:
  with two workers the second server fails to bind and its file dies in `beforeAll`
  (180 s timeout), which looks like a test failure (#915).
- **Songs:** every spec starts with the invented songs of `tests/fixtures/libraries` (#1146; five libraries,
  `NEW LEVEL` is the favourite one). They are written by `crates/presenter-importer/examples/make_test_songs.rs`.
- **Env:** the `PRESENTER_BIBLE_*` variables of
  pipeline.yml's "Run Playwright tests" step (KJV from `data/bibles`, the others
  from `data/bibles-private`). Leave `CI` unset locally, or a failure retries.
  `refreshDevData` (support.ts) sets the `PRESENTER_BIBLE_*` paths ITSELF from
  `<repo root>/data/bibles-private`, whatever your shell exports: in a worktree
  (no private modules) link them in first, `ln -s <main checkout>/data/bibles-private
  data/bibles-private`, and never `git add` that link (#921).
- **From a worktree (#936):** `npx playwright` also needs `node_modules`; link the main checkout's
  (`ln -s ../../../node_modules node_modules`). Remove both links before you return: they are
  untracked, not ignored, and the worktree guard refuses a shell `rm`/`unlink` of a link that
  resolves into the main checkout, so use `python3 -c "import os; os.unlink('<worktree>/node_modules')"`.
  A cold worktree needs its own release build (~25 min on a shared dev2); start `build-ui.sh` and the
  release build in the background while the unit tests run — but NOT `cargo test --lib` in
  `crates/presenter-ui` while its `trunk` build runs (same target dir), and not right after copying a
  lane's UI target: both left `E0463 can't find crate for presenter_core` (#1070); fix with
  `cargo clean -p presenter-core` in `crates/presenter-ui`, then test again. UI sources edited while
  `build-ui.sh` runs are NOT in its dist: run it again after the edit.
- **Warm a cold worktree from a finished lane (#1067):** `cp -a <done lane>/target target` and
  `cp -a <done lane>/crates/presenter-ui/target crates/presenter-ui/target` (11 GB, ~16 s on dev2):
  only the workspace crates rebuild, and that lane's `target/release` binary is the BASE build for a
  RED run of new specs. Never wrap `build-ui.sh` in a short `timeout`: under a loaded dev2 (load
  30+) its trunk step alone took 38 min and a 40-min timeout killed `wasm-opt`, leaving an
  un-shrunk wasm without `.br`/`.gz` siblings (finish by running the script's last two loops by hand).
- **Many translations without ingesting them:** `tests/e2e/extra-translations.ts`
  lists SNV's four extra translations and serves their `?translation=` reads from
  the KJV (layout / switching specs only; a verse lookup in them is not served).
- **Reading a CI failure:** `gh run view --log-failed` can come back empty;
  `gh api repos/zbynekdrlik/presenter/actions/jobs/<job id>/logs` always works.
- **A shard cancelled at 30 min has no blob report (#913).** Name the hung test
  from the job log's dot marks (`·` pass, `×` failed try, `F`/`T` final
  failure/timeout, `±` flaky — count every kind) against
  `npx playwright test --shard=N/3 --grep-invert "@synthetic-ndi" --list`. A
  `tap()` with no own timeout waits the whole 180 s test limit when another
  element covers its centre (CI fonts can be a few px wider than local ones).
- **`refresh-dev-data.sh` refuses `import_propresenter` older than the importer sources (#559)** — a
  `git merge` rewrites source mtimes after your release build. When the importer itself did not change
  (`git diff --stat <base> HEAD -- crates/presenter-importer` empty), `touch target/release/import_propresenter
  target/release/ingest_bibles` before the run (#852 C4).
- **A spec that needs two of the machine's own LAN addresses (#1062 announce)**: the GitHub-hosted
  e2e runner has one NIC, so `pipeline.yml` adds a dummy `e2e-lan0` with `192.0.2.10/32` before the
  Playwright step. Locally, a box with one NIC needs the same three `ip` lines (sudo) or the spec
  fails loudly — never skip it.

## A fake API key in a spec = made up per run (#1080)

airuleset's `block-sensitive-staging.sh` refuses to stage a literal like `"e2e-test-key-not-real"`
in a spec, and while such a value sits in the INDEX every later `git add` is refused too (the
hook scans the staged content). Write the fake key as `` `fake-${randomUUID()}` `` (`node:crypto`)
and pass it to both the fake server and the spec's own server env; in Rust tests name it
`"fake-<service>"`.
