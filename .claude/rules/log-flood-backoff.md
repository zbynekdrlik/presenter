---
paths:
  - "crates/presenter-kit/src/failures.rs"
  - "crates/presenter-server/src/ableset.rs"
  - "crates/presenter-server/src/ableset/**"
  - "crates/presenter-server/src/resolume/**"
  - "crates/presenter-ndi/src/manager/**"
  - "crates/presenter-ndi/src/pipeline/build.rs"
  - "crates/presenter-ndi/src/pipeline/encoder_timing.rs"
  - "crates/presenter-cameras/src/turn.rs"
  - "crates/presenter-server/src/state/background_tasks.rs"
  - "crates/presenter-server/src/android_stage.rs"
---

# Down-dependency log floods → the resolume-driver #484 backoff + power-of-two gate

When code polls or retries against an EXTERNAL dependency that can be unreachable (AbleSet HTTP,
Resolume HTTP, an NDI lock, an ADB device), a naive "log every failed attempt" loop floods journald
and can evict retention — real incidents: resolume 163,943 lines (#484), AbleSet 244,039 lines
(#735), `pipeline_snapshots` lock-timeout thousands of lines (#736). The canonical fix in this repo
is `presenter-kit` (`crates/presenter-kit/src/failures.rs`), used by every driver:

- **`retry_pause(first, failures, longest)`** — nothing at 0, then `first`, twice as long after each
  failure, never more than `longest`. Drives the *retry cadence* so a down host is not re-hit every tick.
- **`worth_a_line(count)`** — the 1st and every power of two (~log2(N)+1 lines instead of N). Keep the
  log at WARN so a genuinely-down dependency stays visible on the default `info` `RUST_LOG`, but bounded.
- Reset the streak to 0 on any success/reachable response, and log ONE recovery line when a streak
  ends (gate the recovery log on `streak > 0`).

A read that OTHERS poll (Settings, dcontroller) and that fails needs only the log gate: `FailureStreak`,
one static per read.

Never write another copy: until 1.4.x there were ten of the gate and six of the pause. A part keeps only
its own two numbers. Special cases: `ableset/tracker.rs` (#735; since #1095 only a host that sends no
headers backs off, a streak's first WARN comes at most once a minute, and its recovery is logged only when
the streak was) and `manager/whep.rs` (an `AtomicU32` streak field of `NdiManager` shared by its callers, #736).

**comprehensive-logging discipline:** fix the flood by RATE-LIMITING, never by dropping the log
level to hide it or stripping the useful signal. The WARN keeps its full diagnostic text; only its
frequency changes.

**Deep vs shallow fix (bundling):** the log rate-limit is the bundle-safe fix for the flood. The
UNDERLYING contention/retry-storm (e.g. `#741`: `start_pipeline` holding `active` across an 8 s
wait; `#740`: the debug-keystore-per-CI-run behind `adb install -r` failing) is usually a
cross-cutting/concurrency or build change — split it to its own ticket, don't bundle it with the
log fix.

## Repeats driven by a TIMER, not a poll loop: count the streak where the OUTCOME is decided (#858)

SNV's silent Resolume made the 30 s NDI reconnect ticker rebuild a whole pipeline every tick and log
5 INFO lines each (600/h — the entire journal). The repeats were invisible to every log site: the
count has to live where the outcome is decided and travel IN the outcome.

- **The streak:** `NdiManager.silent_streaks` (`presenter-ndi/src/manager/silent_streak.rs`) counts
  consecutive `SourceSilent` outcomes per source and hands it out as
  `PipelineStartError::SourceSilent { attempt }`. It ends when the source reaches Streaming
  (`reset`, on every promote), on delete (`stop_pipeline` → `reset`), on deactivate
  (`stop_all` → `clear`) and on a switch / leftover reap (`stop_other_pipelines` →
  `retain_only(keep)`, which keeps the kept source's streak).
- **The gate:** `worth_a_line(attempt)` — INFO on attempts 1,2,4,8,..., DEBUG in between, on every line about a silent attempt (the
  #448 line of `presenter-cameras` carries `attempt=N`). A 24 h night is 12 INFO lines, not 14 400.
- **Build-time lines are DEBUG** (`pipeline built`, `pinned to system monotonic clock`, `timestamp guard
  installed`): a rebuild that never reaches Streaming has nothing worth an INFO line. The recovery
  line is ONE INFO `NDI pipeline streaming encoder=… timestamp_guard=… silent_attempts_before=N`,
  logged on every promote.
- **Recovery = ONE INFO line**, the manager's `NDI pipeline streaming`. The ticker's repair line
  (`re-activated the source's pipeline`) is DEBUG and reported only when the repair produced a
  STREAMING pipeline.
- **A start that fails** is an ERROR once, and DEBUG while the reason stays the same (`log_failed`).
- **Cadence unchanged.** A backoff on the 30 s repair would delay the picture after Resolume starts
  (acceptance: <= 30 s), and keeping a built pipeline waiting past the 8 s budget changes the #741
  reservation state machine — both rejected in #858. One VA-API init per 30 s on an idle box is accepted.
- **Asserting log lines in a test:** a scoped capture subscriber loses events when a sibling test's
  thread registers the callsite first while only one dispatcher is live (tracing-core caches the
  interest). Use the ONE shared helper, `presenter_kit::capture::Capture::install()`
  (feature `test-helpers`; it keeps the SECOND live `Dispatch` for you) and
  `events_with_message(needle)` — see `tests/looking_after.rs` of `presenter-cameras`. Never add
  another capture subscriber.
