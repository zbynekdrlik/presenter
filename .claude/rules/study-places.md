---
paths:
  - "scripts/dev/gen_study_places.py"
  - "scripts/dev/test_gen_study_places.py"
  - "data/places/**"
  - "crates/presenter-core/src/bible/places.rs"
  - "crates/presenter-core/src/bible/kjv_numbering.rs"
  - "crates/presenter-core/src/bible/kjv_numbering/**"
  - "crates/presenter-bible/src/titled_psalms_tests.rs"
  - "crates/presenter-server/src/state/study_places.rs"
  - "crates/presenter-server/src/router/bible/places.rs"
  - "crates/presenter-server/src/router/bible/places/**"
  - "crates/presenter-ui/src/pages/study/place_sheet.rs"
  - "crates/presenter-ui/src/pages/study/place_map.rs"
  - "crates/presenter-ui/src/state/study_places.rs"
  - "tests/e2e/study-places.spec.ts"
---

# Bible places in the study reader (#1048)

A place name in a verse is underlined (dotted orange); a tap opens its sheet (`s=miesto-a0a52ec`)
with a Leaflet map, confidence, facts, photo and the other verses. Mockup
`docs/mockups/study-places-v1.html`, approved by the owner 2026-12-08.

- **Data = OpenBible.info Bible-Geocoding-Data, CC BY 4.0**, `ancient.jsonl` pinned at commit
  7eb18a5e in `data/study/openbible-geocoding.zip` (`sources.json`, `fetch_study_sources.py --check`).
  The sheet MUST show "Zdroj polohy: OpenBible.info (CC BY 4.0)" and the photo's author.
- **`data/places/places.json` is generated, never hand-edited:** `python3 scripts/dev/gen_study_places.py`
  (needs `data/bibles-private/`, ~45 s). CI's e2e shard 1/3 runs `--check` after the private checkout;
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
- **Precision before coverage:** a Slovak form is accepted only when it is close to one of the
  place's own English names (skeleton similarity ≥ 0.82), no closer to ANOTHER place's name
  (`Rivals`: Ekron's forms never land on Hebron) and at least 34 % of the chapters holding it are the
  place's own (a person's name is mostly elsewhere). `translation_name_counts` holds other words a
  translation wrote instead (Jerusalem: "Jews", "Zion"): only the names similar to the friendly name
  count. An unmatched place is simply not underlined (owner: no guessing).
- **Facts = fixed templates only** (`TEMPLATES`, `NOT_A_PLACE`): an unknown template, a link to an
  ancient place with no Slovak name or an English phrase (`proper_name`) is left out. No runtime AI
  text, ever (approved design).
- **Confidence:** the top identification's `score.time_total` ≥ 500 = "poloha istá" (the dataset
  README's high-confidence bar), else "poloha neistá" with a dashed ring on the map.
- **Numbering (#1052):** the dataset's verse lists are KJV-numbered; the SEB numbers like the Hebrew
  (143 chapters differ), Roháček only in titled psalms and a few splits (84). `GET
  /bible/study/places/{id}?translation=` answers the verses in THAT translation's numbering
  (`study_places::Numbering`, the core `kjv_numbering::BookCounts`), from both translations' verse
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
  stay. `Numbering::load` is cached per translation in `CacheManager::numbering`, valid while both
  modules' import digests (`bible_translations.source_digest`) hold: a page turn reads two keys,
  never two full verse-count scans. The other KJV-numbered dataset, the OpenBible cross-references
  (`study_crossref`), maps through the same `Numbering` (#1053, `bible-study.md` read API) — but its
  targets use `Numbering::exact` (core `kjv_to_other_exact`): `None` instead of a clamp, because a
  reader showing a verse's TEXT must fall back to the KJV, never show a neighbour. A place chip keeps
  the clamp (the right chapter at least). A new KJV-numbered consumer picks one of the two on that rule.
  Checking a mapping change against the real SEB / ROH: dump the mapped place verses from a
  throwaway (uncommitted) core test, read the modules in memory like the generator
  (`sqlite3.deserialize`) and count, for every MOVED verse, whether the place's stems are in the
  new verse vs the KJV number (#1052: 260 vs 15). Commit only counts (the unit tests' arrays), never text.
- **Leaflet 1.9.4 is vendored** (`crates/presenter-server/src/ui/study_map/`, the npm tarball's
  `dist/` bytes, BSD-2 licence kept) and served at `/ui/study/map/leaflet.{js,css}`; the sheet adds
  the `<script data-role="leaflet-js">` only when a map first shows, so the wasm carries none of it.
  The calls go through a `wasm_bindgen` extern with `js_namespace = L` (resolved at call time). A
  failed load removes its script, so the next sheet tries again. Tiles: Esri **World_Topo_Map**
  (#1056, owner 09.12.2026: the bare World_Shaded_Relief showed "ani aké moria tam sú" — no sea to
  orient by): seas, coasts, rivers and modern names in Latin script, `maxZoom` 13, attribution = the
  service's own `copyrightText` (`…/World_Topo_Map/MapServer?f=json`) in Leaflet's control (OSM tiles
  were rejected: modern Hebrew / Arabic labels). The view opens at zoom 7 (a region over 60 km: 6),
  ~4° of longitude on a 390 px phone, so the Mediterranean / Sea of Galilee / Dead Sea are in sight.
  A ring under 16 px at that zoom (an unsure place's 6 km) is drawn as a 16 px `circleMarker`,
  never hidden under the marker (`ring_pixels`); the Jerusalem orientation dot shows only ≥ 0.25°
  away (nearer, the labels overlap at zoom 7). The attribution starts "Powered by Esri" (Esri's
  basemap attribution guideline). Tooltips get a text node, never an HTML string. **Phone size (#1056, SNV 09.12):** the map is 260 px on a phone (300 px ≥ 1024 px) and Leaflet's
  attribution stays ONE line (`.leaflet-bottom.leaflet-right { left: 0 }` gives the control a width,
  then nowrap + ellipsis, 10 px): at 160 px with a wrapped 6-line attribution only Beirut and
  Damascus showed. Leaflet's own "Leaflet |" prefix comes before "Powered by Esri"; the E2E checks
  the phrase is inside the line box and the line is < 15 % of the map.
- **Tap order in `VerseBody`:** a place name wins over a Strong's word (with Čísla on, a KJV place
  word opens the place, not the word sheet) and never also counts as a text tap.
- **E2E (`study-places.spec.ts`):** tiles and the Wikimedia photo are answered with a blank PNG by
  `page.route`, so CI needs no internet and the console stays clean; the settle markers are the
  sheet's `data-state` and the map's `data-map-state` (`loading|ready|error`).
