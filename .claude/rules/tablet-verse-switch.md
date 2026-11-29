---
paths:
  - "crates/presenter-core/src/bible/wall_tap.rs"
  - "crates/presenter-server/src/state/bible_manager.rs"
  - "crates/presenter-server/src/state/bible_manager/**"
  - "crates/presenter-server/src/state/bible.rs"
  - "crates/presenter-server/src/state/bible/wall_tap*.rs"
  - "crates/presenter-server/src/router/bible/tapped.rs"
  - "crates/presenter-server/src/router/bible/broadcast.rs"
  - "crates/presenter-ui/src/api/limited.rs"
  - "crates/presenter-ui/src/state/wall_tap.rs"
  - "crates/presenter-ui/src/pages/tablet.rs"
  - "crates/presenter-ui/src/pages/tablet/**"
  - "tests/e2e/tablet-verse-switch.spec.ts"
---

# Switching a verse on the tablet (#1009)

SNV, 2026-11-29: the server handled every trigger in 0–3 ms, but taps reached it late and several
taps of one slide arrived together. What stalled them outside the deploy window is NOT known. The
measurement below is there to find out; do not write a cause down without evidence.

## The budget (a hard limit)

- **From the tap's input event to the verse painted on `/stage`, and to Resolume's clip connect:
  median ≤ 300 ms over ≥ 10 switches, every switch < 1 s**, both pages' CPU throttled 4×.
  `tests/e2e/tablet-verse-switch.spec.ts`, in the ordinary E2E shards.
- **Never raise the budget, add a retry or move the test out of the shards.** `retries: 0` is set in
  the spec on purpose. A miss means something got slower: find it.
- The shards run on GitHub-hosted VMs, not on the shared dev2 runner (the #386 problem). Against a
  VM that freezes there is one guard, which cannot hide a product fault: a **witness** thread that
  only sleeps 10 ms at a time. A switch is replaced only if the witness slept > 150 ms too long
  during it. It never looks at the measured time, slow and fast switches alike are replaced, at
  most a third more switches are tried, and running out of them FAILS ("no verdict"). Never let
  it look at the measurement, or pass without one.
- Read the numbers with the paint time the page records (MutationObserver + two frames), never with
  `expect(...)`: its retry pauses add up to 1 s (`ui-payload.md`).

## The newest tap wins (server)

- **Two rules, judged under `BibleManager::wall_order`** (`wall_order.rs`, pure): (1) a page's own
  taps by `seq`; (2) against everyone else by the wall **revision**: a tap made before another
  source's newest change is refused. The page's own changes never count for (2), so quick taps need
  no new revision. `seq` alone cannot order a tap against the operator's Clear.
- **Never compare device clocks.** The revision is opaque; it only starts from the server's start
  time so that it is higher than any handed out before a restart.
- **Every wall change goes through `AppState::change_wall` with that lock held** across the store,
  the live events and the Resolume hand-over: show, Clear, tapped or not. A path around it breaks
  the order AND lets a late tap win. `wall_order` is taken first; nothing that holds another lock
  may wait for it.
- **A tapped change runs in its own task (`change_wall_if_newest`).** An abort makes hyper drop the
  handler: a tap recorded but not shown would be confirmed on its retry.
- **A retry of the newest tap** answers `applied` without showing it again, and only while its
  change is still the newest; after anything else it is `superseded`, which the page never resends.
- **Memory:** 64 pages, and only an APPLIED tap takes a place. That is what makes forgetting safe: a
  page is forgotten only after 64 others changed the wall, so rule 2 refuses its late taps.
  Never let a refused tap take a place.
- **No `tap` in the body = the old behaviour**, whatever else is in it (operator, Companion, cached
  pages): always applied, same answer. A malformed `tap` is a 400; a malformed `previousTap` is only
  dropped. **A refusal is HTTP 200** (`applied: false`): a 4xx puts an error in the console.
- `LiveEvent::BibleWall { revision, source }` follows every `Bible` + `BibleSlide` / `BibleCleared`;
  `GET /bible/wall` is the same state for the page's start and its reconnect.

## The tablet

- **Every decision is in `state/wall_tap.rs`** (no browser types, host tests);
  `pages/tablet/wall_sender.rs` only owns the request and the timers.
- **`is-pending` / `is-failed` are about the TAP, `is-active` about the wall.** Only the server sets
  `is-active` (an `applied` answer or a live event), never a tap. Another device's change clears the
  tablet's own mark.
- **Limits:** 2 s per attempt (server 0–3 ms, a good link far under 300 ms: 2 s is "stalled"), four
  attempts, pauses 250 / 500 / 1000 ms, so a tap ends after ≤ 9.75 s. Do not raise them to make a
  stall "work". The spec repeats the first two values.
- **The limit is a race against a timer, not the abort** (`api/limited.rs`): Safari stops an aborted
  fetch only since 12.1 (iOS 12.2); 11.1–12.0 have an `AbortController` that stops nothing. Never
  `AbortSignal.timeout()` (Safari 16). Where the abort does nothing, the ordering still holds.
- **A tap keeps its `seq` and the revision it knew WHEN TAPPED** through every retry. The one
  exception: refused with `wallChanged`, ≤ 1 s old, and no change by another device seen since the
  tap (the page only missed a revision): sent again ONCE with the new revision.
- The first revision a page learns is not "another device changed the wall" (a tap can be faster
  than the first read).
- **A live event confirms a tap too**, also when its answer is lost.
- **A failure stays** (card + red message) until the next tap. Clear goes the same way as a show.
- **One list refresh at a time, 8 s limit.** Over plain http a browser has six connections per
  server, and the 10 s poll had no limit: in a long stall hung polls could take all six and no tap
  could leave. Found by reading the code; NOT shown to be what happened on 2026-11-29 (the public
  hostname is HTTP/2, without that limit). A new timer-driven request on this page needs a limit too.

## The measurement

- The next tap carries `previousTap` `{seq, roundTripMs, attempts, outcome}`: from the tap to its
  end on the tablet's own monotonic clock, all attempts together; `outcome` = `confirmed`,
  `refused`, `failed` or `replaced` (a newer tap came first).
- One INFO line per APPLIED tap, target `presenter::bible::tap`. A refused tap or a late retry logs
  `presenter::bible::late_tap`. Dev's `gst-debug.conf` hides both (`observability.md`).
- After a service:
  `journalctl -u presenter --since today | grep -E 'presenter::bible::(tap|late_tap)'`.
  `attempts` > 1 or a long `round_trip_ms` next to a 0–3 ms server latency = the time was lost
  between the tablet and the server. The service's LAST tap is never reported.
