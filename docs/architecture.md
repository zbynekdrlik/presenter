# Architecture

What the system is made of today, how a change reaches the screens, and where it is going. Kept short on
purpose: details of one area are in its rule file (`.claude/rules/`, listed in [CLAUDE.md](../CLAUDE.md)),
reasons are in the [decision records](adr/README.md). When this text and the code differ, correct the text
in the same change.

## In one paragraph

One Rust process per church (Axum, Tokio) with one SQLite file. It serves the pages as one WebAssembly
application (Leptos) that is built into the binary, keeps every open page current over a WebSocket, and
drives the things outside: Resolume, Companion, the stage TVs, NDI video, AbleSet and Dante sound. There is
no other service to run, and services keep working without the internet; only AI, remote Bible translations
and access from outside need it.

## Crates

| Crate | What it owns | Uses |
|---|---|---|
| `presenter-core` | Domain types and pure logic, the live messages (`LiveEvent`). Compiled for the server and for the browser | nothing of ours |
| `presenter-api` | What the server and the pages say to each other: every request with its address, question and answer, written once. No input or output (#1142) | core |
| `presenter-migration` | The database schema, one incremental migration per change | core |
| `presenter-persistence` | `Repository`: every read and write of the database | core, migration |
| `presenter-bible` | Reading Bible modules into our form | core |
| `presenter-importer` | Command-line imports of ProPresenter songs and of Bibles | core, bible, persistence |
| `presenter-ndi` | NDI in, H.264 out to the TVs over WebRTC (GStreamer). Knows nothing about songs or the database | kit |
| `presenter-cameras` | The video source of the stage displays: which NDI source is on, whether its picture comes and why not, its receiver and the displays connected to it. The one place that changes it | core, api, kit, persistence, ndi |
| `presenter-kit` | What every part that runs by itself needs: settings from the environment, the clock, how a failing thing is tried again and logged | nothing of ours |
| `presenter-listen` | The four microphones, channels of Presenter's own Dante device: recording, transcription, the guests' translation, the transcript. The server gives it a folder, a key and a place to store | core, kit |
| `presenter-ai` | The AI provider: one call with its price, time and failure remembered, one question with one checked answer, whether the AI works | kit |
| `presenter-scripture` | The Bible's text: the translations, their books, chapters and verses, the search, how each numbers its verses. The one place that knows the NLT is read over the internet | core, kit, persistence |
| `presenter-study` | The study page: a chapter with what is marked in it, the original's words, places, people and things, bookmarks, what the AI writes, summaries of talks, the Bible read aloud. The server gives it a folder, the other hall, a key and the AI | core, api, kit, persistence, ai, scripture |
| `presenter-sermons` | What is prepared for the wall before a service: a passage divided into slides, the preachers' sermons, the presentations with verses. The one place that writes them | core, api, kit, persistence, scripture |
| `presenter-library` | The church's songs: libraries, songs and their slides, playlists, what the two halls take from each other. Says that something changed to whoever follows it | core, api, kit, persistence |
| `presenter-program` | What is on the screens now: the song and its slide, the song start from AbleSet, the layout of the displays, the texts of another program, the timers, the verse on the wall and the order of its changes. The one place that changes it | core, api, kit, persistence, library |
| `presenter-graphics` | The stream's graphics: outputs, scenes, elements, presets, what is on air, the names of guests, the pictures, fonts and films that are drawn. The one place that changes them | core, api, kit, persistence, program |
| `presenter-server` | The process: HTTP, live socket, state, integrations, the AI chat with its tools | all of the above |
| `presenter-ui` | All pages, WebAssembly: one library and seven small programs, one for each kind of device (`programs.json`). Outside the workspace, with its own lock file and build (`scripts/build-ui.sh`) | core, api |

## Inside the server

- `router/` turns HTTP into calls on `AppState`; one module per area. `router/contract.rs` serves the requests
  of `presenter-api`; `presenter-ui/src/api/call.rs` makes them.
- `state/` is `AppState`: what connects the parts.
- `outputs/` draws the program on what is not a page of ours: the LED wall. (`companion/` does it for buttons.)
- `live.rs` is the hub of live messages; `/live/ws` sends them to the pages.
- `companion/`, `resolume/`, `osc/`, `ableset/`, `android_stage/` each talk to one thing outside.
- `ai/` is the chat of the operator with its tools and the settings of the AI, a paid service.
- `https/` and `access/` serve the public names directly in the church's network and tell who is reading.
- `ui/home.rs` is the one page written on the server, the signpost at `/`.

## Pages

| Address | For whom |
|---|---|
| `/ui/operator` | The operator: songs, Bible, AI chat. Has its own phone layout |
| `/ui/tablet` | The preacher's tablet: verses |
| `/ui/study` | Reading and study of the Bible, preparing a sermon |
| `/ui/interpreter`, `/ui/guest-qr` | The interpreter; the code for guests who listen on their phones |
| `/` on the guests' own port | The guests: live translation as text and sound. That port serves nothing else |
| `/ui/stream`, `/stream/{slug}` | Editor of the stream graphics; the transparent page OBS shows |
| `/ui/sepkar` | Anybody in the room who sends the interpreter a short tip |
| `/stage`, `/ui/camera` | What the TVs on stage and the camera crew see |
| `/ui/settings` | Settings |

Each kind of device downloads a program of its own, so a change of one page cannot break the start of another
and a TV does not carry the operator's code:

| Program | Pages |
|---|---|
| `operator` | the operator with its songs, Bible, nameplates and settings |
| `display` | `/stage`, `/ui/camera`, `/stream/{slug}`: what only shows |
| `tablet`, `study`, `settings` | the one page each |
| `editor` | the stream editor |
| `listen` | the interpreter, the tips, the guests and their code |

## How a slide reaches the screens

1. A tap on a page, a Companion button or the AI chat calls `Program::choose`. A note from Ableton is first
   decided in `osc/song_start.rs` (which song it belongs to) and then calls `Program::note`.
2. The program changes its one picture, `Shown`, and tells the live hub (TVs, pages, stream) in the same step.
   The wall (`outputs/wall.rs`, which sends the texts to Resolume) and Companion follow the newest picture.
3. What is on is stored in the database for the next start. The screens never wait for that.

A verse goes the same way: `state/bible.rs` makes it ready (its passage, the second language, the labels) and
`Program::show_verse` puts it on. The program also keeps the order of the tablet's taps. A verse tapped on the
tablet must be on the wall in about 300 ms.

NDI video does not pass through the state: `presenter-ndi` encodes one source once and sends the same stream
to every TV; the state only chooses the source.

## Stream graphics

An **output** is one page (`/stream/{slug}`), it holds **scenes** (one base scene, any number of overlays),
a scene holds **elements** (`StreamElementProps`: image, colour, countdown, lyrics, verse, nameplate,
playback). Switching a scene is a small live message;
editing one raises the output's revision and the page loads its definition again. `presenter-graphics` stores
a change whole or not at all and tells the pages of one change after another. What is on is in the
database and survives a restart; only the name of a guest does not.
Reasons and the wire format: [ADR 0009](adr/0009-stream-graphics.md).

## Two churches

SNV and PP run the same build, each with its own database. Songs and their libraries are exchanged over
HTTP by `presenter-library` (`exchange.rs`): the newer write wins, deletions travel as tombstones
(`.claude/rules/sync-lww.md`). Paid study content (what the AI wrote about a place, translated captions,
speech) is not copied ahead; before a site pays for it, it asks the other one for its copy. Everything else
stays local: settings, playlists, stream scenes, sermons, what is on the screens.

## Who owns what (#1142)

Until December 2026 `AppState` did the work of every area and any part could call any other. Now an area that
has data of its own is a crate from the table above, and whoever wants to change that data asks it.
`AppState` holds these parts and connects them. What is still written in `state/`: the way of a verse to the
program, the addresses of the devices, the switches that a site stores (recorder, transcription, tips of the
AI, Companion), and the interpreter's tips and places with the storing of the transcript. The way of a note
from Ableton is in `osc/`, the usage log and what was changed or sent and when is in `records.rs`.

New code keeps to this:

- A handler or a tool of the AI asks the part that owns the data. It cannot reach the database itself:
  `AppState::repository()` is there only for tests and for the trial of the AI. `AppState` does not get a field
  for another area's data.
- What the server and a page say to each other is written once, in `presenter-api`.
- A page takes its colours, sizes of text, corners and controls by name from `wstack-look` and the theme.
  `scripts/ci/check_ui_names.py` refuses one written by hand; the displays on the stage and the pictures of the
  stream are drawn for one place and keep their own.
