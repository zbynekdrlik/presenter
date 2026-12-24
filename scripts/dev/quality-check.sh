#!/usr/bin/env bash
set -euo pipefail

# Nothing here reads stdin. An rg without a path would search an inherited pipe
# and wait forever on one that never closes; on /dev/null it searches the tree.
exec </dev/null

# Quality & Architecture checks aligned with Issue #41 (2025 Baseline)
# Usage: scripts/dev/quality-check.sh [--strict] [--json]

STRICT=0
EMIT_JSON=0
BASE_REF="origin/main"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --strict) STRICT=1; shift ;;
    --json) EMIT_JSON=1; shift ;;
    --against) BASE_REF="$2"; shift 2 ;;
    -h|--help)
      cat <<'USAGE'
Usage: scripts/dev/quality-check.sh [--strict] [--json]

Runs repository policy checks used by Issue #41 (Recurring Quality & Architecture Review).
Fails the build when --strict is provided and any required check does not pass.
USAGE
      exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

# shellcheck source=scripts/dev/lib/local-cargo.sh
source "$ROOT_DIR/scripts/dev/lib/local-cargo.sh"

failures=()
warnings=()

# File size exemptions per CLAUDE.md:
# - Migration files are declarative schema definitions, exempt from limits
# - Test files are exempt
EXEMPT_FILESIZE_PATTERNS=(
  "*/presenter-migration/src/*.rs"
  "**/tests.rs"
  "**/tests/*.rs"
)

note() { printf '%s\n' "$*"; }
warn() { warnings+=("$*"); }
fail() { failures+=("$*"); }

# 1) Router feature modules present. A feature module may be a flat file
#    (`router/<name>.rs`) OR a directory of submodules (`router/<name>/mod.rs`
#    — e.g. `bible/`, split in #590 the same way `router/integrations/`
#    already was) — either form satisfies the check.
#
# The check itself lives in scripts/dev/feature_router_check.sh (#625) so the
# gate self-test (tests/ci/feature-router-gate.test.sh) can invoke the EXACT
# SAME logic this gate runs, instead of a hand-copied duplicate that stays
# green even if this check regresses to the old flat-file-only assumption.
set +e
router_check_out=$(bash "$ROOT_DIR/scripts/dev/feature_router_check.sh" "$ROOT_DIR")
router_check_rc=$?
set -e
if (( router_check_rc != 0 )); then
  # F5: the checker now reports EVERY missing router (one "MISSING:<name>"
  # line each), not just the first — walk all of them so a single run
  # surfaces every gap instead of making the operator re-run the gate to
  # discover the next one.
  while IFS= read -r router_line; do
    [[ "$router_line" == MISSING:* ]] || continue
    missing_name="${router_line#MISSING:}"
    fail "Missing feature router: crates/presenter-server/src/router/${missing_name}.rs (or .../${missing_name}/mod.rs)"
  done <<< "$router_check_out"
fi

# 2) router.rs should not contain legacy presentation handlers
if command -v rg >/dev/null 2>&1 && rg -n "(insert_slide_handler|duplicate_slide_handler|delete_slide_handler|reorder_slides_handler|update_slide_content_handler)" crates/presenter-server/src/router.rs >/dev/null; then
  fail "router.rs still contains legacy presentation handler impls; move to router/presentations.rs"
fi

# 3) UI pages present (tablet + settings migrated to WASM in presenter-ui)
for f in crates/presenter-server/src/ui/home.rs; do
  [[ -f "$f" ]] || fail "Missing UI page: $f"
done

# 4) No direct playwright show-report usages (policy requires helper script)
if command -v rg >/dev/null 2>&1 && rg -n "playwright show-report" \
      -g 'scripts/**' -g 'tests/**' -g 'crates/**' -g 'package*.json' \
      -g '!scripts/dev/show-playwright-report.sh' \
      -g '!scripts/dev/quality-check.sh' \
      -g '!docs/**' -g '!prompts/**' -g '!node_modules/**' >/dev/null; then
  fail "Direct 'playwright show-report' usage found; use scripts/dev/show-playwright-report.sh"
