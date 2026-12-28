---
paths:
  - "crates/presenter-ui/src/state/saves.rs"
  - "crates/presenter-ui/src/state/saves/**"
  - "crates/presenter-ui/src/state/slide_saves.rs"
  - "crates/presenter-ui/src/components/slide_save.rs"
  - "crates/presenter-ui/src/components/nameplates/save_control.rs"
  - "crates/presenter-ui/src/components/nameplates/saving.rs"
  - "crates/presenter-ui/src/pages/study/bookmark_writes.rs"
  - "crates/presenter-ui/src/pages/study/sermon_state.rs"
  - "tests/e2e/unsent-texts.spec.ts"
---

# Saving what somebody writes: one controller (#1142)

The rules (one save of a thing on its way, a page being closed sends at once, a failed save goes again) are in
the head of `state/saves.rs`. They are the same for a slide, a nameplate, a saved place and a sermon, and a new text field
uses them too. Never write a second timer, queue or `online` listener for a text.

| Part | Has |
|---|---|
| `state/saves.rs` | the decisions, pure and tested on the host |
| `state/saves/run.rs` | what they need from the browser; a page gives it a `Kept`: where the texts are, how one is sent, what is shown |
| `state/saves/page.rs` | hidden, closed, seen again, network back; the question before closing |
| `slide_saves.rs`, `save_control.rs`, `bookmark_writes.rs`, `sermon_state.rs` | what only that kind has |

What only one kind has, and why:
- **Slides:** what is read from the server gets the unsent texts laid over (`with_unsent`), in EVERY place that shows a song
  that was read. A new read without it shows the old text, and the next key saves that one.
- **Nameplates:** two fields in one save, each settles by itself; Zobraziť waits for the save (`nameplates-ui.md`).
- **Saved places:** their page has no line to the server (the study opens one with the first sermon), so nothing tells it
  that the server is back: it tries every 15 s (`trying_every`). A delete goes after the text of its own place, so Späť has the last words.
- **Sermon:** a save names the revision it was written on, so two never go beside each other (`MAY_GO_BESIDE = false`), and
  the server's answer may be two devices' texts put together (`merged`).

- Another write of the same thing: `hold` before it and `free` after it, only where that write needs the newest text on
  the server. A held text does not go out when the page is closed.
- With each new line of the page (`live-events.md`) everything that waits goes: the server is back.
- 401, 403, 408, 429 and 5xx keep the text and try again; another 4xx is a refusal, and the same text is not sent again.
- `tests/e2e/unsent-texts.spec.ts` is the proof for all four: the network cut, the page closed, the song opened again.
