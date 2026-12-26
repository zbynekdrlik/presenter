# Study reader: the place sheet, version 2 (#1089)

Status: draft for the owner's approval. Ticket: #1089. Replaces the sheet of #1048
(`.claude/rules/study-places.md`); the place detection, the place table and the verse
numbering of #1048/#1052/#1056 stay as they are.

## Intent and why

The owner reads the Bible on his phone in the Study page (`/ui/study`) and taps a place
name. Today he gets a Leaflet map with modern labels (Haifa, Tel Aviv, Amman), two template
lines ("Poloha: Tell Hum"), one small photo whose tap opens the Wikimedia Commons file page,
and verse chips. His words (17.12.2026): "hnusná mapa … hnusný obrázok … čistý bordel …
ako keby som mal 20 rokov starú aplikáciu". He wants to LEARN about the place while reading:

- a map like the ones in a printed Bible: the map that belongs to the period he is reading,
  with what matters for it: borders, the surrounding nations, a route through points;
- photos and videos he can look at inside the app;
- text about the place: not only Wikipedia, the AI knows more, and news (archaeology and
  other) are written about places all the time;
- all of it gathered when he taps, stored, reused next time, and refreshable on demand
  when the stored state is old or a better model exists.

## Goals

1. A place tap opens a modern, phone-first sheet: an era map of the chapter being read,
   the place's photos, an AI article in Slovak with sources, videos, the verses.
2. The era map shows the period of the CHAPTER: its kingdoms / peoples / provinces as named
   areas, the routes that belong to it, the chapter's places, the tapped place highlighted;
   no modern city, road, border or label.
3. Everything AI-made is produced ON DEMAND at the first tap, stored, and served from storage
   afterwards; the sheet shows when and with which model it was made, and an "Aktualizovať"
   button regenerates it (text, media and map).
4. Photos open in an in-app full-screen viewer (swipe, zoom, author + licence), never a
   Commons page.

## Non-goals

- No bulk generation of all places or chapters (owner: "nie že všetky veci naraz budeš
  teraz generovať").
- No change to which words are underlined, the place table or the numbering.
- No editing of the AI text by hand in the app.
- No AI on the wall / operator surfaces; this is the Study reader only.

## Anti-goals (failure even if it "works")

- A map that still looks like a modern road atlas, or shows modern names.
- A photo tap that leaves the app.
- Waiting on a blank sheet: the sheet must open at once with what is known and fill in.
- Silent AI invention presented as fact: every AI part is labelled as AI-made, lists its
  sources, and invalid geometry is dropped, never drawn.
- Paying twice for the same place or chapter (on one site or across SNV/PP).

## Constraints

- Public repo: no keys, no licensed Bible text in prompts or storage (references and our own
  place names/coordinates only).
- Paid AI goes through the ONE backend (`ai/client.rs`, OpenRouter, the site's model; #761).
  The model is the owner's choice (the site's configured model); the stored result records it.
- Phone first (GUI usage on SNV: `bible-place` 19 taps / 5 days on the phone, `place-photo`
  8); 390 px wide is the design width; desktop gets the same sheet as a side panel.
- Cloudflare tunnel cuts a request at 100 s: generation runs in its own task, the page polls
  (the talk-summary pattern, `talk_summary/mod.rs`).
- Licences shown in the app: OpenBible.info (CC BY 4.0), OpenStreetMap (ODbL) for the vector
  base, the terrain tiles' sources, each photo's author + licence, each source link.

## Approaches considered

**Era map**

- **A — AI composes the chapter's scene at the first tap, stored (CHOSEN by the owner
  17.12.2026).** The AI gets the book, chapter, the chapter's known places (our ids, Slovak
  names, coordinates) and the tapped place, plus web search; it returns the era, the named
  areas around (approximate polygons), the routes (ordered stops from OUR places, so the points
  are exact), extra points. Drawn over a terrain map without modern features. Per-chapter
  relevance, nothing up front; risk: an AI area may be off, mitigated by soft areas, validation
  and the update button.
- B — a curated atlas of ~25 era maps built once, chapter → map. More consistent, much work up
  front, per era not per chapter. Rejected.
- C — show ready-made maps from the internet. Mostly copyrighted, static images, cannot
  highlight the place. Rejected.

**Text about the place**

- **AI article with web search, not limited to Wikipedia, generated at the first tap and
  stored (CHOSEN by the owner).** Rejected: a Wikipedia excerpt as is (thin or English-only
  for most places), pre-generating all places.

## Decided by the owner

