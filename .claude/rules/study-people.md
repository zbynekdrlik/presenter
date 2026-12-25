---
paths:
  - "scripts/dev/gen_study_people.py"
  - "scripts/dev/test_gen_study_people.py"
  - "scripts/dev/tipnr_people.py"
  - "data/people/**"
  - "crates/presenter-core/src/bible/people.rs"
  - "crates/presenter-core/src/bible/people/**"
  - "crates/presenter-core/src/bible/place_story/person.rs"
  - "crates/presenter-server/src/state/study_people.rs"
  - "crates/presenter-server/src/router/bible/people.rs"
  - "crates/presenter-server/src/router/bible/people/**"
  - "crates/presenter-ui/src/pages/study/person_*.rs"
  - "crates/presenter-ui/src/pages/study/sheet_left.rs"
  - "crates/presenter-ui/src/pages/study/sheet_story.rs"
  - "crates/presenter-ui/src/state/study_people.rs"
---

# People of the Bible and their family trees (#1102)

- **The data is generated:** `tipnr_people.py` reduces STEPBible's TIPNR (CC BY 4.0, pinned commit and
  SHA-256) to `data/people/tipnr.jsonl`; `gen_study_people.py` joins it with the SEB and Roháček names into
  `people.json`. Never edit `people.json`: correct `data/people/curated.json` and run the generator (CI runs
  `--check`). TIPNR gives psalm titles as verse 0; the reduction makes them verse 1.
- **Only names, relations and references are committed,** never verse text (the modules are licensed, the
  repository public). `python3 scripts/dev/gen_study_people.py` needs `data/bibles-private/`.
- **Everybody with several verses and a Slovak name is tappable (#1130),** a relative is not needed (Paul, Elijah
  and Hiram have none in the data); without a family the sheet has no tree. A word is one mark: the place
  wins where it lists the verse, else the person (`state/study_people.rs::verse_marks`). Two people of one name
  in a verse = no mark. Who has one verse and no relative stays in `namesakes`: opens nothing, but the name must
  not open somebody else. A wrong stem (another name of the same verses) is corrected in `curated.json` `stems`.
- **Years:** `lived` / `reigned` / `appears` are curated; everybody else has the first lifetime of the chapters
  naming them, without genealogies and clan lists (`years.rs::genealogy`). Who first appears in Genesis 1-11 has
  no year on purpose: the owner's chronology has none there.
- **`fatherIs`** (curated `legalFather`, `forefather`, or a gap the data fills with "unnamed" people): the sheet
  says "otec podľa zákona" for Joseph and "predok" where generations are missing, never a plain "otec".
- **TIPNR is not always right.** Its guesses (John the Baptist of Judah, Mary's sister Salome) are taken out in
  `curated.json` (`tribeOf`, `roleOf`, `notRelated`); after a new TIPNR version compare the children's years with
  the parents'.
- **The labels avoid inflecting names** ("Matka: Batšeba", never "s Batšebou"): the data has no cases.
- **A relative is a new history entry** (`nav::go_to_person`), so Back walks the people one by one with their
  folds and offset (`SheetLeft`, by history index), and the cross leaves the whole run (`close_chained`). A
  name tapped in the TEXT replaces the open sheet instead (`place_sheet::open_tapped`).
- **The AI text** is one stored story per person (`StoryKey::Person`), made at the first opening without web
  search; the prompt has references only, never verse text.
- **A spec that taps a verse's text** must not land on a name: that opens the person.
