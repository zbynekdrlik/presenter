---
paths:
  - "crates/presenter-core/src/bible/sermon/**"
  - "crates/presenter-core/src/bible/running_text.rs"
  - "crates/presenter-core/src/matching.rs"
  - "crates/presenter-api/src/bible/sermons.rs"
  - "crates/presenter-migration/src/m20261227_000001_sermon_text.rs"
  - "crates/presenter-persistence/src/entities/sermon.rs"
  - "crates/presenter-persistence/src/repository/bible/sermons.rs"
  - "crates/presenter-sermons/**"
  - "crates/presenter-server/src/router/bible/presentations.rs"
  - "crates/presenter-server/src/router/bible/sermons.rs"
  - "crates/presenter-ui/src/pages/study/sermon*.rs"
  - "crates/presenter-ui/src/pages/study/add_to_sermon.rs"
  - "crates/presenter-ui/src/state/sermon_*.rs"
  - "crates/presenter-ui/src/state/study_range.rs"
  - "crates/presenter-ui/src/pages/bible_prepared_slides.rs"
  - "crates/presenter-ui/src/pages/bible_console/prepared.rs"
  - "crates/presenter-ui/src/state/bible_console_prepared.rs"
  - "crates/presenter-ui/src/pages/tablet/sermon_select.rs"
  - "tests/e2e/sermon-*.ts"
---

# Sermon preparation

## What a sermon is (#1150, owner 27.12.2026)

