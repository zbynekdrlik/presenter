---
paths:
  - "crates/presenter-graphics/**"
  - "crates/presenter-core/src/stream.rs"
  - "crates/presenter-core/src/stream/**"
  - "crates/presenter-api/src/stream/**"
  - "crates/presenter-persistence/src/repository/stream*.rs"
  - "crates/presenter-server/src/router/stream/**"
  - "crates/presenter-server/src/companion/stream.rs"
  - "crates/presenter-server/src/companion/nameplate*.rs"
  - "crates/presenter-migration/src/*stream*.rs"
  - "tests/e2e/stream-playback.spec.ts"
  - "tests/e2e/stream-uploads*.spec.ts"
  - "tests/e2e/stream-companion.spec.ts"
---

# The graphics of the stream, on the server (#718, ADR 0009)

`presenter-graphics` owns all of it (#1142): outputs, scenes, elements, presets, what is on air, the
names of guests, pictures, fonts, and the files of Playback. The routes (`router/stream/`) and
Companion only ask it. The page for OBS is in `stream-output-page.md`, the editor in `stream-editor-ui.md`.

## Changes

- **Every change goes through `Changes::make`** (`changes.rs`): one after another, to its end also when the
  asker left, and the pages are told before the next one begins. What they are told is read in the
  transaction that stored the change (`StreamOutputNow`), never afterwards. A write beside it brings back
  pages that show something else than the database has.
- **`config_revision` grows with a change of the configuration, never with what is on air.** Every page of
  the output builds its scenes anew when it grows, which is seen on the stream. So a change in a preset
  that is not on air must not raise it (`bump_if_shown`).
- What is told: configuration → `StreamConfigChanged`; what is on → one `StreamState`; a fork, reshare or
  unlink → both, in this order; a list of names → `StreamNameplatesChanged`, never a new revision.
- What is on air survives a restart; the owner relies on it for `pre` and `post`. **A name of a guest does
  not**: a start of the server must not bring one back in front of the people.
- A client's id is `i64`, a row's is `i32`: `i32::try_from`, never `as`, which would pick another row.
- An element whose stored values cannot be read is left out with a WARN; the rest of the output is shown.

## The API

- An output is addressed by its slug, a scene and an element by its id. There is no route for "what is on":
  it is in `GET /stream/api/outputs` and in `…/{slug}/def`.
- An element is sent as its bare values with `kind` at the top (`{"kind":"image","asset_id":2,"frame":{…}}`),
  not under `props`. The names at the top are snake_case, those inside a `frame` or a style camelCase.
- `x` and `y` of a frame may lie outside the picture (−200 to 300), its size may not be zero.
- A picture is uploaded to `POST /stream/assets` and listed at `GET /stream/api/assets`. A route that takes
  a file needs its own `DefaultBodyLimit`: axum's is 2 MiB.
- Reserved slugs: `api`, `assets`, `fonts`, `playback`.

## Files

They lie in `stream-assets` beside the database (`PRESENTER_STREAM_ASSETS_DIR`), each under the sha256 of
its content; no deploy touches the folder. `fonts/` and `playback/` are inside.

- **Fonts** (#778, #830, `fonts/`). The repository is public: no font of the church in it. A browser drops a
  whole font for one bad table, so `browser_check.rs` refuses what Chrome would refuse; it was written from
  the source of its sanitiser. The command `ots-sanitize` refuses much more than Chrome does: do not tighten
  the check after it. Before a change run it over all stored fonts, listed from the database, because the
  API hides the refused ones. A stored font that fails is only left out of the list.
- A font often says weight 400 for Light and Heavy too: the name of its style decides (`weight.rs`), and a
  new face can move the weight of another one, so a family is judged anew after each upload and deletion.
- Broken fonts for tests are made in memory (`fonts/test_fonts.rs`, `tests/e2e/font-surgery.ts`): a changed
  OFL font must not carry the original's name.
- `scripts/ops/import-resolume-fonts.sh <address> [--dry-run]` brings the fonts of Resolume's PC.

## Playback: the copy of a Drive folder (#843, `drive/`, `playback/`)

- Drive is read without a key, from the page `embeddedfolderview`. A page without `class="flip-entries"` is
  an error, never an empty folder, or a sign-in page would delete the whole copy.
- `Response::content_length()` is 0 for a HEAD: read the header. The client has a read timeout, or one
  request without an answer would stop the only worker.
- One worker, one folder at a time: every 5 minutes, after a change of the scenes, and after „Obnoviť". The
  folders come from the elements of **all** presets. A folder that no element names is deleted after a day.
- A file that left the folder is served for 5 more minutes: a page's list can be a minute old. A file that
  fails is left alone for a growing time; „Obnoviť" tries it at once.
- Kept: jpeg, png, webp, gif, avif, bmp, mp4, webm, mp3, m4a, ogg, wav, flac. Not HEIC, which no browser
  shows, and not SVG, which could run a script.
- **Copies for a browser without the licensed codecs (#1188).** OBS plays H.264 and AAC; a plain Chromium
  (vswitcher, streamer, Playwright) does not. Each `mp4` and `m4a` gets a `<file id>.plain.webm` made by
  `ffmpeg` (`plain.rs`), one at a time, the smallest first. The list names both and the page asks its
  browser, so a missing copy never touches OBS. The service's `CPUQuota` counts `ffmpeg` too: one thread.
- `PRESENTER_PLAYBACK_MAX_GB` limits the whole copy (20 GiB). Free space on the disk is not looked at.

## Playback: files sent straight here (#1202, `playback/uploads.rs`)

- An element holds for its pictures and for its music where they come from (`source`) and the ids of the
  uploaded files in their order; the link of Drive stays beside them. The files lie in one more folder of
  the same store, `playback/uploaded`, with the same kind of list. That list is the only record of their
  names: one that cannot be read is never written over.
- **An id is the beginning of the sha256 of the ending and the content**, so an address never changes what it
  gives, and the same file sent twice lies here once. Named twice in an element it plays twice.
- **In pieces of 4 MiB**, because one request through the tunnel may have 100 MB at most. The page itself
  names the upload (a uuid), and a beginning or a piece that comes again changes nothing: the answer says
  which byte is next, so a page sends the same until it is answered. An upload that nobody goes on with for
  an hour, or whose server was restarted, is 404: the page begins it anew.
- What a file is, its first bytes say, never its name.
- **Films of an iPhone (`mov`) are taken; those in HEVC play from their copy.** Chrome plays only the sound of
  HEVC and says no error, so the server looks into the file (`kinds::is_film_for_chromium`) and names the
  copy alone (`only_copy`). Nothing plays without that copy: it comes first and may use the whole budget,
  other copies only half of it. HEIC and MKV are refused with what to do instead.
- What no element of any preset names is deleted after 30 days, and after an hour when there is no room: an
  unsaved element or a restored database still finds its files. **Nothing is deleted while one element
  cannot be read**, or when all that may go would still not be enough.
- An element that names a file which is not here is refused at its save (`keep_for`), but only for what it
  names anew: a lost file must not keep the rest of the element from being saved.
- `/small` is the picture for the editor's list, made by `ffmpeg`. Without one the list shows the name.

## Names of guests (#779)

- The element `LowerThird` is only the look. Who is on is in memory (`nameplates.rs`), and the song's name
  is not in the list: it is the title in presenter, without the number of the setlist (#956), never
  AbleSet's.
- The server hides a name after the longest time that a `LowerThird` of the output has; it takes away only
  itself, never the one that came after it.
- `…/nameplates/sample` is for the editor's picture only (#970). It is never told to anybody.
- **Companion's grid (#870): a button is a place in the list of `stream`**, never an id. Label and press are
  resolved from the same list, and the press says which id its label had (`expect_id`, `expect_empty`): when
  the list changed meanwhile nothing goes on. Only `stream` has these places, so another output is refused.
- Companion gets the list before the variables, because it drops a value whose variable it does not know.
- The deletion of an output tells `StreamNameplatesChanged` only for `stream`: an editor would otherwise ask
  for the names of an output that is gone and log a 404.

## Presets (#1022)

- A scene belongs to one preset (`stream_scenes.preset_id`); others can show it (`stream_preset_scenes`,
  with their own order and with what was on when they were left). The methods of the repository without
  `_in` or `_for` mean the preset that is on air.
- What the preset on air does not show cannot be put on (422). A switch remembers what was on, puts on what
  the other one remembers, or nothing, and raises the revision of every output.

## Tests

- The crate's tests use `fixture.rs`: a real database, songbook and program, and what the pages were told in
  a few words. `stand_in.rs` puts files into the copy of a folder without Drive.
- Fixtures with a colour: `json!`, or `r##"…"##`, because `"#` ends an `r#"…"#`.
- A fresh database already has `stream` and `timer` with a scene: look for your own rows, never count all.

## At the halls

- Only look. `GET /stream/api/playback?url=https%3A%2F%2Fexample.com%2Fx` answers 422 and puts nothing in
  the queue. A trial needs an output of its own on dev.
- `/overlays/timer` leads to the output `timer` (#785).
