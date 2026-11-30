---
paths:
  - "crates/presenter-server/src/osc/**"
  - "crates/presenter-server/src/ableset.rs"
  - "crates/presenter-server/src/ableset/**"
  - "crates/presenter-server/src/state/song_start*.rs"
  - "crates/presenter-server/src/state/stage_state.rs"
  - "crates/presenter-server/src/state/stage_display.rs"
  - "crates/presenter-server/src/state/broadcasting.rs"
  - "crates/presenter-persistence/src/repository/pool_tests.rs"
  - "crates/presenter-ui/src/state/arrow_step.rs"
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
  is on the stage. Any other slide: its presentation's own name, next name only from its playlist,
  after the TRIGGERED occurrence (`active_entry_index`). The check never reads the DB (it runs for
  every snapshot).
- An active song without a number (or not in the setlist) is NO song: `last_song = None`.
- Everything that changes the stage state, or re-reads it to publish it, holds `stage_trigger_lock`.
  It is not re-entrant: a holder uses `broadcast_stage_snapshots_locked`. A snapshot reads the wait
  flag and the stored row TOGETHER under it (`read_stage_source_locked`) and builds the rest outside.
- A click and the broom run in their own task (`finish_stage_change`): a request dropped between the
  write and the broadcast left the displays empty. A step that fails after the write publishes the
  stored state. A dead listener ends its wait (`WaitGuard`).

## 2. Who owns the stage decides what a song change may do

- `StageDriver`: AbleSet (a note showed it) or Manual (operator, tablet, Companion, AI tool). **A song
  change clears only AbleSet's slides**, stored as "new song, no slide" (`StageState::cleared()` when
  Presenter lacks the song), so every reader agrees. The operator's slide stays at any age, with its
  playlist place. Accepted cost (ROZHODNUTÉ 29.11): after a manual selection the old song's text can
  stay until the first note. Resolume is not touched.
- **The broom keeps the owner**: what a note showed and was swept takes the next song's name; what
  the operator showed and swept stays theirs.
- The owner is saved (`feature.stage.driver`, only when it changes): Manual BEFORE the slide, AbleSet
  AFTER it, so a crash in between errs towards keeping the slide. Nothing saved = `Unknown` =
  AbleSet's only when the stage shows exactly the song AbleSet left.
- **A → B → A:** what a change cleared comes back when AbleSet names that song id again in LESS than
  `STEADY` (1.5 s), with no note, click or broom in between, the stage still as it was cleared, and
  both slides (current, next) equal by id and content. Exactly 1.5 s = a real change. `SongWatch`
  uses the same limit (`before`): a moment's song is no change, so the next first note still waits.
- While a wait blanks the stage, `settle_stage_for_song` does nothing: `settled` (the song that was
  left) must survive it. The shown note or the end of the wait settles it.

## 3. Index 0 waits, every other note does not

`osc/song_start.rs` is pure (times + `SongObservation` in, `Decision` out). The listener `select!`s
on packets, AbleSet reads and the next deadline, and NEVER awaits the wait. Notes that come during
it queue in order and are all replayed; a note that fails does not cost the ones after it.

| Case | Decision |
|---|---|
| A read asked AFTER the note; the song changed ≤ `SETTLE` before the note (or after it), nothing shown for it yet, one first note waits | at once (`SongChanged`) |
| The same song in a read asked ≥ `SETTLE` (1.5 s = `STEADY`) after the note; with two first notes: steady that long since the last note AND the last change | `SameSong` |
| 2.5 s after the LAST first note (`MAX_WAIT`) or 4 s after the FIRST one (`MAX_TOTAL`), a read asked after the last one has succeeded | `Unsettled` = the latest song AbleSet named |
| the same limits without such a read, or `SETTLE` over and the last read failed | `Unconfirmed` = last known song, WARN |

- Judge an answer by when it was ASKED (`read_since`), never by when it arrived. Only the tracker
  reads AbleSet, so an older answer can never replace a newer one. Only the first note of a wait
  restarts a running read (`read_now`); every note doing it meant no read ever finished.
- `ReadPace`: 100 ms ONLY while a start waits (1.6 MB each); 250 ms without the #735 back-off while
  it can be corrected (an outage would hide the late change); else normal. Set the pace BEFORE
  `read_now`: a read that fails at once would be followed by the back-off.
