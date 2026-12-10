---
paths:
  - "data/reading-plans/**"
  - "scripts/dev/gen_reading_plan.py"
  - "crates/presenter-core/src/bible/reading_plan.rs"
  - "crates/presenter-core/src/bible/reading_plan/**"
  - "crates/presenter-server/src/router/bible/study_plan*"
  - "crates/presenter-ui/src/state/reading_plan.rs"
  - "crates/presenter-ui/src/pages/study/plan.rs"
  - "crates/presenter-ui/src/pages/study/plan/**"
  - "crates/presenter-ui/src/pages/study/audio/playlist.rs"
  - "tests/e2e/study-plan.spec.ts"
---

# Reading plan in Study (#1067)

Owner ROZHODNUTÉ 10.12.2026: the chronological Gospels (his workbook "Evanjelia za 8 tyzdnov.xlsx",
59 days 1.1.–28.2.2027) in `/ui/study` ONLY — never the verse console, never the wall — by days,
the Gospel named above every passage, MIL, read aloud.

- **Data = references only** (`data/reading-plans/<id>.json`, public repo): never Bible text. Made
  by `scripts/dev/gen_reading_plan.py <xlsx> <out> --id … --title … --translation slk-mil
  --fallback slk-seb` (stdlib zip/XML, no openpyxl on the boxes). Sheet 1 = day / date / refs
  (column E side notes ignored, a trailing `;` adds nothing); sheet 2 = weeks — their days come
  from the "Obdobie" dates, never from "Dni" (the spreadsheet turned `1-7` into a date serial).
- **One binding, on the server:** `presenter_core::bible::reading_plan::bind_plan` reads every
  reference with the ONE resolver (`parse` + `resolve`, only `Resolution::Passage`, no leftover —
  an ambiguous reference is refused, never guessed) against the plan's translations in order
  (`source_codes()`: `slk-mil`, then `fallbackTranslations`). MIL holds ONLY the four Gospels, so
  `2Pt` / `1Kor` / `Skutky` come from the SEB and the page tags them. `Mk 10:1a` reads the whole
  verse, the label keeps the `a`. A cross-chapter range is one segment per chapter (whole middle
  chapters). The label = the TRANSLATION's book name + the typed verses (`Lukáš 1:1-4`).
- **Tests bind every reference against real structures:** `resolver/testdata/structure-slk-mil.json`
  is SNV's `GET /bible/books?translation=slk-mil` (structure only). A new plan or a changed xlsx
  re-runs those tests; a reference that binds nowhere fails them.
- **API:** `GET /bible/study/plans/{id}` (`router/bible/study_plan.rs`), 404 for an unknown id; a
  passage no installed translation has stays in the answer with `translation: null` (the page says
  so) and is logged once as a WARN (`presenter::study::plan`).
- **UI:** `StudyView::Plan { day }` = `view=plan` (list) / `view=plan&day=N`; the plan is read once
  per page (`PlanState` on `Study`); the text only through `load_chapter` + the page `ChapterCache`.
  Entry = the ☰ row `study-menu-plan` (a rare entry is a menu row, #1058), which opens TODAY's day
  while the plan covers today (`open_today`, a `nav::replace` of the list). Settle marker
  `plan-day[data-day][data-state=loading|ready|error]`.
- **Day read aloud = a playlist over the #1051 player** (`audio/playlist.rs`): the day's ranges in
  order; a range in the chapter already loaded is a SEEK in its file, another chapter the usual
  `start` (cached, never paid twice). A range ends where the next verse starts (`end_of`):
  `timeupdate` is only ~4 Hz, so within 0.35 s of the end a one-shot `Timeout` (`range_timer`)
  lands on the end itself and re-checks the element's own clock (a pause or seek leaves it to the
  next `timeupdate`). At the file's end `ended` moves on ONLY for the range's own recording —
  never the 48 ms unlock clip's `ended`, never a file left while the next is prepared — and is
  never the reader's next-chapter continue. Another chapter = the element is PAUSED first, so the
  old file does not run on during the synthesis. `on_time` checks the range end FIRST, so the
  verse after a range is never shown. "▶ Počúvať" in the verse sheet and ✕ clear the playlist.
- **The plan's verses are plain `number + text`** (`plan/day.rs` `Passage`), a deliberate
  exception to "VerseBody is the ONE verse renderer": the plan view hosts no verse / word / place
  sheet (`StudyRoute::parse` drops them off the reader), so `VerseBody`'s taps would be dead.
- **Follow:** the passage being read scrolls into view (scoped to the day view's node) unless it
  is on screen or the reader touched / scrolled in the last 10 s (`audio::follow_paused`).
- **E2E:** `study-plan.spec.ts` (fake Soniox like `study-audio.spec.ts`, `page.clock.setFixedTime`
  for "today"); the skipped verses are proven with a MutationObserver on `study-player-verse`.
