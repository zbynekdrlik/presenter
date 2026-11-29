---
paths:
  - "crates/presenter-server/src/osc/**"
  - "crates/presenter-server/src/ableset.rs"
  - "crates/presenter-server/src/ableset/**"
  - "crates/presenter-server/src/state/song_start*.rs"
  - "crates/presenter-server/src/state/stage_state.rs"
  - "crates/presenter-server/src/state/broadcasting.rs"
  - "tests/e2e/stage-song-start.spec.ts"
---

# Song start: one song on the stage, never the previous one (#1010)

SNV 2026-11-29: at two song starts the displays showed another song's singers and next text. The
OSC note (UDP) and AbleSet's active song (HTTP poll) have no order between them. The first wrong
start was a PARKED song: AbleSet stood on 077, not played for an hour, and 085 was started. So
"AbleSet's song has not started yet" never proves that a first note belongs to it.

## 1. A snapshot describes ONE song

- `enrich_stage_context` uses AbleSet's name AND next name (one `stage_song_names()` read, never two)
  only when `shows_ableset_song` says the slide's presentation IS AbleSet's song, or no presentation
  is on the stage. Any other slide: its presentation's own name, next name only from its playlist.
  The check reads the cache, never the DB (it runs for every snapshot) and records no attempt.
- A song change stores "new song, no slide" (`settle_stage_for_song`; `StageState::cleared()` when
  Presenter does not have the song), so broadcast, `GET /stage/snapshot` and Companion agree. Never
  fix this in the client only. Resolume is not touched.
- An active song without a number (or not in the setlist) is NO song: `last_song = None`. Keeping the
  previous one showed its slides for the new song's notes.
- Everything that changes the stage state, or re-reads it to publish it, holds `stage_trigger_lock`.
  It is not re-entrant: a holder uses `broadcast_stage_snapshots_locked`. Without it, a timer
  broadcast could publish an older slide after a newer one.

## 2. Index 0 waits, every other note does not

`osc/song_start.rs` is pure (times + `SongObservation` in, `Decision` out). The listener `select!`s
on packets, AbleSet reads and the next deadline, and NEVER awaits the wait. Notes that come during
it queue in order and are all replayed (a layout marker on slide 0 must still act).

| Case | Decision |
|---|---|
| A read asked AFTER the note; the song changed ≤ `SETTLE` before the note (or after it), nothing shown for it yet, one first note waits | at once (`SongChanged`) |
| The same song in a read asked after note + `SETTLE` (1.5 s) | `SameSong` (a restart) |
| The last read failed and `SETTLE` is over, or `MAX_WAIT` (2.5 s) is over | `Unconfirmed` = last known song, WARN |
| Two first notes in one wait | the song must be steady for `SETTLE`: the first change may belong to the first note |

- Judge an answer by when it was ASKED (`read_since`), never by when it arrived. `request_reads`
  restarts a read already running; then 100 ms reads that ignore the #735 back-off and do not push
  it up. Only the tracker reads AbleSet, so an older answer can never replace a newer one.
- During the wait the stage shows NO song (`StageResolution::undecided()`: no name either); the
  stored state stays. Not shown when the change came just before the note (the stage is already
  clear, the name must not blink). Every end of a wait ends it: `end_song_start_wait`, also when the
  listener stops.
- A late change within `LATE_CHANGE_WINDOW` (4 s) of the note resolves the same note again, only if
  that start was assumed (not `SongChanged`) and only first-slide notes were shown. A replayed TEXT
  could put lyrics of a song that does not play on the walls.
- Every show checks under the lock that AbleSet still names the note's song (`SongMoved` → resolve
  again).
- `SETTLE` comes from the 16.–29.11 journal (17 221 notes): no text slide sooner than 2.4 s after
  a first slide. Before changing it, read AbleSet's real delay:
  `journalctl -u presenter | grep presenter::song_start` (note received → song change seen → song
  start decided / correction applied). Its INFO lines have a budget (`log_budget.rs`).

## 3. The operator wins

`update_stage_state` (operator, tablet, Companion, AI tool) and `clear_stage` are MANUAL: they end
the empty stage and bump `manual_actions`. A note remembers the count it arrived at, so an older
note or a correction is refused (`ManualNewer`). A note AFTER the click still waits: the click
decides what is shown, not which song AbleSet plays. AbleSet notes go through `show_ableset_slide`
only. A song change leaves a manual slide alone when it is another song than the one AbleSet left,
or younger than `LATE_CHANGE_WINDOW`; a swept stage has no slide to protect and takes the new name.

## What cannot hold (do not promise it)

An AbleSet later than `SETTLE` shows the previous song's first slide until it reports the change. A
start in the MIDDLE of another song (first note index > 0) cannot wait. With AbleSet down there is
no song information, so the last known song is used. A parked song within `SETTLE` of its change
counts as the one that starts.

## Tests

`state/song_start_tests.rs`: real UDP notes + the real tracker + a fake AbleSet whose answer
describes the moment its request ARRIVED; every published frame is checked, so a one-frame flash
fails. Build new cases on its `Rig`. `stage-song-start.spec.ts`: the real `/stage` page. One live
frame updates the boxes in several DOM writes, so it reads them in a NEW task after the mutation
(a `MutationObserver` callback alone reports half-applied states that are never painted), plus one
read per animation frame and every `stage` frame on the wire. `startMockAbleSet` has `setSetlist`,
`setActiveId` and `setLatency`.
