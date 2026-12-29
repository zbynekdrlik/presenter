---
paths:
  - "crates/presenter-ui/src/state/saves.rs"
  - "crates/presenter-ui/src/state/saves/**"
  - "crates/presenter-ui/src/state/slide_saves.rs"
  - "crates/presenter-ui/src/state/slide_fields.rs"
  - "crates/presenter-ui/src/state/prepared_saves.rs"
  - "crates/presenter-ui/src/state/save_note.rs"
  - "crates/presenter-ui/src/components/nameplates/save_rules.rs"
  - "crates/presenter-ui/src/components/nameplates/saving.rs"
  - "crates/presenter-ui/src/pages/study/bookmark_writes.rs"
  - "crates/presenter-ui/src/pages/study/sermon_state.rs"
  - "tests/e2e/unsent-texts.spec.ts"
---

# Saving what somebody writes: one controller (#1142)

The rules (one save of a thing on its way, a page being closed sends at once, a failed save goes again but never
over somebody else's text) are in the head of `state/saves.rs`. They are the same for a slide of a song or of
Biblia, a nameplate, a saved place and a sermon, and a new text field uses them too. Never write a second timer, queue or `online` listener for a text.

| Part | Has |
|---|---|
| `state/saves.rs` | the decisions, pure and tested on the host |
| `state/saves/run.rs` | what they need from the browser; a page gives it a `Kept`: where the texts are, how one is sent, what is shown |
| `state/saves/page.rs` | hidden, closed, seen again, network back; the question before closing |
| `save_note.rs` | "Ukladám… / Uložené ✓ / Uloženie zlyhalo" on a slide |
| `slide_saves.rs` + `slide_fields.rs`, `prepared_saves.rs`, `nameplates/saving.rs` + `save_rules.rs`, `bookmark_writes.rs`, `sermon_state.rs` | what only that kind has |

What only one kind has, and why:
- **Slides:** a song is read only by `SlideSaves::read_song` (never one from before a save) and shown only by
  `slide_fields::show_song` (what is typed is saved first, the unsent texts are laid over). Any other way shows the old
  text, and the next key saves that one.
- **Prepared Bible slides:** read and shown only through `PreparedSaves` (the unsent texts are laid over). Such a slide
  goes to the wall by its id, with the text the SERVER has: a tap on one with a text on its way waits for it, 5 s at
  most, and the latest tap wins. Naživo shows the slide's text, not what stands in its fields (a refused one stays there).
- **Nameplates:** two fields in one save, each settles by itself; Zobraziť waits for the save (`nameplates-ui.md`).
- **Saved places:** their page has no line to the server (the study opens one with the first sermon), so nothing tells it
  that the server is back: it tries every 15 s (`trying_every`). A delete goes after the text of its own place, so Späť has the last words.
- **Sermon:** a save names the revision it was written on, so two never go beside each other (`MAY_GO_BESIDE = false`), and
  the server's answer may be two devices' texts put together (`merged`). It needs no `look`: the server says itself that
  somebody else was first.

- **`look`** is a read of the one thing's text as the server has it. Without it a try by itself minutes later writes over
  what somebody else wrote meanwhile. It compares texts, so a kind's texts must come back from the server as they were
  sent (trimmed on the page where the server trims).
- **A field left with nothing typed is not an answer** (`left`): the browser's window coming back to the front leaves it
  too. It tries again with a `look`, and an overtaken text stays put. Only typing on (`touched`) or an action on the
  thing (Zobraziť) writes over the other person's text.

- **A field that goes away while the page stays** (`field_gone`: the stream editor switches its output) sends its text at
  once like a page being closed. A `look` reads the list of the output on the page, so there the plate would be "gone"
  and its text thrown away.
- Another write of the same thing: `hold` before it and `free` after it, only where that write needs the newest text on
  the server. A held text does not go out when the page is closed.
- With each new line of the page (`live-events.md`) everything that waits goes: the server is back.
- 401, 403, 408, 429 and 5xx keep the text and try again; another 4xx is a refusal, and the same text is not sent again.
- `tests/e2e/unsent-texts.spec.ts` is the proof for all of them: the network cut, the page closed, the song opened again.
