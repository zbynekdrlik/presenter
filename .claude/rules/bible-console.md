---
paths:
  - "crates/presenter-ui/src/pages/bible_console/**"
  - "crates/presenter-ui/src/state/bible_console*.rs"
  - "crates/presenter-ui/src/state/bible_translations.rs"
  - "crates/presenter-ui/src/state/keyboard_inset.rs"
  - "crates/presenter-ui/styles/verses.css"
  - "tests/e2e/bible-console.spec.ts"
  - "tests/e2e/bible-console-selectors.spec.ts"
  - "tests/e2e/bible-translation-bar.spec.ts"
---

# The verse console (#850 B2)

- **The reference is resolved in the browser**: `presenter_core::bible::resolver::lookup` against
  `state::bible_console::versification(bs.books)` — the MAIN translation's `/bible/books`, verse
  counts placed by chapter NUMBER. Never a server round trip per keystroke.
- **First read = one answer (#850 S8):** `GET /bible/console-start?translation=<this browser's main>`
  brings preferences + books (same shape as `/bible/books`, `null` when unknown or unread). The books
  effect takes them only when the code matches; anything else reads `/bible/books`, so a switch and a
  failure behave as before. Two requests in a row cost a cold phone ~760 ms in the connection queue.
- **Pure half / thin half.** Everything decidable without a DOM lives in `state/bible_console*.rs`
  with host tests over the core's structure fixtures (`include_str!` of
  `presenter-core/src/bible/resolver/testdata/structure-*.json` — they are `/bible/books`
  snapshots). Components only wire signals.
