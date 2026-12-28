---
paths:
  - "data/reading-plans/**"
  - "scripts/dev/gen_reading_plan.py"
  - "crates/presenter-core/src/bible/reading_plan.rs"
  - "crates/presenter-core/src/bible/reading_plan/**"
  - "crates/presenter-study/src/reader/plan.rs"
  - "crates/presenter-ui/src/state/reading_plan.rs"
  - "crates/presenter-ui/src/pages/study/plan.rs"
  - "crates/presenter-ui/src/pages/study/plan/**"
  - "crates/presenter-ui/src/pages/study/audio/playlist.rs"
  - "crates/presenter-ui/src/pages/study/audio/fade.rs"
  - "crates/presenter-study/src/aloud/mp3.rs"
  - "crates/presenter-server/src/router/study/aloud.rs"
  - "tests/e2e/study-plan.spec.ts"
  - "crates/presenter-ui/src/pages/study/passages.rs"
  - "crates/presenter-ui/src/pages/study/folder_view.rs"
  - "tests/e2e/study-bookmark-reading.spec.ts"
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
- **API:** `GET /bible/study/plans/{id}` (`reader/plan.rs`), 404 for an unknown id; a
  passage no installed translation has stays in the answer with `translation: null` (the page says
  so) and is logged once as a WARN (`presenter::study::plan`).
