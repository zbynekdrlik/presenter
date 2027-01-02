---
paths:
  - "scripts/dev/gen_study_places.py"
  - "scripts/dev/test_gen_study_places.py"
  - "data/places/**"
  - "crates/presenter-core/src/bible/places.rs"
  - "crates/presenter-core/src/bible/kjv_numbering.rs"
  - "crates/presenter-core/src/bible/kjv_numbering/**"
  - "crates/presenter-bible/src/titled_psalms_tests.rs"
  - "crates/presenter-study/src/tables.rs"
  - "crates/presenter-scripture/src/numbering.rs"
  - "crates/presenter-study/src/reader/**"
  - "crates/presenter-ui/src/pages/study/place_sheet.rs"
  - "crates/presenter-ui/src/pages/study/era_map.rs"
  - "crates/presenter-ui/src/pages/study/photo_viewer.rs"
  - "crates/presenter-ui/src/pages/study/place_article.rs"
  - "crates/presenter-ui/src/state/study_places.rs"
  - "crates/presenter-ui/src/state/study_place_story.rs"
  - "crates/presenter-ui/src/state/study_ways.rs"
  - "crates/presenter-ui/src/state/study_arrow.rs"
  - "crates/presenter-ui/src/state/study_names.rs"
  - "crates/presenter-core/src/bible/place_story.rs"
  - "crates/presenter-core/src/bible/text_refs*.rs"
  - "crates/presenter-core/src/bible/chronology*.rs"
  - "crates/presenter-core/src/bible/place_story/**"
  - "crates/presenter-study/src/stories/**"
  - "crates/presenter-server/src/router/study/**"
  - "crates/presenter-persistence/src/repository/place_stories*.rs"
  - "crates/presenter-persistence/src/repository/place_questions*.rs"
  - "crates/presenter-ui/src/pages/study/place_questions.rs"
  - "crates/presenter-persistence/src/repository/study_text_translations*.rs"
  - "crates/presenter-ui/src/pages/study/place_texts.rs"
  - "crates/presenter-ui/src/pages/study/video_player.rs"
  - "crates/presenter-ui/src/state/study_video.rs"
  - "crates/presenter-server/src/ui/study_map/**"
  - "crates/presenter-server/src/router/study_pwa.rs"
  - "tests/e2e/study-places.spec.ts"
  - "tests/e2e/study-place-story.spec.ts"
  - "tests/e2e/study-map-routes.ts"
---

# Bible places in the study reader (#1048)

A place name in a verse has a quiet grey line (1.5 px, 65 %; 1 px at 38 % was invisible to the owner), the same as a person's (#1130, owner: it must not disturb the
reading); a tap opens its sheet (`s=miesto-a0a52ec`).
**Since #1089 (v2, owner-approved mockup `docs/mockups/study-places-v2.html`, spec
`docs/design/2026-12-17-study-place-sheet-v2-design.md`) the sheet is: the era map of the
chapter being read, the photos (in-app viewer), an AI article with web search, videos, the verses,
and "Aktualizovať".** The detection, the table and the numbering below are #1048/#1052/#1056 and
unchanged; the v1 Leaflet map, confidence chip and facts list are gone (see "Place sheet v2" at the end).

- **Data = OpenBible.info Bible-Geocoding-Data, CC BY 4.0**, `ancient.jsonl` pinned at commit
  7eb18a5e in `data/study/openbible-geocoding.zip` (`sources.json`, `fetch_study_sources.py --check`).
  The sheet MUST credit "OpenBible.info (CC BY 4.0)" (its source line) and every photo's author and
  licence (the viewer), plus OpenStreetMap / OpenFreeMap / AWS Terrain Tiles for the map.
- **`data/places/places.json` is generated, never hand-edited:** `python3 scripts/dev/gen_study_places.py`
  (needs `data/bibles-private/`, ~45 s). CI's e2e shard 1/5 runs `--check` after the private checkout;
  the quality job runs the offline unit tests. The output must stay deterministic under any
  `PYTHONHASHSEED` (iterate sorted, break ties by name): a set-ordered tie made `--check` flap.
  A display-name fix goes into `data/places/curated.json` (`names`), and the generator refuses a
  curated name whose stem is not in the place's verses.
