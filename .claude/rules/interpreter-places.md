---
paths:
  - "crates/presenter-core/src/listen/places.rs"
  - "crates/presenter-core/src/listen/places/**"
  - "crates/presenter-core/src/listen/guest_mic.rs"
  - "crates/presenter-server/src/state/interpreter_places.rs"
  - "crates/presenter-server/src/state/interpreter_places/**"
  - "crates/presenter-ui/src/components/interpreter/places.rs"
  - "crates/presenter-ui/src/components/interpreter/reader.rs"
  - "crates/presenter-ui/src/state/interpreter_places.rs"
  - "crates/presenter-ui/src/pages/interpreter.rs"
  - "crates/presenter-ui/src/components/interpreter/transcript.rs"
  - "tests/e2e/interpreter-places.spec.ts"
  - "tests/e2e/fixtures/listen/soniox-places.jsonl"
---

# The interpreter's Bible places and his own reader (#1042)

Owner 6.12.2026 + ROZHODNUTÉ (mockup v1 @47aeea92): the interpreter needs the places the GUEST
names, extremely fast, with a history and the translation named, and a reader of his OWN in the
right column. He never sees the wall.

- **Whose speech:** core `guest_mic::interpreter_hears(sessions, mic, language)` is the ONE rule,
  shared with the transcript column (`transcript.rs::shows_text` calls it): the chosen guest mic
  (`guest` on its session, the last received wins), else a mic whose speaker is foreign — and in
  BOTH cases never an `sk`/`cs`-tagged text (#1031 round 3, ROZHODNUTÉ 15.12.2026: the no-guest
  fallback showed the interpreter's Slovak once the choice let go in the DEV replay). A tail is
  probed cut before its first Slovak-tagged word (`TranscriptTail::without_slovak`, `listen-asr.md`). Never a
  second copy of the rule.
- **Separate from the operator's suggestions** (`state/bible_suggestions.rs`, #1043's area): its own
  task `state/interpreter_places.rs` on the transcript hub, its own `Detector` and `StructureCache`,
  its own list (core `places::GuestPlaces`), its own event `LiveEvent::InterpreterPlaces { items }`
  (FULL list, also in what a new line is told). Never feed the interpreter from `BibleSuggestions`.
- **Latency = detect on the TAIL:** every `tail` (final + partial text) is probed on a CLONE of the
  detector (`Detector: Clone`), so the real per-mic memory / carry only ever sees closed sentences;
  `GuestPlaces::set_open` replaces the mic's open places each tail, `settle` swaps them for the
  closed sentence's. An open place keeps the id (and first time) of the place it repeats; publish
  only when `items()` changed. Budget: tail → event < 250 ms (server test), guest's words sent →
  place on the tablet ≤ 1 s (`interpreter-places.spec.ts`, fake Soniox `sent[]` log, 25 ms poll).
- **The list:** newest first, ≤ 20, 4 h life; the same place (book + chapter, overlapping verses or
  a whole chapter) moves up with the new time and keeps its id. Translation: the detector's
  `Detection::translation` (the nearest name AFTER the reference before the next reference, else
  the nearest before it — a name taken as "after" is never also the next one's "before";
  `tokens::Kind::Barrier(label)` carries the short label), or a later sentence of that mic naming one
  alone within 20 s (`name_translation`).
- **UI (`components/interpreter/{places,reader}.rs`, pure half `state/interpreter_places.rs`):** the
  list renders only with places; ≥ 3 in full, older dimmed; the newest has a yellow edge for 60 s,
  the place he read last has the ground `--chosen` with "Späť". The reader replaces the side column
  (`data-reading="true"` hides list / tips / numbers, they stay MOUNTED); its state is the device's
  (`PlacesModel::reading`), nothing else moves it. Chapter = `GET /bible/study/chapter`
  (`api::chapter::load_chapter`, whose `ChapterText` carries `prev`/`next` across books); settle marker
  `interpreter-reader-text[data-loaded-for="<code>:<BOOK>.<ch>"][data-state]`, only the newest read
  lands; landing = scroll the verse's `offsetTop` in a rAF (`try_` reads). A newer settled place = the
  yellow bar "Nové miesto … Otvoriť", never a jump; "Miesta" (back) stores the verse at the top for Späť.
- **No wall:** the page reads no `BibleSlide` / `BibleCleared` / `/bible/active-slide`; the E2E
  asserts no wall request from the tablet and that a wall show never appears on it.
- **While he reads, the tips and numbers are hidden too** (mockup v1 screen 2: the reader is the
  whole side column); they stay mounted, so nothing is lost and they are back on "Miesta". The column scrolls when its
  parts need more room than it has, on a phone always, and there the reader fills it;
  `components/interpreter/mod.rs::show` brings what he opened to its top and moves nothing but the
  column (`scroll_into_view` moved the page too). On its side and in usual letters the numbers and names stay
  at the bottom of the column (`position: sticky`).
- **Room is tested** (`interpreter-room.spec.ts`): the names of the places stand whole and break only
  before the verses, at least three places are seen in full, text on `--chosen` is `--soft` or
  stronger (`--muted` is 4.1:1 there), small and low phones keep a readable line of the chapter under
  the yellow bar. For that a row of the list (`--place-scale`) and what stands around the chapter
  (`--around-scale`) stop growing before A+ 2.0 where the screen is small, and from 1.5 on
  (`LARGE_LETTERS`) the key of a row stands under the name. What opens, closes or leaves the list under a
  finger raises the `TapShield`, also the cross of a tip.
- **Translation names that are everyday words** ("the message", "amplified", "amp",
  `tokens::EVERYDAY_NAMES`) stay a barrier but carry a label only with "in / from / per / using
  (the) …" before or "translation / version / Bible / paraphrase / classic" after — "the message of
  John 3:16" is no MSG. Only references that survive the carry filter and `finish` take a name.
- **One detection = one place:** within one sentence a known place is claimed once ("Luke 24" then
  "verse 38 … verse 44" = 24:38 refines the chapter, 24:44 is new); ids are given in the order said.
  An open place keeps the words it was first shown with while its label stays (a growing tail is no
  event to every `/live/ws` client); the list is a `<For>` keyed by what a row shows, its position,
  clock and "reading" state reactive inside the row.
- **The 1 s E2E bound is the owner's budget, kept per-PR on purpose:** the path has no GPU / encoder
  work (unlike the #386 NDI latency check). If shared-runner load ever false-reds it, move that
  assertion to an on-demand workflow like `ndi-latency.yml` — never raise the bound.
- **Transcript underline (mockup v1 screen 1):** `Detection::said` = the reference's own words
  (`text[span]` of the detector's existing span, clamped to THIS sentence after a carried "N.").
  `PlaceDto::said` (`#[serde(default)]`) = the wordings of every CLOSED sentence that named the place
  (≤ `MAX_SAID` = 4, once each, newest last), so "Luke chapter 24." + "verse 38" keeps both
  underlined; an open sentence adds none (its words may still change, and a tail stays no event).
  The column cuts each CLOSED sentence with the pure `mark_runs(text, mic, place_words(items))`
  (`state/interpreter_places.rs`: every exact occurrence of a wording on ITS mic, overlaps merged,
  blank words ignored) into `<mark data-role="transcript-place">` (underlined in `--accent`, no
  background); the open tail is never marked (mockup: the partial words are plain). Known limit: a
  relative wording ("verse 38") is underlined wherever that mic says it again while the place lives
  (4 h). Marks follow the places list (an expired place loses its marks). No second detection path,
  no sentence ids on the wire; no tap on the mark (the mockup has none).
