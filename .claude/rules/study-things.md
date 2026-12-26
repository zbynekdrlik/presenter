---
paths:
  - "scripts/dev/gen_study_things.py"
  - "scripts/dev/test_gen_study_things.py"
  - "data/things/**"
  - "crates/presenter-core/src/bible/things.rs"
  - "crates/presenter-core/src/bible/measures.rs"
  - "crates/presenter-core/src/bible/place_story/thing.rs"
  - "crates/presenter-server/src/place_story/thing.rs"
  - "crates/presenter-server/src/place_story/media.rs"
  - "crates/presenter-server/src/place_story/photo_choice.rs"
  - "crates/presenter-core/src/bible/place_story/photo_choice.rs"
  - "crates/presenter-server/src/state/study_things.rs"
  - "crates/presenter-server/src/router/bible/things.rs"
  - "crates/presenter-ui/src/pages/study/thing_sheet.rs"
  - "crates/presenter-ui/src/state/study_measures.rs"
---

# Plants, metals, animals … and lengths in the text (#1129)

- **Never edit `things.json`.** Correct `data/things/curated.json` and run `gen_study_things.py` (needs
  `data/bibles-private/`; CI runs `--check`). `sk` holds regexes for whole lower-case words, `en` KJV words,
  `strongs` the original words. `only` = words that mostly mean something else ("vlny", "palm"): marked in the
  thing's own verses only. A word that hits far from the thing's Strong's verses belongs there or out.
- A place or a person wins over a thing on the same word. With Čísla on nothing here is marked.
- **"meď" is bronze** (Roháček's word for the same Hebrew one): one thing, `also`.
- **Commons answers 429 with `Retry-After: 32` after about eight quick calls** from one address:
  `searched_photos` asks one search after another and waits at most five times an article. Never run them in parallel.
  **Its overloaded search answers 200 with `{"error":{"code":"cirrussearch-too-busy-error"}}`**: "no pages" in
  a 200 is not "nothing found". It can last for hours, so photos come first from the category of the same name
  (`categorymembers` keeps working), the search only fills the gaps.
- **Lengths:** 1 cubit = 45 cm, the long cubit of Ezekiel 40–48 = 52.5 cm. One tap turns all lengths of the
  chapter; the state is the page's, not stored.
- **A thing's photos are chosen by the AI, which sees the previews** (`photo_choice.rs`): bronze had shown an
  indecent statuette and a tourist at a plaque, and Commons' captions do not tell. When that call fails, the
  article is stored without photos; never fall back to unchecked ones.