fi

# 5) No focused/skipped Playwright tests
# Allow test.skip(true, ...) which is Playwright's conditional skip API (reports as SKIPPED in CI).
# The skip call may span multiple lines, so exclude any line containing 'test.skip(' since the
# conditional form always uses test.skip(true, ...). Block .only() and definition-level .skip().
if command -v rg >/dev/null 2>&1 && rg -n "\\.(only|skip)\\(" tests/e2e --glob '*.spec.ts' | grep -vP 'test\.skip\(' >/dev/null 2>&1; then
  fail "Found focused/skipped E2E tests ('.only' or '.skip')."
fi

# 6) No continue-on-error in CI workflows (strict mode)
# Matches the YAML KEY only — "continue-on-error:" at the start of a line
# (optionally after a leading "- " list marker), any indentation, any
# value. Deliberately does NOT match the same substring inside a comment:
# a comment line always has "#" as its first non-whitespace character,
# which breaks the start-of-line anchor below before "continue-on-error:"
# can match. A plain substring scan here previously flagged a COMMENT that
# was merely explaining the ban (d4e2cb3d, #661), forcing that comment to
# be worded around the very gate it was describing.
if command -v rg >/dev/null 2>&1 && rg -n '^\s*(-\s+)?continue-on-error:' .github/workflows/*.yml >/dev/null 2>&1; then
  fail "Found continue-on-error in workflows - remove for strict CI"
fi

# 6b) No shell-level soft-fail patterns in workflows
# Catches the equivalent of continue-on-error but written in shell: an
# `echo "::warning::..."` line immediately followed, on the very next
# line, by `exit 0`, e.g.:
#   ... || {
#     echo "::warning::..."
#     exit 0
#   }
# This pattern silently turns failures into green CI and is exactly what
# allowed the dev DB drift regression on 2026-04-10 (prod SSH key never
# installed → migration test silently skipped for weeks).
#
# Both matched lines are anchored to require "echo"/"exit 0" as the FIRST
# real token of the line (`(?m)^\s*echo`/`(?m)^\s*exit 0`) — any
# indentation, but NOT a YAML comment: a comment line always has "#" as
# its first non-whitespace character, so "echo"/"exit 0" can never be the
# first real token there and the anchor cannot match. Same comment-
# immunity reasoning as check 6's continue-on-error scan above. A plain
# substring/no-anchor scan here would ALSO trip on a COMMENT merely
# documenting this shape (e.g. this very header comment, if it lived
# inside a workflow file instead of this script).
if command -v rg >/dev/null 2>&1 && \
   rg -nU --multiline '(?m)^\s*echo[^\n]*::warning::[^\n]*\n^\s*exit 0' .github/workflows/*.yml >/dev/null 2>&1; then
  fail "Found shell soft-fail pattern (echo ::warning:: followed by exit 0) in workflows. CI steps must fail loudly. If a step is genuinely optional, document why and exit non-zero on failure with a clear ::error::."
fi

# Determine changed files vs base
git fetch -q origin || true
if command -v rg >/dev/null 2>&1; then
  mapfile -t changed < <(git diff --name-only "$BASE_REF"...HEAD 2>/dev/null | rg '^crates/.+\.rs$' || true)
else
  mapfile -t changed < <(git diff --name-only "$BASE_REF"...HEAD 2>/dev/null | grep -E '^crates/.+\.rs$' || true)
fi

# If no changed list (e.g., shallow), fall back to all files but only warn
target_files=("${changed[@]}")
if (( ${#target_files[@]} == 0 )); then
  if command -v rg >/dev/null 2>&1; then
    mapfile -t target_files < <(rg --files -g 'crates/**/*.rs')
  else
    mapfile -t target_files < <(find crates -type f -name '*.rs')
  fi
  warn "No diff against $BASE_REF; checking all Rust files in advisory mode"
  QC_FN_ADVISORY=1
