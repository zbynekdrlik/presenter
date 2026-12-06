---
paths:
  - "crates/presenter-core/src/listen/detect/**"
  - "crates/presenter-server/src/state/bible_suggestions.rs"
  - "crates/presenter-server/src/state/bible_suggestions/**"
  - "crates/presenter-ui/src/pages/bible_console/suggested.rs"
  - "crates/presenter-ui/src/state/bible_console_suggested.rs"
  - "crates/presenter-ui/src/state/bible_console_tips.rs"
  - "crates/presenter-ui/styles/bible_suggestions.css"
  - "crates/presenter-core/src/listen/ai_tips.rs"
  - "crates/presenter-server/src/state/ai_tips.rs"
  - "crates/presenter-server/src/router/ai_tips.rs"
  - "tests/e2e/bible-suggestions.spec.ts"
  - "tests/e2e/bible-suggestions-typing.spec.ts"
  - "tests/e2e/fixtures/listen/soniox-verse.jsonl"
---

# Verse suggestions from the mics (#852 C4 v1, spec §7.1–§7.4, §22.8)

- **Pure detector, core `listen/detect/`:** `lex` → `spoken_numbers` → `mask_translations` → book phrase
  (`books.rs`) → chapter/verse part (`spec.rs`) → resolver `resolve` against a structure. Numbers are chosen
  PER WORD, never per mic: English cardinals ("one hundred nineteen"; a unit never takes a teen, so "three
  sixteen" = 3, 16), first/second/third as book ordinals, Slovak cardinals + ordinals 1–199 in every
  case/gender (stem + ending tables; `sté` is excluded — folded `ste` = "you are").
- **Books = the A resolver's table only** (`resolver::parse` + `names_table::BOOK_KEYS` for the exactness
  check — the resolver keeps ONE candidate per book, its best form, so "Mark" arrives as a Prefix of the
  Slovak "Marka"; never a second name table). Speech is not typing: the phrase must equal a key, ≥ 3
  letters, not in `COMMON_WORD_KEYS` ("mal", "sám", "nám", "súd", "kráľ", "king" …) unless an ordinal
  precedes it. Translation names ("King James", NKJV/NIV/ESV/NLT, "Amplified (classic)", "the Message")
  become ONE `Barrier` token: never a book, and a number never crosses it (§22.8 "2 King James. 1:2.").
- **Between a book and its first number only keywords and commas** ("John is the one" is no
  reference); after the chapter up to 3 loose words before a VERSE keyword. Bare `<book> <n> <n>` =
  chapter + verse. A book without a chapter ("the book of Acts") = no card, but it seeds the mic's memory.
- **Per-mic memory, 2 min** (`MEMORY_WINDOW_SECS`): "verse five" / "piaty verš" / "chapter four" read the
  mic's last book + chapter, LOW confidence; another mic never borrows it.
- **Which numbering:** `sk`/`cs` sentences resolve against the MAIN translation; every other language
  (and an untagged sentence) against eng-kjv; an impossible chapter/verse drops. §7.3: a KJV-read reference
  whose chapter's verse count differs in the main translation (or is missing there) carries
  `numberingMayDiffer` → the card's "číslovanie sa môže líšiť". The card's book name is the main
  translation's.
- **The list (core `suggestions.rs`):** a service's HISTORY (#1043): newest first, ≤ 30, a card lives 3 h
  after its passage was LAST heard; an overlapping passage refreshes its card (same id); another mic within 20 s = `high`. A passage
  on the wall today is marked `alreadyShown` (at add time from "Táto bohoslužba" AND the passage on the wall now — a sermon slide is never in that list —, and by
  `record_shown_verse` → `mark_suggestions_shown` for EVERY show, a sermon slide too: `ShownVerse::of_broadcast`, SNV 29.11 Hosea 4:6), never repeated.