- **Licensed text never leaves the generator:** only names, stems and KJV forms are written. SEB /
  Roháček are read in memory (`sqlite3.deserialize`), never copied to disk.
- **The matching rule lives twice and must agree:** `gen_study_places.find` and
  `presenter_core::bible::places::PlaceIndex::names` — a Slovak stem at a word start,
  case-sensitive, the rest one of the table's `endings` (or nothing); `skExact` / `en` forms whole
  words; words = letters with inner hyphens (`words()` = the generator's `WORD`). The endings list is
  written INTO the table, so the server never carries a second copy.
- **Coverage (#1056, owner 09.12.2026: "Damask nie je možné kliknúť"):** the skeleton folds a `c`
  by language — English `c` = k (s before e/i/y, Latin ae / oe = e: Caesarea), Slovak `c` = ts →
  s — and drops a Latin `-us/-um/-os` from the ENGLISH name (Damascus = Damask); a Slovak form is
  tried with and without it (Patmos) but never cut below the stem (Alúš, Arum, Chúš); a short shape
  (≤ 3) a letter longer or shorter needs ≥ 0.9 (Kasluch is the Casluhim, never Calah); the same consonants (≥ 3, p = f) on a shape already ≥ 0.75
  score 0.99, just under exact (Ninive = Nineveh), while `Rivals` compare the PLAIN shape only (an
  exact spelling keeps its form: Gézer stays Gezer's, Salamín Salamis's); namesakes (seven Ramahs)
  count each other's chapters as their own for `MIN_OWN_SHARE`. Places with no Slovak form:
  203 → 85, `MAX_UNNAMED` (the generator refuses more, the unit test reads the table) — lower it
  when a rule names more, never raise it to let a rule slip. A net count hides a place dropping
  out, so `lost_places` also refuses a table where a place the COMMITTED table named in Slovak has
  no form left (accept one only via `curated.json` `unnamedOk` + a reason). The rest are names the
  Slovak Bibles spell far apart (Rím, Judsko, Etiópia, Kinneret: English `ch` = k is not folded),
  plain words at a sentence start (Tábor, Ai) and a few more (Rhodes, Colossae, Aram, Ephraim).
  Adjective stems stay underlined as the place (Kanaánsky, Karmelský, Damašský: the reader taps a
  word about that place), but are never its title.
- **The title is a nominative, never a declined hit (#1056: "Chóbu", "Rámy", "Sýr"):**
  `display_name` takes, among the seen forms and each stem's `nominative` by the English ending
  (-ia → +ia / +a after i, a stem in -sk → +o; -a/-ah → +a, a ch stem bare (Kálach); a consonant →
  the bare stem, +ia or +a only as a word the SEB writes (`StemIndex.known`: Kedeš yes, Antioch no)
  or +ia when the forms decline it (Antiochie → Antiochia); -um → +on / +um / bare as known; -us →
  bare if seen else +us, -os on an -os stem stays (Samos); a vowel ending → a known form), the
  one closest to the English name (sh read š: Šeba); an `adjective` form (incl. possessives
  -ova/-ovu/-ovej and demonyms -ťan) is never a title — the English name then; `title` prefers the SEB's forms when the SEB names the place at least a third as often
  as the others (Damask, not the Roháček's Damašek). The residue goes to `curated.json`
  (Filištínsko, Dalmanutha, Sarepta).
- **Words for inhabitants** (Týrčan, Filištínci) are too far from the English name for the rules: by hand in
  `curated.json` `inhabitants`, matched in ANY chapter, after the places the dataset lists there (#1130).
- **Precision before coverage:** a Slovak form is accepted only when it is close to one of the
  place's own English names (skeleton similarity ≥ 0.82), no closer to ANOTHER place's name
  (`Rivals`: Ekron's forms never land on Hebron) and at least 34 % of the chapters holding it are the
  place's own (a person's name is mostly elsewhere). `translation_name_counts` holds other words a
  translation wrote instead (Jerusalem: "Jews", "Zion"): only the names similar to the friendly name
  count. An unmatched place is simply not underlined (owner: no guessing).
- **Facts = fixed templates only** (`TEMPLATES`, `NOT_A_PLACE`): an unknown template, a link to an
  ancient place with no Slovak name or an English phrase (`proper_name`) is left out. (#1089: the
  sheet no longer shows them; the AI article replaced them — owner ROZHODNUTÉ 17.12.2026.)
- **Photos + Wikidata (#1089):** the generator reads `modern.jsonl` + `image.jsonl` of the SAME
  pinned OpenBible commit (members of `openbible-geocoding.zip`): `photos` = up to 4 curated Commons
  photos of the top identification's modern site (thumbnail first, then `media.alternate`), URLs at
  Wikimedia's STANDARD widths only (500 / 1280; another width answers an error, a smaller original
  is its own file), `licence` as `CC BY-SA 4.0`; `wikidata` = the site's `coordinates_source` or a
  `secondary_sources` wikidata id. `fetch_study_sources.py` rebuilds EVERY file at once and aborts
  when any unpinned upstream changed (the cross-references zip did on 17.12.2026): rebuild only the
  geocoding zip by the script's own `verified()` + `ZIP_EPOCH` when that happens.
- **Confidence:** the top identification's `score.time_total` ≥ 500 = `sure` in the table (the
  dataset README's high-confidence bar); the v2 sheet no longer shows a confidence chip.
- **Numbering (#1052):** the dataset's verse lists are KJV-numbered; the SEB numbers like the Hebrew
  (143 chapters differ), Roháček only in titled psalms and a few splits (84). `GET
  /bible/study/places/{id}?translation=` answers the verses in THAT translation's numbering
  (`presenter_scripture::Numbering`, the core `kjv_numbering::BookCounts`), from both translations' verse
  counts alone — no text, so every installed translation works and nothing licensed is read. Three
  shapes: a titled psalm (`KJV_TITLED_PSALMS` = the KJV USFM's `\d` psalms, pinned by
  presenter-bible's `titled_psalms_tests`) shifts by its extra verses and KJV verse 1 becomes the
  title + first verse (`verseEnd`: Aram-naharaim, PSA.60.1 = SEB 60:1-3, chip "Žalmy 60:1-3");
  a moved chapter boundary = 2 ↔ 2 chapters of equal totals, or 1 ↔ 2 / 2 ↔ 1 only when the book
  has a chapter more on that side (KJV Joel 3:8 = SEB 4:8, Malachi 4 = SEB 3:19-24), position kept;
  anything else (a split inside a chapter: 1 Sam 21, Acts 19, 3 John) keeps the number, clamped
  — never a wider lookahead (a 3 ↔ 3 close over 1 Sam 21-23 mis-mapped all of chapter 22). No
  `translation`, the KJV and the NLT = the dataset's numbers (no query). The sheet asks with the
  reader's translation (a `Memo`, so another verse asks nothing; a late answer for a translation no
  longer read is dropped). The chapter read maps each verse BACK to KJV numbering (`Numbering::kjv_place`) before
  `PlaceIndex::mentions`, so a titled psalm's own places rank first; the ±1 chapter neighbours
  stay. `Scripture::numbering` keeps the map per translation, valid while both
  modules' import digests (`bible_translations.source_digest`) hold: a page turn reads two keys,
  never two full verse-count scans. The other KJV-numbered dataset, the OpenBible cross-references
  (`reader/cross_references.rs`), maps through the same `Numbering` (#1053, `bible-study.md` read API) — but its
  targets use `Numbering::exact` (core `kjv_to_other_exact`): `None` instead of a clamp, because a
  reader showing a verse's TEXT must fall back to the KJV, never show a neighbour. A place chip keeps
  the clamp (the right chapter at least). A new KJV-numbered consumer picks one of the two on that rule.
  Checking a mapping change against the real SEB / ROH: dump the mapped place verses from a
  throwaway (uncommitted) core test, read the modules in memory like the generator
  (`sqlite3.deserialize`) and count, for every MOVED verse, whether the place's stems are in the
  new verse vs the KJV number (#1052: 260 vs 15). Commit only counts (the unit tests' arrays), never text.
- **The map opens on the satellite picture** (owner, #1129): EOX Sentinel-2 cloudless raster layers in
  `era-style.json`; Kresba / Satelit switches, the device keeps it (`study.mapLook`).
- **The era map (#1089) = MapLibre GL JS 5.24.1, vendored** (`ui/study_map/maplibre-gl.{js,css}`,
  the npm UMD `dist/` bytes pinned by sha256 in `study_pwa.rs`; v6 is ESM-only with a separate worker
  module, unusable from a wasm extern) + `era-style.json` (OpenFreeMap vector land / water / rivers /
  landcover + AWS Terrain Tiles hillshade; a test refuses any `symbol` layer or another host). Loaded
  on demand (`script[data-role=maplibre-js]`). Driven from Rust (`pages/study/era_map.rs`,
  `wasm_bindgen` externs with `js_namespace = maplibregl`), NEVER a hand-written JS helper (house
  stack). GeoJSON + bounds are pure (`state/study_place_story.rs`). **No 3D terrain:** `setTerrain`
  made Chrome log "GPU stall due to ReadPixels" console warnings (zero-console rule); hillshade instead. A map `error` listener logs to `console.log` (without one MapLibre writes every
  failed tile as a console error). Settle markers: `[data-role=place-map-canvas][data-map-state=
  loading|ready|error|unsupported]` (set on the element, not a Leptos attribute), `data-scene-drawn`,
  and `[data-role=place-map][data-scene-state]`.
- **Distances and the scale (#1217):** the km of a route are counted on the page from the scene's stops
  (`leg_tenths`, as the crow flies), never asked from the AI, so an old scene has them too. The map's labels,
  the list under the map and the legend take them from there. The map opens from straight above, north up, because of the
  scale bar: at the 45° of before a north-south way of 153 km measured 110. Our table has 583 places on a spot
  they share (Tabéra and Kibrót-Hattaava), so a dot is a spot with all its names.
- **A route says from where to where (#1221, owner 2.1.2027: "male sipocky namiesto ciar").** A way is a row of
  arrows (`era-route`, a symbol layer along a line, no line under it) from one stop to the next. There and back are
  two ways, each on the right of who goes; never join them again, that is what #1219 did and nobody saw the way back.
  A way that would run over a stop or another way is an arc (`state/study_ways.rs`, pure geometry). Every visit has
  its number, counted on over all routes of the map, so a dot says "1·3", and the pin of the tapped place has its
  number too. The km stand beside their way; where there is no room they are only in the list.
  The ways are quieter than the places (owner: "trosku viacej prehliadne"): 0.7 is right, at 0.55 they are lost on
  the satellite's picture. They take the four tints of `WAY_TINTS` in turn, the km of a way have its tint.
  - The order of `overlay_layers` is the order of who gets room: MapLibre places the topmost layer first. Numbers,
    names, arrows, km, names of lands. With the arrows above the names, Aphek itself had no name on a phone. A name
    goes to the side its ways do not take, the km of a slope stand by their corner (`state/study_names.rs`).
  - **The ways have three sources (`WAYS` in `era_map.rs`), one for each part of the zoom.** MapLibre lays arrows out
    anew on each tile (two stand on each other at a seam) and rounds them to 1/8192 of it. From one source with
    `maxzoom: 4` the row was torn from zoom 10 on, and 2 Samuel 24 blocked the page for 12 s at zoom 16.
  - A point of the scene is left out when it is a stop or the tapped place again: the same name within 50 km,
    or any name within 100 m. At 1 km the Mount of Olives was lost beside Jerusalem, and there are two Antiochs.
  - The pin is a ring where no route goes to the tapped place: Kidron's pin hid the number of Jerusalem.
  - Look at a change on the stored scenes (`place_stories`, keys `scene:%`), also at 358 px: 2 Samuel 24 has ten
    stops, 1 Kings 11 two routes, 1 Kings 20 a third way between there and back.
- **Tap order in `VerseBody`:** a place name wins over a Strong's word (with Čísla on, a KJV place
  word opens the place, not the word sheet) and never also counts as a text tap.
- **E2E:** `study-places.spec.ts` (AI off, the default server) and `study-place-story.spec.ts` (AI on,
  one node fake = OpenRouter + oEmbed + Wikidata). Both `test.use(WEBGL_LAUNCH)` (SwiftShader flags:
  headless Chromium has no WebGL otherwise) and `serveMapAndMedia` (`study-map-routes.ts`): a fake
  TileJSON, empty pbf tiles / glyphs, a REAL 256 × 256 Terrarium PNG (MapLibre refuses a smaller DEM
  tile) and blank photos. Never let a tile 404: Chrome logs it as a console error.

## Place sheet v2: the AI stories (#1089)

- **Two stored stories, made at the FIRST tap, stored, reused, remade on "Aktualizovať"** (owner
  ROZHODNUTÉ 17.12.2026 on the ticket): the ARTICLE per place id, the era SCENE per (book, KJV
  chapter) — a SEB chapter maps through `Numbering::kjv_place` (SEB Joel 4 = KJV Joel 3). Never a
  bulk generation. API `GET|POST /bible/study/places/{id}/article` and `…/scene` (a GET asks with `?book=&chapter=&translation=`) (a POST asks in its body; `"update": true` remakes); the page POSTs only when the GET says `missing` and polls the
  GET while `running` / `updating` (`follow` in `place_sheet.rs`, `poll_delay_ms`, `MAX_POLLS`).
- **Table `place_stories`** (one row per key `article:<id>` / `scene:<BOOK>.<n>`: the latest attempt's
  status + the last READY body, kept while an update runs and after it fails) and `place_ai_calls`
  (every paid call, the daily cap counts it, a failed one too). `Story.state`: missing / running /
  ready (+ `updating`) / failed / off; a `running` row no job of this server holds reads as cut off.
- **The article is ONE call** (live finding 17.12.2026: `google/gemini-3.8-flash` returns OpenRouter's
  `openrouter:web_search` tool AND the strict `response_format` together; ~30 s, ~$0.03): news cite by
  `sourceUrl` matched against the reply's `url_citation` annotations (a model's number cannot be tied
  to their order), YouTube links are videos, not sources; videos kept only when YouTube oEmbed answers;
  photos = the table's + the Wikidata item's Commons category (P373), open licences only (no NC/ND).
  The scene is one structured call (~13 s, <$0.01) with the chapter's located places
  (`PlaceIndex::chapter_places`, ±1 chapters) by id; `parse_scene` DROPS (never fixes) a non-simple
  ring, a vertex outside lon 5…65 / lat 15…50, an unknown stop id, a nameless point. The real answers
  are the parser's fixtures (`place_story/fixtures/`).
- **Two sites:** before a paid call the site GETs the same story from its sync peer
  (`PRESENTER_SYNC_PEER_URL`, 5 s) and copies a ready one with its model and date, of any prompt version whose body it can read (#1115); an update never
  asks the peer. A site makes stories only with `PRESENTER_STUDY_PLACES_AI=on` (deploy input
  `study_places_ai`, SNV + PP); cap `PRESENTER_STUDY_PLACES_DAILY_MAX` (40).
- **The map's box is ours, MapLibre's css comes later** (live SNV v0.4.448, 18.12.2026: an empty
  parchment box): `maplibre-gl.css` is loaded on demand AFTER `study.css`, so any rule of ours on the
  map element (`.maplibregl-map` = `position: relative; overflow: hidden`) needs two classes or it
  loses and the map is 0 px high. `data-scene-drawn` proves layers, never pixels: the spec checks the
  canvas box height and that `elementFromPoint` on the map lands inside it.
- **News dates are stored as a Slovak reader reads them** (`news_date_label`: "1. 3. 2026", "marec
  2026", "2026"; not understood or a slash date = as written); the prompt asks ISO. A prompt or schema
  change bumps `PROMPT_VERSION`; tests name the constant.
- **Live check on SNV:** launch headless Chromium with ALL THREE flags of the specs' `WEBGL_LAUNCH`
  (`--enable-unsafe-swiftshader --use-angle=swiftshader --ignore-gpu-blocklist`). With none it logs
  two "Automatic fallback to software WebGL has been deprecated" warnings; with the first flag alone
  it logs four "GL Driver Message … GPU stall due to ReadPixels" (v0.4.449, 18.12.2026: the page
  called `readPixels` 0 times, instrumented) — both the test browser's, never the page's. A finger
  test (`elementFromPoint`) counts only with the map in the viewport: a tap on Aktualizovať scrolls
  the sheet to the button. Read the cost from the journal (`presenter::ai::spend` `cost_usd`, per
  call; a remake of Kafarnaum: article $0.045, scene $0.0075) and the rows with `sqlite3 -readonly`
  (`place_stories`, `place_ai_calls`).
- **Bible references in the article open the passage (#1100).** `text_refs` finds them when the article
  is READ (`stories/links.rs`, `?translation=`), never at writing, so a stored article needs
  no remake. The AI numbers like the KJV; a link carries the reader's numbers, and a `label` where they
  differ. Offsets are BYTES. A passage opened from the sheet goes through `nav::go_from_sheet`: the sheet
  stays in its history entry and `sheets_left` restores its scroll, so Back returns to the sheet.
- **The reader's questions (#1101)** live in `place_questions`, never in the stored article: `kept_at` lays an
  answer into the article when it is read, so "Aktualizovať" cannot lose it. A kept one is taken out
  first (`PUT {kept:false}`), only then can it be dropped. They share the article's lock, job limit and
  daily cap, and never go to the sync peer.
- **Captions and video titles in Slovak (#1117)** live in `study_text_translations` by their SOURCE text, laid
  over when shown (`SlovakTexts`); the stored article keeps the originals, so nothing is remade and a photo of
  two places is paid once. `translatable` (any alphabet) decides what is asked for, `photo_caption` (Latin) what
  is shown. The sheet starts the paid call only when the article is settled: one call for all texts. A row
  without `slovak` = asked and not answered, asked again after an hour. `POST …/captions` answers 200 also with
  AI off or the cap reached: a 4xx would be a red console line over a photo.
- **Slovak captions in the video (#1118)** = YouTube's own translation, asked over `postMessage` with the words of
  its `iframe_api` (undocumented; measured on 9 videos). The player tells its tracks in `apiInfoDelivery`, but an
  AUTOMATIC track it has not switched on is in no list, and it ignores without a word a language it does not
  have: `state/study_video.rs` then sends them all, English last (the last one the video has wins). `iw` = Hebrew,
  `en-US` is not `en`. A message with a target origin the frame does not have is a red console line: commands go
  only to a player that has already answered.
- **The captions' size is `setOption('captions','fontSize', 1…3)` (#1130),** also undocumented; the player's own 0
  is 10 px upright on a phone. YouTube puts captions at the bottom of the PLAYER, not of the picture, and its
  logo lies over that line while its controls show: hence the square player upright.
- **Years come from `chronology.rs`, never from the AI** (the first line, the era chip, the scene prompt):
  one table per chapter (Exodus 1446 BC, Thiele's kings). `None` = "rok nie je známy" (Job, Psalms …).
- **No verse text in any prompt** (references and our table only). The article is labelled
  "Pripravila AI …", with "AI nenašla zdroje — text je z vedomostí modelu" when no source came back.
