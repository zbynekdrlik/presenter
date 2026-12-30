---
paths:
  - "crates/presenter-core/src/bible/wall_*.rs"
  - "crates/presenter-program/src/verse.rs"
  - "crates/presenter-server/src/state/bible.rs"
  - "crates/presenter-server/src/state/bible/wall_tap*.rs"
  - "crates/presenter-server/src/router/bible/wall.rs"
  - "crates/presenter-server/src/resolume/mod.rs"
  - "crates/presenter-ui/src/api/limited.rs"
  - "crates/presenter-ui/src/state/server_clock.rs"
  - "crates/presenter-ui/src/state/wall_tap.rs"
  - "crates/presenter-ui/src/state/wall_tap/**"
  - "crates/presenter-ui/src/pages/tablet.rs"
  - "crates/presenter-ui/src/pages/tablet/**"
  - "tests/e2e/tablet-verse-switch.spec.ts"
---

# Switching a verse on the tablet (#1009)

SNV, 2026-11-29: the server handled every trigger in 0–3 ms, but taps reached it late and several
taps of one slide arrived together. What stalled them outside the deploy window is NOT known. The
measurement below is there to find out; do not write a cause down without evidence.

## The tablet sends ids only

The tablet sends `(presentation_id, slide_id)`; the server looks the slide up and broadcasts the full data.
Never rebuild slide data in the tablet. A fix to its behaviour goes into the Rust code (`pages/tablet.rs`,
`state/tablet.rs`), not into CSS.

## The budget (a hard limit)

- **From the tap's input event to the verse painted on `/stage`, and to Resolume's clip connect:
  median ≤ 300 ms over ≥ 10 switches, every switch < 1 s**, both pages' CPU throttled 4×; the
  same for the last verse of quick bursts. `tests/e2e/tablet-verse-switch.spec.ts`, in the ordinary
  E2E shards.
- **Never raise the budget, add a retry or move the test out of the shards.** `retries: 0` is set in
  the spec on purpose. A miss means something got slower: find it.
