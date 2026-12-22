---
paths:
  - "crates/presenter-ui/src/pages/study/**"
  - "crates/presenter-ui/src/state/study.rs"
  - "crates/presenter-ui/src/state/study_history.rs"
  - "crates/presenter-ui/src/state/study_search.rs"
  - "crates/presenter-persistence/src/repository/bible/query.rs"
  - "crates/presenter-server/src/router/bible/browse.rs"
  - "crates/presenter-ui/src/state/study_word.rs"
  - "crates/presenter-ui/src/state/study_field.rs"
  - "crates/presenter-ui/src/api/study.rs"
  - "crates/presenter-ui/styles/study.css"
  - "crates/presenter-server/src/router/study_pwa.rs"
  - "crates/presenter-server/src/ui/study_sw.js"
  - "tests/e2e/study-*.ts"
  - "crates/presenter-server/src/router/bible/study.rs"
  - "crates/presenter-server/src/state/bible_source/study.rs"
  - "crates/presenter-ui/src/pages/study/bookmarks.rs"
  - "crates/presenter-ui/src/state/study_bookmarks.rs"
  - "crates/presenter-ui/src/api/bookmarks.rs"
  - "crates/presenter-server/src/router/bible/bookmarks.rs"
  - "crates/presenter-server/src/state/study_bookmarks.rs"
  - "crates/presenter-persistence/src/repository/bible/study_bookmarks.rs"
  - "crates/presenter-persistence/src/repository/bible/study_bookmark_folders.rs"
  - "crates/presenter-server/src/state/study_bookmark_folders.rs"
  - "crates/presenter-server/src/router/bible/bookmark_folders.rs"
  - "crates/presenter-ui/src/pages/study/bookmark_folders.rs"
---

# The study page `/ui/study` (#851 S1–S5)

The preacher's reader, replacing MySword on his phone and tablet: reading, searching and sermon
preparation (the sermon views are in `sermon-prep.md`).

- **Nothing here reaches a wall (T11).** No trigger, clear or stage call; every test in the study
  specs ends with `finish()` (`study-support.ts`), which asserts that and the clean console. The test
  that passes through the operator empties `wallRequests` once it is back: the operator polls the
  stage.
