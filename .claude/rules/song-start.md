---
paths:
  - "crates/presenter-server/src/osc/**"
  - "crates/presenter-server/src/ableset.rs"
  - "crates/presenter-server/src/ableset/**"
  - "crates/presenter-server/src/state/song_start*.rs"
  - "crates/presenter-program/src/start.rs"
  - "crates/presenter-program/src/start/**"
  - "crates/presenter-program/src/playing.rs"
  - "crates/presenter-persistence/src/repository/pool_tests.rs"
  - "crates/presenter-ui/src/state/arrow_step.rs"
  - "tests/e2e/stage-song-start.spec.ts"
  - "crates/presenter-ui/src/components/ableset_status.rs"
  - "crates/presenter-ui/src/state/ableton.rs"
  - "crates/presenter-ui/src/pages/settings/ableton.rs"
  - "tests/e2e/ableset-status-chip.spec.ts"
---

# Song start: one song on the stage, never the previous one (#1010, #1095)

SNV 2026-11-29: at two song starts the displays showed another song's singers and next text. The
OSC note (UDP) and AbleSet's active song (HTTP poll) have no order between them. The first wrong
start was a PARKED song: AbleSet stood on 077, not played for an hour, and 085 was started. So
"AbleSet's song has not started yet" never proves that a first note belongs to it.

## 1. A snapshot describes ONE song

- `song::draw` uses AbleSet's name AND next name (one `NowPlaying`, never two reads) only when the
  slide's song IS AbleSet's song, or no song is on the stage. Any other slide: its song's own name,
  next name only from its playlist, after the TRIGGERED occurrence (`entry`).
- An active song without a number (or not in the setlist) is NO song: `last_song = None`.
- The slide, the wait and the names change together under the program's one lock and are published as
  one `Shown` (`program.md`), so nothing can mix them. A dead listener ends its wait (`WaitGuard`).

## 2. Who owns the stage decides what a song change may do

- `StageDriver`: AbleSet (a note showed it) or Manual (operator, tablet, Companion, AI tool). **A song
  change clears only AbleSet's slides**, stored as "new song, no slide" (`StageState::cleared()` when
  Presenter lacks the song), so every reader agrees. The operator's slide stays at any age, with its
  playlist place. Accepted cost (ROZHODNUTÉ 29.11): after a manual selection the old song's text can
  stay until the first note. Resolume is not touched.
- **The broom keeps the owner**: what a note showed and was swept takes the next song's name; what
  the operator showed and swept stays theirs.
- The owner is saved (`feature.stage.driver`, only when it changes): Manual BEFORE the slide, AbleSet
  AFTER it (`kept.rs`), so a crash in between errs towards keeping the slide. Nothing saved = `Unknown` =
  AbleSet's only when the stage shows exactly the song AbleSet left.
- **A → B → A:** what a change cleared comes back when AbleSet names that song id again in LESS than
  `STEADY` (1.5 s), with no note, click or broom in between, the stage still as it was cleared, and
  both slides (current, next) equal by id and content. Exactly 1.5 s = a real change. `SongWatch`
  uses the same limit (`before`): a moment's song is no change, so the next first note still waits.
- While a wait blanks the stage, a change of the song settles nothing: `settled` (the song that was
  left) must survive it. The shown note or the end of the wait settles it.

## 3. Index 0 waits, every other note does not

`osc/song_start.rs` is pure (times + `SongObservation` in, `Decision` out). The listener `select!`s
on packets, AbleSet reads and the next deadline, and NEVER awaits the wait. Notes that come during
it queue in order and are all replayed; a note that fails does not cost the ones after it.