fi
QC_FN_ADVISORY="${QC_FN_ADVISORY:-0}"
export QC_FN_ADVISORY

# Helper: check if file matches any exempt pattern
is_exempt_file() {
  local file="$1"
  for pattern in "${EXEMPT_FILESIZE_PATTERNS[@]}"; do
    case "$file" in
      $pattern) return 0 ;;
    esac
  done
  return 1
}

# 6) File size limits (only for target files)
for file in "${target_files[@]}"; do
  [[ -f "$file" ]] || continue

  # Skip exempt files (migrations, tests)
  if is_exempt_file "$file"; then
    continue
  fi

  is_changed=0
  for cf in "${changed[@]:-}"; do
    if [[ "$cf" == "$file" ]]; then is_changed=1; break; fi
  done
  # Count production lines only (exclude the inline #[cfg(test)] module). #407:
  # delegated to count_prod_lines.sh, which stops ONLY at an inline `mod ... {`
  # test module — NOT at a `#[cfg(test)] mod tests;` external-file declaration
  # (the old inline awk stopped there and undercounted, letting 1100-line files
  # slip past the cap). Self-test: tests/ci/file-size-gate.test.sh.
  lines=$(bash "$(dirname "${BASH_SOURCE[0]}")/count_prod_lines.sh" "$file")
  if (( lines > 1000 )); then
    if (( is_changed )); then
      fail "${file} exceeds hard cap (1000 lines): ${lines}"
    else
      warn "${file} exceeds hard cap (1000 lines): ${lines}"
    fi
  elif (( lines > 800 )); then
    warn "${file} exceeds target size (800 lines): ${lines}"
  fi
done