- During the wait the stage shows NO song (`StageResolution::undecided()`, `songStartPending` in the
  snapshot). It is blanked only when AbleSet owns the stage or Presenter has AbleSet's song: a first
  note of any other song may show nothing, and it blanked the operator's slide every time. Not
  blanked either when the change came just before the note (the name must not blink).
- **Correction:** a change within `LATE_CHANGE_WINDOW` (4 s of the note) resolves the same note
  again, only if that start was assumed (not `SongChanged`) and only first-slide notes were shown: a
  replayed TEXT could put lyrics of a song that does not play on the walls. A database error or
  `SongMoved` keeps it for the next read, a song Presenter lacks does not use it up, a shown one can
  be corrected again. Only a newer manual action drops it.
- Every show checks under the lock that AbleSet still names the note's song (`SongMoved`).

**What the 1.5 s rests on:** a compromise, not a measurement. The journal of 16.–29.11 says nothing
about AbleSet's own delay. 91 % of its first notes are four songs, and the samples read cycle by
themselves. Its 2.4 s minimum is the gap to the SECOND slide. Songs 069 and 153 have text on slide 0,
and the library's first slides carry a layout marker, so after a restart or from a parked song that
text and the layout switch come 1.5 s later (at most 4 s). They cannot go early: until AbleSet
answers, a first note can belong to any song. Before changing it, read the real delay:
`journalctl -u presenter | grep presenter::song_start` (lines have a budget, `log_budget.rs`).

## 4. The operator wins

`NoteStamp` = how often the operator had acted when the note arrived, two counters:
- `actions` (slide, broom): an older note or correction is refused (`ManualNewer`). A note AFTER the
  click still waits: the click decides what is shown, not which song AbleSet plays.
- `layouts`: an older note still shows its slide, only its layout MARKER is skipped. Counted and
  compared under the `stage_layout` write lock, for every `set_stage_layout_code` (operator, API,
  Companion), also when the chosen layout is already on.

**Arrow keys** (`state/arrow_step.rs`, host-tested): opening a song and pressing → starts it, also
over another song. From an EMPTY stage (cleared, swept) → starts only a song the operator opened,
that the stage has not shown since and Follow has not replaced (`SongToStart`); ← starts nothing.
While a start is undecided both do nothing. Never a songplayer push as the stage (`arrow_stage`).

## What cannot hold (do not promise it)

An AbleSet later than `SETTLE` shows the previous song's first slide until it reports the change. A
start in the MIDDLE of another song (first note index > 0) cannot wait, nor can a mid-song note while
AbleSet names a moment's wrong song. With AbleSet down the last known song is used. A parked song
within `SETTLE` of its change counts as the one that starts.

## Tests

- `state/song_start_rig.rs`: real UDP notes, the real tracker, a fake AbleSet whose answer describes
  the moment its request ARRIVED (`script` = the next answers, `answers()` counts them), servers on a
  database file for restarts. Every published frame is recorded; a missed frame fails the test. Test
  files: `song_start_tests.rs`, `_operator_tests.rs`, `_robust_tests.rs`.
- **Exact times belong in the pure tests** (`osc/song_start.rs`, `song_watch.rs`, the `ClearedSlide`
  ones). A rig test checks content and order; its only upper bound is "shorter than the shortest
  wait". That a mid-song note never waits for AbleSet = it is shown while AbleSet answers nothing.
- A cancelled request needs a database FILE: sqlx can close a cancelled query's connection, and an
  in-memory database is gone with its only connection.
- `stage-song-start.spec.ts`: one live frame updates the boxes in several DOM writes, so it reads
  them in a NEW task after the mutation, plus one read per animation frame and every wire frame.
- **No pool of ours starts the sqlx maintenance task** (`pool_tests.rs`, #1010, #1012). In sqlx 0.8.6 `num_idle`
  can wrap to `usize::MAX`, then that task spins without an await and every acquire times out:
  multi-threaded tests hung. Never "fix" such a hang with a longer timeout. sea-orm 1.1 cannot turn
  the two timers off, so `connect` (a file) and `connect_in_memory` share `Repository::sqlite_pool`,
  made with sqlx's options. Never open a pool with `Database::connect` in production code. Fixed
  upstream in sqlx 0.9.1 (launchbadge/sqlx#4289), which needs sea-orm 2.