- **Server (`state/bible_suggestions.rs`):** ONE task from `start_listen` (never validate mode) subscribes
  to the transcript hub (a lag = resubscribe, missed sentences are not detected) and ticks the expiry every
  5 s. Structures cached (`StructureCache`, re-read on a main-translation change or after 10 min; no main
  stored → the first installed `slk-*`). Every detection = one INFO `presenter::listen::suggest` "verse
  reference heard" (mic, code/chapter/verses, confidence, `heard` quoted). Every change publishes
  `LiveEvent::BibleSuggestions { items }` (FULL list); `GET /bible/suggestions` = the same list. Each
  detection names its speaker (`speaker`: guest / interpreter / preacher, `#[serde(default)]`): core
  `ai_tips::speaker_of` over the transcription status (the mic's `guest` flag, whether any mic is the
  guest's, the mic's spoken language), set on the card `add` just put first (`set_newest_speaker`; an
  unknown speaker keeps the card's old one).
- **Wire (shared with T3's interpreter Bible area):** `/live/ws` frame
  `{"type":"bible_suggestions","items":[SuggestionDto…]}`, items newest first → `items[0]` is the latest
  detected reference. `SuggestionDto` (camelCase): `id, bookCode, bookNumber, book, chapter, verseStart?,
  verseEnd?, label, translationCode, confidence (low|medium|high), heard, micIds[], micLabel, language?,
  numberingMayDiffer, alreadyShown, detectedAt, expiresAt, text` (`text` = the verses in the main
  translation, ≤ 12 verses, empty for a chapter; read by the server before the list lock). The interpreter
  page feeds the newest card into T3's `BibleAreaModel::show_detected` ONCE per hearing
  (`newest_for_interpreter`, key = id + `detectedAt`: a republish after an expiry or a show is no new hearing).
- **UI "Návrhy AI" (`pages/bible_console/suggested.rs`, #1043 mockup v1):** `AppContext::bible_suggestions`
  (event + the operator resync's `GET /bible/suggestions`, generation-guarded). The section is always
  on screen: it carries this operator's "AI tipy" switch (a `ui-toggle`, `console-ai-tips`). The cards
  show only while the switch is ON — NEVER hidden because the field has text (#1024, owner 2.12.2026:
  he types a verse exactly when the hint helps; `bible-suggestions-typing.spec.ts`, list routed in,
  switch clicked on first). A card = label, speaker chip (`console-suggestion-source`, else the mic),
  "pred N s/min/h" (a 15 s clock), the passage text (2 lines, `console-suggestion-text`), "už bolo na
  stene", the heard line; cards heard > 30 min ago fold under `<details>` "Staršie návrhy (N)"
  (`state/bible_console_tips.rs`, pure); a tap = a `Picked` with the card's `translationCode` as `main` (like a "Táto bohoslužba" chip,
  `rebase` renames it) — PREVIEW only; only ZOBRAZIŤ sends; auto-show stays OFF. Desktop `order: 6` under
  the bar, before "Táto bohoslužba".
- **E2E (`bible-suggestions.spec.ts`):** its own server + fake Soniox with `soniox-verse.jsonl`, the real
  VBAN sender; asserts no `/bible/trigger*` POST before ZOBRAZIŤ and exactly one after, and (#1043) no
  fake connection while the switch is off, the card's speaker / time / text once on, `off:noDemand` after
  switching off.
- **AI tipy switch (#1043, owner 6.12.2026 "v noci resetovať na vypnuté"):** per operator = per browser
  (`presenter.aiTips.operator` in localStorage, a v4 uuid), default OFF. Server row `listen.aiTips`
  `{day, operators}` (core `ai_tips.rs`: an id counts only while `day == today`, so EVERY switch is off
  after the server's local midnight without a write; ≤ 32 operators, id 8–64 `[A-Za-z0-9-]`, else 422).
  `GET|PUT /bible/suggestions/tips` (`router/ai_tips.rs`, `state/ai_tips.rs`: save lock, audit row,
  INFO `AI tips switched`, the answer after the supervisor decided). The view
  `TranscriptionDemand {day, tipsOperators, interpreterScreens, needed, active, reason}` rides
  `LiveEvent::TranscriptionDemand` (one forwarding task from `start_listen`) and the operator resync;
  the line under the switch is `demand_line`. The dev deploy deletes `listen.aiTips`.
- **False positives are the main risk (review of the lane):** a spoken chapter ALONE before a word is
  speech ("Ján dva roky", "Mark one thing", "John two weeks ago") — it counts only at a pause (stop, comma,
  end, translation name) or with a keyword / `:` / `,`; a bare pair followed by another number is counting
  ("Numbers one two three four"). ASR digits keep counting before a word ("John 10 10 says"). `heard_around`
  cuts only at char boundaries (a U+00A0 before the reference once panicked the task). The task is
  supervised (a panicked pass restarts after 5 s, WARN).
- **A sentence cut after "N." (the assembler closes at every `.`, keep it so: a card must not wait for
  the next sentence):** the detector carries a sentence ending with a standalone 1–3 digit number + dot per
  mic and reads it with that mic's next sentence within 10 s (`CARRY_WINDOW_SECS`), keeping only references
  that run into the new sentence ("Čítame 2." + "Korinťanom 5, 17." = 2 Kor, never 1 Kor). In the lexer
  "N." is an ordinal only before a LOWER-case word ("28. verš"); before a capital the dot stays a Stop and
  `book_at` reads a digit + adjacent dot as the book's ordinal ("2. Korinťanom"), so "John 3. Verse 16"
  keeps JHN 3 and the relative 3:16.
