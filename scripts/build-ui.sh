#!/usr/bin/env bash
# The interface: one WASM program for each kind of device (#1142), listed in
# crates/presenter-ui/programs.json, all into one crates/presenter-ui/dist. The
# server embeds it and sends <program>.html (router/wasm_ui.rs).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
UI_DIR="$PROJECT_ROOT/crates/presenter-ui"
CHECKS="$PROJECT_ROOT/scripts/ci"

for tool in trunk esbuild wasm-opt brotli pigz; do
  command -v "$tool" >/dev/null || { echo "ERROR: $tool is not installed" >&2; exit 1; }
done

cd "$UI_DIR"
rm -rf .build dist
mkdir -p .build dist
mapfile -t programs < <(python3 "$CHECKS/ui_programs.py" .)
[ "${#programs[@]}" -gt 0 ] || { echo "ERROR: no program in programs.json" >&2; exit 1; }

# Step 1: Build WASM targeting Safari 12 (iOS 12) compatibility.
# Uses nightly + -Zbuild-std (via .cargo/config.toml) to recompile std with
# target-cpu=mvp, disabling post-MVP WASM features (bulk-memory, sign-ext,
# nontrapping-fptoint) that Safari 12 cannot execute.
# All programs in one cargo call: the shared code is compiled once and the links
# run side by side. Trunk then finds them built.
export RUSTUP_TOOLCHAIN=nightly
echo "==> Compiling ${#programs[@]} programs (MVP WASM for Safari 12)..."
cargo build --release --target wasm32-unknown-unknown --bins

# One program's page and files, from Trunk to what Safari 12 can run.
finish_program() {
  local program="$1" part=".build/$1"
  local page="$part/$program.html"
  echo "==> $program: page, JS and stylesheet..."
  trunk build --release --dist "$part" --html-output "$program.html" ".build/pages/$program.html"

  # Step 2: Transpile JS glue code to ES2017 (Safari 12 compatible syntax).
  # `--supported:import-meta=true` overrides the es2017 default (#533): the
  # trunk-generated wasm loader resolves the .wasm URL via
  # `new URL('...wasm', import.meta.url)`, and the module IS loaded as an ES
  # module at runtime (Safari 12.1+/iOS 12.2+, our actual target, supports
  # import.meta), so esbuild must NOT down-level import.meta to `{}` — doing so
  # empties the URL base and can break wasm loading. We keep every other es2017
  # syntax down-level; only import.meta is declared runtime-supported.
  local esbuild_out
  esbuild_out=$(esbuild "$part/$program"-*.js \
    --target=es2017 \
    --supported:import-meta=true \
    --outdir="$part" \
    --allow-overwrite 2>&1)
  echo "$esbuild_out"
  # Regression guard (#533): the empty-import-meta warning must not reappear — it
  # means the wasm URL base was silently emptied. Fail the build if it does.
  if grep -q 'empty-import-meta' <<<"$esbuild_out"; then
    echo "ERROR: esbuild emptied import.meta (#533 regression) — wasm URL base broken." >&2
    exit 1
  fi
  # The same in positive form: the loader MUST still resolve its URL via
  # import.meta.url, also when a future esbuild/trunk prints no warning.
  if ! grep -q 'import\.meta\.url' "$part/$program"-*.js; then
    echo "ERROR: the wasm loader of $program lost import.meta.url (#533 regression) — wasm URL base broken." >&2
    exit 1
  fi

  # Step 3: Patch the page for Safari 12.
  # - Wrap top-level await (ES2022) in async IIFE, keeping static import at top
  # - Remove SRI integrity attrs (hash mismatch after esbuild; filenames are hashed)
  # - Remove modulepreload/preload hints (unsupported or buggy in Safari 12)
  sed -i "/^import init/a (async () => {" "$page"
  # Only Trunk's module loader: the inline #990 boot guard has its own </script>.
  sed -i '/<script type="module">/,/<\/script>/ s|</script>|})();</script>|' "$page"
  # Both halves of the wrap must have landed exactly once, or the page has a
  # syntax error (and the #990 guard would turn that into endless reloads).
  if [ "$(grep -c '^(async () => {$' "$page")" != 1 ] || [ "$(grep -c '})();</script>' "$page")" != 1 ]; then
    echo "ERROR: Safari-12 loader wrap of $program did not apply exactly once — did Trunk change its <script type=\"module\"> output?" >&2
    exit 1
  fi
  sed -i 's| integrity="sha384-[A-Za-z0-9+/=]*"||g' "$page"
  sed -i 's| crossorigin="anonymous"||g' "$page"
  sed -i '/<link rel="modulepreload"/d' "$page"
  sed -i '/<link rel="preload"/d' "$page"

  # Step 3b (#850 S8): one stylesheet, in the page's order. On LAN http six
  # connections per host made fifteen of them three rounds before the wasm started.
  python3 "$CHECKS/bundle_ui_css.py" "$page"

  # Step 4 (#850 B1c): shrink the WASM. -Oz with ONLY the MVP features plus
  # mutable globals (the Safari 12 target of .cargo/config.toml); wasm-opt
  # validates the module against that feature set, so a post-MVP instruction
  # fails the build here instead of breaking iOS 12 at runtime.
  # --converge repeats the passes until the module stops shrinking: measured
  # with binaryen 123 it takes 0.9 % off the gzip size (#999 C1).
  local wasm
  wasm=$(echo "$part/$program"-*_bg.wasm)
  wasm-opt -Oz --converge --mvp-features --enable-mutable-globals "$wasm" -o "$wasm.opt"
  mv "$wasm.opt" "$wasm"
  # The fonts and the copied script are the same in every part.
  cp -r "$part/." dist/
}

wasm-opt --version
for program in "${programs[@]}"; do
  finish_program "$program"
done

# A sheet left out of programs.json shows up as an ugly page and nowhere else.
echo "==> Checking the stylesheets of every program..."
python3 "$CHECKS/check_ui_styles.py" . dist

# Step 5 (#850 B1c): precompressed siblings; the server sends the one the
# client accepts (router/wasm_ui.rs) instead of compressing per request.
# pigz -11 = zopfli: gzip-compatible, the LAN phone's wasm is 5 % smaller (#850 S8).
echo "==> Precompressing assets (brotli -q 11, pigz -11)..."
for asset in dist/*.wasm dist/*.js dist/*.css; do
  brotli -q 11 -f -k "$asset"
  pigz -11 -n -f -k "$asset"
done

echo "==> UI build complete."
