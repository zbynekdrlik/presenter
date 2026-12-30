---
paths:
  - "crates/presenter-ui/src/state/phone_shell.rs"
  - "crates/presenter-ui/src/state/section.rs"
  - "crates/presenter-ui/src/components/phone_tab_bar.rs"
  - "crates/presenter-ui/src/components/phone_column.rs"
  - "crates/presenter-ui/src/components/header.rs"
  - "crates/presenter-ui/src/components/header_menus.rs"
  - "crates/presenter-ui/src/components/surface_nav.rs"
  - "crates/presenter-ui/src/state/phone_over.rs"
  - "crates/presenter-ui/src/state/tap_shield.rs"
  - "crates/presenter-ui/src/state/page_history.rs"
  - "crates/presenter-ui/src/state/theme.rs"
  - "crates/presenter-ui/styles/theme.css"
  - "crates/presenter-ui/styles/frame.css"
  - "crates/presenter-ui/styles/songs.css"
  - "tests/e2e/operator-songs-look.spec.ts"
  - "tests/e2e/phone-songs.spec.ts"
  - "tests/e2e/operator-stage-preview-layout.spec.ts"
  - "tests/e2e/operator-header-layout.spec.ts"
  - "crates/presenter-ui/src/components/stage_now.rs"
  - "crates/presenter-ui/src/components/more_sheet.rs"
  - "crates/presenter-ui/src/components/stage_layout_select.rs"
  - "crates/presenter-ui/src/components/ai_status.rs"
  - "crates/presenter-ui/src/components/resolume_status.rs"
  - "crates/presenter-ui/src/components/slide_list.rs"
  - "tests/e2e/phone-shell.spec.ts"
  - "tests/e2e/worship-touch.spec.ts"
  - "tests/e2e/operator-labels-h3.spec.ts"
---

# The operator on a phone (#850 B1)

The 2026-10-12 service failed from a phone: the burger never closed, the header was 1,112 px wide,
fields were 13.6 px (iOS zooms) and the Bible page was a 153 px nested scroll box.

- **One condition.** `state::phone_shell::PHONE_SHELL_QUERY` (`(max-width: 768px), (pointer: coarse)
  and (max-height: 500px)`) → `body[data-shell="phone"|"desktop"]` + `AppContext::phone_shell`.
  CSS keys on `[data-shell]` only; never add another "phone" media query. A landscape phone
  (844×390, coarse) is a phone; a short desktop window (fine pointer) is not — the spec pins both.
  Safari < 14 has no `MediaQueryList.addEventListener`: keep the `addListener` fallback.
