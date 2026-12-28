---
paths:
  - "crates/presenter-core/src/live.rs"
  - "crates/presenter-program/src/screens.rs"
  - "crates/presenter-server/src/live.rs"
  - "crates/presenter-server/src/companion/protocol.rs"
  - "crates/presenter-ui/src/live/**"
  - "crates/presenter-ui/src/state/on_now.rs"
  - "crates/presenter-ui/src/pages/operator_live.rs"
  - "tests/e2e/live-line.ts"
  - "tests/e2e/lost-connection.spec.ts"
---

# Live messages (`LiveEvent`)

- **What is on the screens is told only by the program** (`presenter-program/src/screens.rs::told`), inside its
  lock, so the messages come in the order of the changes. Nobody else publishes `Stage`, `StageLayout`,
  `Timers`, `Bible*` or `BroadcastLive`.
- No match on `LiveEvent` is exhaustive, so the compiler does not point at a page that should follow a new
  message. Look for the pages yourself: `OnNow::take` and whoever opens a line (`live::events`).
- **The buttons of Companion take the screens from the program's picture** (`CompanionVariableState::apply_shown`):
  what the displays show, so under the layouts `api` and `api-ambient` the other program's texts and no song of ours;
  and only streams, nameplates and the lists from live messages (`protocol.rs::handle_live_event`). A message
  carries ids; the names are read there, because it may wait for the database.

## A page's line to the server (#1142 step 7)

- **One client: `presenter-ui/src/live/line.rs`.** Every socket of every page is a `Line` (`live::events` for
  `/live/ws`, `live::display` for the TVs, the listening pages with their own address). Never open a second
  kind of client: five of them had five different answers to a lost connection, and the camera crew's page had none.
- **The server tells every new line everything that is on now** (`live/line.rs::open_line`): what the memory has
  (the displays, the suggestions, the interpreter's places) and the program's picture at once, whose last
  message is `broadcast_live`; the tips, the video source and the stream's outputs when the database has answered.
  Nothing may wait for the database before the picture: a page gives up on a line that is silent for 5 s. So a page asks for nothing that is on, neither at the start nor after
  a lost connection. **A new message that says a state must be told there too**, or a page that connects
  later never learns it.
- **What is on lives in `state/on_now.rs` and only the line writes there** (`OnNow::take`). A page that shows the
  operator's own choice before the server confirms it uses `state/choice.rs`, never `OnNow`.
- **A message handler gets each message as it comes.** Never keep "the last message" in a signal: a signal
  joins what comes at once, so a switch of the layout was lost behind the picture that follows it.
- **A page that fell behind by 256 messages is disconnected** (`WsEndReason::Behind`) and is told everything on
  its next line. Going on would skip the lost messages for good.
- Lists that are read (songs, plates, prepared verses) are read again after every connect: `connects`
  counts the lines that have spoken. What was read before the first of them may be old too.
- Timing: silent for 5 s = dead, tried again after 1, 2, 4, 8, 10, 10 … s, at once when the page comes back from a
  hide of 30 s or the network returns. `disconnected` (red) after 12 s without a line.
- **Tests:** `tests/e2e/live-line.ts`. `routeLive` + `goDeaf` + `reconnect` lose messages and break the
  socket; `tellInstead` puts a state into what the page is told. Name the surface: the operator's page holds the
  line of the small stage picture too.
