---
paths:
  - "crates/presenter-ui/src/pages/bible*.rs"
  - "crates/presenter-ui/src/state/bible.rs"
  - "crates/presenter-ui/src/state/bible_deck.rs"
  - "crates/presenter-ui/src/state/bible_grid.rs"
  - "crates/presenter-ui/styles/verses.css"
  - "crates/presenter-persistence/src/repository/bible/presentation_order.rs"
  - "tests/e2e/wasm-bible.spec.ts"
  - "tests/e2e/bible-work-area.spec.ts"
  - "tests/e2e/bible-prepared-*.spec.ts"
---

# Bible page (`/ui/operator/bible`) — DOM contract & E2E determinism

The look and the way it works are the owner's (28.12.2026, #1142): `docs/mockups/look-bible-v1.html`.
The frame, the lists, the slides and the dialogs are those of Piesne (`frame.css`, `songs.css`,
`dialogs.css`); `verses.css` holds only what Biblia has besides.

- **Left** (`pages/bible.rs`): Verše = the verse console (`bible-console.md`), Pripravené, Nastavenie,
  and at its end what is on the wall. **Right:** on Verše the chapter (`bible_deck.rs`), on Pripravené
  the open presentation (`bible_prepared_slides.rs`).
- **The chapter:** its verses as pieces (a tap makes one ready), its slides, the ready passage in its
  place among them. `[data-ready=true]` is the slide Zobraziť sends (one, also of a passage of several),
  `[data-on-wall=true]` what the wall shows (`is_on_wall`: the same text of the same chapter as
  `OnNow::verse`). So in a test the FIRST card is verse 1 of the chapter: use `[data-ready=true]`.
  A phone draws only the ready slide, under the choice (`[data-role=console-preview]`). It must be
  seen above Zobraziť after a show, so there the pieces are one row that goes sideways and a screen
  under 780 px has no title.
- **A card names its verses without the translation** ("Ján 3:16"); the full references are fields in
  Úprava (`readyReferences` in `support.ts`).
- **What is ready is in view with the row after it** (`components/slide_list_scroll.rs`, the same
  for a song): a show makes the next slide ready, so the grid moves by itself.
- **"Do pripravenej"** (`bible_put.rs`) adds the ready passage to a chosen or a new presentation.
- **An open prepared presentation lies over a phone's lists** (`state/phone_over.rs`, like a song); its
  `.slides` is then the only scroller (#941).
- **An empty slide is a line** that parts two topics; shown, it takes the verse off the wall, and the
  console says so before.
- **Settle marker:** the books effect publishes `books_translation` as its LAST write (after a
  stale-answer check against the selected translation); `[data-role="bible-console"]` carries it as
  `data-books-translation`. E2E awaits that attribute after any main translation change, never a
  timing guess (#727 rule: a bigger poll timeout cannot fix a predicate).
- **E2E entry:** `selectPassage(page, query)` from `support.ts` types into the console field and
  waits for `data-preview-ready="true"` plus the ready card. A translation is picked with the bar's
  buttons: `[data-role="console-translation"][data-kind="main|secondary"][data-translation=<code>]`
  (`""` = Žiadny), never a select. NLT is never a main button. Since #921 a row shows only the
  preferred chips that fit (phone 3, desktop 4): a translation outside them is picked through ▾
  (`[data-role="console-translation-menu"][data-kind=…]`, then
  `[data-role="translation-option"][data-kind=…][data-translation=<code>]`).
- **Reproducing on the live dev server:** `http://dev2.lan:8080/ui/operator/bible`,
  `/bible/translations`, `/bible/books?translation=<code>`. Book codes are canonical and shared
  across full translations; `slk-mil` is partial (Gospels only).

## Prepared tab: order + archive (#874)

- `GET /bible/presentations` = ACTIVE only, by `position` (tablet, verse console, AI tools never see
  the archive); `?archived=true` = the archive. A new consumer that should see archived ones asks for
  them explicitly. `sermon_ids_on` (today's hand-off) leaves archived sermons out; `/ui/study` lists all.
- New, sermon-created and restored presentations go to the TOP (`move_to_top`). E2E that picked "the
  last card = the new one" broke; pick a card by name. The collapsed archive also carries
  `data-presentation-id`: scope selectors to `[data-role="presentation-card"]`.
- Every write transaction starts with its WRITE (sermon-prep rule): create = INSERT then one UPDATE
  with a subquery; reorder = position UPDATEs, THEN the active-set check (rollback = drop the txn);
  archive / restore = one conditional UPDATE. Concurrency test uses a FILE DB (`file_repo`), the
  in-memory one shares a cache and never shows SQLITE_BUSY.
- UI (`bible_prepared_list.rs`): keyed `<For>` (key = id + every shown field), the moved card's
  handle refocused after a move, drag ended by window `pointerup`/`pointercancel`, reorder PUTs
  serialized (newest waiting order only), list answers gated by `presentation_list_gen` and
  `presentation_order_sending`; a 409 just reloads (no toast). `BibleState` is `Copy`.
