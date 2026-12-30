---
paths:
  - "crates/presenter-ndi/src/manager/**"
  - "crates/presenter-cameras/src/**"
---

# NdiManager active-map locking + the reservation activation pattern (#741)

`NdiManager.active` is a `tokio::sync::Mutex<HashMap<String, ActiveSource>>`. It is the
single choke point for the probe readers (operator-dashboard status poll
`pipeline_snapshots_checked`, `/healthz` `pipeline_health_snapshots`, `/ndi/snapshot`
`pipeline_snapshot(:id)`), `record_client_stats`, `stop_*`, `periodic_reap`, AND every WHEP
POST/PATCH/DELETE (they lock it to clone the pipeline `Arc`).

## Iron rule: NEVER hold `active` across a slow pipeline op

Do not hold the `active` guard across `NdiPipeline::build` + `start()` + the ~8 s
streaming-ready wait, nor across `pipeline.stop().await` when it can be avoided. Holding it
across the 8 s wait stalls ALL of the callers above for 8 s per activation (#736 was the log
flood from that; #741 removed the contention). `MutexGuard` is `Send`, so the compiler will
NOT catch a hold-across-`.await` — you must confine the guard by hand (a `{ … }` block whose
tail moves the needed `Arc` out, or a helper that owns the whole lock scope).

## A bounded lock-wait timeout is "busy", never "not found"

The bounded `active` waits (`PROBE_LOCK_WAIT` 200 ms for the probes `pipeline_snapshots_checked` /
`pipeline_health_snapshots` / `pipeline_snapshot`; `CLIENT_STATS_LOCK_WAIT` 2 s for
`record_client_stats`, which is not a probe) can expire during the remaining legitimate contention
(reserve/finalize, `stop_*` teardown). Report that as its own outcome — `None` for the list readers
(#546; `/healthz` adds `ndi_pipelines_busy`), `NdiSessionError::Busy` for `pipeline_snapshot` and
`record_client_stats` (both → 503) — never as an empty result, `Ok(None)` "not active" or
`SessionNotFound` (→ 404): a reader that acts on "nothing there" (the stage reload guard skips the
reload, the stats reporter stops for good, the operator is told an active source is not active)
turns a busy moment into a wrong decision. Every probe reports its wait through `note_probe` (one
streak-gated WARN naming the reader, #736). The seams `clone_active_sources` /
`clone_active_pipeline` / `clone_active_pipelines` (`manager/whep.rs`) take the bare map, so a test
holds the lock and asserts the outcome without libndi — on a PAUSED clock
(`#[tokio::test(start_paused = true)]`, tokio `test-util` is a presenter-ndi dev-dependency): the
2 s wait elapses instantly, and "the POST outlasts a hold the probe gives up on" is deterministic
(`Arc::clone(&map).lock_owned()`, released by a spawned task after a 300 ms `sleep`). Start BOTH
readers together (`tokio::join!`) against such a hold: run one after the other, the first eats
part of the hold and the second passes with a wait it should fail on (a 200 ms client-stats wait
stayed green that way). The router side maps the typed refusals in pure fns
(`client_stats_error`, `snapshot_error` in `router/integrations/ndi.rs`) so the status is tested
without libndi.

## `presenter-cameras` owns the source that is on (#1142)

`Cameras` is the one place that switches the stage's source on and off. Its row in the database, what
the displays are told and the receiver change together, by whoever has the `Turn` (`turn.rs`):

- **Every change takes the turn first** (`switch_on`, `switch_off`, `remove`, `restore`, `look_after`, the
  waking of a parked source), and reads what is on only after it has it. Without it, a source switched off
  during another one's 8 s start ended as "off in the database, on the stage for ever" (#745), and the 30 s
  look brought back a source just switched off (#747). `Turn::new` wants the guard, so a new method cannot
  forget it.
- **Order: the turn, then the manager's `active`, never the other way.** Nobody who only reads takes the turn.
- **A change goes on when its page has left** (`presenter_kit::to_the_end`): a request dropped in the middle
  of a start would leave the old receiver running.
- **What is on is a `watch` (`follow`)**, and each page's line tells the difference (`told` in `on_now.rs`). A
  page that missed a change gets it from its own line, so the 30 s look says nothing again.
- **After every start the other receivers are stopped**, also when it failed: one picture is ever encoded
  (#370).

### The look every 30 s (`look_after`) repairs; it never starts a source that streams

- **No receiver, or one that ended:** it is started again. A silent sender (#448) comes here every time for
  hours, so its lines are rare (`log-flood-backoff.md`), and "re-activated" is DEBUG and only when it streams.
- **Streams, or is parked on purpose:** left alone; any other receiver is stopped with a WARN.
- **Starts, or the receivers cannot be read in time:** nothing.
- **Parked (#979):** `NdiManager::park_if_idle` (`manager/park.rs`) stops a receiver that nobody has watched for
  `PARK_AFTER_IDLE` (60 s, so 60–90 s with the look). Consumers = live sessions + `joining` (POSTs still
  inside `add_consumer`) → `take_for_park` under the second `active` lock: kept if the slot holds another
  `Arc` or `has_consumers_now()` (a POST takes its `JoinTicket` UNDER the same lock in `joining_pipeline`, so
  the count→remove gap can't strand a viewer); else `mark_parked` BEFORE the remove (a POST that finds no
  slot always finds the park), supervisor aborted, pipeline stopped OUTSIDE the lock, INFO `NDI source
  parked`. The step that opens a display's connection (`Cameras::connect`) wakes it first, with no write to
  the database; `SourceNotActive` while parked = parked meanwhile → woken + ONE more try. `start_pipeline`
  clears the park only AFTER the start is decided; `stop_*` end it at once. `/healthz` `ndi_parked[]` and the
  Settings row „Čaká na obrazovku" are read from the park even while `active` is busy.

## The reservation pattern (`manager/activation.rs`, #741)

`start_pipeline` / `rebuild_pipeline` do: **reserve under the lock** (check_active_entry →
build → `start()` → insert an `ActiveSource` in `Starting` state) → **RELEASE** → **wait
UNLOCKED** (`wait_for_streaming`) → **finalize under the lock** (`finalize_reservation` →
`Promote` / `Removed` / `Superseded`, keyed on `Arc::ptr_eq(slot.pipeline, ours)`; it stops
any removed/orphaned pipeline OUTSIDE the lock).

- The `Starting` entry is BOTH the per-source in-flight marker (a concurrent `start(A)`
  sees it via `check_active_entry` → Idempotent → `observe_in_flight`, never double-builds)
  AND what keeps the status reader #546-safe (a `Starting` slot classifies as `Connecting`,
  not the alarming "active in DB, no pipeline"). `check_active_entry` treats
  Streaming/Starting as Idempotent — do NOT change that; the reservation relies on it.
- The supervisor is spawned ONLY on `Promote` (after Streaming), then attached under a
  re-lock that re-checks `ptr_eq` (a concurrent op may have removed/replaced the slot in the
  gap — then abort the just-spawned supervisor and stop the orphan). `rebuild_pipeline`
  re-inserts `supervisor: None` (its calling supervisor re-subscribes via `state_watcher_for`).
- `PipelineStartError::Superseded` means "a concurrent deactivate/switch owns the outcome" →
  `Turn::start` changes nothing and stops no other receiver.
- `PipelineStartError::SourceSilent { ndi_name, attempt }` (#858): `attempt` is the source's
  consecutive silent-start streak, kept in `NdiManager.silent_streaks`
  (`manager/silent_streak.rs`; a std mutex held only for the count, never across an await).
  `finalize_start` and `observe_in_flight` count it (`silent` in `manager/lifecycle.rs`); it ENDS on a promote
  (`start_pipeline` AND a supervisor `rebuild_pipeline` — `note_streaming`, which also logs the one
  INFO `NDI pipeline streaming` line), `stop_pipeline(id)` (even with no active entry — a silent
  start leaves only the streak), `stop_all` (clear) and `stop_other_pipelines(keep)` (`retain_only`:
  it runs after EVERY silent start and MUST keep that source's streak). The stand-in of
  `presenter-cameras` keeps these rules too; `Display` ignores `attempt`.

## Testing the seam without libndi

`NdiManager::try_new()` needs an NDI library → an error on CI, so you cannot construct a manager
in a CI test. Test the PURE seam instead: `wait_for_streaming` with a `watch::channel(PipelineState)`,
and `finalize_reservation` / `check_active_entry` / `retain_only_active` against a bare
`HashMap<String, ActiveSource>` built from `NdiPipeline::stopped_for_test()`
(+ `set_state_for_test(&mut self)` BEFORE wrapping in `Arc`). The structural
"lock released during the wait" property is verified by design + a fresh-context review, not
by a libndi integration test.

**The part above is tested with `presenter_cameras::StandIn`** (feature `test-helpers`), which stands in for
the library and the encoder: `Hall` in `fixture.rs` inside the crate, `AppState::with_a_receiver()` in the
server. Two changes at once are tested without sleeps: `receiver.hold_the_start_of(id)` gives
`(reached, go)`; wait for `reached`, start the second change, let `go`, and bound every wait with a timeout.

## Supervisor ownership: the entry's `supervisor` is ALWAYS the live owner (#745c)

`check_active_entry` is 3-way: `Idempotent | RebuildDead(Option<JoinHandle<()>>) | Vacant`. It
MOVES a removed dead entry's supervisor into `RebuildDead(..)` (it still NEVER aborts it — the
self-rebuild task calls it). Invariant to preserve: **`ActiveSource.supervisor` is `Some(live
owner)` after every promote AND every rebuild**, `None` only transiently during a not-yet-promoted
`Starting` reservation. That is what lets every abort path (`stop_pipeline`/`stop_all`/
`retain_only_active`/`start_pipeline` reactivate) reach the owning supervisor.

- `rebuild_pipeline` on `RebuildDead(carried)` RE-INSERTS `supervisor: carried` (was `None`, the
  double-watch bug); on `Vacant` it returns `Ok(())` WITHOUT building (source gone →
  `resubscribe_after_rebuild`'s `state_watcher_for` finds no entry → `SupervisorStep::Exit`; the
  30 s look owns recovery). `start_pipeline` on `RebuildDead(Some h)`
  ABORTS `h` before building (operator reactivate → no double-watch).
- A FAILED rebuild (`Err`) exits the supervisor (`handle_dead_state` → `SupervisorStep::Exit`),
  never loops — retrying off the old watcher's unseen `Stopped` echo could re-attach the orphaned
  supervisor to a concurrently-promoted pipeline. The 30 s look starts it again.
- **TRAP:** matching `StateCheckOutcome` with `if let StateCheckOutcome::Idempotent = …`
  compiles UNCHANGED when the enum is later widened and SILENTLY DROPS the new variant's payload
  (the carried handle). ALWAYS a total `match`, never `if let`, on this enum. (See the general
  `if let` trap in `quality-gates.md`.)
