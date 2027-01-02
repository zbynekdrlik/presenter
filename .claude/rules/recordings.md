---
paths:
  - "crates/presenter-server/src/recordings/**"
---

# Recordings: what every command does on every output (#1142)

- A recording is a text file next to the test. It fails when a command does something else on a TV,
  the stream page, the wall or the buttons. First ask whether the change was wanted; then
  `PRESENTER_RECORD=1 cargo test -p presenter-server --lib --features mock-integrations,test-helpers
  recordings::` writes the files anew and the diff is what the reviewer reads. Without a build on dev2:
  `gh workflow run pipeline.yml --ref <branch>`, and the failed job "Test" keeps the new files in its
  artifact `recordings`. On a branch other than `dev` the pipeline runs the checks and the browser
  tests, and neither the camera tests nor the deploy.
- The server is started from its configuration on a database file, as `main` does it, and a restart
  ends it with everything it was doing. Do not build an `AppState` by hand here: the restart test once
  restored the choices itself and would have passed with the server's own restore removed.
- The recordings may use only the addresses and messages of the server. A test that calls a module of
  the server belongs beside that module. The fakes (`fake_resolume.rs`, `ableset/fake.rs`) keep what
  the server wrote and answer with it: an Arena that always said "opacity 1.0" hid the fade of the
  sermon title.
- The lines "a screen switched on now shows something else" are known differences between a screen
  that followed the messages and one opened later. A refactoring may remove such a line, never add one.
- Two receivers have no common order, so each has its own lines. What the clock drives (the countdown,
  heartbeats) is recorded as `<running>` or left out.
- A new command gets its line here in the same change.
- `answers/<area>.txt` (`recordings/answers/`) holds what the server answers to the pages, one request of
  `presenter-api` after the other: what each one says for a stored thing, for nothing and for a wrong
  question. An area is recorded BEFORE its types move into `presenter-api`; the answers then stay the same
  byte for byte. A request of the contract that is not in these files fails a test.
- `song_starts.txt` holds its commands itself: one example of every kind of song start in SNV's journal
  (16.–27.12.2026), as seconds and letters, never a song's name, number or text. A new kind seen in a
  service is added with its `>` lines; the test writes what the TVs showed. Keep a change of the song at
  least 0.15 s away from the limits in `osc/song_start.rs`, 0.6 s from the one before the note
  (`CHANGE_BEFORE_NOTE`), and at least 0.6 s before the next change or silence: AbleSet is read every
  0.25 s, and otherwise the result depends on the machine. When a busy machine plays
  something late, or the server reads a change later than that, the replay moves what follows by as much.
  A picture in brackets lasted less than 0.1 s: a TV may skip it, because it takes the newest one.
- A screen is a page that opens the socket of the live events, so its first lines are everything the server
  tells a page that opens: the program's picture, and beside it what is read from the database. A "message to the screens" is one that brings no picture of its own.
- Only the state at the end of a command is written, for the screens and for the buttons: they take the newest
  picture and may skip one that lasted a moment.
- A TV puts the timers' message into the picture it has, and so does the recorder: a timer command has lines
  only under `timers` and `buttons`.
- **Not recorded:** switching an NDI source on (it needs the library and an encoder; the NDI browser
  tests cover it), interpreters and guests, and the exact times of a song start
  (`state/song_start_*tests.rs` cover them).
