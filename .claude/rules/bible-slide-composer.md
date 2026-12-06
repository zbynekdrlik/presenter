---
paths:
  - "crates/presenter-server/src/state/slides/compose.rs"
  - "crates/presenter-server/src/state/slides/tests.rs"
  - "crates/presenter-server/src/state/slides/verse_split.rs"
  - "crates/presenter-server/src/state/slides/repack.rs"
  - "crates/presenter-server/src/state/slides/repack_tests.rs"
  - "crates/presenter-server/src/state/bible_repack.rs"
  - "crates/presenter-ui/src/pages/bible_prepared.rs"
  - "crates/presenter-server/src/router/bible/resolve.rs"
  - "crates/presenter-ui/src/state/bible_grid.rs"
  - "crates/presenter-server/src/ai/bible_validator.rs"
  - "crates/presenter-server/src/state/bible.rs"
  - "crates/presenter-server/src/state/bible_labels.rs"
  - "crates/presenter-server/src/state/bible/legacy_wall_tests.rs"
  - "crates/presenter-server/src/resolume/handlers.rs"
  - "crates/presenter-ui/src/pages/bible_slides.rs"
---

# Bible slide composer + the legacy trigger path (#824, #828)

## Character limit = the LONGER text, in characters (#828)

`compose_bible_slides` adds a verse to the current slide only if NEITHER the
main NOR the translation accumulator would exceed `character_limit`
(`SlideDraft::would_exceed`). Count with `chars().count()`, never `.len()`:
`.len()` is UTF-8 bytes, so every Slovak diacritic used to count twice and an
English secondary line was never measured at all. The slide construction lives
in `BibleSlideFrame::push_slide`; keep `compose_bible_slides` a thin loop (it
sat at 115/120 lines before #828).

## Verses on one slide: ONE space, never a newline (#1039)

Owner ROZHODNUTÉ 6.12.2026 ("defaultne to tak ma byt", reverses the old `\n`-joined lines):
consecutive verses of one slide continue in the same text separated by ONE space —
`38. text 39. text` — in the main AND the translation text, everywhere: both composers
(`push_line`, `VerseAccumulator`), the re-pack, the sermon `render_item` text
(`RenderedItem::numbered_text`) and the legacy `/bible/trigger` text (`numbered_verse_text`,
was a blank line). One constant `state/slides/verse_text.rs::VERSE_SEPARATOR`. The space counts
one character exactly like the newline did, so no slide split changed
(`separator_tests.rs::the_space_counts_like_the_newline_did_so_the_splits_stay`).

Reading a slide text back goes through ONE parser, `verse_text::read_verse_text(text, known)`
(re-pack, the sermon outage fallback `stored_verse_lines`): a text with `\n` is the old format
(one verse per line, blank lines skipped); otherwise the markers ` N. ` are searched in verse order
by `KnownVerses`: a MAIN text = `Exact(metadata_verse_numbers)` — only the list's NEXT number is a
marker (a sermon's struck verse 2 or a later "13. " inside verse 11 is text); if it is not in the
text the list is stale and the rest reads `N+1`. A TRANSLATION = `MaySkip(main numbers)` — the
list's later numbers in list order, the nearest one present wins (a translation may lack a verse).
`Unknown` (no metadata, or a list not naming the first verse) = `N+1`. A part (`16a. `) is always
alone. NEVER a bare `\d+\. ` split. Where the next number also stands inside the verse before it,
the occurrence after punctuation wins (`… prišli. 12. Na`), else the earliest — the words are
identical either way, only the boundary moves (`a_number_with_a_dot_inside_a_verse_keeps_every_word`,
`a_later_verse_number_inside_a_verse_keeps_the_real_next_verse`). A re-pack rewrites old newline
slides with spaces; stored slides are NOT converted otherwise (a re-pack runs after a limit change,
a sermon regenerates on its next write).

## The limit is a HARD maximum — a verse that does not fit is split (#1026)

Owner, 2.12.2026 (reverses #434 "a lone oversized verse stays whole"): as many
whole verses as fit go on a slide; a verse whose line does not fit on its own is
split into the SMALLEST number of parts N (2, then 3, …) where every part fits —
main AND translation into the same N, each part of both ≤ limit in `chars()`.
One pure module, `state/slides/verse_split.rs` (`split_verse`), used by both
composers; never a second splitter.

- Part lines are `"{verse}{letter}. {text}"` — `16a. `, `16b. `, … (`part_letter`,
  `z` → `aa`); each part keeps its verse number in the slide data
  (`BibleSlideVerseRef` 16–16) and the passage's label (#292: every slide of a
  passage shows the same reference).
- Cuts: word boundaries near `k/N` of the joined length; a clause end
  (`. ; : , ! ?`) within a quarter part of the even cut wins, otherwise the
  nearest boundary; if the clause-end cut does not fit, the plain nearest is
  tried before N grows. Only a single word longer than the limit is ever cut
  inside (`split_by_characters`, the last resort that keeps the maximum hard).
  Its chunks are even (sizes differ by ≤ 1, a space kept with the character
  before it), so no part is empty or whitespace only, and it makes at most
  `len / MIN_PART_TEXT` (10) parts: a limit below the `16a. ` label (the
  Prepared page accepts 1..4000) never gives one slide per character.
- A split verse never shares a slide: the draft is flushed, its parts each get a
  slide, packing continues after the last part. A translation with fewer words
  than parts gets empty lines; a main part with no word shows `…` (an empty main
  would drop the slide with its translation).
- The console's "add to sermon" (`state/sermons/append.rs::item_ranges`) counts
  the parts of a split verse once: a range starting inside the last item merges
  into it. A card caption names its part (`Ján 3:4a`,
  `state::bible_grid::slide_verse_label`, from the `4a. ` line prefix).
- The sermon outage fallback (`state/sermons/generate.rs::stored_verse_lines`)
  reads `16a. ` / `16b. ` lines back as ONE verse (parts joined with a space).

The AI item composer (`VerseAccumulator::slide_texts`, main text only — AI slides
carry no translation) splits a lone over-limit verse at flush, AFTER #394 merged
same-number fragments; the bible validator's length rule has NO lone-verse
exception any more and its verse prefix accepts `16a. `. Move the composers and
the validator TOGETHER, or the composer emits a slide the validator rejects and
the agent loops (#784). The system prompt (rule 8) tells the model the server
splits a long verse itself.

The operator card shows the same count: `slide_body_view` renders a
`data-role="slide-char-count"` badge per text (`data-field="main|translation"`,
`data-over="true"` above `BibleState.character_limit`), computed by the
host-tested `state::bible::slide_char_count` — the same `chars()` rule as the
server, so the badge and the split always agree (since #1026 a composed card is
never over the limit; `data-over` is left for an edited or legacy slide).
`tests/e2e/bible-slide-char-count.spec.ts` pins the split on the cards (1 Ján
1:1-3 at 50, Ester 8:9 at 300).

## Which verses a slide's reference names (#1028)

Owner, 2.12.2026: no end verse entered -> the reference names only the verse(s) ON the slide; an
explicit start + end -> that passage's start-end. `ReferenceScope` (compose.rs) carries it:
`/bible/resolve` WITHOUT `verseEnd` (the console's whole chapter, "neh 4") composes with
`EachSlide` (`AppState::generate_bible_slides_scoped` -> `compose_bible_slides_scoped`):
each slide's main AND secondary label is built from its own `draft.verses` (`4:14`, `4:1-2`,
a split part `4:3a` via `SlideDraft::part`). Everything else (an explicit range, the AI tools,
sermons, legacy paths) is `Passage`: the whole range on every slide (#292). The bug it fixes:
SNV showed verse 14 of a chapter preview as "Nehemiáš 4:1-23 (ROH)" — since the #850 console
(4bafbba3) a chapter loads with verse 1 and no end, while the old inputs mirrored the start verse
into the end (#702), so a lone verse never carried a chapter label. The grid title
(`state::bible_grid::passage_title`) spans the slides' metadata when their references differ.
Pinned by `router/bible/resolve_reference_tests.rs` and the last two tests of
`bible-slide-char-count.spec.ts` (wall + `/stage`).

## The secondary reference names the SECONDARY book (#824)

- Live path: the composer takes the secondary label's book name from the
  secondary passages (`secondary_book_name`); no secondary passage → no label.
- Legacy `/bible/trigger` path (Companion, the AI `trigger_bible_verse` tool):
  `trigger_secondary_text` returns `TriggerSecondary { text, translation_code,
  book }`; `state/bible_labels.rs::legacy_slide_output` builds the ONE
  `BibleSlideOutput` from it — the secondary book swapped into the main
  reference ("1 John 1:1-3 (KJV)", falling back to the main name), and NO
  secondary reference without a secondary text (an empty `translationText`
  with a stored secondary translation used to still send "… (KJV)").
- **One shape of output for every path (#850 A2b, spec §5.10).**
  `trigger_bible_passage` and `trigger_bible_slide_output` both end in
  `AppState::show_bible_on_wall` (show log, `slide_output` + `broadcast`,
  `Bible` + `BibleSlide`, `BibleUpdate::from_slide_output`). There is no
  legacy Resolume branch any more: `BibleUpdate` carries only `slide_output`
  (`None` = clear). The legacy trigger still returns and publishes its passage
  broadcast (translation name, code, number) — the `/bible/trigger` and
  Companion `apply_bible` contract — while the slide path publishes the
  metadata broadcast (`slide_broadcast`). Each caller passes a
  `BibleShowOrigin` (`trigger` with the client IP, `companion` / `ai` via
  `BibleShowOrigin::internal`, client IP `-`).
- A legacy reference may carry ONLY the main-language name ("1 Ján", no or a
  blank `book_code`): look the secondary translation up by the canonical code
  (`secondary_book_code` → `bible_source::canonical_book`), never by the main
  name — eng-kjv has no "1 Ján" rows, so the secondary text was silently empty
  before.
- The edited-text branch reads the book name from the translation's STRUCTURE
  source (`bible_remote::structure_source`): for the NLT that is eng-kjv, so it
  never waits on an API request before going on air.
- Build a `BibleUpdate` only through `BibleUpdate::from_slide_output`. Legacy-path
  wall tests live in `state/bible/legacy_wall_tests.rs`: real host workers
  (`resolume_registry.set_hosts`) against `resolume::tests::mount_full_composition`
  (`pub(crate)`, the 16-clip Arena with every Bible lane clip), compared push for
  push with the slide path. Driver-level tests reuse `tests::setup_bible_driver`
  and stay out of the over-long `resolume/tests.rs` (#487).

## Caller labels: `compose_bible_slides_labelled` (#851 P2a)

`compose_bible_slides` is a thin wrapper: it builds today's integer-range labels and calls
`compose_bible_slides_labelled(main, secondary, passages, lookup, limit, SlideLabels { main,
translation })`, which holds the whole #828 loop. A sermon item passes its computed label
("Hebrejom 11:1a (SEB)") and the secondary book's plain-number label; the line format stays
`"{verse}. {text}"` (the integer verse prefixes the verse, the label carries the letter). A new
caller with its own labels calls the labelled form; never fork the loop. "(SEB)" comes from
`presenter_core::bible::sermon::translation_short_code` (one copy for the composer and the
sermon labels).

## Re-pack saved presentations to a new limit (#1039)

Owner 6.12.2026: after changing the limit, "Použiť aj na prezentácie (N)" in the Bible Settings tab
(`data-role="repack-presentations"`, shown only after a save that CHANGED the limit: the save reads
the stored limit first; the offer carries the SAVED limit, never the field's unsaved value; the
form group's `data-saves` counts finished saves = the E2E settle marker) calls
`POST /bible/presentations/repack` (`{characterLimit}` optional, else the saved one; outside
`presenter_core::bible::CHARACTER_LIMIT_RANGE` (also the UI field's clamp) = 422).
`state/bible_repack.rs` walks the ACTIVE list (`list_bible_presentation_summaries`, so archived are
skipped) minus sermons (`sermon_date`, they regenerate themselves), stores a changed one through
`replace_bible_presentation_slides` (one txn, `BibleSlidesChanged`; a presentation deleted meanwhile
= `NotFound` is left out, an edit racing the read-write window is overwritten — accepted), one INFO
`presenter::bible::prepared` "bible presentation re-packed" per presentation. The pure half
`state/slides/repack.rs` reuses the composer's `SlideDraft` (made `pub(super)`) and `split_verse` —
never a third packing rule:

- a passage = consecutive slides with the SAME main + secondary reference whose every line is a
  verse line (`16. ` / `16a. `); anything else (emphasis, free text, a mixed slide, a label twice
  on one slide — main or translation) is kept and ends the passage. A whole-chapter preview saved
  with per-slide references (#1028) therefore never merges across slides.
- `Na.`/`Nb.` parts are joined back (only lettered parts of the same number, the `…` filler of an
  empty main part dropped), translation lines are matched by number + letter (a translation line
  without its main line = not a verse slide). A run that STARTS at a part (`16b` without `16a`)
  comes back as `16. …` (no word lost, the letter is).
- an unchanged passage keeps its slides byte for byte (ids too); a changed one reuses the old ids in
  order, the first slide's references + metadata with each slide's own `verses`. Labels stay the
  passage's (#292) unless the run is a per-slide one (`names_own_verses`: ONE slide whose label's
  verse part equals its own lines next to a verse slide of the same book / chapter / translation
  with another label, or the parts of one verse under their own labels) — then each new slide
  names its own verses (`4:14`, `4:14a`) in the main, secondary and metadata labels, so a split
  never brings the #1028 bug back. A run of several slides under one label is always a passage
  label. A single-slide explicit range next to a same-chapter neighbour looks the same as a
  per-slide one and gets part labels (`3:16a`) — accepted, nothing stored tells the scope.
- the parts of one verse (`3a` → `3b`, same book / chapter / translation) stay in ONE run even
  under different labels (`continues_split_verse`), so a second press at the same limit changes
  nothing (`a_per_slide_split_verse_is_stable_at_the_same_limit`).
- `repack_tests.rs` pins word identity + ≤ limit at 7 limits and the round trip
  (limit → 1000 → limit gives the same slides).
