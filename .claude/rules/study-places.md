---
paths:
  - "scripts/dev/gen_study_places.py"
  - "scripts/dev/test_gen_study_places.py"
  - "data/places/**"
  - "crates/presenter-core/src/bible/places.rs"
  - "crates/presenter-server/src/state/study_places.rs"
  - "crates/presenter-server/src/router/bible/places.rs"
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
- **Numbering:** the dataset's verse lists are KJV-numbered. The matcher tries the verse's chapter and
  its neighbours (SEB Joel 4 = KJV Joel 3), the verse's own places first. A verse chip opens the
  dataset's number in the reader's translation: where the numbering differs (Psalms titles, Joel,
  Malachi) the chip lands on the KJV's verse number.
- **Leaflet 1.9.4 is vendored** (`crates/presenter-server/src/ui/study_map/`, the npm tarball's
  `dist/` bytes, BSD-2 licence kept) and served at `/ui/study/map/leaflet.{js,css}`; the sheet adds
  the `<script data-role="leaflet-js">` only when a map first shows, so the wasm carries none of it.
  The calls go through a `wasm_bindgen` extern with `js_namespace = L` (resolved at call time). A
  failed load removes its script, so the next sheet tries again. Tiles: Esri World_Shaded_Relief,
  `maxZoom` 13, attribution in Leaflet's control (OSM tiles were rejected: modern Hebrew / Arabic
  labels). Tooltips get a text node, never an HTML string.
- **Tap order in `VerseBody`:** a place name wins over a Strong's word (with Čísla on, a KJV place
  word opens the place, not the word sheet) and never also counts as a text tap.
- **E2E (`study-places.spec.ts`):** tiles and the Wikimedia photo are answered with a blank PNG by
  `page.route`, so CI needs no internet and the console stays clean; the settle markers are the
  sheet's `data-state` and the map's `data-map-state` (`loading|ready|error`).