# 7) Function length (naive) — warn > 80, fail > 120 lines
# Provide targets to the checker to scope analysis
if (( ${#target_files[@]} )); then
  QC_TARGETS=$(printf '%s\n' "${target_files[@]}")
else
  QC_TARGETS=""
fi
export QC_TARGETS

# The checker logic lives in scripts/dev/fn_length_check.py so it can be
# exercised directly by the gate self-test (tests/ci/fn-length-gate.test.sh,
# regression guard for #374: the abs/rel no-op bug). It reads QC_TARGETS and
# QC_FN_ADVISORY from the environment (exported above).
fn_check=$(python3 "$ROOT_DIR/scripts/dev/fn_length_check.py" "$ROOT_DIR") \
  || { fail "Function length checker crashed"; fn_check='{"violations":[],"warnings":[]}'; }

# Report hard failures (>120 lines)
viols=$(echo "$fn_check" | jq -c '.violations')
if [[ -n "${viols:-}" && "${viols}" != "[]" ]]; then
  while IFS= read -r row; do
    file=$(echo "$row" | jq -r '.file')
    start=$(echo "$row" | jq -r '.start')
    length=$(echo "$row" | jq -r '.length')
    fn_name=$(echo "$row" | jq -r '.fn')
    fail "Function too long (>120): ${file}:${start} fn ${fn_name} (${length} lines)"
  done < <(echo "$viols" | jq -c '.[]')
fi

# Report warnings (>80 lines)
fn_warns=$(echo "$fn_check" | jq -c '.warnings')
if [[ -n "${fn_warns:-}" && "${fn_warns}" != "[]" ]]; then
  while IFS= read -r row; do
    file=$(echo "$row" | jq -r '.file')
    start=$(echo "$row" | jq -r '.start')
    length=$(echo "$row" | jq -r '.length')
    fn_name=$(echo "$row" | jq -r '.fn')
    warn "Function long (>80): ${file}:${start} fn ${fn_name} (${length} lines)"
  done < <(echo "$fn_warns" | jq -c '.[]')
fi

# 8) Format & Lint (strict)
if ! cargo fmt --all -- --check >/dev/null 2>&1; then
  fail "cargo fmt reported formatting changes (run: cargo fmt --all)"
fi

if local_cargo_allowed; then
  if ! cargo clippy -p presenter-server --tests --no-deps --quiet -- -D warnings >/dev/null 2>&1; then
    warn "cargo clippy (presenter-server) reported warnings (advisory for this branch; will be enforced next)"
  fi
else
  warn "clippy advisory skipped: compiles, Tier-0 runs it in CI only (#802; set PRESENTER_ALLOW_LOCAL_CARGO=1 to run)"
fi

# 9) Dependency and security checks
if command -v cargo-deny >/dev/null 2>&1; then
  if ! cargo deny check >/dev/null 2>&1; then
    fail "cargo-deny policy violations (licenses/bans/duplicates)"
  fi
else
  warn "cargo-deny not installed; skipping (install: cargo install cargo-deny)"
fi

if command -v cargo-audit >/dev/null 2>&1; then
  if ! cargo audit -q >/dev/null 2>&1; then
    fail "cargo-audit found vulnerabilities (update dependencies)"
  fi
else
  warn "cargo-audit not installed; skipping (install: cargo install cargo-audit)"
fi

# 10) Production code hygiene (no unwrap/expect/panic — CLAUDE.md Banned Patterns)
# The checker lives in scripts/dev/no_panic_check.py: telling production code from
# `#[cfg(test)]` code needs a lexer + the module tree, which a flat rg pattern cannot
# do (the old rg pattern here did not even parse — rg exited 2, the `if` was false,
# and this gate never fired). It reads QC_TARGETS from the environment (exported in
# section 7) and exits 0 clean / 1 violations / 2 crash. Exemptions, the
# `// allow-panic: <reason>` escape and the self-test (scripts/dev/
# test_no_panic_check.py, run by the CI Quality job) are documented in its header.
nopanic_rc=0
nopanic_out=$(python3 "$ROOT_DIR/scripts/dev/no_panic_check.py" "$ROOT_DIR" 2>&1) || nopanic_rc=$?
case "$nopanic_rc" in
  0) ;;
  1)
    while IFS= read -r row; do
      if [[ "$row" == *" in production code: "* ]]; then
        fail "unwrap/expect/panic in production code: ${row}"
      fi
    done <<<"$nopanic_out"
    ;;
  *) fail "no_panic_check.py failed (exit ${nopanic_rc}): ${nopanic_out}" ;;
esac

# 11) Async anti-patterns in server (blocking in async paths)
if command -v rg >/dev/null 2>&1 && rg -n "std::thread::sleep|block_on\\(" \
    crates/presenter-server/src \
    -g '!**/tests/**' >/tmp/qc-async-blocking.txt 2>/dev/null; then
  if [[ -s /tmp/qc-async-blocking.txt ]]; then
    fail "Found blocking calls in async paths (see /tmp/qc-async-blocking.txt)"
  fi
fi

