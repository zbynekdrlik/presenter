---
paths:
  - "crates/presenter-program/**"
  - "crates/presenter-server/src/outputs/**"
---

# The program: what is on the screens now (#1142)

`presenter-program` owns the song, its slide and playlist, a waiting song start, the layout of the
displays, the texts of another program, the timers, the verse on the wall with the order of its changes, the
verses of today and the "live" switch.

- **A command reads, then changes under one short lock.** Nothing is awaited under the lock (`Memory` is plain
  code, so its tests need no database). A command of a page runs through `to_the_end`: the page may leave.
- **One task stores (`kept.rs`), always the newest.** `change` hands it what is on; no command writes. A choice
  waits until it was tried, a note from AbleSet and the clock do not. After a failure everything is written
  again, because the failed write may be there or not.
- **`Shown` is always whole.** Never publish a part of it, and never read a part of it from the database: the
  rows are only for the next start. A stage that cannot be stored is still shown, and the request is answered
  with success.
- **Two ways out.** The pages are told of every picture in its order, inside the lock (`screens::told`). An
  output that may skip a picture follows the newest one (`Program::follow`), as `outputs/wall.rs` does. A new
  output is a new file in `outputs/`, no new call in a command. Companion follows the newest picture too, so a
  value that lasted a moment may never reach a button.
- **`chosen` is new with every choice** (a tap, a note, a button, the broom), also of the same slide, and holds
  the texts of that moment. The wall shows those: a corrected word reaches the TVs at once and the wall with
  the next choice. A song that AbleSet starts empties the TVs and not the wall.
- **The songbook and AbleSet are inputs.** A change of either makes the program look at its song again, so an
  edit, a deletion or the exchange with the other hall needs no call. The answer of an edit can come before
  the pages have it: a test waits for it. What could not be read is read again (`look.rs`).
- **The place in a playlist is an entry, not a number.** When the playlist changes, `playlist_read` finds the
  entry again by its id.
- **A verse is ready before the program gets it.** `state/bible.rs` reads its passage and labels; showing it
  waits for nothing, so a request that ends early shows it whole or not at all. It is not stored: a restart
  forgets it. The order of the taps is in `tablet-verse-switch.md`.
- The next slide is always the one after the current one. `nextSlideId` of an older client is ignored.
- A change of AbleSet's song must be in the program before a note that was resolved from it: the reader sends
  `NowPlaying` before the observation the notes wait for, and `Program::note` takes it in under the lock.
- To test "the page left in the middle", stop the request at an exact await (`give_up_after`) and use a
  database FILE: a dropped query closes its connection, and an in-memory database is gone with it.