- **Entry from the operator = the Stránky menu item "Štúdium"** (#875 H1, same tab), never a link in the
  Obrazovky surface list (those open a new tab). The page is also entered from `/`.
- **A chapter comes from `GET /bible/study/chapter`, in ONE function** (`api/study.rs::load_chapter`).
  An empty `verses` = this translation lacks it; specs gate it with a URL regex, it has no body.
- **The header = ONLY the place ▾, Biblia | Kázne, Záložky, ☰ (#1058, owner-approved mockup
  `docs/mockups/study-header-v1.html`, 09.12.2026).** Placement follows `/ui/usage` (#913): a rare
  control or a new setting is a ROW in the ☰ menu (`pages/study/menu.rs`, `s=menu`: Čítanie = text
  size A−/A+, Preklady, Čítanie nahlas; Kde si bol = Späť / Dopredu / two places / Celá história;
  O aplikácii = version), never a header button, and never without the owner's OK. The place is a
  button in the reader (`study-place-open`, focuses the field). `nav::open_menu` has two shapes:
  with a place AHEAD (and no other sheet) it REPLACES the place's own entry, `listed: true`, because
  a push would cut the browser's forward list and Dopredu would never light; otherwise it is PUSHED
  like any sheet (`listed: false`), so the system Back closes it. `listed` on a menu entry is the
  only mark of the two (`menu_replaced`). A replaced menu closes in place before every move
  (`from_menu`, `go`, `open_sheet`), and a popstate that lands on a listed `s=menu` entry (system
  Back left it) strips the sheet (`strip_left_menu`), so no place reopens the menu. Usage roles:
  the old header "Aa" is now `study-text-smaller` / `study-text-larger` (+ the row `study-text-size`),
  the place taps split between `study-place` (text) and `study-place-open` (▾ / padding) — add them
  up when reading `/ui/usage` across 09.12.2026.
  Specs reach ◀ ▶ through the menu (`study-navigation.spec.ts` `back()` / `forward()`); a tap on the
  page after a menu assertion needs `closeMenu()` first (the backdrop takes it).
- **Every view leads back to the verses in ONE tap, without the history (#966):** the header's
  Biblia | Kázne switch (`study-bible` / `study-sermons`, `aria-pressed` = where you are: Kázne in the
  sermon views, Biblia everywhere else) is on EVERY view; Biblia away from the reader opens
  `sermon_pane::reading_route` (the last reading place, its saved verse) and drops the sheet. A tab
  reopened there has no ◀ (owner, 2026-11-06; 2026-11-16: "je stale vela miest z ktorych sa neviem
  vratit do biblie"). A new view gets this for free; `study-back-to-reading.spec.ts` walks every
  non-reader view from a cold link — add a new view to its list.
  The header sits ABOVE a sheet's backdrop (`.study-head` z-index 9 > `.study-backdrop` 8): a modal
  sheet dims the page but never the header, so Biblia stays tappable (CI found the covered button, a
  `tap()` waiting out 180 s). Sheets never reach the header (phone ≤ 70/86 % from the bottom, ≥ 1024 px
  beside the text), except the place sheet, which covers a phone's whole screen (#1100, owner); a spec that taps the backdrop to close a sheet taps below y = 48. Strong's book row
  scrolls sideways on purpose — check the header's width, not the whole page.
- **The URL is the state.** `state::study::StudyRoute::{parse,to_url}`; every view AND sheet has a
  URL (`s=akcie|historia|menu|prekladN`), so the system Back closes a sheet. `v=3-12` = the
  selected verses. Moves go through `pages/study/nav.rs`, never a direct `route.set`.
- **`StudyHistory` mirrors the browser's list:** `history.state` = `<generation>:<index>`, the list's
  own id and the entry's index. A state of no list or of another one (the tab left the page and came
  back, or Back reached an older list) starts a NEW list at that entry (`nav::start_list`), so ◀ and
  a sheet's ✕, which only walk the list, can never leave the page. A sheet entry is `listed: false`:
  a step for Back, never a row of the history list, never a reason to light ▶. `nav::go` closes a
  sheet in place first and the entry stays unlisted, so Back never lands on a sheet and the place
  is no second row; only `nav::go_from_sheet` (a verse opened from the place sheet, #1100) keeps it. The list keeps 50; `base` is the browser index of `entries[0]`, and a push after
  going below it rebases there.
- **Settle markers, never timing:** `study-chapter[data-loaded-for="slk-seb:HEB.11"]` +
  `data-state=loading|ready|missing|error`, `search-results[data-loaded-for="slk-seb:viera"]`. A
  chapter on its way leaves the old text on screen; only the newest (`Study::pending`) may land.
- **The scroll is a plan** (`scroll.rs`): the owner of a move sets `ScrollPlan`, `settle` runs it
  in a `requestAnimationFrame` once that chapter (or that search) is on screen. `study.lastVerse` holds
  `<chapter key>|<verse>`, written for the chapter ON SCREEN and read only for that chapter: a saved
  verse is ignored anywhere else, and a link's `v=` wins over it (a reload keeps the place).
- **A tap on a verse's text highlights it** (`reader::on_text_tap`, `v=<n>` by `nav::replace`, no
  history entry; a second tap lets go; with the verse sheet open it grows the selection like the
  number; with Čísla on a KJV word tap highlights AND opens the word sheet, `VerseBody`'s `on_tap` runs first; with Čísla off a word is plain text, #913).
  Owner 2026-11-06: "aby bolo jasné, na ktorý sa fokusujem".
- **The header names the chapter on screen** (`study-place`, #913): `Chapter::Ready` in the reader, else "Štúdium". A long book gives way, its chapter never.
- **The field and the chips share one row** (`.study-tools`, #913). Up to 932 px the field leaves room while it has no focus (✕ and ▾ hidden, so the whole field is one target: at 360 px ▾ reached its middle and `tap()` hung to the 180 s limit on CI's slightly wider chips only), and with focus takes the row (`data-focused` + a sibling rule, not `:focus-within`: a tapped chip takes the focus too). `.study-suggest` still starts at 100 px.
- **Every installed translation is one tap behind ▾** (#921, owner 2026-11-09: "chcem mať tieto novo
  pridané preklady aj v štúdiu"): the favourites row = the favourites that fit
  (`state::bible_translations::study_chip_cap`: 4 under 420 px — `Study::narrow`, one `watch_media`
  at page start, so the field keeps ~94 px at 360 — else 5) + `study-translations-open` ▾, which opens
  the `s=preklady` sheet (`StudySheet::Translations`, `components::translation_list`, grouped by
  language, short code + full name). A pick is the chip's `switch()` (keeps the verse in place) and
  never changes the favourites; the open translation outside the shown chips takes the LAST chip's
  place (`favourite_row`, the chip keeps that slot, so a long press there still sets the slot). Long
  press keeps customising slots. Compare's column `<select>` already lists every translation. E2E:
  `pickTranslation` (`study-support.ts`) always goes through ▾ (a chip is tapped with `favourite`); the NLT, the fifth
  favourite, is in ▾ on a 360/390 phone. `study-translations.spec.ts` routes SNV's four extra
  translations in from the KJV (`tests/e2e/extra-translations.ts`).
- **A translation switch keeps the eye's verse at its screen offset** (`ScrollPlan::VerseAt`): the
  highlighted verse while it shows, else `verse_in_view`. `verse_in_view` reads 2 px below the
  landing gap (`SLACK_PX`): a landed verse sits at the gap and the verse before ends there plus a
  fraction of a pixel, so without the slack every switch stepped one verse back (20 → 16 in seven).
  `land` rounds its whole-pixel scroll step DOWN (`scroll_step`): rounding 412.53 up left the verse
  0.47 px above the reader's top and failed the `>= 0` E2E bound on CI only.
  `verse_offset` rounds DOWN too (`screen_offset`): read to the nearest, a verse landed at 172.8 read
  173 and every switch walked it a pixel down the screen. Read and landing must agree.
- **Its own app:** manifest + icons under `/ui/study/` (open book, `study_icons/`, not the tablet's
  "B"), `<link rel=manifest crossorigin="use-credentials">`: a cookie-less manifest fetch behind
  Cloudflare Access (`prsnv.newlevel.media`) gets the login page and Android offers no install. Dev2
  and the church sit on the Access bypass IP, so only a phone off-site shows that case.
- **A verse number works only on the route's chapter** (`reader::chapter_settled`): during a load
  the URL has moved on and the old text is on screen, so numbers are disabled and the sheet reads
  nothing from a chapter the route does not name.
- **Study search = every hit in the Bible's order (#983, owner 2026-11-20: "výsledky boli random miesta"):**
  Study sends `order=bible&limit=1000` (`results::fetch_search`, `SearchOrder::Bible`); the server orders
  book number, chapter, verse (both FTS and LIKE) and caps that order at 1000, relevance (the operator
  console, no `order=`) stays at 100. The server sends no total, so at 1000 the count line says
  "Zobrazených prvých 1000 výsledkov"; below it the count IS the total. The search view has its OWN
  translation row above the hits (`search-translation` chips = every searchable favourite, no chip cap:
  the row scrolls sideways; `state::study_search`, + ▾); the header's `study-favs` show on the reader
  only, so `favourite()` in a spec finds nothing on a search view. The favourites are ONE `Memo` in
  `SearchResults`, passed to every row (up to 1000 rows). Each hit row (`pages/study/hit.rs`) carries
  the favourites' codes (`hit-translation`): a tap reads that chapter through the page's
  `ChapterCache` (never an EMPTY chapter into the cache: the reader reads a cached chapter as Ready)
  and shows the hit's verses inline, a failed read is retried by the same chip, the hit's own code
  goes back to the marked text. The label names the chip pressed; the row tap, "Porovnať" and "+" act
  in the other translation only while its text is shown (`Shown::acting`), else in the hit's own.
  `data-book-number` on `search-hit` lets a spec check the order.
- **Back from a hit keeps the list:** `Search::Ready` stays for its key, nothing is asked again, and the
  offset by history index restores the scroll. Back with no offset: the route's verse, else the top.
- **A failed `/bible/books` is not silent** (`structures_failed`): inline card + retry, a neutral bar
  (never Začiatok/Koniec), and `suggest_unresolved`: a reference gets a hint, only words naming no
  book may search, or the reader gets a false "Nič sa nenašlo".
- **`touch-action: pan-y pinch-zoom`** on the reader: pan-y alone turned pinch-zoom off.
- **A verse number is a control (T3), the first thing on its verse's line** (#932, owner 2026-11-11:
  "zbytočne veľké odsadenie zľava a sprava"): `VerseBody`'s `lead` puts the button first in
  `p.study-line`. Phone shell: 10 px edges, the lines after the first run to that edge, the first
  starts at 40 px (`text-indent`, reset on the line's children); the button is a real 44 × 44 box,
  absolutely placed on the first line's middle from the screen's edge (`assertMinTapTarget`). Never
  a float with negative margins there: Chrome keeps it as an exclusion over the SECOND line too
  (measured: line 2 at 31 px). Specs read the glyph lines with a `Range`, never the `p` box.
  Desktop hangs it as a float in the 44 px gutter (negative margin, zero net width). Its click stops propagation: a number tap is never also a text tap. The
  reader has no chapter title (#932): the header's `study-place` names it, the chip the translation.
- **A translation lacking a place** answers no slides: `Chapter::Missing`, and `step_chapter` walks to
  its nearest chapter by the canonical book number, so the reader never gets stuck.
- **The field keeps an opened reference** (`Field::opened`): while that chapter is read, in any
  translation, the typed text stays so "2kor 5" is fixed to "1kor 5" in place (owner, 2026-11-06);
  another chapter, view or Back empties it (not while the field has focus). One `FieldPlace` effect
  owns the field's text for both this and the search query.
- **✕ and ▾ in the field** (owner, 2026-11-06): ✕ clears and keeps the focus; ▾
  (`field_recent.rs`) lists this browser's earlier searches (`state::study_recent`, localStorage
  `studyRecent`, 12, newest first, case/space duplicates move to the top). What is kept: the typed
  text on Enter, a row's label, "Book N" for a chapter cell, the Strong's number, the search words.
  A pick only FILLS the field (Enter opens it); typing, a blur or Escape closes the list.
- **A tap on a † is the note's** (`tapped_note`), never the verse's. **A chip tapped during a load**
  keeps the waiting `ScrollPlan`: what is on screen is the chapter being left. **`nav::replace` keeps
  `listed`** unless a sheet closes: a highlight on a closed sheet's step is no second row. **Whatever
  opens a passage leaves its text in the field** (`Field::open`), a row's label or "Book N" too.
- **The field shares the console's row builder** (`console_view`) and adds only the chapter grid and
  the text search (`state::study::suggest`; a word naming a book offers both, Enter opens the book). `Suggestions` shows while the field has focus and
  prevents `mousedown`'s default, or the blur removes a row before its `click`.
- **No dead buttons.** New actions are one `VerseAction` + its arm in `run` (`verse_actions.rs`).
  A new view is a `StudyView` variant. Scope chips and the quoted phrase are the server's (`scope`, D4):
  never filter on the client.
- **CSS:** `study.css` carries its own tokens on `.study` (`position: fixed` over the body). No `inset`
  shorthand: the bundle targets Safari 12. The phone test is `body[data-shell]`, the landscape row
  keys on `(orientation: landscape) and (min-width: 560px)` like the rail. ≥ 1024 px docks the
  sheets as the side pane.
- **The service worker has no `fetch` handler:** network-only, and a page under test stays
  `page.route`-able (Playwright does not see requests a worker makes).
- **The backdrop closes only on a press that started on it:** the finger of the long press that opened a
  sheet lifts over the backdrop, and that click would close the sheet at once.
- **The verse sheet covers the chapter bar on a phone:** the swipe on the text still turns the chapter.
- **E2E:** `study-support.ts`; a late answer is `gateRoute` + `landed()` + `settled()`, never
  `networkidle`; "only the newest lands" is proven to fail with the `pending` guard removed; `body` has no height under the fixed `.study`, so wait for
  `data-wasm-ready` with `state: "attached"`; a long press = `touchDrag` from a point to itself with the assertion
  in `whileHeld`; the deliberate NLT 503 is filtered by status, the failure paths are malformed 200s.
- **Local E2E of a UI change:** the server EMBEDS `presenter-ui/dist` (`include_dir!`), so a CI or
  `/opt/presenter-dev` binary runs the OLD UI. Build it (`cargo build --release -p presenter-server
  --features mock-integrations,test-helpers`, ~11 min) and stop `presenter-dev` for the run (the mock
  Resolume binds 8091). Run `bash scripts/build-ui.sh` FIRST: the server's `build.rs` never runs
  trunk, it only embeds `presenter-ui/dist` (re-run when `dist/index.html` changes), so a dist from
  build-ui.sh is patched and `finish()` sees no `integrity` warnings (#936, 2026-11-12: 159 study /
  sermon tests clean locally). A bare `trunk build` dist still gives those warnings.
- **Local UI builds need nightly and `--release`** (`.cargo/config.toml` has `build-std`):
  `RUSTUP_TOOLCHAIN=nightly trunk build --release`; on stable, wasm-bindgen fails with
  `__wbindgen_externref_table_alloc`, and a debug build floods the console with reactive warnings.
- **`refresh-dev-data` refuses as stale:** `cargo build --release -p presenter-importer --bin
  import_propresenter --bin ingest_bibles`.

## Bookmarks (#915, reshaped by #951; `pages/study/bookmarks.rs`, `/bible/study/bookmarks*`)

- **Server-side, one list per reader e-mail** (`AccessEmail`, `.claude/rules/access-identity.md`): a verified Access
  login, or the device cookie that login left (so the same phone keeps its list through the church's Access bypass,
  ROZHODNUTÉ 1, 2026-11-09). NULL = the shared list: the LAN address, a device that never logged in. An id of
  another list is 404. The e-mail is a convenience scope, never a protection: bookmarks are no secret.
- **"Where did I stop" (#951, owner 2026-11-14: "ja len potrebujem vediet kde som skoncil citanie"):** the list is
  NEWEST FIRST; a row = the place ("Hebrejom 11:4", `offered_name`) + a small translation tag + ONE ellipsized line
  of the verse's text, the whole row opens it. No rename, no "Presunúť sem" (both had 0 presses on SNV; the PATCH
  route is gone, the `name` column stays = the place). Reorder = a drag on the row's handle (`bookmark-drag`,
  `touch-action: none`, the `sermon_reorder.rs` pointer pattern; DOM half = the shared `components::drag_rows`,
  decisions = `nameplates::order`). Order PUTs and the bulk delete share ONE page-level queue
  (`Study::bookmark_writes`: one write at a time, the newest order before a delete), so a waiting order never lands
  after a delete as a 409 whose toast would replace Späť, and a write waiting when the sheet closes is still sent
  (the sheet's signals are written with `try_*` there). Delete = "Vybrať" (`bookmarks-choose`, the `Sheet`'s `action` slot) → a row tap
  chooses (`bookmark-pick`) → ONE "Zmazať (N)" (`bookmarks-delete`, the `Sheet`'s fixed `footer` slot) → Späť.
- **Newest first WITHOUT a migration:** the stored `position` keeps "ascending = older" (SNV's rows were 0..n
  oldest→newest); the repository flips at its edge: `list` reads `position DESC, id DESC`, every API index (create's
  `index`, delete's answered `index`, `PUT …/order`'s `ids`) is TOP-FIRST, `renumber` writes `len-1-i`, a create
  with no index goes to the TOP.
- **The row's text comes with the list, one query:** a correlated sub-select on `bible_passages`
  (`idx_bible_passages_place`, `verse_start <= v <= verse_end`) for the bookmark's translation, `COALESCE`d with the
  main translation (`bible preferences`; a remote NLT main reads its `structure_source`, the KJV), so an NLT row
  always has text; the state layer cuts it to
  160 chars (`excerpt`). A write answers `text: null`.
- **Bulk delete = `POST …/delete {ids}` in ONE transaction**, answered with each row's index in the list as it WAS
  (ascending). Späť re-creates them lowest index first (`restore_order`), so each lands on its old place; N single
  DELETEs could not (each index would be relative to an already shortened list). An unknown id deletes nothing (404).
  `PUT …/order` with any set but the whole list = 409 "Záložky sa medzitým zmenili — skús znova", the page reloads.
- **Rules live in `state/study_bookmarks.rs`** (`BookmarkRefusal` → 422, Slovak): trimmed name 1–80 chars, ≤ 100 per
  list (per FOLDER since #952), a place the translation really has (`bible_book_chapter_summaries`, so the NLT is checked against its
  structure with no request); the refusal names the book as the translation does. The row stores `book_name`.
- **The bookmark is added in the Záložky sheet, in ONE tap** (#996, owner 2026-11-24, as in MySword; was the verse
  sheet's "Pridať záložku" #932): `AddHere` (`bookmarks-add`) under the folder chips reads "Pridať Hebrejom 11:4" and
  adds into the folder SHOWN. The place (`bookmarks::here`, through `reading_place`) = the highlighted verse (`v=`, a
  text tap or a number) → `scroll::verse_in_view` → verse 1, only once `reader::chapter_settled` (else disabled +
  `bookmarks-add-why`, `add_disabled_reason`). The sheet stays open, `load` re-reads the list (new row on top), notice
  `added_notice`; a busy flag makes a double tap one add. The verse sheet has NO bookmark button (and no ▾ picker): its
  actions are Kopírovať (first, "Kopírovať (3 verše)" via `counted_label` like "Pridať do kázne"), Porovnať, Pridať do
  kázne, Odkazy. No `s=zalozka` (an old link opens the verse).
- **The list sheet starts every visit in `Loading`** and carries `data-state=loading|ready|error` (the spec's settle
  marker); its keyed `<For>` sits OUTSIDE the state match. A row's position is a `Memo` over the list, never captured.
- **E2E (`study-bookmarks.spec.ts`):** phone 390 (touch, `touchDrag`) and desktop 1280 (mouse); each test empties the
  list first (the server lives through the file); a drop on the row's own place sends no PUT. The add: text tap →
  Záložky → Pridať; no highlight = the verse at the top (`scrollToVerse`); off while the next chapter's read is gated.
- **Folders (#952, owner 2026-11-20: folders, not tags):** the default folder "Kde som skončil" is NO row — it is
  `study_bookmarks.folder_id IS NULL` (every bookmark from before #952); own folders are `study_bookmark_folders`
  (m20261120, incremental; never edit m20261108). Every bookmark call names its folder (`?folder=` on the list, a
  `folder` body field on writes; absent = default) and the repository checks the folder is the owner's FIRST
  (`ensure_folder`, inside the write's transaction) — another reader's folder is 404 for any use. Folder rules in
  `state/study_bookmark_folders.rs` (1–40 chars, ≤ 30, the default name reserved → 422); a name in use (case-blind)
  is the repository's 409; a folder delete takes its bookmarks in one transaction. `PUT …/bookmark-folders/order` exists (the design's folder
  reorder) with no UI caller yet: server-only on purpose, tested over HTTP. The folder is in the sheet's URL:
  `StudySheet::Bookmarks(Option<i64>)` = `s=zalozky` / `s=zalozky<id>`; a chip is a `nav::replace` (Back closes the
  sheet in one step) and remounts `BookmarksSheet`, whose `load` drops an answer for a folder no longer shown. An own
  folder's list is asked only after a folder read asked by THIS sheet answered (`fresh`, `Study::folder_reads`: only
  the newest read lands, the chips stay on screen meanwhile) and still holds it, else the default shows
  (`folder_gone`) — no 404 for a gone folder. Writes (order, delete, Späť)
  carry their folder (`ListUi::folder`, `Undo::Bookmarks { folder }`). New / rename = `window.prompt`, delete =
  `window.confirm` naming the count. Saving into a folder = its chip, then the sheet's add button (#996; the verse
  sheet's ▾ `FolderPicker` is gone). E2E: `study-bookmark-folders.spec.ts` (empties folders AND the default list
  first).

## Compare and cross-references (#851 S4, `pages/study/{compare,crossrefs}.rs`)

- **Compare is a view, its ◀ ▶ a `nav::replace`:** Back leaves it at once, the verses are no history
  rows. Stacked = phone shell; columns = `CompareLayout` (2, 3 at ≥ 1024 px), the spec's aligned grid.
- **Compare's bar is `◀ Čítať ▶` (#915):** Back alone cannot leave compare opened with no history (a
  reopened app), and the usage counters showed the bar's place text pressed as an exit. `Čítať` opens
  the lead translation at the verse; the place lives in the header (`compare::header_place`).
- **One `CompareCell` per chapter:** a chapter left behind drops its cell, so a late answer has nowhere
  to land; only what is on screen is asked (the NLT's 500 requests). A step inside a chapter asks nothing.
- **`study-compare[data-loaded-for="HEB.11.1"]`** = every shown translation answered or failed.
- **A chip writes the WHOLE list back (`listed`), never the fitted one** (`shown`): a narrow tablet must
  not shorten what a wider screen shows. `data-columns` = the columns on screen, not the layout's room:
  a grid with an empty track runs the verses diagonally.
- **Landing is keyed on the place AND the layout** (a rotation lands, a retry does not); Back's offset
  wins. Compare keeps `pane` in its route without showing it, so a tap on a row returns to the sermon.
- **A sheet in the way of a sheet:** "Odkazy" replaces the verse sheet, or `nav::go` closes only the top
  entry and a second Back lands on a sheet. `popstate`'s `sheet_only` needs the sheets to DIFFER: another
  verse of the same chapter is a move and scrolls.
- **Cross-references come once, whole (`limit=500`)** when the verse sheet opens, so the button can say
  `Odkazy (N)`; ten show first, the rest is local. URL: `v=16&s=odkazy`, not the spec's `x=`: a sheet
  over the selection like the others.
- **A row's tap and add use the translation of the text it shows** (`fallbackTranslation`): a verse
  the translation has no exact counterpart of opens the KJV. Only the NLT stays itself. A reference
  across chapters has no add button: a sermon passage stays in one chapter.

## Word sheet and Strong's view (#851 S5, `pages/study/{markup_view,word_sheet,strongs_view}.rs`)

- **`VerseBody` is the ONE verse renderer** of the reader and compare. A tap is read once per verse by
  delegation (`tapped_word`), not one closure per word; the chip re-renders a verse, one closure each.
  Badges are rendered only while on: a hidden badge would still be `textContent` and break
  `toContainText("Through faith")`. `text` stays what a copy or a sermon takes.
- **`w`/`wv` is the place, `w` may be foreign:** `wv` must name a tagged word on the page (`find_word`),
  `w` may be a derivation link's number. `word_sheet::install` drops a place with no word once the text
  answered (`Gone`, never while `Waiting`), so a bad URL leaves no sheet and a reload keeps a good one.
  Compare's page = the KJV column, on a phone only the verse shown: ◀ ▶ stay in it.
- **Links add entries, ◀ ▶ and tabs replace.** `popstate` uses `only_sheet_differs`, which also sees a
  change of word under the same sheet, or Back from a link scrolls. ✕ and the backdrop walk the whole run
  of word entries (`close_word_sheet`), only Back walks one. A list starting on the sheet: the walk ends on
  its first entry and `AfterPop::CloseSheet` closes it there, one ✕. "Všetky výskyty" walks the links first
  (`leave_word_sheet`), or a later Back reopens one; a `popstate` finishes what a walk left (`after_pop`).
- **A failed read keeps the word:** `TextFailed`, never `Gone` (only a Ready text with no such word or a
  chapter the translation lacks, or no KJV column in compare). The sheet has its own retry: a phone's
  backdrop covers the text's.
- **The modal word sheet reserves no space at ≥ 1024 px** (`:not([data-role="word-sheet"])`): §6.6, the
  reading position never moves. The other docked sheets still do.
- **A click ending a mouse selection is no tap** (`text_selected`).
- **No KJV word has two numbers in today's data** (0 of all verses): the tab test mocks a chapter.
- **The Strong's list stays in `Study::occurrences`:** Back asks nothing. A page lands only on the list
  that asked for it, right after what it holds (`land_page`). A scope chip is a `nav::replace`. The chips
  read `Study::book_counts`, so they outlive a scope change and a failed read. On a phone they are one
  sideways row (`assertNoHorizontalOverflow` flags such a row, so the spec checks the page itself).
- **`study-*` local E2E pace:** every test fails `finish()` on the local `integrity` line, so each one
  starts a new worker and re-imports: ~30 s per test.

## The read API (#851 D4, `router/bible/study.rs`, `state/bible_source/study.rs`)

- **Counts are verses, not words.** `occurrenceCount`, `total` and `perBook` count rows of
  `bible_strongs_occurrences`, the same rows the list shows. `perBook` always covers the whole Bible,
  `total` follows the scope.
- **Cross-references never call a remote API.** The NLT reads the KJV's text and says so with
  `fallbackTranslation`: ten rows would spend ten of 500 daily requests and fail whole with the API.
- **Cross-references are KJV-numbered, the reader is not (#1053):** `study_crossrefs` asks with
  `Numbering::kjv_place` (SEB Joel 4:8 → KJV 3:8, SEB Ps 51:3 → KJV 51:1, a title verse → KJV verse 1)
  and places every target through `renumbered` (`Numbering::exact`): KJV Joel 2:28-32 = SEB "Joel 3:1-5"
  from the SEB's own text, KJV Ps 60:1 = SEB 60:1-3 (title + verse). The UI never maps: it asks with
  the reader's numbers and opens what the server answers. `study_places.md` has the mapping's shapes.
  The asked verse uses the CLAMPING map on purpose: a verse past the KJV chapter's end (a split of its
  last verse) asks that last verse's list, never an empty one.
- **A verse with no exact counterpart comes from the KJV, never clamped:** a clamp shows a wrong verse
  under a true-looking label (pre-#1053: 1,337 rows in SEB and SEVP). The exact mapping answers `None`
  where the place-chip mapping would clamp (a join or split no count locates, a chapter the translation
  lacks), and the row then reads the KJV under its KJV numbers. Only the KJV's own gap keeps a place
  inside the chapter (3 John 15 → 14). Only a range's END is clamped (an end without an exact
  counterpart keeps the KJV's numbers). A range leaving the book reads to the book's end; only the label
  shows the other book. E2E: Acts 2:17 → SEB "Joel 3:1" opens `slk-seb:JOL.3`; SEB Ps 51:3 lists Acts 3:19.
- **A chapter the translation lacks answers 200 with no verses**, `prev`/`next` still move on (Joel 4
  exists in the SEB and not in the KJV, so the KJV is no judge of what exists); 404 = unknown translation
  or book. `BookScope` is the one scope parser (`all|ot|nt|<BOOK>`).
- **An exact phrase searches `content` only:** the FTS table also indexes the book name (`"job"` = 1,074
  hits, 54 real). A phrase of no words is an empty answer, never `%%`.
- **A study read has a book code, not a name.** `idx_bible_passages_reference` starts with the name, so
  `idx_bible_passages_place` (translation, code, chapter, verse) serves these lookups; without it each
  one scans the translation.

## Sermon specs

- **A spec opens its own sermon by id,** never `.first()`: the server lives through the whole file and the list runs by service date, so an earlier test's sermon comes first. Only the retry's fresh database hid this.
- **Repeating a spec locally:** the local-only `integrity` warning fails every test at `finish`, so each repeat restarts the server (~20 s). Filter it in a throwaway edit first. A `[pageerror]` line now carries the stack: read it before calling a failure a scroll or timing problem.
- **Search scope** lives in the URL (`scope=`, left out for `all`) and in the settle marker (`slk-seb|HEB:viera`, the scope before the query: a query holds any character); the book chip is the chapter still held behind the search, so a search opened from a bare URL has none. A quoted query matches the server's phrase rule, curly quotes included: `mark_matches` marks the whole run.

## No `<Show>` swapping a component with its own memos in a view branch (#1051)

The reader branch of `StudyPage`'s `body` once rendered `<Show when=player fallback=ChapterBar>`: the
fallback's memos (`previous`, `next`, `known`) were disposed under ChapterBar's own label effects, and
the next view change (Kázne, Všetky výskyty) panicked "Tried to access a reactive value that has
already been disposed" — the WASM died, the header kept the old chapter (local E2E: study-reader's
header test + four study-word-sheet tests). Keep such a component MOUNTED and hide it with CSS
(`.study[data-player=on] [data-role=study-chapter-bar]`); mount the extra piece from a PAGE-owned
`Memo` (`player_on`), so it is built once per change, not on every signal it reads. Run the whole
`study-*` + `sermon-*` set locally (206 tests, ~7 min, `--workers=1`) after touching the body.

## No signal write after a move from a spawned task (#1080)

A task that awaits a request and then calls `nav::go` / `open(...)` must NOT write its component's
own signals afterwards (`busy.try_set(false)` after the move): `try_set` still succeeds (the view is
replaced in a LATER task), it wakes the component's effects, then the move disposes the component and
the woken effect reads a disposed signal → WASM panic "Tried to access a reactive value that has
already been disposed" inside a task (CI E2E, pipeline 49349017779). Write back only on the paths that
stay on the page (a refusal); read cross-owner signals (a parent's `Memo` prop) with `try_get` in
render closures.

## No `on:scroll` on a view's scroller (#851)

Leptos 0.7 drops an `on:` closure with its view but leaves the listener on the element; the browser still delivers a scroll queued for that `<main>` (the reader landing on a verse, then Back in the same frame) → page error "closure invoked recursively or after being dropped" (intermittent CI flake in `study-compare`). The reader uses `use:save_on_scroll=(s, ticket)` (`scroll.rs`): its own `Closure`, removed in `on_cleanup` (cleanups run before the owner's stored values go). Spec: dispatch `scroll` on the detached element after Back.

## Verse number: tap selects, long press opens the sheet (#1035)

A short tap on `study-verse-number` = a text tap (highlight / let go); `LongPress` (500 ms, contextmenu too) opens `s=akcie` for the highlighted range if it holds the verse. On a wide screen the opened sheet covers the number, so the release `click` lands on the verse TEXT and would close the sheet again: `LONG_PRESS_OPENED` (reader.rs) swallows that one click and the scroller's `pointerdown` clears it. Specs open the sheet with `openVerseSheet` (`study-support.ts`, hold 700 ms); a bare `verseNumber().click()` only selects.
