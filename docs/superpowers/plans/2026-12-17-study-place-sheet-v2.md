# Study place sheet v2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the #1048 place sheet with an era map composed by AI per chapter, an AI article with web search, an in-app photo viewer and videos — generated at the first tap, stored, reused, and regenerated on "Aktualizovať".

**Architecture:** Pure types, prompts, schemas and validation in `presenter-core` (`bible::place_story`); two stored results per key (article per place id, scene per KJV chapter) in a new migration + repository; a server job manager modelled on `talk_summary` (own task, start lock, daily cap, live guard, restart marking, peer copy); MapLibre GL vendored and loaded on demand by the Leptos sheet.

**Tech Stack:** Rust (axum, sea-orm, reqwest, serde), Leptos/WASM (wasm_bindgen extern to MapLibre GL JS), OpenRouter via `ai::client`, Playwright E2E with node fakes.

**Spec:** `docs/superpowers/specs/2026-12-17-study-place-sheet-v2-design.md` (approved by the owner 17.12.2026, ticket #1089). Mockup: `docs/mockups/study-places-v2.html`.

## Global Constraints

- Version bump is the first commit (done: 0.4.448).
- Every AI call goes through `crate::ai::client` with the site's `resolve_effective_settings` (one backend, #761); the stored row records `model` and `prompt_version`.
- No Bible verse TEXT in any prompt or stored body; references and our place table only (public repo, licences).
- Generation only where `PRESENTER_STUDY_PLACES_AI=on` (deploy sets it at SNV and PP); daily cap `PRESENTER_STUDY_PLACES_DAILY_MAX`, default **40** paid AI calls per site per local day, every call counts (first tap = article + scene = 2; a two-call article = 2), a failed one too.
- At most **2** generations run at once per site; one running job per key (a second tap joins it).
- Scene key = (book code, KJV chapter); article key = place id. Only the latest result per key is kept; an update keeps the stored body visible until the new one is ready; a failed update keeps the stored body.
- Validation DROPS, never fixes: a polygon ring that is not simple or has < 3 distinct vertices or > 60; any vertex outside lon 5…65 / lat 15…50; a route stop id not in our table; a point with no name. A scene with only its era is still `ready`.
- Areas render translucent (fill opacity ≤ 0.25, blurred edge line, no hard border); routes = straight segments with direction.
- No media cache: photos load from Wikimedia thumbnail URLs at standard widths (500 / 960 / 1280 px), videos through `https://www.youtube-nocookie.com/embed/<id>`.
- Map: MapLibre GL JS vendored + served from `/ui/study/map/`, loaded only when a sheet first shows a map; base = OpenFreeMap vector tiles (land, water, rivers, landcover only — no symbol layer of any base source) + AWS Terrain Tiles (Terrarium) hillshade and 3D terrain; attributions: OpenStreetMap, OpenFreeMap, AWS Terrain Tiles, OpenBible.info (CC BY 4.0), each photo's author + licence. No WebGL2 → the map area says "Mapa potrebuje novší prehliadač", the rest works. Leaflet and Esri are removed.
- Slovak UI copy (exact strings): "Pripravujem mapu obdobia…", "Zbieram informácie o mieste…", "Pripravila AI z webových zdrojov · môže obsahovať chyby", "AI nenašla zdroje — text je z vedomostí modelu", "Uložené {d. m. yyyy} · model {model}", "Aktualizovať", "Aktualizujem… zatiaľ vidíš uložený stav", "Aktualizácia zlyhala — zostáva uložený stav.", "Skúsiť znova", "AI tu nie je zapnutá — zobrazujem len mapu, fotky a verše.", "Dnes už bolo použitých {n} AI volaní pre miesta (denný limit) — skús zajtra.", "Prerušil reštart servera — skús znova.", "Mapa potrebuje novší prehliadač".
- Every new control has its own `data-role` (`ui-usage.md`); no `on:scroll`; no signal write after a move from a spawned task (`bible-study.md`).
- E2E never reaches the internet: tiles, Wikimedia, YouTube, Commons and the AI are fakes or `page.route`; zero console errors.

## Review Focus

1. **A place with no coordinates** (`lonlat` none, 1088 places include some): the sheet opens, the map frames the chapter's other places (or shows the era chip on the base map), nothing throws → test in Task 8.
2. **AI garbage** (unknown stop ids, self-crossing ring, vertices in the Atlantic, empty arrays, prose around the JSON): the scene stores what survived with counts → tests in Task 1.
3. **Two taps on places of the same chapter while its scene runs, and a double tap on Aktualizovať:** exactly one paid call per key, the second joins → test in Task 5.
4. **SEB chapter numbering ≠ KJV** (SEB Joel 4 = KJV Joel 3): the scene of SEB Joel 4 is stored under JOL.3 and the same scene opens from the KJV reader → test in Task 5.
5. **The peer is down or slow** (`PRESENTER_SYNC_PEER_URL` set, no answer): the local generation starts within the peer timeout (5 s), never waits on it → test in Task 5.

---

### Task 1: Core place-story types, schemas, validation (presenter-core)

**Files:**
- Create: `crates/presenter-core/src/bible/place_story.rs`
- Create: `crates/presenter-core/src/bible/place_story_tests.rs`
- Modify: `crates/presenter-core/src/bible/mod.rs` (declare module), `crates/presenter-core/src/lib.rs` only if items must be re-exported at the root (they are used as `presenter_core::bible::place_story::*`, no root re-export needed)

**Interfaces:**
- Produces:
  - `pub const PROMPT_VERSION: u32 = 1;`
  - `pub enum StoryKey { Article { place_id: String }, Scene { book: String, chapter: u16 } }` with `fn as_text(&self) -> String` (`"article:a0a52ec"`, `"scene:JOL.3"`) and `fn parse(text: &str) -> Option<StoryKey>`.
  - `pub enum StoryStatus { Running, Ready, Failed }` (serde lowercase).
  - Scene: `PlaceScene { era: SceneEra, areas: Vec<SceneArea>, routes: Vec<SceneRoute>, points: Vec<ScenePoint>, focus: Option<[f64; 4]> }`, `SceneEra { title, years, summary }`, `SceneArea { name, kind: AreaKind, ruler: Option<String>, ring: Vec<[f64; 2]>, colour: AreaColour, label: [f64; 2] }`, `AreaKind { Kingdom, Empire, Province, People, Region, Tribe }`, `AreaColour { Rust, Violet, Teal, Crimson, Slate, Olive, Ochre, Indigo }`, `SceneRoute { name, who: Option<String>, stops: Vec<RouteStop> }`, `RouteStop { place_id: Option<String>, name: String, lonlat: [f64; 2] }`, `ScenePoint { name, lonlat: [f64; 2], note: Option<String> }`, `SceneDrops { areas: u32, stops: u32, points: u32 }` — all `Serialize + Deserialize`, camelCase.
  - `pub fn scene_schema() -> serde_json::Value` (JSON schema the model must follow: era, areas with `ring` as `[[lon,lat],…]`, routes with `stops` of `{placeId}` or `{name, lon, lat}`, points, focus).
  - `pub fn parse_scene(text: &str, known: &dyn Fn(&str) -> Option<(String, [f64; 2])>) -> Result<(PlaceScene, SceneDrops), StoryParseError>` — `known(place_id)` = (Slovak name, lonlat) from our table; an area's `label` = the ring's centroid.
  - Article: `PlaceArticle { sections: Vec<ArticleSection>, news: Vec<NewsItem>, sources: Vec<ArticleSource>, videos: Vec<ArticleVideo>, photos: Vec<ArticlePhoto> }`, `ArticleSection { heading, text }`, `NewsItem { date, text, source: Option<usize> }` (1-based into `sources`), `ArticleSource { title, url, site }`, `ArticleVideo { id, title, channel, thumbnail }`, `ArticlePhoto { thumb, full, page, credit, licence, caption }`.
  - `pub fn article_schema() -> serde_json::Value` (sections, news, video_urls).
  - `pub struct ArticleDraft { pub sections: Vec<ArticleSection>, pub news: Vec<NewsItem>, pub video_urls: Vec<String> }` and `pub fn parse_article(text: &str, sources: usize) -> Result<ArticleDraft, StoryParseError>` (a news `source` beyond `sources` becomes `None`; ≥ 1 section required).
  - `pub fn scene_messages(book_name: &str, book: &str, chapter: u16, places: &[(String, String, [f64; 2])], tapped: &str) -> Vec<serde_json::Value>` and `pub fn article_search_messages(name: &str, english: &str, today: Option<&str>, references: &[String]) -> Vec<serde_json::Value>` and `pub fn article_structure_messages(name: &str, found: &str) -> Vec<serde_json::Value>`; system prompts as `const` (Slovak output, era / peoples / journeys for the scene; what it is, in the Bible, history and archaeology, today, dated news, video links for the article; never quote Bible text).
  - `pub enum StoryParseError` (thiserror): `NotJson`, `NoSection`, `NoEra`.
  - Reuse `presenter_core::talk_summary::video_id` for YouTube ids (do not write a second parser).

- [ ] **Step 1: Write the failing tests** in `place_story_tests.rs`:
  - `a_valid_scene_keeps_its_areas_routes_and_points` — a fixture with 2 areas, a route `["af5884f","af2161c"]`, 1 point; `known` resolves both ids; assert 2 areas, route stops' `lonlat == [35.29769, 32.70214]` and `place_id == Some("af5884f")`, `drops == SceneDrops::default()`, area `label` inside the ring's bbox.
  - `garbage_geometry_is_dropped_not_fixed` — a bow-tie ring, a 2-vertex ring, a ring with a vertex at lon −10, a 61-vertex ring, an unknown stop id `"zzz0000"`, a nameless point; assert all dropped, `drops == SceneDrops { areas: 4, stops: 1, points: 1 }`, the valid parts kept.
  - `a_scene_with_only_its_era_is_valid` and `a_scene_without_an_era_is_refused` (`Err(StoryParseError::NoEra)`).
  - `prose_around_the_json_is_tolerated` — the JSON wrapped in ```` ```json ```` fences parses.
  - `an_article_needs_a_section_and_clamps_news_sources` — news `source: 7` with 3 sources → `None`; zero sections → `Err(NoSection)`.
  - `story_keys_round_trip` — `StoryKey::parse(k.as_text()) == Some(k)` for both kinds; `"scene:JOL.x"` → `None`.
  - `the_prompts_carry_no_verse_text` — `scene_messages` / `article_search_messages` output contains the references given and no string longer than the inputs (assert the joined content contains `"MAT.4"` and none of a sentinel verse string passed nowhere).

- [ ] **Step 2: Run** `cargo test -p presenter-core place_story` — expect compile failure (module missing).
- [ ] **Step 3: Implement** the module. Simple-ring test = no two non-adjacent edges intersect (O(n²) segment test, n ≤ 60). Centroid = area-weighted polygon centroid.
- [ ] **Step 4: Run** `cargo test -p presenter-core place_story` — PASS; `cargo clippy -p presenter-core --all-targets -- -D warnings` clean.
- [ ] **Step 5: Commit** `feat(core): place story types, schemas and validation (#1089)`.

### Task 2: Place table carries Wikidata and every curated photo (generator + data)

**Files:**
- Modify: `data/study/sources.json` (add members `modern.jsonl`, `image.jsonl` of the same commit 7eb18a5e, sha256), `scripts/dev/fetch_study_sources.py` if it lists members explicitly, `data/study/openbible-geocoding.zip` (re-fetched)
- Modify: `scripts/dev/gen_study_places.py` (`photos()` replaces `photo()`; `wikidata`), `scripts/dev/test_gen_study_places.py`
- Modify: `data/places/places.json` (regenerated)
- Modify: `crates/presenter-core/src/bible/places.rs` (`PlaceRecord`: `photos: Vec<PlacePhoto>`, `wikidata: Option<String>`; `PlacePhoto` gains `full: String`, `licence: String`; `photo` field removed)

**Interfaces:**
- Produces: `PlaceRecord.photos` (≤ 4, the top identification's modern site: its `media.thumbnail` first, then `media.alternate` via `image.jsonl`; `url` = 500 px thumb, `full` = 1280 px, `page` = `credit_url`, `credit` = author, `licence` = image.jsonl `license` as written, `caption` = description with tags stripped), `PlaceRecord.wikidata` (`modern.jsonl` `coordinates_source` of type wikidata, else a `secondary_sources` wikidata id).

- [ ] **Step 1: Failing tests** in `test_gen_study_places.py`: `test_photos_take_the_thumbnail_then_the_alternates` (fixture modern + image rows → 3 photos, first = thumbnail, widths 500/1280 in URLs, licence `CC-BY-SA-4.0`) and `test_wikidata_from_the_modern_site` (coordinates_source wins over secondary_sources).
- [ ] **Step 2: Run** `python3 -m unittest scripts/dev/test_gen_study_places.py` — FAIL.
- [ ] **Step 3: Implement**, re-fetch sources (`fetch_study_sources.py`), regenerate `places.json` (`python3 scripts/dev/gen_study_places.py`, needs `data/bibles-private/`), run `--check`.
- [ ] **Step 4: Run** the Python tests + `cargo test -p presenter-core places` (update the core tests that read `photo` to read `photos[0]`) — PASS. Assert in a core test that Capernaum `af2161c` has ≥ 3 photos and `wikidata == Some("Q59174")`.
- [ ] **Step 5: Commit** `feat(places): every curated photo and the Wikidata id in the place table (#1089)`.

### Task 3: Storage — migration + repository

**Files:**
- Create: `crates/presenter-migration/src/m20261217_000001_create_place_stories.rs` (+ register in the migrator list)
- Create: `crates/presenter-persistence/src/repository/place_stories.rs`, entities as the crate does for `talk_summaries`
- Test: `crates/presenter-persistence/src/repository/place_stories_tests.rs` (`#[cfg(test)] mod`)

**Interfaces:**
- Tables: `place_stories(key TEXT PRIMARY KEY, status TEXT NOT NULL, body TEXT NULL, model TEXT NULL, prompt_version INTEGER NULL, ready_at TEXT NULL, started_at TEXT NOT NULL, error TEXT NULL)` — ONE table for both kinds, keyed by `StoryKey::as_text()`; `place_ai_calls(id INTEGER PK AUTOINCREMENT, at TEXT NOT NULL, key TEXT NOT NULL)` with an index on `at`.
- Produces on `Repository`:
  - `place_story(&self, key: &StoryKey) -> anyhow::Result<Option<PlaceStoryRow>>`
  - `begin_place_story(&self, key: &StoryKey) -> anyhow::Result<PlaceStoryRow>` (insert, or set `status=running`, `error=NULL`, `started_at=now`, keeping `body`)
  - `finish_place_story(&self, key: &StoryKey, body: &str, model: &str, prompt_version: u32) -> anyhow::Result<()>` (`status=ready`, `ready_at=now`)
  - `fail_place_story(&self, key: &StoryKey, error: &str) -> anyhow::Result<()>` (`status=failed`, body untouched)
  - `fail_running_place_stories(&self, error: &str) -> anyhow::Result<u64>`
  - `store_copied_place_story(&self, key: &StoryKey, row: &PlaceStoryRow) -> anyhow::Result<()>` (peer copy: body, model, prompt_version, ready_at as given, `status=ready`)
  - `record_place_ai_call(&self, key: &StoryKey) -> anyhow::Result<()>`, `count_place_ai_calls_since(&self, since: DateTime<Utc>) -> anyhow::Result<u64>`
  - `pub struct PlaceStoryRow { pub key: StoryKey, pub status: StoryStatus, pub body: Option<String>, pub model: Option<String>, pub prompt_version: Option<u32>, pub ready_at: Option<String>, pub started_at: String, pub error: Option<String> }`

- [ ] **Step 1: Failing tests:** `begin_keeps_the_stored_body_while_an_update_runs`, `a_failed_update_keeps_the_body`, `restart_fails_only_running_rows`, `ai_calls_are_counted_since_midnight`, `a_peer_copy_keeps_its_model_and_date`.
- [ ] **Step 2: Run** `cargo test -p presenter-persistence place_stories` — FAIL.
- [ ] **Step 3: Implement** (incremental migration; never touch an earlier one).
- [ ] **Step 4: Run** the tests — PASS; `cargo test -p presenter-migration`.
- [ ] **Step 5: Commit** `feat(persistence): stored place stories and the AI call log (#1089)`.

### Task 4: AI calls — web search, article, scene, media

**Files:**
- Modify: `crates/presenter-server/src/ai/client.rs` (`call_with_web_search`)
- Create: `crates/presenter-server/src/place_story/{mod.rs,article.rs,scene.rs,media.rs,peer.rs}`; tests `place_story/tests.rs`

**Interfaces:**
- Consumes: Task 1 types/prompts, Task 2 `PlaceRecord.photos/wikidata`, `talk_summary::video_id`.
- Produces:
  - `pub(crate) struct Searched { pub text: String, pub sources: Vec<ArticleSource> }` and `pub(crate) async fn call_with_web_search(messages: &[serde_json::Value], settings: &AiSettings, limits: CallLimits, max_results: u32) -> anyhow::Result<(Searched, Option<Usage>)>` — OpenRouter's `openrouter:web_search` server tool; sources from the response's `url_citation` annotations (deduped by URL, site = host).
  - `PlaceStoryConfig { enabled: bool, daily_max: u32, model_timeout: Duration (180 s), max_tokens: u32 (12_000), search_results: u32 (8), oembed_url: String (default "https://www.youtube.com/oembed"), commons_url: String (default "https://commons.wikimedia.org/w/api.php"), wikidata_url: String (default "https://www.wikidata.org/w/api.php"), peer_timeout: Duration (5 s) }` + `from_env()` (`PRESENTER_STUDY_PLACES_AI`, `_DAILY_MAX`, `_OEMBED_URL`, `_COMMONS_URL`, `_WIKIDATA_URL`), INFO line like talk summaries.
  - `pub(crate) async fn make_article(settings: &AiSettings, config: &PlaceStoryConfig, client: &reqwest::Client, place: &PlaceRecord, references: &[String]) -> Result<(PlaceArticle, u32 /* ai calls */), String>` — search call → structure call (`call_structured` with `article_schema()`); if the plan's step 1 proves ONE call returns both search and structure on the site's model, use one call and count 1.
  - `pub(crate) async fn make_scene(settings: &AiSettings, config: &PlaceStoryConfig, book: &str, chapter: u16, places: &[(String, String, [f64; 2])], tapped: &PlaceRecord) -> Result<(PlaceScene, SceneDrops), String>` — one `call_structured` with `scene_schema()`.
  - `media::check_videos(client, oembed_url, urls) -> Vec<ArticleVideo>` (oEmbed 200 + JSON → keep; thumbnail = oEmbed `thumbnail_url`; at most 4), `media::commons_photos(client, wikidata_url, commons_url, wikidata: &str, limit: usize) -> Vec<ArticlePhoto>` (Wikidata P373 category → Commons `categorymembers` files → `imageinfo` with `extmetadata` LicenseShortName / Artist (tags stripped) and `thumburl` at 500 / 1280; open licences only: CC0, CC BY, CC BY-SA, public domain), `media::photos(place, extra) -> Vec<ArticlePhoto>` (table photos first, ≤ 12, dedup by page URL).
  - `peer::fetch_ready(client, peer_url, key, timeout) -> Option<PlaceStoryRow>` (GET the peer's story endpoint of Task 5; only `state == "ready"` with a body).

- [ ] **Step 1: Read the current OpenRouter docs** (`openrouter.ai/docs/guides/features/server-tools/web-search`) and record the exact request field and the citation shape as a comment on #1089; then make ONE live call on dev2 with the site model (`google/gemini-3.8-flash`) through a throwaway test-only binary or `curl` with `secret exec`, asking for Capernaum with the tool AND `response_format`; record whether one call returns both (decides the two-call path). Cost ≤ $0.05.
- [ ] **Step 2: Failing tests** (wiremock for OpenRouter, oEmbed, Wikidata, Commons): `a_search_answer_brings_its_citations_as_sources`, `an_article_is_search_then_structure_and_counts_two_calls` (or one, per step 1), `a_video_oembed_refuses_is_dropped`, `commons_photos_keep_only_open_licences_and_strip_html_authors`, `a_scene_drops_are_counted_and_logged`, `an_unreachable_peer_answers_none_within_its_timeout` (wiremock delay 10 s, timeout 300 ms in the test → `None` under 1 s).
- [ ] **Step 3: Run** `cargo test -p presenter-server place_story` — FAIL.
- [ ] **Step 4: Implement.** INFO per call: key, kind, model, ms, prompt/completion tokens, kept vs dropped counts; WARN on failure; dropped reasons at DEBUG.
- [ ] **Step 5: Run** tests — PASS; clippy clean.
- [ ] **Step 6: Commit** `feat(study): place article and era scene from the AI with web search (#1089)`.

### Task 5: Jobs, API and the two sites

**Files:**
- Modify: `crates/presenter-server/src/place_story/mod.rs` (`PlaceStories` service), `crates/presenter-server/src/state/bible_manager.rs` (field `stories: Arc<PlaceStories>`), `crates/presenter-server/src/main.rs` (close cut-off stories at start, not in validate mode)
- Create: `crates/presenter-server/src/state/place_story.rs`, `crates/presenter-server/src/router/bible/places/story.rs` (+ route in `places.rs::routes()`), tests `router/bible/places/story_tests.rs`
- Modify: `crates/presenter-server/src/router/request_log.rs` (the story GETs are quiet polls, the POSTs are logged)

**Interfaces:**
- Consumes: Tasks 1–4.
- Produces:
  - `PlaceStories { config, start: Mutex<()>, jobs: Arc<Semaphore> (2 permits), live: Arc<Mutex<HashSet<String>>> }` with `hold(key) -> LiveGuard`, `is_live(key)`.
  - `StoryRefusal` (thiserror → router 409 `Off` / 429 `DailyCap(u32)` / 404 `Unknown`), Slovak messages from Global Constraints.
  - On `AppState`: `place_story_view(&self, key: &StoryKey) -> anyhow::Result<StoryView>`; `start_place_story(&self, key: StoryKey, update: bool, settings: AiSettings) -> anyhow::Result<StoryView>` (under `start`: running+live → hand back; ready and !update → hand back; else peer copy when !update and a peer is set; else cap check (`count_place_ai_calls_since(local_midnight)` + this job's calls ≤ `daily_max`) → `begin_place_story` → spawn `run_place_story`); `close_cut_off_place_stories(mode)`.
  - `StoryView { state: "missing"|"running"|"ready"|"failed"|"off", updating: bool, body: Option<serde_json::Value>, model: Option<String>, readyAt: Option<String>, error: Option<String> }` (camelCase). `running` with a stored body = `ready` + `updating: true`; a `running` row not live = `failed` + "Prerušil reštart servera — skús znova." (body kept).
  - Routes (all under the existing places router):
    - `GET /bible/study/places/{id}/article` → `StoryView`; `POST …/article?update=1` → `StoryView` (starts).
    - `GET /bible/study/places/{id}/scene?book=MAT&chapter=4&translation=slk-seb` → `StoryView` of `Scene { book, chapter: kjv }` where `kjv = Numbering::load(translation)?.kjv_place(book, (chapter, 1)).0` (no translation / KJV / NLT = as given); `POST …/scene?…&update=1` starts it with the chapter's places = `place_index()` places of (book, kjv chapter) ∪ ±1 chapters, as `(id, Slovak name, lonlat)`, tapped = `{id}`.
  - `GET /bible/study/places/{id}/article` and `…/scene` are ALSO what a peer calls (Task 4 `peer::fetch_ready`).
  - The existing `GET /bible/study/places/{id}` stays as it is (now with `photos` and `wikidata`).
- [ ] **Step 1: Failing tests** (fake AI = wiremock through the DB `ai-settings` row, as `router/talk_summary/tests.rs` does): `the_first_get_is_missing_and_a_post_starts_one_job`, `a_second_post_while_running_joins_it_and_pays_once` (Review Focus 3: two POSTs → exactly 1 search + 1 structure request at the fake), `update_keeps_the_stored_body_visible_until_ready`, `a_failed_update_keeps_the_body_and_says_so`, `the_daily_cap_counts_every_call_and_refuses_with_429`, `off_refuses_409_and_reaches_nothing`, `a_restart_turns_running_into_failed_with_the_body_kept`, `the_seb_joel_4_scene_is_the_kjv_joel_3_scene` (Review Focus 4), `a_ready_peer_story_is_copied_with_its_model_and_date`, `a_down_peer_never_delays_the_local_start_past_its_timeout` (Review Focus 5), `an_unknown_place_is_404`.
- [ ] **Step 2: Run** `cargo test -p presenter-server story` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** — PASS; `QC_TARGETS=… python3 scripts/dev/fn_length_check.py .` and `count_prod_lines.sh` on every touched file; clippy.
- [ ] **Step 5: Commit** `feat(study): place story jobs, API and copy between sites (#1089)`.

### Task 6: Deploy — switch it on at SNV and PP

**Files:**
- Modify: `.github/workflows/deploy-site.yml` (input `study_places_ai: boolean`, drop-in `study-places.conf` with `PRESENTER_STUDY_PLACES_AI=on` when true, removed when false — the `talk_summary` drop-in pattern), `deploy.yml` (SNV caller `study_places_ai: true`), `release.yml` (PP caller `study_places_ai: true`), `pipeline.yml` dev deploy (false)
- Modify: `scripts/ci/check_deploy_workflows.py` only if an invariant lists drop-ins
- Modify: `CLAUDE.md` env table rows for `PRESENTER_STUDY_PLACES_AI` / `_DAILY_MAX` / `_OEMBED_URL` / `_COMMONS_URL` / `_WIKIDATA_URL`

- [ ] **Step 1:** Add the input + drop-in step mirroring `talk_summary` (`deploy-site.yml` ~line 759).
- [ ] **Step 2: Run** `python3 scripts/ci/check_deploy_workflows.py` — PASS.
- [ ] **Step 3: Commit** `ci(deploy): study place AI on at SNV and PP (#1089)`.

### Task 7: MapLibre vendored + the era style

**Files:**
- Create: `crates/presenter-server/src/ui/study_map/maplibre-gl.js`, `maplibre-gl.css` (the npm tarball's `dist/` bytes of a pinned 5.x release older than two weeks; its LICENSE kept), `crates/presenter-server/src/ui/study_map/era-style.json`
- Delete: `crates/presenter-server/src/ui/study_map/leaflet.js`, `leaflet.css`
- Modify: `crates/presenter-server/src/router/study_pwa.rs` (serve `/ui/study/map/maplibre-gl.js`, `/ui/study/map/maplibre-gl.css`, `/ui/study/map/era-style.json`; remove the Leaflet routes and tests)

**Interfaces:**
- Produces: `era-style.json` = the mockup's style (background `#e7dcc4`, `landcover` sand/rock + wood/grass/farmland fills, `hillshade` from source `shade`, `water` fill + edge, `waterway` rivers), sources `omt` (`https://tiles.openfreemap.org/planet`), `shade` + `dem` (Terrarium, `maxzoom` 12), `glyphs` `https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf`; NO symbol layer.
- [ ] **Step 1: Failing tests** in `study_pwa.rs`: `the_vendored_maplibre_is_the_pinned_release` (version banner + sha256 constant), `maplibre_and_the_era_style_are_served` (content types), `the_era_style_has_no_symbol_layer` (parse JSON, no layer of type `symbol`, every source URL host in the allowed list).
- [ ] **Step 2: Run** — FAIL. **Step 3:** vendor + style + routes. **Step 4:** PASS.
- [ ] **Step 5: Commit** `feat(study): vendored MapLibre and the era map style; Leaflet removed (#1089)`.

### Task 8: The sheet (Leptos/WASM)

**Files:**
- Modify: `crates/presenter-ui/src/api/study.rs` (`PlaceDetail.photos`, `.wikidata`; `StoryView`, `load_article(id)`, `start_article(id, update)`, `load_scene(id, book, chapter, translation)`, `start_scene(…, update)`)
- Modify: `crates/presenter-ui/src/state/study_places.rs` (pure: `stored_label(ready_at: &str, model: &str) -> String` → "Uložené 17. 12. 2026 · model google/gemini-3.8-flash" in Europe/Bratislava; `poll_delay(attempt: u32) -> u32` ms (1500, then 3000); `area_colour(c: AreaColour) -> &'static str` = the mockup's hexes `#c2410c #7c3aed #0f766e #b91c1c #475569 #4d7c0f #b45309 #3730a3`)
- Create: `crates/presenter-ui/src/pages/study/era_map.rs` (replaces `place_map.rs`, deleted), `photo_viewer.rs`, `place_article.rs`, `place_videos.rs`
- Modify: `crates/presenter-ui/src/pages/study/place_sheet.rs` (layout per the mockup), `crates/presenter-ui/src/styles/study.css` (or the study sheet stylesheet in use)

**Interfaces:**
- Consumes: Task 5 endpoints, Task 7 assets.
- Produces (DOM contract for E2E): `[data-role=place-sheet][data-state=loading|ready|error]`; `[data-role=place-map][data-map-state=loading|ready|error|unsupported]` with `[data-role=place-era]`, `[data-role=place-map-full]`, `[data-role=place-map-legend]`, `data-scene-state=missing|running|ready|failed|off`; `[data-role=place-photos] [data-role=place-photo]` → `[data-role=place-photo-viewer]` (`[data-role=place-photo-count]` "1 / 3", author + licence text, `[data-role=place-photo-source]` link); `[data-role=place-article][data-article-state=…]` with `[data-role=place-article-ai-note]`, `[data-role=place-article-source]`; `[data-role=place-videos] [data-role=place-video]` → `[data-role=place-video-player] iframe[src^="https://www.youtube-nocookie.com/embed/"]`; `[data-role=place-stored]`, `[data-role=place-update]`, `[data-role=place-retry]`; verse chips unchanged (`place-verse`).
- Behaviour: opening a sheet GETs article + scene; `missing` → POST both at once (first tap), then poll each with `poll_delay` until not running; Aktualizovať POSTs both with `update=1` and shows "Aktualizujem… zatiaľ vidíš uložený stav" while `updating`; MapLibre script added once (`script[data-role=maplibre-js]`), map built after both the script and the scene (or the base view with the place pin while the scene runs); scene layers per the mockup (fill ≤ 0.25 + blurred line, italic area labels, dashed route + numbered stops, chapter place dots + labels, the tapped place as an HTML pulse marker); a scene's `focus` (or its features' bbox) ∪ the place → `fitBounds` then pitch 45; no `lonlat` → the chapter places' bbox, else the scene's, else the region default `[35.45, 32.55]` zoom 6.6.
- [ ] **Step 1: Failing host tests** in `state/study_places.rs`: `the_stored_line_is_slovak_and_local` (`"2026-12-17T09:30:00Z"` → "Uložené 17. 12. 2026 · model x"), `polls_slow_down_after_the_first`, `every_area_colour_has_its_hex`.
- [ ] **Step 2: Run** `cd crates/presenter-ui && cargo test --lib study_places` — FAIL. **Step 3:** implement state + views. **Step 4:** PASS; `cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings`; `cargo fmt --check` in the crate.
- [ ] **Step 5: Commit** `feat(study): the place sheet v2 — era map, photos, article, videos, update (#1089)`.

### Task 9: E2E + playbook

**Files:**
- Rewrite: `tests/e2e/study-places.spec.ts`; Create: `tests/e2e/fake-place-ai.ts` (node fake OpenRouter: answers the web-search call with text + `url_citation` annotations, the structure call with a fixed article, the scene call with a fixed scene for 2SA.8 / MAT.4; a fake oEmbed answering one id 200 and one 404; a fake Commons/Wikidata with two CC BY-SA files)
- Modify: `tests/e2e/support.ts` (every server: AI for places off, oEmbed/Commons/Wikidata URLs = dead loopback, unless a spec sets them)
- Modify: `.claude/rules/study-places.md` (sheet part rewritten: MapLibre, style, story API, jobs, cap, peer, the DOM contract, the fakes), `CLAUDE.md` playbook router row for study places

- [ ] **Step 1: Write the specs** (phone 390 unless named): `first tap gathers, then the stored sheet opens at once` (loading states visible → ready; a reload of the sheet → ready with no new POST: assert the fake's request count), `the era map draws the scene: era chip, areas, route` (`data-map-state=ready`, the era text, `map.queryRenderedFeatures` count > 0 through a `window` test hook OR the legend rows), `a photo opens in the app, swipes and shows author + licence` (no navigation: `page.url()` unchanged; count "2 / 3" after a swipe), `a video plays inline` (iframe src nocookie, `page.route` answers the embed), `Aktualizovať regenerates and keeps the old one visible meanwhile` (fake delayed 1.5 s: old text still visible with the banner, then the new text), `a place with no location still opens` (Review Focus 1, pick a table place without `lonlat`), `AI off: map base, photos and verses, the note` (default server), `desktop 1280: the sheet docks beside the text`; every test ends with `finish()`; tiles/glyphs/terrain/Wikimedia answered by `page.route`.
- [ ] **Step 2: Run locally** per `.claude/rules/local-e2e.md` (or rely on CI shard if the local build does not fit memory; state which) — all PASS.
- [ ] **Step 3: Update the rule file and router row; Commit** `test(study): place sheet v2 E2E with fake AI; playbook (#1089)`.

### Task 10: Ship and verify live

- [ ] **Step 1:** `./scripts/dev/quality-check.sh --strict --against origin/main < /dev/null`, push, monitor the pipeline to terminal; fix root causes.
- [ ] **Step 2:** PR dev→main, gates green, review 0/0/0, merge; Deploy green.
- [ ] **Step 3:** SNV live: `/healthz` + DOM version; open Kafarnaum in MAT.4 on a 390 px headless Chrome against `http://presenter-snv.lan` → first tap generates (real AI, ~2 calls), screenshot, read the stored article and scene back via GET; a second open is instant (no POST). Record cost/tokens from the INFO lines on #1089.
- [ ] **Step 4:** PP release (parity), live read the same place on `companion-pp.lan` → copied from SNV (no paid call: INFO line says copied).
- [ ] **Step 5:** Tick #1089, close it, completion report.
