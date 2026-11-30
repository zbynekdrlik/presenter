#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
UI_DIR="$PROJECT_ROOT/crates/presenter-ui"

cd "$UI_DIR"

# Step 1: Build WASM targeting Safari 12 (iOS 12) compatibility.
# Uses nightly + -Zbuild-std (via .cargo/config.toml) to recompile std with
# target-cpu=mvp, disabling post-MVP WASM features (bulk-memory, sign-ext,
# nontrapping-fptoint) that Safari 12 cannot execute.
echo "==> Building WASM UI with Trunk (MVP WASM for Safari 12)..."
RUSTUP_TOOLCHAIN=nightly trunk build --release

# Step 2: Transpile JS glue code to ES2017 (Safari 12 compatible syntax).
# `--supported:import-meta=true` overrides the es2017 default (#533): the
# trunk-generated wasm loader resolves the .wasm URL via
# `new URL('...wasm', import.meta.url)`, and the module IS loaded as an ES
# module at runtime (Safari 12.1+/iOS 12.2+, our actual target, supports
# import.meta), so esbuild must NOT down-level import.meta to `{}` — doing so
# empties the URL base and can break wasm loading. We keep every other es2017
# syntax down-level; only import.meta is declared runtime-supported.
echo "==> Transpiling JS for Safari 12..."
esbuild_out=$(esbuild dist/presenter-ui-*.js \
  --target=es2017 \
  --supported:import-meta=true \
  --outdir=dist/ \
  --allow-overwrite 2>&1)
echo "$esbuild_out"
# Regression guard (#533): the empty-import-meta warning must not reappear — it
# means the wasm URL base was silently emptied. Fail the build if it does.
if echo "$esbuild_out" | grep -q 'empty-import-meta'; then
  echo "ERROR: esbuild emptied import.meta (#533 regression) — wasm URL base broken." >&2
  exit 1
fi

# Step 3: Patch index.html for Safari 12.
# - Wrap top-level await (ES2022) in async IIFE, keeping static import at top
# - Remove SRI integrity attrs (hash mismatch after esbuild; filenames are hashed)
# - Remove modulepreload/preload hints (unsupported or buggy in Safari 12)
echo "==> Patching index.html for Safari 12..."
sed -i "/^import init/a (async () => {" dist/index.html
# Only Trunk's module loader: the inline #990 boot guard has its own </script>.
sed -i '/<script type="module">/,/<\/script>/ s|</script>|})();</script>|' dist/index.html
# Both halves of the wrap must have landed exactly once, or every page has a
# syntax error (and the #990 guard would turn that into endless reloads).
if [ "$(grep -c '^(async () => {$' dist/index.html)" != 1 ] || [ "$(grep -c '})();</script>' dist/index.html)" != 1 ]; then
  echo "ERROR: Safari-12 loader wrap did not apply exactly once — did Trunk change its <script type=\"module\"> output?" >&2
  exit 1
fi
sed -i 's| integrity="sha384-[A-Za-z0-9+/=]*"||g' dist/index.html
sed -i 's| crossorigin="anonymous"||g' dist/index.html
sed -i '/<link rel="modulepreload"/d' dist/index.html
sed -i '/<link rel="preload"/d' dist/index.html

# Regression guard (#533), positive form: the wasm loader MUST still resolve
# its URL via import.meta.url in the shipped dist. Catches a future esbuild/
# trunk change that empties it even without printing the warning above.
if ! grep -q 'import\.meta\.url' dist/presenter-ui-*.js; then
  echo "ERROR: dist wasm loader lost import.meta.url (#533 regression) — wasm URL base broken." >&2
  exit 1
fi

# Step 3b (#850 S8): one stylesheet, in the index.html order. On LAN http six
# connections per host made fifteen of them three rounds before the wasm started.
echo "==> Bundling stylesheets..."
python3 "$PROJECT_ROOT/scripts/ci/bundle_ui_css.py" dist

# Step 4 (#850 B1c): shrink the WASM. -Oz with ONLY the MVP features plus
# mutable globals (the Safari 12 target of .cargo/config.toml); wasm-opt
# validates the module against that feature set, so a post-MVP instruction
# fails the build here instead of breaking iOS 12 at runtime.
# --converge repeats the passes until the module stops shrinking: measured
# with binaryen 123 it takes 0.9 % off the gzip size (#999 C1).
echo "==> Optimizing WASM (wasm-opt -Oz --converge, MVP features)..."
command -v wasm-opt >/dev/null || { echo "ERROR: wasm-opt (binaryen) is not installed" >&2; exit 1; }
wasm-opt --version
for wasm in dist/*.wasm; do
  wasm-opt -Oz --converge --mvp-features --enable-mutable-globals "$wasm" -o "$wasm.opt"
  mv "$wasm.opt" "$wasm"
done

# Step 5 (#850 B1c): precompressed siblings; the server sends the one the
# client accepts (router/wasm_ui.rs) instead of compressing per request.
# pigz -11 = zopfli: gzip-compatible, the LAN phone's wasm is 5 % smaller (#850 S8).
echo "==> Precompressing assets (brotli -q 11, pigz -11)..."
command -v brotli >/dev/null || { echo "ERROR: brotli is not installed" >&2; exit 1; }
command -v pigz >/dev/null || { echo "ERROR: pigz is not installed" >&2; exit 1; }
for asset in dist/*.wasm dist/*.js dist/*.css; do
  brotli -q 11 -f -k "$asset"
  pigz -11 -n -f -k "$asset"
done

echo "==> UI build complete."
