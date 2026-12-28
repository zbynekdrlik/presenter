---
paths:
  - "crates/presenter-core/src/live.rs"
  - "crates/presenter-program/src/screens.rs"
  - "crates/presenter-server/src/live.rs"
  - "crates/presenter-server/src/companion/protocol.rs"
---

# Live messages (`LiveEvent`)

- **What is on the screens is told only by the program** (`presenter-program/src/screens.rs::told`), inside its
  lock, so the messages come in the order of the changes. Nobody else publishes `Stage`, `StageLayout`,
  `Timers`, `Bible*` or `BroadcastLive`.
- No match on `LiveEvent` is exhaustive, so the compiler does not point at a page that should follow a new
  message. Look for the pages yourself: `presenter-ui/src/pages/` and `presenter-ui/src/ws/`.
- **The buttons of Companion take the screens from the program's picture** (`CompanionVariableState::apply_shown`):
  what the displays show, so under the layouts `api` and `api-ambient` the other program's texts and no song of ours;
  and only streams, nameplates and the lists from live messages (`protocol.rs::handle_live_event`). A message
  carries ids; the names are read there, because it may wait for the database.