| Case | Decision |
|---|---|
| A read asked AFTER the note; the song changed ≤ 1.5 s (`CHANGE_BEFORE_NOTE`) before the note (or after it), nothing shown for it yet, one first note waits | at once (`SongChanged`) |
| The same song in a read asked ≥ `SETTLE` (0.4 s) after the note; with two first notes: steady that long since the last note AND the last change | `SameSong` |
| 2.5 s after the LAST first note (`MAX_WAIT`) or 4 s after the FIRST one (`MAX_TOTAL`), a read asked after the last one has succeeded | `Unsettled` = the latest song AbleSet named |
| the same limits without such a read, or `SETTLE` over and a read asked AFTER the note failed (one from before it says nothing) | `Unconfirmed` = last known song, WARN |
| one of the last two rows while the body of a new setlist is arriving (`arriving`) | waits on, at most to `MAX_TOTAL` |

- Judge an answer by when it was ASKED (`read_since`), never by when it arrived. Only the tracker
  reads AbleSet, so an older answer can never replace a newer one. Only the first note of a wait
  restarts a running read (`read_now`); every note doing it meant no read ever finished.
- `ReadPace::Waiting` = 100 ms, ONLY while a start waits. Set the pace BEFORE `read_now`: a read that
  fails at once would be followed by the back-off.
- During the wait the stage shows NO song (`SongOnStage::waits`, `songStartPending` in the
  snapshot). It is blanked only when AbleSet owns the stage or Presenter has AbleSet's song: a first
  note of any other song may show nothing, and it blanked the operator's slide every time. Not
  blanked either when the change came just before the note (the name must not blink).
- Every show checks under the lock that AbleSet still names the note's song (`SongMoved`). So `tracker.rs`
  sends `NowPlaying` to the program BEFORE the observation the notes wait for.

### The correction, for every slide (#1095)

19.12.2026: the change was missed at the start of a song and the WHOLE song ran under the previous
number (138 s). `Unconfirmed` keeps the last first-slide note's time and the LAST note since. When
AbleSet names another song, that last note is shown for it at once, also minutes later and also when
nothing could be shown before (the last known song is not in Presenter).

- **Confirmed = dropped:** a good read that names the same song, asked ≥ `SETTLE` after the first
  note, the song steady (`STEADY`). A first slide ALONE stays correctable for 4 s even then
  (`LATE_REPORT`): AbleSet may report a moment late. Once a later slide came after a confirmation,
  nothing is replayed: lyrics of a song that does not play would be on the walls.
- **Without a first note** since the last confirmation a late change only clears the stage (section
  2): nobody knows which slide of the new song is on. The same when the last note is older than 60 s
  (`SONG_PLAYS`: 952 of 959 pauses inside a song at SNV were shorter) or a note since the first one
  had a higher index than the new song has slides (`Correction::fits`): a whole song was played
  unseen and AbleSet is parked on the next one, which must not appear on the walls. What is left:
  the parked song is the longer one and AbleSet comes back within that minute.
- A song without a number takes the notes over once it is confirmed, so the song after it does not.
- A correction stays open until the new song is steady (A → B → A). A database error or `SongMoved`
  is tried again for 4 s, a song Presenter lacks does not use it up. Only a newer manual action
  drops it. One INFO line: `AbleSet song correction applied from to index since_note_ms`.

### Reading AbleSet (`ableset/fetch.rs`, `ableset/tracker.rs`)

- `GET /api/setlist` returns the whole session. `internalMeta.skipped: true` marks a song that is not in the
  active set.
- `GET /api/setlist` is 1.6 MB with the active song at the END. `If-None-Match` + the stored `ETag` →
  `304`, no body, 33–45 ms: the song is confirmed every 250 ms for the whole song, the body is read
  only after a change (also of things that are not the song). The `ETag` and its parsed setlist are
  one pair; a broken body leaves the old pair, a 404 or a new tracker (settings) drops it; a 304
  without one is an error. A 304 goes through `watch.succeeded` like any answer and logs nothing.