- **UI:** `StudyView::Plan { day }` = `view=plan` (list) / `view=plan&day=N`; the plan is read once
  per page (`PlanState` on `Study`); the text only through `load_chapter` + the page `ChapterCache`.
  Entry = the ☰ row `study-menu-plan` (a rare entry is a menu row, #1058), which opens TODAY's day
  while the plan covers today (`open_today`, a `nav::replace` of the list). Settle marker
  `plan-day[data-day][data-state=loading|ready|error]`.
- **Day read aloud = a playlist over the #1051 player** (`audio/playlist.rs`), each range its OWN
  file (owner bug report 10.12.2026: "vôbec to netrafia začiatky a konce veršov"). Measured on SNV:
  the server's verse starts are right (inside the ~0.12–0.16 s silence between verses); the misses
  were the CLIENT's — a seek into an MP3 is approximate (worst on iOS Safari) and a range end judged
  from ~4 Hz `timeupdate` + a timer let a word of the next verse through. So:
  - **Server cut, cache only:** `GET /bible/study/audio/file/<key>.mp3?from=A&to=B` = exactly the
    frames from verse A's start to the next verse's start after B (the file's end for the chapter's
    last verse), led by its own Xing header (`mp3::slice`, times from `cache::range_times`, the
    nearer frame boundary), Range-aware (`stream_playback::bytes_response`), never a synthesis;
    404 for a range with no recorded verse, 422 for only one of `from` / `to`. Every verse start is
    a frame boundary (each verse is its own synthesis, joined frame by frame).
  - **Client:** a range = `play_range` (`slice_url`), played from 0: no seek, and its `ended` IS
    the range's end (never `timeupdate`). Times inside it go through the player's `FileClock`
    (`lead` = the place, `start` = the first verse); `verse_in_range` never shows the verse after the
    range. Another chapter is
    the usual `start` first (cached, never paid twice), the element PAUSED meanwhile; `play` sees
    the playlist's range for that chapter (`range_for`) and plays the range's file. `ended` moves on
    ONLY for the range's own recording (never the unlock clip's, never a file left while the next
    is prepared), never the reader's next-chapter continue.
  - **The place is said first (#1171, owner 28.12.2026: "citaci audio hlas mi necita aj miesto v
    biblii"):** `PlayItem::place` (`reading_plan::place_said`) is set on a chapter's FIRST range of a
    passage, for all its ranges; the next ranges of that chapter follow without a word, the
    passage's next chapter says only itself (`goes_on`). An item with a place always goes through
    `start` (the ask carries it); a tap on a verse inside a range drops it (`read_from`). It is in
    the SAME file as the verses (`&place=<key>`): a locked phone starts no extra file. The words are
    in `study-audio.md`. Bookmark folders say theirs too. While a passage is read, the place of the
    next one in the SAME chapter is asked for (`look_ahead`), so it starts straight from `ended`.
    ← in the place says it again, → goes to its first verse; another voice and ↻ read on without it.
  - **Fade** (`audio/fade.rs`, 60 ms in and out): Web Audio — `element.volume` is ignored on iOS.
    The element is routed `MediaElementAudioSourceNode → GainNode → destination` ONCE per page,
    only inside a tap that starts a day (a context made outside a gesture starts suspended, and a
    routed element in a suspended context is silent); every play resumes a suspended context. The
    gain drops to 0 before a range's file is set, ramps up on `playing` near its start
    (`fade_in_needed`), and ramps down to end with the file once `timeupdate` sees the end within
    0.35 s wall (`fade_out_window`); a resume mid-range or the reader's chapter is at full gain.
    No `AudioContext` (iOS 12 has only the prefixed one) = no fade, the audio plays as before.
    `data-fade="on"` on `study-audio` marks a routed element, `window.__presenterStudyFade`
    `{context, gain}` is the specs' read of it. The gain path is wired BEFORE the element is
    captured (a capture that cannot reach the gain goes straight to the speakers, never silence);
    every play (`play_now`) and the page coming back on screen resume a suspended context; a seek
    inside a range (← →, lock screen) puts the gain back to 1 and re-arms the fade out
    (`fade::full`). Once routed the element plays through the context for the page's life: a
    locked iPhone may pause a Web Audio graph (NOT verified on a device) — only after a plan day
    was started on that page.
  - "▶ Počúvať" in the verse sheet, a reader tap on another chapter and ✕ clear the playlist.
  - **"Pokračovať ďalším dňom" (owner 10.12.2026: "chcel by som mat moznost aktivovat aj citanie
    automaticky na dalsi den")** = the `plan-continue` checkbox under "▶ Počúvať deň", on the plan
    DAY only, per browser (localStorage `study.planContinue`, `"1"` = on, OFF by default — then the
    day stops at its end exactly as before; never the reader's `study.audioContinue`). `Playlist`
    carries `plan_day` (set by the day's `ListenButton` / verse tap through the optional
    `plan_day` prop; a bookmark folder passes none and never chains). At the day's end
    (`advance`, no next range) `plan::continue_after` → `reading_plan::next_listen_day` (switch
    off / the plan's last day = `None` = stop) → the next day's readable items (`listenable`)
    start from their first range under `<plan>:<N+1>` through the same `play_day` — no new tap:
    the element is unlocked and the fade routed by the first tap (`fade::install` is idempotent,
    `play_now` resumes the context). The page moves to `view=plan&day=N+1` (`nav::go`, Back
    returns to day N) only while day N is the view on screen with NO sheet over it; a reader
    opened by a verse hold, the ☰ menu or a sheet is not pulled away, the bar reads on. A next
    day with nothing readable stops (no skip to N+2). The switch is off (`disabled`) while the
    day's listen button is. The audio module knows the plan only through `plan_day` +
    `plan::continue_after` (accepted coupling; a callback on `Playlist` would be the next step if
    another list ever chains). A day chained on a LOCKED iPhone starts outside a gesture after a
    fetch, like the reader's next chapter: NOT verified on a device.
- **The list shows where the reader is (#1171):** the day whose reading aloud was started last is
  kept per browser (`study.planRead` = `<plan>:<day>`, `plan::install`), its row says "Číta sa" or
  "Naposledy" (`data-here=now|last`), its week is lit with "Tu si", and the list opens at it, else at
  today. Only a voice that is heard moves it: a day opened to look, or whose recording failed, does not.
- **The VERSE read is marked** (`plan-verse[data-reading=now]`, `reading_verse` = passage +
  chapter + verse, so the same verse in two passages is not both marked) and **followed**: it is
  scrolled into the middle of `study-plan` when off screen, unless the reader touched / scrolled
  in the last 10 s (`audio::follow_paused`); the tap that STARTS a reading clears that pause
  (`untouch`). The passage keeps `data-reading=now` for its heading.
- **A tap on a plan verse reads the day from it** (owner 10.12.2026: "ved ked chcem tak si mam
  vediet kliknut na vers ktory chcem citat"): `play_day_from_verse` = that verse's range starts
  there, the later ranges follow. **A hold** (`LongPress`, 500 ms / `contextmenu`) opens the verse
  sheet over that verse in the READER (`nav::go` + `nav::open_sheet`, `reader::long_press_opened`
  swallows the release click): every verse action works on the reader's chapter, Back closes the
  sheet, Back again returns to the day, the day's reading goes on. The plan's verses stay plain
  `number + text` (`PlanVerse`), no word / place sheet in the plan view.
- **E2E:** `study-plan.spec.ts` (fake Soniox like `study-audio.spec.ts`, `page.clock.setFixedTime`
  for "today"); the skipped verses are proven with a MutationObserver on `study-player-verse`, each
  range's own file with one on the `<audio>` element's `src` (`watchSources`); 390 / 360 px tests
  for the bar's fit, the verse mark + follow, the verse tap and the hold; the next-day chain (a tap on day 22's last verse → day 23's first range, the switch kept over a reload) and the last day's stop.
- **A bookmark folder reads the same way (#1070, owner 10.12.2026: "si robim zalozky o uzdraveni do
  priecinku health a chcel by som si tie verse citat/pocuvat").** The day's passage list is the
  SHARED `pages/study/passages.rs` (`Texts` = the chapters via `load_chapter` + `ChapterCache`,
  `PassageList` / `Passage` / `ListVerse` = number + text, mark + follow, tap = read from here, hold =
  the verse sheet; `ListenButton`) — one renderer, one player; never a second one. A list is a
  `Vec<BoundPassage>` + a playlist key; `ListCopy` gives its role prefix (`plan-verse`,
  `folder-verse`, so `/ui/usage` counts each list on its own) and words. `play_items(&[BoundPassage])`;
  `study_bookmarks::folder_passages` = one passage per bookmark in the folder's (top-first) order,
  label = its place, its one verse. `StudyView::Folder { folder }` = `view=folder` (default folder) /
  `view=folder&folder=<id>` (`pages/study/folder_view.rs`), entry = the Záložky sheet's
  `bookmarks-read` "▶ Čítať a počúvať" (only with rows, not while choosing, not over that folder's
  own view); `folder-bookmarks` "‹ Záložky" opens the sheet over the view. The folder is read again
  when that sheet closes and when a bookmark write lands while the view is shown
  (`Study::bookmark_edits`, bumped by the write queue and Späť); only the newest read lands. The
  playlist key = `folder:<id>:` + the bookmark ids in order (`folder_reading_key`): a folder changed
  in the sheet is another list, and a reading of its older version stops (`stop_if_stale`) — its
  passage indices no longer match the page. Settle markers `folder-view[data-state]` (the list) and
  `folder-passages[data-state]` (the texts). **Listen rule (both lists):** a translation the page
  cannot read aloud (the NLT, no key) is SKIPPED (`reading_plan::readable_items`) with the note
  `<prefix>-listen-skipped`; the button is off with its reason only when nothing is left. E2E:
  `study-bookmark-reading.spec.ts` (fake Soniox; folders + bookmarks made over the API). A
  one-verse range lasts 0.72 s with the fake: never `expect(...).toHaveAttribute("data-reading")`
  on it (Playwright's 100/250/500/1000 ms polls can miss it) — record the marks and sources with
  ONE MutationObserver (`watch` / `watched`) and assert the sequence after the reading's end (no
  passage marked, `data-playing=false`; `data-playing` alone is already false while preparing).