- The shards run on GitHub-hosted VMs, not on the shared dev2 runner (the #386 problem). Against a
  VM that freezes there is one guard, which cannot hide a product fault: a **witness** thread that
  only sleeps 10 ms at a time. A switch is replaced only if the witness slept > 150 ms too long
  during it. It never looks at the measured time, slow and fast switches alike are replaced, at
  most a third more switches (and one burst) are tried, and running out of them FAILS ("no
  verdict"). Never let it look at the measurement, or pass without one.
- Read the numbers with the paint time the page records (MutationObserver + two frames), never with
  `expect(...)`: its retry pauses add up to 1 s (`ui-payload.md`).

## The ordering rule

**A newer tap never loses to an older change it could have known of, and an older tap never beats a
newer change.** Every time is the SERVER's own clock (ms since its start, `Instant`), and means
something only with `serverId`, which is new for every start. No device clock is ever compared
with another device's.

- **A proof, not an estimate** (`server_clock.rs`): a message stamped `r` that arrives proves the
  server's clock is at least `r`. So the page knows a lower bound `tappedAfter` for its tap:
  - before the tap: `r` + (time since it arrived) less 0.1 % drift and 5 ms, never below `r`;
  - from every message after the tap: `r` − (age of the tap when it arrived) × 1.001 − 5 ms.
  The higher one counts. Every measured time is counted with the 0.1 % drift in the direction
  that claims less (`DRIFT`), the bound "made at the latest" of a refusal too. A late message only makes it weaker. WHEN an event arrives says nothing:
  never count arrivals, never use a "fresh enough" limit (both lost correct taps, see the
  scenarios).
- **The server applies a tap (`WallOrder::judge`, pure, in presenter-core) only if:** it is for this
  `serverId`; no newer `seq` of its page was applied (the same `seq` again is answered as applied
  without showing it twice, while its change is still the newest); `now ≤ tappedAfter + 10 s`;
  `tappedAfter ≥` the newest change by ANYONE ELSE. The page's own changes count only through
  `seq`, so quick taps need no round trip. `0` = no change yet and is never compared (a tap from
  just before the start has a negative bound).
- Each change gets a time of its own, LATER than every time handed out before it (`now + 1`), so
  "not before this time" can never be read as "after this change".
- **A refusal carries the proof for the next step** (`now`, `changedAt`, `otherChangedAt`): proven
  newer → sent again at once; proven older (`now` − age when that attempt was sent) → over;
  neither → asked again, at most 3 times (a faster answer narrows the gap), then refused.
- **Where both cannot hold:** a tap less than one-way network time (server → page, the best
  message, plus the margins) after a change the page had not heard of. Nobody can tell it from a
  tap just before it, so the wall stays as it is and the tablet says so; a second tap works at once.
- **`performance.now()` may stop in sleep, `Date.now()` may be set.** Time since a message = the
  SMALLER elapsed time, the age of a tap = the LARGER one (`PageTime`). Both only weaken the proof.
  A clock set back takes away the time since the page last heard the server, so its next tap may
  be refused (not provable newer); the one after works.
- **What the proof needs** (stated in `server_clock.rs`): the server's clock runs while it serves
  (the server host never sleeps; a sleeping tablet is fine), and the page's clocks stay within
  0.1 % of it while they run. Not covered: the tablet sleeps AND its clock is set back within one
  tap (no clock measured the time). The simulation keeps to these limits and checks the proof
  after every event.
- **Which server runs: only an ANSWER switches** (`ServerClock::hear`). One presenter process
  serves at a time. An answer to a request sent while the page knew server K, from another server,
  comes from a newer one; it switches the page, but only while K is still the server it knows.
  Anything else from another server (a live event, an answer overtaken by a switch) changes
  nothing: it puts the page in doubt, and reads of `/bible/wall` sent AFTER it settle it (one at a
  time, 1 / 2 / 4 / 8 s apart, `WallSender::settle`). A read sent before the doubt settles only
  what was heard before it was sent. Never order servers by arrival, by their `now` or by a wall
  clock. A tap needs no read: its request names K, the new server refuses it, that answer is the
  proof. At most two switches give one tap its asks back (`MAX_SWITCHES`): two processes on one
  address, outside the assumption, cost pauses, not a request per round trip. `/bible/wall` is `no-store`. Assumed: two presenter processes never serve one address at
  once (the deploys stop the old one first, the validation run has its own port).
- **A restart is not another device's change.** The new server refuses the old id, so nothing sent
  to the old one can apply; the page works out the bound on the new clock and sends the tap again.
  The verse that was on is brought back as no change (`changed_at` 0), so the tap is shown unless
  someone changed the wall since the start. The one gap: a change by another device after the tap, on
  the old server, that the page never heard of (nobody knows WHEN it was any more). If the page DID hear of one and cannot prove the tap newer, the tap
  ends (`lost_with_server`).

## The server side

- **Every change of the verse goes through the program** (`Program::show_verse`, `tap_verse`): show, Clear,
  tapped or not. The order is judged, the verse changed and the pages told under its one lock, which waits
  for nothing. So a tap that hyper drops (the tablet gave up) is shown whole or not at all, and its retry
  counts. The clock is read under the lock.
- **A wall gets the newest verse** (`outputs/wall.rs`), so nothing here waits for a device. A save of the
  Resolume hosts is ONE spawned task under `host_changes`, which no push takes
  (`ResolumeRegistry::change_hosts`, `resolume-port-drift.md`).
- **Memory:** 64 pages, and only an APPLIED tap takes a place, so a page is forgotten only after 64
  others changed the wall and its late taps fail the "anyone else" rule.
- **An older server's answer is final** (after a rollback): exactly `{"success":true,…}` (200) to a
  show and an empty 204 to a Clear mean "shown, order not checked": confirmed, never sent again.
  The rollback steps say to reload open tablets.
- **No `tap` in the body = the old behaviour**, whatever else is in it (operator, Companion, cached
  pages): always applied, same answer. A malformed `tap` is a 400; a malformed `previousTap` is only
  dropped. **A refusal is HTTP 200** (`applied: false`): a 4xx puts an error in the console.
- `LiveEvent::BibleWall { wall }` follows every `Bible` + `BibleSlide` / `BibleCleared`;
  a new line is told it too. `GET /bible/wall` is the same state, read only while the page is in doubt which
  server runs.

## The tablet

- **Every decision is in `state/wall_tap.rs`** (no browser types, every time is a parameter);
  `pages/tablet/wall_sender.rs` only owns the requests and the timers.
- **Change the rules only with `wall_tap/scenarios.rs`**: it runs the REAL server order against the
  REAL page in simulated time (delays, lost messages, restarts, sleep, clock drift, a set
  wall clock, pages that open at any time, late messages of earlier servers), 11 000 random
  timelines included, and after every event `sim.rs` checks that the tap was really made between the page's
  two bounds. A new rule needs its scenario first. `cargo test --lib -- wall_tap server_clock` in
  `crates/presenter-ui`.
- **One absolute deadline: 10 s from the tap** (`TAP_LIFETIME_MS`, the same for the server, which
  refuses what is still on its way then). Checked before every send, on every end of an attempt,
  by a timer and when the page becomes visible. A timer is never trusted to be on time.
- **Attempts:** the next one goes out after 2 s without an answer (the server needs 0–3 ms, a good
  link far under 300 ms: 2 s is "stalled"), or after a lost one with pauses of 250 / 500 / 1000 /
  1000 … ms. Each is listened to for 4 s, so a link just over 2 s is no false failure. At most
  three attempts of a tap are open at once (two for a slow link, one sent again at once after an
  answer); the simulation checks it. Do not raise these to make a stall "work". The spec repeats
  2 s and 10 s.
- **The limit is a race against a timer, not the abort** (`api/limited.rs`): Safari stops an aborted
  fetch only since 12.1 (iOS 12.2); 11.1–12.0 have an `AbortController` that stops nothing. Never
  `AbortSignal.timeout()` (Safari 16). Where the abort does nothing, the ordering still holds.
- **`is-pending` / `is-failed` are about the TAP, `is-active` about the wall.** Only the server sets
  `is-active` (an `applied` answer or a live event), never a tap, and a tap that fails does not deny
  it. The slide of the tablet's own last tap (`own_slide`) says more than the verse the line told of
  (`active_broadcast`), so without a line only one card is marked. It also keeps whether the slide
  was empty, known from the tapped card (`TapAction::Show.is_empty`) and not looked up later, because
  the slides are read again after each cut of the line. Another device's change clears it, also when only the answer to a refused tap told of that change
  (`TapFailure::OtherDevice { is_told }`). What the page knows about the newest change never goes down within one server
  start (a late refusal is no news).
- **A touch meant for something else is never a verse** (`tablet-taps.spec.ts`): while "Viac" is open
  its key lies over the page (`tablet.css`), and `TapShield` is up for 350 ms after the menu or the
  list went away under the finger. wstack shrinks a pressed key with a `transform`, which would
  shrink the cover too (`position: fixed` is measured by it), so this key keeps its size. A test of a
  cover waits until the shield is gone; otherwise it only sees the shield. A finger that came down on
  the shield makes no click also when it rises after the 350 ms (`components/talk.rs::Shield`).
  A tap on the message about a failure puts it away and raises the shield too: a verse lies under it.
- **A live event or a read of the wall confirms a tap too**, also one already reported as a failure:
  its mark and message go. Otherwise a failure stays until the next tap. Clear works like a show.
- **Every read that can repeat has a limit (8 s), and one list refresh runs at a time.** Over plain
  http a browser has six connections per server, and hung polls could take all six. Found by
  reading the code; NOT shown to be what happened on 2026-11-29. Slides that did not load are read
  again by the next refresh (tapping the open presentation does not read it).

## The measurement

- The next tap carries `previousTap` `{seq, roundTripMs, attempts, outcome}`: from the tap to its
  end on the tablet's own monotonic clock, all attempts together; `outcome` = `confirmed`,
  `refused`, `failed` or `replaced` (a newer tap came first).
- One INFO line per APPLIED tap, target `presenter::bible::tap`. A refused tap or a late retry logs
  `presenter::bible::late_tap` (`OtherServer` / `Expired` there can be a first tap after a restart
  or a long pause, which is sent again at once).
- After a service:
  `journalctl -u presenter --since today | grep -E 'presenter::bible::(tap|late_tap)'`.
  `attempts` > 1 or a long `round_trip_ms` next to a 0–3 ms server latency = the time was lost
  before the server handled the tap. The service's LAST tap is never reported.

## Testing with a browser

- A test that makes the live socket miss events must let the **heartbeats** through: after 5 s of
  silence the app replaces the socket, in the middle of the test.
- Let a "person" react (500 ms) between another device's change the tablet did not hear of and the
  tap: a test can tap inside the margins above.
- The tablet's service worker has the scope `/ui/tablet/` and does not control `/ui/tablet` (checked
  in Chromium); the spec checks that, because `page.route` cannot see through a worker.