# 12) Serde convention: Serialize structs with multi-word fields must have rename_all
if command -v rg >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1; then
  serde_issues=$(python3 - "$ROOT_DIR" <<'SERDE_PY'
import re, sys, os

root = sys.argv[1]
issues = []

for dirpath, _, filenames in os.walk(os.path.join(root, "crates")):
    for name in filenames:
        if not name.endswith(".rs"):
            continue
        path = os.path.join(dirpath, name)
        rel = os.path.relpath(path, root)
        # Skip test files
        if "/tests.rs" in rel or "/contract_tests.rs" in rel or "/tests/" in rel:
            continue
        with open(path, "r") as f:
            content = f.read()
        # Find derive(Serialize) blocks
        for m in re.finditer(
            r"#\[derive\([^)]*Serialize[^)]*\)\]"
            r"((?:\s*#\[[^\]]*\])*)"
            r"\s*(?:pub(?:\([^)]*\))?\s+)?(struct|enum)\s+(\w+)",
            content,
        ):
            attrs_after = m.group(1)
            kind = m.group(2)
            struct_name = m.group(3)
            if kind == "enum":
                continue
            if "rename_all" in (m.group(0) + attrs_after):
                continue
            # Check if struct has multi-word (underscore) fields
            start = m.end()
            brace = 0
            body = ""
            for i, c in enumerate(content[start:]):
                if c == ";" and brace == 0:
                    break  # a tuple struct has no named fields
                if c == "{":
                    brace += 1
                elif c == "}":
                    brace -= 1
                    if brace == 0:
                        body = content[start : start + i + 1]
                        break
            fields = re.findall(r"\b(\w+)\s*:", body)
            if any("_" in f for f in fields):
                line_num = content[: m.start()].count("\n") + 1
                issues.append(f"{rel}:{line_num} struct {struct_name}")

for issue in issues:
    print(issue)
SERDE_PY
  )
  if [[ -n "$serde_issues" ]]; then
    while IFS= read -r line; do
      fail "Serde convention: $line missing #[serde(rename_all = \"camelCase\")] with multi-word fields"
    done <<< "$serde_issues"
  fi
fi

# 13) Toolchain pin
if [[ ! -f rust-toolchain.toml ]]; then
  warn "rust-toolchain.toml is missing; pin toolchain for reproducible builds"
fi

# 14) cargo check warnings (advisory)
if local_cargo_allowed; then
  check_out=$(cargo check 2>&1 || true)
  if echo "$check_out" | grep -q "warning:"; then
    warn "cargo check reported warnings; run clippy/fixes when feasible."
  fi
else
  warn "check-warnings advisory skipped: compiles, Tier-0 runs it in CI only (#802; set PRESENTER_ALLOW_LOCAL_CARGO=1 to run)"
fi

# 15) Test integrity: no assertion-free test functions
if command -v rg >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1; then
  test_integrity=$(python3 - "$ROOT_DIR" <<'TEST_PY'
import re, sys, os, json

root = sys.argv[1]
issues = []

test_attr = re.compile(r'^\s*#\[test\]')
fn_start = re.compile(r'^\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)')
assert_kw = re.compile(r'\b(assert!|assert_eq!|assert_ne!|assert_matches!|panic!|expect\(|should_panic|unwrap_err)')
false_positive = re.compile(r'assert!\(\s*true\s*\)')

for dirpath, _, filenames in os.walk(os.path.join(root, "crates")):
    for name in filenames:
        if not name.endswith(".rs"):
            continue
        path = os.path.join(dirpath, name)
        rel = os.path.relpath(path, root)
        with open(path, "r", encoding="utf-8") as f:
            lines = f.readlines()

        i = 0
        while i < len(lines):
            if test_attr.match(lines[i]):
                # Find the fn line
                j = i + 1
                while j < len(lines) and not fn_start.match(lines[j]):
                    j += 1
                if j >= len(lines):
                    i = j
                    continue
                fn_match = fn_start.match(lines[j])
                fn_name = fn_match.group(1)
                fn_line = j + 1

                # Find function body (brace matching)
                k = j
                brace = 0
                started = False
                body_lines = []
                while k < len(lines):
                    brace += lines[k].count("{")
                    brace -= lines[k].count("}")
                    if "{" in lines[k]:
                        started = True
                    if started:
                        body_lines.append(lines[k])
                    if started and brace == 0:
                        break
                    k += 1

                body = "".join(body_lines)

                # Check: no assertions at all
                if not assert_kw.search(body):
                    issues.append({"file": rel, "line": fn_line, "fn": fn_name, "type": "no_assertions"})

                # Check: assert!(true)
                if false_positive.search(body):
                    issues.append({"file": rel, "line": fn_line, "fn": fn_name, "type": "false_positive"})

                # Check: low assertion density (>20 body lines, <=1 assertion)
                body_line_count = len([l for l in body_lines if l.strip()])
                assertion_count = len(assert_kw.findall(body))
                if body_line_count > 20 and assertion_count <= 1:
                    issues.append({"file": rel, "line": fn_line, "fn": fn_name, "type": "low_density",
                                   "body_lines": body_line_count, "assertions": assertion_count})

                i = k + 1
            else:
                i += 1

print(json.dumps(issues))
TEST_PY
  )

  if [[ -n "$test_integrity" && "$test_integrity" != "[]" ]]; then
    while IFS= read -r row; do
      file=$(echo "$row" | jq -r '.file')
      line=$(echo "$row" | jq -r '.line')
      fn_name=$(echo "$row" | jq -r '.fn')
      issue_type=$(echo "$row" | jq -r '.type')
      case "$issue_type" in
        no_assertions)
          fail "Test integrity: ${file}:${line} fn ${fn_name} has no assertions"
          ;;
        false_positive)
          fail "Test integrity: ${file}:${line} fn ${fn_name} uses assert!(true)"
          ;;
        low_density)
          body_lines=$(echo "$row" | jq -r '.body_lines')
          assertions=$(echo "$row" | jq -r '.assertions')
          warn "Test integrity: ${file}:${line} fn ${fn_name} has ${assertions} assertion(s) in ${body_lines} lines"
          ;;
      esac
    done < <(echo "$test_integrity" | jq -c '.[]')
  fi