- Approach A for the map; AI article with web search for the text.
- On-demand generation at the first tap, stored, reused.
- An "Aktualizovať" button that regenerates text, media and map from scratch with the current
  model, available whenever he wants (the sheet shows the stored state's date and model).

## The design

### 1. What the reader sees (phone, mockup `docs/mockups/study-places-v2.html`)

From top to bottom, in a sheet that opens to ~92 % of the screen height:

1. **Header:** place name (the #1056 title), kind, "spomína sa N-krát", close.
2. **Era map** (~45 % of the screen): MapLibre, 3D terrain tilted slightly, soft shaded
   relief, seas, rivers and lakes; NO modern labels / roads / borders / cities. On it: the
   scene's areas as soft tinted regions with italic names (kingdom, people, province, ruler
   when known), the scene's routes as animated dashed lines with numbered stops, the
   chapter's places as small labelled dots (Slovak names from our table), the tapped place as
   a highlighted pin. An era chip on the map ("Ježišova služba v Galilei · okolo 28 po Kr.").
   Tap "⤢" → full-screen map (pinch, rotate, legend). While the scene is being made, the map
   shows the terrain, the place pin and the chapter's dots with "Pripravujem mapu obdobia…".
3. **Photos:** a horizontal strip of large thumbnails; a tap opens the full-screen viewer
   (swipe, pinch-zoom, caption, author, licence; one small "zdroj" link at the bottom).
4. **O mieste** (AI article, Slovak): short sections — what the place is; in the Bible; history
   and archaeology; today; news (dated items). Under it "Pripravila AI z webových zdrojov ·
   môže obsahovať chyby" and the numbered sources (title + site, links open in a new tab).
5. **Videá:** cards (thumbnail, title, channel, length); a tap plays inline (YouTube
   privacy-enhanced embed), never leaves the app.
6. **Vo Biblii:** the existing verse chips (unchanged behaviour, #1052 numbering).
7. **Footer:** "Uložené 17. 12. 2026 · model google/gemini-3.8-flash · [Aktualizovať]",
   then the location source line (OpenBible.info, CC BY 4.0) and the map attributions.

States: `loading` (first tap, nothing stored: the article area shows a skeleton and
"Zbieram informácie o mieste…", the rest fills as parts arrive), `ready`, `failed` (a Slovak
message + "Skúsiť znova"), `off` (this site has no AI and the peer has nothing: the sheet shows
map base, photos from the dataset and verses, and says the AI part is not available here).

### 2. The era map

- **Library:** MapLibre GL JS, vendored like Leaflet is today (served from the server, loaded
  only when a sheet first shows a map). Leaflet, its vendored files and the Esri tiles are
  removed with the old sheet.
- **Base style (our own JSON, committed):** OpenFreeMap vector tiles (OSM data, no key) drawing
  only land, water, rivers, lakes and natural areas; a `raster-dem` terrain source (AWS Open
  Data Terrain Tiles, Terrarium encoding, no key) for hillshade and 3D terrain. No symbol layer
  of the base style is kept. Colours: warm parchment land, deep blue-green water (light and
  dark variants follow the page theme).
- **Scene = one per (book, chapter), KJV numbering** (translation-independent; the tapped place
  is highlighted on it, and the view is fitted to the scene's focus box extended to the place).
- **Scene JSON** (the AI's structured output, validated before it is stored):
  - `era`: `title` (Slovak, short), `years` (Slovak text, e.g. "okolo 28 po Kr."), `summary`
    (1–2 sentences: what the map shows);
  - `areas[]`: `name`, `kind` (`kingdom|empire|province|people|region|tribe`), optional `ruler`,
    `polygon` (lon/lat ring, ≤ 60 vertices), `colour` (one of a fixed palette of 8 names);
  - `routes[]`: `name`, optional `who`, `stops[]` — each a place id from OUR table, or
    `{name, lon, lat}` only when no table place fits;
  - `points[]`: extra named points (`name`, `lon`, `lat`, optional `note`);
  - `focus`: bounding box.
  Validation drops (never "fixes") a polygon that is not a simple ring, a vertex outside the
  plausible region (lon 5…65, lat 15…50), a route stop id we do not know, a point with no name.
  A scene with nothing left but the era is still stored and drawn (era chip + places).
- **Prompt input:** book/chapter (reference only, no Bible text), the chapter's places from our
  table (ids, Slovak names, coordinates; the #1052 KJV mapping applies), the ±1 chapters'
  places, the tapped place; the instruction to give the period's political situation, the
  peoples around, and any journey/route that belongs to this chapter; web search allowed.

### 3. The place article and media

- **One article per place id** (independent of the chapter).
- **AI call with web search** (OpenRouter's web-search server tool, `openrouter:web_search`;
  the builder verifies the current request/response shape in the official docs before coding,
  per the project rule): structured output with
  - `sections[]`: `heading`, `text` (Slovak),
  - `news[]`: `date`, `text`, `source` index,
  - `videos[]`: YouTube URLs the search found that show this place,
  - `sources[]`: from the response's URL citations (title, URL, site).
- **Gathering after the AI call:**
  - videos: each YouTube URL checked through YouTube's oEmbed endpoint (exists, embeddable;
    title + channel + thumbnail from there); the ones that fail are dropped;
  - photos: OpenBible's curated photos of the place's identified modern site (`image.jsonl` /
    `modern.jsonl` of the same pinned dataset: author, licence, size, thumbnail pattern), then
    Wikimedia Commons images of the place's Wikidata item / Commons category when it has one
    (open licences only, author + licence read from Commons' metadata); at most ~12.
- Text never includes Bible verse text; references only.

### 4. Generation, storage, update

- Two new tables (incremental migration): `place_articles` (place id, status
  `running|ready|failed`, JSON, model, created_at, finished_at, error, prompt version) and
  `place_scenes` (book, chapter, same columns). Only the latest result per key is kept.
- **API:**
  - `GET /bible/study/places/{id}` keeps its current answer and adds `article`
    (`{state, createdAt, model, …content}`) and `scene` for the chapter the page passes
    (`?chapter=BOOK.N`);
  - `POST /bible/study/places/{id}/article` and `POST /bible/study/scenes/{book}/{chapter}`
    start a generation (`?update=1` = regenerate even when a result exists); they answer at once
    with the `running` row; the page polls the GET (the talk-summary pattern).
- **First tap:** the page starts both generations when the GET says `missing`. One running job
  per key (a second tap joins it). A job runs in its own task; a restart marks `running` rows
  as failed ("prerušil reštart — skús znova").
- **Update:** "Aktualizovať" regenerates article (incl. media) and the current chapter's scene;
  the stored result stays visible until the new one is ready, then is replaced.
- **Limits:** a daily cap of paid generations per site (setting, default 40), a running-job cap
  (2 at once); over the cap the sheet says so in Slovak and keeps the stored state.
- **Two sites:** before generating, a site asks its sync peer (`PRESENTER_SYNC_PEER_URL`, the
  #1051 read-aloud pattern) for a stored result of the same key and copies it (an update always
  generates). A site generates only where the AI part is switched on (`PRESENTER_STUDY_PLACES_AI=on`,
  a deploy input like `talk_summary`).

### 5. Observability

INFO line per generation (key, kind, model, duration, tokens/cost when the response carries it,
counts of areas/routes/points kept vs dropped, videos kept vs dropped, photos); WARN on a
failed generation; the dropped-geometry reasons at DEBUG with the count at INFO.

### 6. Tests

- Server: validation of the scene JSON (each drop rule), the job states, peer copy, the cap,
  update replacing a result, restart marking — the AI through a scripted fake, YouTube oEmbed
  and Commons through mocks.
- E2E (phone viewport): first tap shows the loading states then the filled sheet (fake AI);
  the photo viewer opens in-app and swipes; a video card plays inline (page.route answers the
  embed); "Aktualizovať" replaces the stored result; zero console errors; tiles answered by
  `page.route`. MapLibre needs WebGL in headless Chromium (SwiftShader): the builder confirms the
  CI runner renders it and settles on a `data-map-state` marker like today.

### 7. Rules settled after the builder check (my calls)

- **Search + structure:** if the site's model cannot return structured output and use web search
  in ONE call, the article is TWO calls: (1) web search, free text with URL citations;
  (2) structured output from that text (no search). The plan verifies which on the real model
  first. Sources always come from the search call's citations, never from the model's prose.
- **Scene geometry bar (lenient, honest rendering):** areas may overlap and may cover sea; they
  are drawn translucent (fill ≤ 25 %, a soft blurred edge, no hard border line), so an
  approximate border never looks exact. Routes are straight segments between stops (arrows
  show direction); no distance limit (Paul's voyage to Rome is long). Only the drop rules of §2
  apply.
- **States:** an article is `ready` as soon as it has at least one section; with zero sources
  the footer says "AI nenašla zdroje — text je z vedomostí modelu"; zero photos / videos just
  hide those strips. A scene is `ready` with at least the era. `failed` = the AI call failed or
  returned nothing usable.
- **Cap counting:** every paid AI call counts (a first tap = article + scene = 2; a two-call
  article = 2), a failed one too. A failed update keeps the stored result and says the update
  failed.
- **Peer copy:** a site copies the peer's `ready` result as is (its `model` and `createdAt`
  stay, so the footer shows when and with what it was made); a peer that is `running` or has
  nothing → this site generates itself (a rare double payment is accepted). An update never
  asks the peer.
- **Media storage:** only metadata is stored (URLs, author, licence, title); photos are loaded
  from Wikimedia's thumbnail URLs and videos through YouTube's privacy-enhanced embed, as the
  photo is today. No media cache.
- **Old browsers:** the Study page is read on current phones; no WebGL2 → the map area says
  "Mapa potrebuje novší prehliadač" and the rest of the sheet works. No Leaflet fallback.

## Left to the builder

- MapLibre version and the exact style JSON; the palette; the 3D tilt amount.
- Exact prompt wording (versioned in the stored row), token limits, the web-search result count.
- The Commons query (Wikidata P18 / P373 / category members) and the photo ranking.
- Desktop side-panel width.
- Whether to keep one previous result for a "späť" (not asked; default: no).

## Calls I made (for the owner to check)

1. Scene key = chapter (not chapter + place): one map per chapter, the tapped place highlighted.
2. Article key = place (the same article from any chapter).
3. Both SNV and PP: copy from the other site first; a site generates only where the AI part is
   switched on. Default proposal: on at SNV and PP.
4. Daily cap 40 paid generations per site.
5. Leaflet and the Esri tiles are removed; MapLibre only.