- **Navigation** = `PhoneTabBar` + `state::section` (`Section` has the order, the Slovak label and the word
  of each section for the address, `body[data-view]` and the tab's memory; an unknown word is Piesne). The burger is gone; never bring back an overlay menu.
- **The tab's history has one owner** (`state/page_history.rs`, #1142): nobody else calls `pushState`, `back`
  or `go`. Each thing over a phone's page (the song, a prepared presentation, "Viac", each dialog and question)
  has an entry of its own, and an entry says what lies there on it. Whoever opens or closes something only sets
  its signal; the owner compares the entry with the page (`next_step`) and brings it there, also after a turn of
  the phone and after a reload. Three ways of doing it by hand before that lost an open song, left a dead Back
  and brought a deleted song back as an empty page. After Back or Forward the entry is right and the page follows
  it (`Entries::show`). The operator's page says what lies over it in `state/phone_over.rs` (`impl Page`); on a
  computer nothing does, but `go_to` closes the dialog and the question there too, or they stay over the wrong
  section. Known: Forward to a song does nothing on a phone on its side.
- **16 px fields** come from the rule for `(pointer: coarse)` in `base.css`: every page, every new field.
  It stands in `@supports`, because Safari 12 has no `max()` and with a `var()` in it that browser takes the
  size of what is around instead of skipping the line. The same goes for `min()` and `clamp()`.
- **No sideways scroll.** The 2026-10-15 offenders were the absolutely positioned brand-nav and
  the unwrapped timers row. A new flex row gets `flex-wrap`, a long token `overflow-wrap:
  anywhere`; `phone-shell.spec.ts` checks every section at 360×740, 390×844 and 844×390.
- **Touch never sends on press.** `slide_list.rs`: `pointerdown` triggers only for a mouse; touch
  and pen use `click`, cancelled when the pointer moved > 10 px (`moved_past_tap`). A scroll that
  starts on a card must send nothing (`worship-touch.spec.ts`, CDP `touchDrag`).
- **No second app on a phone:** the mirror of the stage (an iframe) is mounted only on a computer. A
  phone has a strip instead (`StageStrip`): the line that is on, the count of displays and Zmazať;
  Ableton and Sledovať stand in the bar while a song is open.
- **Height:** `100vh` would put the tab bar under a browser's toolbar; the phone's body has `100dvh`
  after it. Playwright has no dynamic toolbar, so only the computed value is testable.
- **Rail = landscape AND ≥ 560 px.** `interactive-widget=resizes-content` makes a small portrait
  phone wider than tall while the keyboard is open.
- **Header search:** the SONG search (songs, libraries) is in the desktop header row on every
  section, Biblia too (mockup v3, #875); picking a result shows it on Piesne (`Section::show_in`). Only a
  phone's Biblia drops it (#850 B2c): there the verse console's field is the reference AND the
  full-text verse search. The old header VERSE search is gone everywhere.
- **E2E:** profiles `PHONE_360` (360×740), `PHONE_390`, `PHONE_LANDSCAPE` in `support.ts`;
  `(pointer: coarse)` needs `hasTouch` (ui skill #569); tap with `.tap()`.

- **Piesne on a phone = the lists, and the song over them (#1142).** The lists scroll as one column;
  a tapped library or playlist brings its songs to the top (`components/phone_column.rs`, opened only
  through `components/catalog_open.rs`: list, dialog, search). A tapped song lies over the whole page
  (`state/phone_over.rs`, `body[data-song="open|list"]`): "Späť" in the bar, the tab Piesne and the
  phone's own Back return to the lists at the place they were. It opens only AFTER its slides are
  there, and then taps fall on nothing for 350 ms (`state/tap_shield.rs`), or the second tap of a
  double tap would send a slide. A song that AbleSet opened stays under the lists for the same
  reason, and so does one that loads when the operator is already in "Viac" or in another section.
  A reload keeps it, because the entry of the history has it. On its side a phone shows the lists and the song
  beside each other and nothing lies over anything.
  A list needs `toBeInViewport` in a spec: `toBeVisible` passes for a row that is scrolled away (the
  songs had a height of 0 on every phone for months, #1144).
- **Biblia the same way:** an open prepared presentation lies over its lists (`state/phone_over.rs` has
  both, `body[data-prepared]`), and leaving Pripravené forgets one still on its way. Nobody remembers
  which one was open: after a reload, or when it was deleted, its list is there.
- **ONE scroller under a finger (#941).** A scroller with nothing to scroll inside one that scrolls
  latches the finger: on SNV's data the page "froze" over a sermon's slides until a reload. The suite's
  headless Chromium passes the scroll on anyway, so a spec looks for a second scroller itself
  (`bible-prepared-phone.spec.ts`), never only drags. Reproduce on SNV read-only with
  MCP Playwright (abort every non-GET) and CDP `Input.dispatchTouchEvent`.
- **What the page says and asks is `ctx.talk`** (`components/talk.rs`, #1142), on every page: `good` / `bad` /
  `plain` say something in wstack's one `Message`, which owns how long it is seen; `undoable(words, undo)` has the
  key "Späť", and what is said meanwhile waits behind it (`withdraw` takes it back when it would undo something else
  by now); `bad_until_next` stays until it is pressed, `hush()` or the next message (a tap of the tablet that failed);
  `ask`, `ask_with` and `ask_name` are the page's questions. Never `confirm()` or `prompt()`: they stop the whole
  page, also the line that brings what is on the wall. The answer is an `Arc`: a `Callback` belongs to the row that asked and is gone when the row is drawn
  anew, and then the answer panics. A key of the page asks `talk.is_asking()` first. The message stands `--ws-bar` above the lower edge: a page
  whose own bar lies there says its height, so it is never over Zobraziť. A spec answers with `answer(page, yes)`.
- **What comes or goes over the page with a press** (a dialog, a question, a name, the sheet, a song;
  `operator-boxes.spec.ts`): a dialog opens only through `modal::open`, a question through `ctx.talk`. Then
  `Talk::shield` lets a tap fall on nothing for 350 ms (or the second tap of a double tap answers the question
  or sends a slide; a change of the section alone raises it not, the next tap is for another tab), a held Enter presses nothing twice, and a button pressed
  with a mouse gives the focus up, or Space would open the dialog again instead of going to the field. A spec
  that presses by coordinates waits first until `tap-shield` is hidden.

## The page's frame and look (#1142, `docs/mockups/look-songs-v1.html`, approved 28.12.2026)

- **What the look settles:** areas differ by their tone and have no frames; a row of a list is plain
  text and only the chosen one is filled; slides are black as on the wall; red says one thing only:
  it is on the wall (`beside_red` in `utils/color.rs` moves a part's own colour away from it); the
  song's parts have colours and a map under the song's name. `operator-songs-look.spec.ts` pins it.
- **Colours are wstack's** (`wstack-look`, themes `blue` and `turquoise`, chosen in Nastavenia →
  "Farby", `state/theme.rs`), and so are the six sizes of text (`--text-tiny` … `--text-big`) and the four
  corners (`--round-mark` … `--round-sheet`); its README says what each is for. A sheet names a variable, never
  a number: `scripts/ci/check_ui_names.py` refuses one. `theme.css` adds only what wstack has no name for
  (`--wall…`, `--on-live`), and what one page alone has gets its name in that page's sheet (`--clock` of the
  timers). wstack's classes (`ws-button`,
  `ws-row`, `ws-modes`, `ws-field`) come after the page's own sheets, so a rule of ours that changes
  one needs two classes. Safari 12 opens the desktop page: no `inset`, no `gap` in a flex box.
- **The bar** (`components/header.rs`, `frame.css`) is one row of 56 px on a computer: Piesne, Biblia
  (`IN_THE_BAR`), the menus Stránky / Obrazovky / Pripojenia, the search (it gives way first), the
  stage's layout and text, Naživo / Úprava, Nastavenia. The version stands at the end of Pripojenia
  and of the phone's sheet "Viac", not over the page.
- **Menus** (wstack's `Menu`) are mounted only on a computer; what is in them stays in the page, so the
  chips ask once and Pripojenia reads them through their `report` signals (`summarize`: a host in
  `error`, AI `unavailable` or a lost server = "Odpojené: <names>" with a red dot; a first question
  or a failed last call is no outage). One open at a time; Escape (focus back on the button), a press
  outside and a click on an item close it.
- **Every section button keeps `data-role="view-toggle"` + `data-view`**, also those in Stránky and
  Nastavenia, so the DOM order stays the order of `Section::ALL`. Specs open a section with `openView(page, id)`
  from `support.ts`, never by clicking a menu item; `headerMenu(page, id)` gives a menu's parts.
- **A dialog** is a `DialogBox` (`components/modal.rs`), which holds wstack's `Dialog`: it keeps the focus, gives it
  back, closes on Escape and lies over another one. `ws-main` = what it is for, `ws-bad` = what cannot be taken
  back, at the far end of its `ws-foot`; on a question both, and last. A tap beside it closes only a list
  (`beside_closes`), never something half written. Its content stays mounted while it is closed. The field it begins
  with has `data-ws-first`, on a phone only where writing is all there is to do (`first_on_a_computer`).
  `dialogs.css` has only what no part of wstack knows.
- **What is on now** (`components/stage_now.rs`): on Piesne and Biblia at the bottom of the left
  column (`SongNow` with the mirror, `VerseNow`), on the other sections the count and Zmazať in the
  bar, on a phone the strip. Exactly ONE copy is mounted (specs locate `clear-slide`, `stage-monitor`
  and `ableset-*` strictly). The mirror's scale `--mirror` belongs to the column's width (no
  `aspect-ratio` in Safari 12). A window up to 740 px high puts the keys beside a smaller mirror, or
  the lists would keep a row each; libraries give way before playlists (`flex-shrink: 1000`).
- **The lists' sizes** are per browser: the handle under Knižnice (`library-resizer`) and the one
  under Playlisty (`catalog-resizer`) set `--catalog-libraries-max` / `--catalog-playlists-max`
  (`components/catalog_resizer.rs`, ends on `lostpointercapture`, so a cancelled drag also stores).
- **Search results** hang under the bar and follow it when the new-version banner pushes it down. A
  spec waits for a result row first: `fill` + an immediate click lands before the list opens.
- **Ableton's warning** (`components/ableset_status.rs`) is the one status outside Pripojenia: "AbleSet: pieseň
  neoverená" only while slides run under an unconfirmed song (#1095), never just because the Ableton PC is off,
  and "Ableton: noty neprichádzajú" when Presenter cannot listen at its port (#1142). In the bar from 1360 px, else hanging under it without taking a tap.
- **Labels (H3):** Slovak, sentence case, no `text-transform: uppercase`. Data stays as stored.
  Controls of a computer are 40 px high except what the approved pictures draw smaller
  (`MOCKUP_DENSE` in `operator-labels-h3.spec.ts`); 48 px = show on the wall / clear the wall.
- **Shared controls:** keys, fields, rows and dialogs are wstack-look's (`ws-…`). A page places
  them and never restyles them. `operator-labels-h4.spec.ts`.
- **Looking at a change without building the server:** a debug build of the one program
  (`cargo rustc --target wasm32-unknown-unknown --bin operator`, `wasm-bindgen`) behind a small proxy
  that serves the page and `styles/` from the tree and everything else from a CI-built server.
- **"Viac" sheet** (`components/more_sheet.rs`): mounted once in the phone shell, toggled by
  `data-open`. ✕, a tap beside it, Escape and Back close it, and the shield (`state/tap_shield.rs`) takes the
  second tap of a double tap (the sheet is gone by then, the slide under it would go to the wall). A page loaded
  again has it closed. Stage controls mount per open: a closed sheet keeps no half-answered confirm.
- **The chips move** between the desktop header and the sheet when a window or an iPad crosses
  768 px, so `<Show>` disposes a mounted copy. A timer that outlives its component reads disposed
  signals and PANICS (`get_untracked`), and a stacked one doubles the polls. A poller in a
  component that can unmount holds its timer in `StoredValue::new_local(interval)` (dropped with
  the owner = cancelled, works on the host build, `on_cleanup` does not), and reads after an
  `await` with `try_get_untracked`. Never `interval.forget()` there.
- **Stage Output from a phone** = `StageLayoutSelect confirm=true`: the change waits for
  "Prepnúť"; the select keeps showing the layout on air. The desktop header switches at once. A
  refused POST puts the select back.

## The Bible Tablet and the Stream editor on a phone (#850 spec §14)

- `/ui/tablet` up to 720 px: the list and the slides take the screen in turn (`.is-collapsed`), the header wraps.
- 44 px targets on `(max-width: 720px), (pointer: coarse)` in `tablet.css`; the editor has the operator's shell (`body[data-shell]`, the bar, sheets, one owner of Back). `tests/e2e/phone-secondary-pages.spec.ts`.

## A phone-size check on a fresh database misses seeded content (#850 §14)

The E2E server starts with no stream scenes and no tablet presentations. A "no target under 44 px" sweep over an empty page passes without seeing a single card: seed the content through the REST routes and assert it rendered (`toHaveCount`) before measuring. Also compare a control's box with its neighbours, not only its size: the tablet's close button reached 44 px and landed on the list's first row.