- Limits: 2 s to the headers, 2 s without a byte of the body, 10 s in all. `ReadError::NoAnswer` (no
  headers) is the ONLY failure that backs off (#735); a broken body, a 5xx or bad JSON is asked again
  after 250 ms. SNV's router lost packets and one body took 2.5 s: the old limit of 2 s for all of it
  failed 60 % of the reads, and the back-off then went blind for up to 60 s.
- While a note came in the last 60 s no pause is longer than 1 s; a note in a longer pause ends it.
- A gap > 5 s without a confirmation while notes come: one WARN, and INFO with `gap_ms` at its end.
  `GET /integrations/ableset/status`: `confirmationAgeMs`, and `songUnconfirmed` = the same gap with
  the last note under 60 s ago = the header's chip "AbleSet: pieseň neoverená"
  (`components/ableset_status.rs`, one copy for both shells). Decided on the server only
  (`SongWatch::song_unconfirmed`). Nobody playing = no chip: the Ableton PC is off most nights.
- `notesUnheard` in the same answer: Ableton is on and its port could not be taken (another program had it when the
  server started). The same chip says "Ableton: noty neprichádzajú". Nothing tries the port again by itself; the
  key off and on, or a save, does.
- **One switch, one state** (#1142): the keys, the form in the settings and the chip read the same answer of the
  server, asked every 2 s (`state/ableton.rs`). A field that somebody is changing in the form is not overwritten.
  **Sledovať** is one switch for all the operators' pages too, stored (`feature.ableset.follow`): a restart
  leaves it, Ableton switched off switches it off.

**What the 0.4 s rests on:** in 24 of 24 song starts at SNV (16.–19.12) the read asked 4–16 ms after
the first note already named the new song, so AbleSet is not late. `STEADY` (1.5 s, A → B → A) and
`CHANGE_BEFORE_NOTE` (1.5 s) are separate limits: do not tie them to `SETTLE`. The real delays:
`journalctl -u presenter | grep presenter::song_start` (lines have a budget, `log_budget.rs`).

## 4. The operator wins

`NoteStamp` = how often the operator had acted when the note arrived, two counters:
- `actions` (slide, broom): an older note or correction is refused (`ManualNewer`). A note AFTER the
  click still waits: the click decides what is shown, not which song AbleSet plays.
- `layouts`: an older note still shows its slide, only its layout MARKER is skipped. Counted and
  compared under the lock, for every `choose_layout` (operator, API, Companion), also when the chosen
  layout is already on.

**Arrow keys** (`state/arrow_step.rs`, host-tested): opening a song and pressing → starts it, also
over another song. From an EMPTY stage (cleared, swept) → starts only a song the operator opened,
that the stage has not shown since and Follow has not replaced (`SongToStart`); ← starts nothing.
While a start is undecided both do nothing. Never a songplayer push as the stage.

## What cannot hold (do not promise it)

While AbleSet cannot be read, the notes run under the last known song: they carry no number. The
first good read corrects it, the header's chip says so meanwhile. An AbleSet later than `SETTLE` shows
the previous song's first slide until it reports the change. A start in the MIDDLE of another song
(first note index > 0) cannot wait and is never corrected, only cleared; nor can a mid-song note wait
while AbleSet names a moment's wrong song. A parked song within 1.5 s of its change counts as the one
that starts.

## Tests

- `state/song_start_rig.rs`: real UDP notes, the real tracker, a fake AbleSet whose answer describes
  the moment its request ARRIVED (`script` = the next answers, `answers()` counts them), with `ETag` +
  304, a slow or stopping body (`BodyPace`) and `failing` = the connection closed without an answer;
  servers on a database file for restarts. Every published frame is recorded; a missed frame fails the
  test. Test files: `song_start_tests.rs`, `_operator_tests.rs`, `_robust_tests.rs`, `_lossy_tests.rs`.
- **Exact times belong in the pure tests** (`osc/song_start.rs`, `song_watch.rs`, `tracker.rs`,
  `presenter-program/src/start/tests.rs`). A rig test checks content and order; its upper bound is `SOON`, over a second
  more than needed. A wait of a known length = a slow answer (`latency`), never a delay close to
  `SETTLE`. Whether a note waited = the logged `reason`. That a mid-song note never waits for AbleSet
  = it is shown while AbleSet answers nothing.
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