fi

# 16) Placeholder / unfinished-work detection (Issue #200; robustness fix #364)
# The scan logic lives in scripts/dev/placeholder_check.sh so it can be
# exercised directly by the gate self-test (tests/ci/placeholder-gate.test.sh).
# It scans an explicit path with `--type rust`/`--type ts` (robust across
# ripgrep versions, unlike the old `crates/**/*.rs` include glob) and branches
# on ripgrep's exit code so a real rg/glob error FAILS LOUDLY instead of being
# swallowed by `2>/dev/null || true` (the silent no-op bug #364 fixed).
if command -v rg >/dev/null 2>&1; then
  set +e
  placeholder_hits=$(bash "$ROOT_DIR/scripts/dev/placeholder_check.sh" "$ROOT_DIR")
  placeholder_rc=$?
  set -e
  case "$placeholder_rc" in
    0) : ;;  # clean
    1)        # markers found
      fail "Placeholder/unfinished text found in production code:"
      while IFS= read -r line; do
        [[ -n "$line" ]] && fail "  $line"
      done <<< "$placeholder_hits"
      ;;
    *)        # real scan error — never silent
      fail "Placeholder gate scan failed (exit $placeholder_rc): ${placeholder_hits:-<no output>}"
      ;;
  esac
fi

# Emit results
if (( EMIT_JSON )); then
  # Serialize bash arrays to JSON arrays correctly (empty arrays => [])
  to_json_array() {
    local -n _arr=$1
    if (( ${#_arr[@]} == 0 )); then
      echo '[]'
    else
      # NUL-delimit to preserve content; drop trailing empty element introduced by printf
      printf '%s\0' "${_arr[@]}" | jq -Rs 'split("\u0000")[:-1]'
    fi
  }
  fail_json=$(to_json_array failures)
  warn_json=$(to_json_array warnings)
  jq -n --argjson failures "$fail_json" --argjson warnings "$warn_json" \
        '{failures: $failures, warnings: $warnings}'
else
  if ((${#failures[@]})); then
    echo "[quality] Failures:"; printf '  - %s\n' "${failures[@]}"
  fi
  if ((${#warnings[@]})); then
    echo "[quality] Warnings:"; printf '  - %s\n' "${warnings[@]}"
  fi
fi

if ((${#failures[@]})); then
  if (( STRICT )); then
    exit 1
  fi
fi
exit 0