- **ONE text of the whole sermon, and everything is made from it.** Two earlier shapes failed with the owner: word
  marks only (#851), and one field per place (#1111: he had "a pile of verses" and no way to part them by topic).
  Never bring back a field per verse or per place, and never a sermon whose slides are locked in the slide editor.
- **The text's rules** (`presenter_core::bible::sermon::Document`, read by the server AND the page): `Hebrejom 11:1 (SEB)`
  alone on a line starts a place, the lines under it are its text; an empty line = the next slide, every further
  one = an EMPTY slide; `#text#` = capitals. After an empty slide and before the first place a line is the
  preacher's own words, except one that starts with a verse number of the place above; `—` alone on a line starts
  own words anywhere (`Document::text` writes it where they would otherwise continue a verse).
- **The words on the wall are the preacher's.** The Bible's text beside it (`sermons/reading.rs`) only names the
  book, tells which verses are cut and whether "↺ Text z Biblie" is offered. So a re-import, or a translation
  that was removed, never changes a sermon. The NLT is never a sermon's text, only its second language.
- **An empty slide clears the wall** (`WallChange::Clear`). It is a gap in the study page, the slide editor, the console
  and on the tablet, so topics are told apart at a glance.
- Wording: operator page "prázdna snímka", study and tablet "prázdny slajd".

## Labels

- Letters stand only on the EDGES of a run of consecutive kept verses, found by matching the text's words with the
  Bible's (`16b-18a`: `b` = the start is cut, `a` = the end). A cut a label cannot say (inside a verse, both ends)
  reads ` … `. An end cut drops a trailing `, ; : – —` and never adds a period; no ellipsis after `. ! ?`, also
  behind closing quotes. A hyphen goes only as a standalone ` - `; "Bar-Jona" stays.
- "(SEB)" comes from `translation_short_code`; never a copy.

## A slide changed in the slide editor changes the text

- `sermons/slides.rs` finds the slide's words in the text (`SermonSlides`) and writes the block back; the marks and
  the slides that were not touched stay. Slides made by older rules of the text do not match it: they are made
  again and the change is refused with "Slajdy kázne sa medzitým zmenili".
- Of a sermon's slide only the main text is written; reference and second language are computed. A verse number deleted on
  the slide comes back: it is the place's, not a word. A slide `16b. …` after the verse's last word is only a translation
  longer than its verse; before it, the ellipsis is a word.
- The whole set of slides cannot be replaced (422): the AI's `update_bible_presentation` would throw the text away.
- **Slide ids survive**: `commit.rs::keep_ids` gives every slide the id of the stored one it is, moved or reworded too, so
  what the console or the tablet selected survives an edit elsewhere.
- Slides are changed one change at a time (`Presentations::change_slides`, a sermon's `Sermons::change_slides`, a lock each):
  leaving a field and tapping "+ Prázdna" are two requests of one moment, and the later one used to be thrown away or refused.

## One door (#1142)

- `presenter-sermons` holds all of it behind `Preparation`: `passages`, `sermons`, `presentations`, reached through
  `AppState::preparation()`. **`Presentations` alone decides whether an id is a sermon** and passes the change on; a caller never
  asks first. Every change takes a `Writer` (who, for the journal) and is one line in the log, `prepared write` or `sermon write`; one that
  changes nothing is none.
- Its tests need no server: `cargo test -p presenter-sermons` fits on dev2 (3 s). The server's tests hold the statuses.

## Writes

- **A sermon IS a Bible presentation** (`bible_sermons.presentation_id`, cascade): the title is its name. `save_sermon_change` is
  the one write: its FIRST statement is the conditional `UPDATE … revision = revision + 1 WHERE revision = expected`.
  Never read-then-update: two readers upgrading to writers end in SQLITE_BUSY (500), not in a 409.
- `bible_sermon_items` and its marks are only history since m20261227: nothing reads or writes the table.
- Every write names `expectedRevision` and answers the whole `Sermon`. What is not done is a `presenter_kit::Refusal` with the
  words the page shows; the server maps it to a status in one place (`AppError`). A new name moves the revision too.
- **Secondary language: none unless the preacher picks one** (#937), never the console's preference. It carries the FULL
  verses of the kept numbers. An outage never takes a stored line; the server's own pass (`Writer::server`) stores
  nothing it cannot complete, and `secondaryMissing` offers "Skús znova" after a reload too.
- A new character limit makes the slides of sermons dated today or later again (`Preparation::change_preferences`). Storing and
  dividing are one task of their own: the page that set it may leave at any moment.
- A sermon is archived once, 30 days after its date (#940, `archive.rs`); a restored one stays restored.
- Sermons do not sync between SNV and PP.
- Dev's journal shows no `presenter::bible::sermon` lines (its log filter); look on SNV.

## The study page

- **`Editor` (`sermon_state.rs`) is the one owner of the open text.** The text goes out 800 ms after the last key
  (`saving-texts.md` has when it goes, waits and goes again); a change
  only the server can make (add a passage, one more verse, another translation) waits for it (`settle_saves`). Every other
  change (delete, order, empty slide, Späť) is a change of the text.
- **Nothing written is thrown away.** Another device's change is merged (`bible::sermon::merged`) in two steps. Changes that do
  not meet are joined line by line, TO THE LETTER (`merge/lines.rs`): a space, an empty row or half a reference under the
  caret is no row of a sermon yet. Changes that meet, and every move, go through rows with an identity in all three texts
  (`merge/side.rs`), whose words, place, verse and cut are each chosen by themselves; there a line-by-line text is taken only
  when it makes the same slides. Lines alone lost the first line or put a verse under another reference; rows alone doubled
  a space at every save and glued two words. Examples never showed either, so change the merge only with its random test
  (`nothing_is_lost_doubled_…`) and `what_two_devices_type_…_to_the_letter`, the first once with far more
  `ROUNDS`. A conflict reads the sermon again, merges and sends once more. A lost answer is recognised by comparing with
  every text SENT since the stored one, or an own change would come in twice. Späť takes back its change and keeps what
  was typed since, also words typed under the passage whose adding it takes back.
- A text the server refused (422) goes out again only by the preacher's key or button. The DRAFT holds which text was refused (`is_refused`), not a flag of the page: a text shortened
  while the refusal is on its way is another text and goes out by itself.
- **The page owns the editors** (`editor_for`, created under `Study::owner`). A view's cleanup must not reach them: it cancelled the
  save's timer (typing lost) and disposed what an answer on its way reads (`get_value` on a disposed value PANICS in
  release).
- **The coloured text is a copy under the field** (`sermon_text.rs`): a `<textarea>` cannot colour its rows. Both must break lines
  alike, so font, padding, `white-space` and width are shared; no bold, no letter spacing in a row. **iOS up to 12
  keeps 3 px of inner padding in a textarea** that CSS cannot remove: `data-old-safari` takes them off the field's own.
- `keepalive` lets the last words leave with a closing tab, but browsers refuse more than 64 KiB of it: a longer sermon
  goes as a plain request (`fits_keepalive`), else it would never be stored.
- Editing must be told from reading at first sight, and only the BACKGROUND OF THE TEXT may change, never the page's (owner).
- **"Pridať do kázne" ALWAYS asks which sermon** (#936: a remembered old one had silently taken the verses);
  `study.activeSermon` only marks the last one "naposledy".
- The sermon beside the text on a wide screen is `route.pane` of a Reader/Search route, never a second view; one effect moves
  the route between the layouts at 1024 px. While it is written it has the whole window and the slides stand beside it.

## Hand-off to the service

- The console plays the STORED slides ("Pripravené kazateľom"), never a fresh `/bible/resolve`; a refresh follows the slide id.
  ZOBRAZIŤ goes through `/bible/presentations/{id}/slides/{slide}/trigger` (log `source=prepared`).
- The tablet's open slides have one read ticket (`sermon_select::next_slide_read`): the tap, the live event, the 10 s poll and a
  visibility change all take it, or an older answer redraws newer text.

## Tests

- A test that needs a 409 must race the write itself (`page.route` on the PUT): a write made beforehand reaches the open
  editor through the socket first. Open a sermon by id, never the list's first row.