- **Row keys carry label + detail.** A translation switch renames a row with the same passage; a
  keyed `<For>` never re-renders an unchanged key (ui skill #496).
- **`Picked`** (a tapped row / chip / search hit, a step) is valid only for the input it was made
  in; otherwise the first row is the target. It outlives a translation switch through
  `bible_console_step::rebase` (new book name; a translation without that verse falls back to the
  rows), and a walk compares by code + segment, never the renamed target. One effect clears it on
  every input change (a comparison alone brings it back when the same text is typed again), and
  disarms `focus_show`, on a main change too: Enter arms that only with a target, any later edit cancels.
- **Stale answers are dropped.** `preview_key` = passage + main + secondary + character limit; a
  `/bible/resolve` answer is applied only while it still equals the target's key (slow Wi-Fi).
- **Settle markers, never timing:** `[data-role=bible-console]` `data-preview-state` /
  `data-preview-ready` / `data-preview-reference`.
- **The console is the left side of the Live tab**; what it makes ready stands among the slides of
  its chapter at the right (`bible-page.md`), on a phone under the choice. On a desktop the field
  takes the focus whenever Biblia's Live tab becomes the shown page (`field.rs`, deferred like
  #819); never on a phone.
- **Kniha · kapitola · od verša · do verša (#1025, owner ruling 2.12.2026, reverses B2c's "never
  bring them back"):** four `<select>`s right under the field, always on screen
  (`pages/bible_console/selectors.rs`, pure half `state::bible_console_pick`, host-tested over the
  SEB structure fixture). They show `selector_source`: right after a show (`after_show`) the verse
  ON THE WALL (`on_air_target` reads the reference of `OnNow::verse` with the resolver, so a
  Companion / AI show fills them too), else the preview target (never a prepared sermon slide),
  else the wall. Options come from the main translation's `Versification` (books in canonical
  order, chapters with verses, the end list starts at the start verse). A change
  (`apply_change`: book → its 1:1, chapter → verse 1, a start past the end moves the end) is a
  `Picked` for the CURRENT input, clears `prepared` / `after_show` / `at_end` and so only moves
  the PREVIEW; the wall changes on ZOBRAZIŤ. Refused while a show is on its way (as ◀ / ▶). Each
  `<option>` carries `prop:selected` (the #827 async-list rule), a "—" placeholder while there is
  no passage (chapter / verses disabled then). Under a coarse pointer they are 16 px (iOS zooms otherwise). `bible-console-selectors.spec.ts` (phone 360 / 390,
  desktop 1280; plus a legacy `/bible/trigger` filling an idle console).
- **iOS autocorrect** is set with `set_attribute` (tachys 0.1.9 has no typed `autocorrect`).
- **E2E idioms:** a failed request is a malformed 200 (`not-json`); a race holds the request with
  `page.route` and releases it after the competing input is confirmed; a request is never
  unrouted before it answered.
- **After a show, wait for the PAGE, not the server:** the server holds the verse before the
  page has the trigger-slide answer, and a pick / step while that answer travels is refused
  (the select snaps back). Before the next pick wait for `data-preview-reference` to move past
  the shown passage (+ `data-preview-ready`), never only for `GET /bible/active-slide`
  (`bible-console-selectors.spec.ts` lost first tries this way, runs 49415420337 / 49390384486).

- **What clears the wall is far from Zobraziť** (`components/stage_now.rs`: on a phone the strip in
  the bar, on a desktop under the lists), so a second tap on a split verse never clears it. One key
  clears everything; "Len verš" is there only while a song is on beside the verse.
- **A show in flight is `aria-disabled`, never `disabled`:** a disabled button drops the focus to
  `<body>`, and the next Space goes to the global search, not to the next part. `show` itself
  refuses a second send. A failed show's inline error is set only while its verse is still the
  target; the toast always.
- **A held key never sends:** the desktop Enter moves the focus to ZOBRAZIŤ and its auto-repeat
  lands there, so the button drops an Enter or Space `keydown` with `repeat` set. E2E: a second `keyboard.down`
  without an `up` is the repeat.
- **Whoever sends is on the strip:** `/bible/trigger` (Companion, AI) stores the wall output and
  publishes `BibleSlide` too; only its Resolume path stays legacy until A2b.
- **No layout shift under a press:** on a phone `Console::keep_keyboard` stands on everything of
  Verše (also the open ▾ list on `<body>`), so a press outside a field leaves the focus and the
  keyboard. A blur brings the tab bar back, everything moves and the click lands on nothing; the
  closing keyboard is a `resize`, which would close the ▾ list.
- **No verse nobody chose:** the grid moves by itself, so a second click of a double one on a card is
  dropped (`utils/tap.rs::is_repeated`), Zobraziť takes no second tap for 350 ms after a show
  (`Console::resting`; Enter and Space it takes, the keyboard steps a long passage quickly),
  and a card takes no tap while cards come or go (`Console::settling`). The grid says so with
  `aria-busy`; in a test wait for `aria-busy="false"` before a tap on a card (`selectPassage` does).
- **A show has 5 s** (`SHOW_WITHIN_MS`): without an answer the keys come back and the page says it.
- **One way to the wall** (`pages/bible_console/wall.rs`): Zobraziť and a tap on a card send the
  same slide and make the next one ready, also with a text written in Úprava (`Console::corrections`:
  found by the text it corrects, since the same verse read again is another slide; they end when a verse
  of another chapter is shown). A sermon's slides are written only on Pripravené. A row, a chip, a piece of the chapter and ◀ / ▶ only make something ready.
- **On-air strip = server truth:** `OnNow::verse`, which only the page's line writes (`live-events.md`).
  The console neither reads the wall nor writes there what its own show answered.
- **Phone layout:** the bar with ◀ Zobraziť ▶ is `fixed` above the tab bar (a show empties the
  field and the rows go, a sticky bar jumped 180 px under the finger).
- **Errors:** a failed preview shows inline (Enter retries); a failed show shows inline AND a
  toast; neither changes the strip.

- **Stepping** (`state::bible_console_step`, `pages/bible_console/stepping.rs`): split slides →
  the typed segments (`walk`, kept while the field is empty after a show, left by a tap elsewhere) → the neighbouring
  verse via `Versification::step`, never into another book. ◀ / ▶ only move the preview (a
  `Picked` for the current input); after a show `advance_after_show` clears the field, pins the
  next target for the empty input and sets `after_show`. Typing resets it. The key names what it
  sends: a phone the verses ("Zobraziť Ján 3:16"), a desktop only the part ("Zobraziť 2 z 6"). The
  input effect keeps a `Picked` made for the value the input just took, or the pin dies with the
  clear. The primary is
  `disabled` only with no target; every wait is `aria-disabled`, so the focus stays for the next
  Enter or Space. No dead tap: over a failed preview it reads "SKÚSIŤ ZNOVA" and asks again, past
  the book's last verse it reads "KONIEC KNIHY" (`at_end`, cleared by ◀, typing, or a
  translation that goes on past it: `recheck_end`) and refuses. ◀ / ▶ refuse while a show is on its way: the show moves on from the preview
  when it lands, a step in between skips a part.
- **iOS keyboard:** `state::keyboard_inset` writes `body`'s `--kb-inset` from the visual
  viewport (0 when pinch-zoomed); the phone bar uses `bottom: var(--kb-inset)`; the tab bar hides
  while the console field has focus (`:has()`, iOS 15.4+). Playwright cannot open an iPhone
  keyboard: a tap on the ready card is the guaranteed path.

## The chapter and the translations

- **A card is kept by its text, not by its slide's id** (`state/bible_deck.rs::CardKey`): the same
  verse read again is another slide with another id, and with it the card, the caret and what was
  being written would go. When verses come before the card somebody writes in, the keyed `<For>` moves
  that card, which takes the focus away, and the letters go into the console's field;
  `utils/caret.rs::keep` gives it back.
- **On a phone the ready verse stands whole above the keys** (`bible_deck.rs::stand_above_the_keys`):
  after a show the page moves up by what is missing; while something is written in the field it is at
  the top.
- **The chapter is read once and the ready passage stands in it** (`reading.rs`, `state/bible_deck.rs`):
  the server packs the rest verse by verse (`verseByVerse`). A chapter that came with a warning (its
  second translation is missing, #826) is no source for the ready passage and is asked again at the
  next target; the warning is a toast and stands above the slides.
- **Translation bar** (`translation_bar.rs`, pure half `state::bible_translations`, #921 owner
  2026-11-09: "keď budem mať 100 prekladov, celá plocha budú tlačidlá"): each row is ONE line that
  never grows or scrolls. It holds the PREFERRED translations (`BibleState::preferred_main` /
  `preferred_secondary`, default SEB ROH SEVP KJV / NLT KJV) up to `console_chip_cap` (phone 3,
  desktop 4; the second row one fewer, "Žiadny" takes a place), the selected translation in the LAST place when it is not
  preferred (`row_chips`, never an extra chip), and ▾ (`console-translation-menu`, never
  `aria-pressed`) opening `components::translation_list` as a popover: every installed translation,
  short code + full name, grouped Slovenské / České / Anglické / Ďalšie (`translation_groups`), the
  main list without the NLT (`offered_as_main`). A pick selects and closes; Escape (a window
  CAPTURE listener that lives only while a list is open, `ListCloser`, so the operator's own window
  Escape never sees it) and the transparent backdrop close without one; leaving Biblia's Live tab
  closes it; an open list counts as an overlay for the window keys (`operator.rs`). Chips: `title` = full name, `aria-label` = "SEB — <name>",
  `min-width: max-content` (the cap is what keeps the line inside the panel, pinned by
  `bible-translation-bar.spec.ts` with four SNV translations routed in from the KJV,
  `tests/e2e/extra-translations.ts`). Labels: "Preklad" / "Pod ním". It writes the same `BibleState`
  signals as the selects, so #701 holds: localStorage per browser + the server default. "Žiadny"
  cannot clear the server default (`BiblePreferencesDraft` reads None as "keep").
- **The open ▾ list lives on `<body>` (#1027, owner 2.12.2026: "preview prekryje biblie na
  spodku"):** the popover and its backdrop go through leptos' `Portal`, because the Biblia column
  scrolls and CLIPS (desktop: the list ended under the wall preview) and the content after the bar
  sits in other stacking contexts (phone: backdrop + tab bar covered the last options). The list is
  `position: fixed` beside its row, placed at the ▾ press by `state::bible_translations::
  popover_place` (below the row, or above it when there is more room there, `max-height` = the
  room left, ≤ 420 px; it scrolls inside itself); a window `resize` closes it. Never put it back
  inside the column with a bigger z-index: no z-index escapes an `overflow` clip. Specs find it by
  `[data-role="translation-list"][data-kind=…]`, never as a descendant of the console. Pinned by
  `bible-translation-bar.spec.ts` (every option is `elementFromPoint`'s top at its centre, the
  last one taken by a real tap, phone + desktop, a preview showing).
- **Preferované preklady** (Biblia → Nastavenie, `pages/bible_preferred.rs`): one checkbox per
  translation and row (`preferred-translation`, data-kind + data-translation); a tick appends, an
  untick removes, saved at once as `BiblePreferencesDraft::preferred_main|secondary` (`Some` =
  replace, normalised in core: trimmed, deduplicated, ≤ 12). Every save carries BOTH lists and
  goes one at a time (`SaveQueue`: the newest waiting change follows the one on its way); a refused
  save re-reads the server's lists. `Scripture::change_preferences` applies one
  draft at a time, so the console's auto-save and a settings save never
  overwrite each other's fields. Stored inside the existing
  `bible-preferences` app-setting JSON (`#[serde(default)]`, no migration); `None` = the defaults,
  never written. The console's auto-save sends no lists, so it never clears them.
- **Log fields:** `/bible/resolve` carries `query` (non-empty input) + `device`; `/bible/trigger-slide`
  carries `source: "console"` + `device`. The server keeps `device` only for `touch` / `desktop`
  and counts `console` only when claimed. A prepared show keeps its own route (`source=prepared`).
- **Text search** (`text_search.rs`, `state::bible_console_search`): only when
  `wants_text_search` (words without a reference; never `zid 11 1`), 300 ms after the last
  keystroke, 10 hits labelled with the translation; a tap previews (a `Picked` from `hit_target`),
  never shows. An answer counts only for its input AND main translation. `build_fts_query` splits
  on punctuation, counts characters and keeps a combining accent inside its word (persistence
  `fts_query_tests`). Numbers stay as tokens: the AI tool calls it too, `Ján 3:16` must not
  answer with every verse holding "Ján". The console is the operator's only full-text verse
  search since B2c (the header search is gone on Biblia).
- **Window keys on Biblia (B2d, `state::global_keys`, host-tested):** with the focus outside a
  field, ←/→ press the console's ◀ / ▶ (the button's own `click()`, so its refusals hold: nothing
  loaded, a show on its way, the end of the book) and never move the song; Space or `/` focus the
  field (prevented, nothing typed). Only on the Live tab (`[data-bible-panel=live][data-visible=true]`),
  in Live and Edit mode alike. Piesne keeps ←/→ = song slides and Space = header search in Live
  mode; other sections: Space = header search, arrows nothing. Never taken: any key while a modal
  or the Viac sheet is open (`overlay_open`: `op.dialog`, `more_sheet_open`, the "Upraviť
  prezentáciu" dialog), and Space / `/` / Enter while a button, link or `role="button"` has the
  focus (`KeyFocus::Button`): Space presses Zhasnúť, ◀ / ▶, a translation button like any button
  (review of 65eab96c, a swallowed Space jumped to the field). Arrows still step from a focused
  button: after the desktop Enter the focus sits on Zobraziť. Pinned by `bible-console.spec.ts`
  (stage POST count unchanged on Biblia, one more on Piesne).

## "Táto bohoslužba" (B2d, `pages/bible_console/shown_today.rs`, `presenter-program/src/today.rs`)

- Server list, in memory, shared by every device: max 20, one entry per passage (code + chapter + verses, so another translation's name is the same entry), a repeat moves up,
  empty after the local date changes. The program records it before it tells `BibleSlide`,
  because the console reads `GET /bible/shown-today` when `OnNow::verse` changes (so Companion,
  AI and another operator's shows arrive too). No `LiveEvent` carries it.
- A sermon's slide is never recorded (`BibleShowSource::Sermon`, logged as `prepared`): its text is the
  preacher's cut, a chip would preview the whole verse, and it has its row under "Pripravené kazateľom".
  A plain presentation's slide is. Companion and the AI name only the book, so the code comes from
  `canonical_book`, never from the reference alone.
- One chip per shown slide's verses and a list of 20 are accepted: the label says what was on the wall.
  A chip for a verse another translation lacks toasts and keeps the preview; a tap waits for a show on its way, like ◀ / ▶. A tap on the previewed chip goes
  back to part 1 (the key does not change, so the preview effect will not).
- A chip is a `Picked` for the empty field with the entry's translation as `main`, so `rebase` renames
  it after a translation switch. A tap only previews. Hidden while empty and while the field has text.
- Mounted after the bar and the phone's ready card, so a long list never hides what Zobraziť sends and
  a chip appearing after a show never moves Zobraziť. The spec has
  its own server because the list starts empty (`bible-shown-today.spec.ts`).
