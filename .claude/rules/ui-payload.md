---
paths:
  - "scripts/build-ui.sh"
  - "scripts/ci/bundle_ui_css.py"
  - "crates/presenter-server/src/router/wasm_ui.rs"
  - "crates/presenter-ui/Cargo.toml"
  - "crates/presenter-ui/.cargo/config.toml"
  - "crates/presenter-ui/page.html"
  - "crates/presenter-ui/programs.json"
  - "crates/presenter-ui/src/bin/*.rs"
  - "scripts/ci/ui_programs.py"
  - "scripts/ci/check_ui_styles.py"
  - "tests/e2e/programs.spec.ts"
  - "scripts/ci/check_ui_size_budget.py"
  - "scripts/ci/ui_size_budget.json"
  - ".github/workflows/ui-perf.yml"
  - "tests/e2e/phone-payload.spec.ts"
  - "tests/e2e/perf-phone.spec.ts"
---

# What a phone downloads (#850 B1c)

- **One program for each kind of device (#1142).** `programs.json` names the seven programs with their style
  sheets, `src/bin/<program>.rs` says which pages it has, `router/wasm_ui.rs` (`Program`) which address gets
  which one. A page therefore downloads only its own kind; a link to a page of another program must be a real
  page load (`<a href>`), never a change of the address inside the page. `page.html` is the page of all of them.
- **A style sheet missing in `programs.json` shows only as an ugly page.** `check_ui_styles.py` runs in the
  build: a class of several words the program sets (`scene-name`, never `empty`), a variable or an animation
  whose sheet is not listed fails it, and so does a rule for bare elements (`input {}`) outside `base.css`: such
  a rule reaches every page or it is a bug (the 16 px of the touch fields were lost on six programs that way).
- **`scripts/build-ui.sh` shrinks and precompresses.** `wasm-opt -Oz --mvp-features
  --enable-mutable-globals` (binaryen from apt): its feature validation is the Safari 12 gate,
  so never add a feature flag to it, and never move it into Trunk (`data-wasm-opt` stays `0`).
  Then `brotli -q 11` + `pigz -11 -n` (zopfli, 5 % under `gzip -9`) siblings for every `.wasm` /
  `.js` / `.css`. `binaryen`, `brotli` and `pigz` are in the "Install system dependencies" step of
  the build job in pipeline, deploy and release (no second `apt-get update`, a stalled mirror has hung that step several times).
- **One stylesheet for each program (#850 S8).** `scripts/ci/bundle_ui_css.py` joins the files
  the program's page links, in the order of `programs.json`, after Trunk and before the precompression, so the
  sources stay separate and a new file is only a new name there. An unclosed rule or comment in a source fails the
  build (it would swallow the next file). The wasm is fetched after the JS (no preload: Safari 12),
  so every stylesheet round delays it on LAN http.
- **`page.html` carries one inline script, the #990 boot guard** (ES5, ~1.5 kB, reload on a failed or
  stuck start; `stage-live-sync.md` section 6). Keep it tiny and dependency-free; `build-ui.sh`'s `})();`
  patch is scoped to the `<script type="module">` block so it never touches the guard's `</script>`.
- **The size profile is in `crates/presenter-ui/.cargo/config.toml`, not the crate's `Cargo.toml`.**
  A config `[profile]` beats a manifest `[profile]`, and the root `.cargo/config.toml` merges into
  this build by directory ancestry, so `opt-level = "z"` in the manifest is silently ignored
  (probed: `opt-level=3`, `lto=thin`). The nearer config wins.
- **`router/wasm_ui.rs` only picks**: `.br` → `.gz` → the file by Accept-Encoding (an explicit
  entry beats `*`, `q=0` refuses), `Content-Encoding` + `Vary: accept-encoding`. Never a runtime
  `CompressionLayer` (6 MB per cold load on the N100).
- **Chrome offers brotli only on HTTPS and on loopback.** A phone on the LAN (plain http) gets the
  gzip sibling, the public host gets brotli, the E2E server (127.0.0.1) gets brotli. A LAN answer
  of `gzip` is correct, not a bug; `curl -H 'Accept-Encoding: br'` proves the `.br` branch.
- **`wasm-opt -Oz --converge`** (#999 C1): measured on dev2 (binaryen 123, both settings on one trunk
  wasm) raw 6 422 386 → 6 415 357, gzip 2 095 926 → 2 076 667, 19 s more; CI's binaryen is another version. Never
  `--low-memory-unused` (another 13 kB of gzip): it assumes addresses below 1024 are unused, which
  Rust does not promise.
- **Size budget:** `check_ui_size_budget.py` in the build job counts raw, brotli and gzip;
  `ui_size_budget.json` has a line for each program, the first measurement + 3 %. Raising one is a
  reviewed edit with the measured numbers in the commit body. Shared code counts in all seven.
  A raise is a local DELTA measured with the SAME wasm-opt as the base it is added to (dev2 has trunk's
  `~/.cache/trunk/wasm-opt-version_123` and an npm binaryen 132; the two differ by ~17 kB raw on the same
  wasm) — #852 C4 measured both: name the version in the commit.
  **Keep ≥ 3 kB brotli headroom** (#1089): `brotli -q 11` swings by kB between near-identical wasms
  (one changed string: raw −241, gz −8, br +2 884), so a raise of measurement + 500 B br fails the next
  build; raw + 2 000 and gz + 1 000 move with the code.
- **Timing:** `@perf-phone` never runs per PR: `chromium` excludes it and its own `perf-phone`
  project exists only with `PERF_BASE_URL` set. `--retries=0`, a retry could pass a missed budget.
  `ui-perf.yml` measures a running instance on demand: after a payload or console release, SNV
  LAN at 3500 ms and the public host at 3000 ms (spec S8).
- **A timing spec never reads through `expect(...)`:** its retries wait 100, 250, 500, 1000 ms, so
  the number can land up to 500 ms after the page was ready (S8: 3040 to 3502 ms on one build).
  `page.waitForSelector` with a selector that holds the whole condition has no such gap.
- **What delays the console, measured by holding a request 3 s:** `/libraries/summary`, `/playlists`
  and `/libraries/favorites` change nothing, so deferring them saves nothing. Hold a request before
  designing a saving (`perf-hold` idea: `page.route`, 5 runs, median).

## Measuring a change against the budget locally (#944)

A local `build-ui.sh` is NOT comparable with CI's numbers: dev2's nightly (rustc 1.96.0-nightly
2026-03-29) builds the same tree ~64 kB raw / ~17 kB br LARGER than CI (main efced913: CI
5 727 835 raw vs local 5 792 250), so a local `check_ui_size_budget.py` fails on an untouched
tree. Measure the DELTA instead: build the parent commit locally
(`git checkout <parent> -- crates/presenter-ui/src crates/presenter-ui/styles`, build, read the
JSON line, `git checkout HEAD -- crates/presenter-ui/src crates/presenter-ui/styles`), build the
change, and add the difference to the CI build job's "check_ui_size_budget" line. A generic
`#[component]` over a closure type is monomorphised per caller; plain `Copy` props keep a shared
component one copy.
