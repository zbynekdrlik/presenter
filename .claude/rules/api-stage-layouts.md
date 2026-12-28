---
paths:
  - "crates/presenter-program/src/shown.rs"
  - "crates/presenter-program/src/screens.rs"
  - "crates/presenter-server/src/router/stage.rs"
  - "crates/presenter-core/src/stage_display.rs"
  - "crates/presenter-core/src/stage_text_mode.rs"
  - "crates/presenter-ui/src/components/stage/api_stage.rs"
  - "crates/presenter-ui/src/components/stage/api_ambient.rs"
  - "crates/presenter-ui/src/components/stage/api_text.rs"
  - "crates/presenter-ui/src/components/stage_text_mode_picker.rs"
  - "crates/presenter-ui/styles/stage_ambient.css"
  - "tests/e2e/api-stage.spec.ts"
  - "tests/e2e/api-ambient-text-mode.spec.ts"
---

# API stage layouts: `api` + `api-ambient`, translation, text mode (#799)

`PUT /api/stage` (songplayer) feeds ONE stored `presenter_api::stage::Texts` that two layouts render:
`api` (WorshipSnv boxes over optional NDI) and `api-ambient` (fullscreen NDI/CG video, lyric
overlay only while text is present, the bottom StatusBar kept, no header chrome). The payload carries optional
`currentTranslation`/`nextTranslation` (serde default "" — old clients unchanged), mapped into
`StageDisplaySlide.translation`.

## Every "is this an API layout?" check uses `is_api_stage_layout(code)`

`presenter_core::is_api_stage_layout` (api OR api-ambient) is the ONE predicate: which picture a layout
draws (`Shown::in_layout`) and who is told of a change (`screens::told`). Never compare to `"api"` /
`API_STAGE_LAYOUT_CODE` directly: a new API-fed layout would silently get the song and overwrite the
API text. Adding a third API layout = extend the predicate + `StageDisplayLayout::api_layout_for`.

## Text mode = persisted setting, carried INSIDE the api snapshot

`StageTextMode` (`original` | `translation` | `both`, default `both`) is part of the program and stored in
`app_settings` under `feature.stage.text_mode` (no audit rows, as `feature.stage.layout`). A change tells
the operators' pickers (`LiveEvent::StageTextMode`) and sends the api snapshot again, whose `textMode` is
what DISPLAYS read, so the reconnect resync (`GET /stage/snapshot`) covers it. Other snapshots have
`textMode: None` (omitted on the wire).
`GET`/`PUT /stage/text-mode` `{"mode": …}`; an unknown mode is a typed-`Json` 422.

## Rendering: one pure helper

`components/stage/api_text.rs::select_api_lines(main, translation, mode)` decides the lines
(host-tested): `translation` falls back to the original when none was sent; `both` with no/identical
translation == `original`; `original` with only a translation sent shows nothing. `api` uses it via
`WorshipSnv api_text_mode=true` (both → joined on a new line inside the SAME boxes — never change
box sizes, project Always-Rule); `api-ambient` renders primary (large) + secondary (smaller, below).
`WorshipSnv` tail-breaks each line BEFORE joining (`api_box_text` → `ApiLines::map_lines`) —
`break_if_long` skips any text that already contains a newline, so breaking the joined string would
silently disable it in `both` mode. The ambient overlay keeps the last non-empty lines while fading
out and ends `visibility: hidden` (Playwright `toBeHidden`, opacity alone reads as visible). Its
text boxes MUST stay `display: block` (top-down flow): `autofit_text` detects overflow via
`scrollHeight > clientHeight`, which never counts overflow ABOVE a box — a `flex-end`/bottom-aligned
text box overflows upward, autofit never shrinks it, and long lines get clipped. The primary fit
re-runs when the secondary line shows/hides (the box height changes on a both ↔ original switch). `api-ambient` reuses the ndi_fullscreen
`Memo` dedup for `<NdiVideo>` (NVENC session leak otherwise) and shows NO NDI status overlays —
black while no source is live.

## `api-ambient` KEEPS the bottom StatusBar (owner ruling on #799)

"Ambient" never means "strip everything": the owner reversed the original "no clock/status
chrome" design — `ApiAmbient` takes `ws_state`/`latency_ms` from `pages/stage.rs` and renders
`<StatusBar … hide_live=true hide_song_number=true />` with EXACTLY the `ndi-fullscreen` flags
(clock + connection + video-latency + version; no live pill, no song number). The StatusBar's
boxes are the shared `stage.css` ones (bottom 7% of the container) — never restyle them per
layout. The lyric overlay is anchored `bottom: calc(7% + 1vh)` (1vh gap above the bar top — an exact `7%` overlapped by 1px from sub-pixel rounding in CI) so
it sits ABOVE the bar and never overlaps it; the E2E asserts overlay bottom <= clock/connection
top. If the StatusBar height ever changes, move the overlay's `bottom` with it.

## Song title on `api-ambient` (#867)

`songName` (SongPlayer's `currentSong`, already `"<song> - <artist>"`) is one amber line in the free middle of the bottom status row, in every text mode, for as long as the snapshot carries it, so it stays through blank stretches where the lyric overlay fades away. It is a sibling of the overlay, never inside it. The `api` layout keeps its own song box. Autofit measures the line box, never the ink, so its `line-height` stays above 1 (at 0.95 the Slovak accents of a short title were clipped). It is the one autofit box centred with flex: a single nowrap line overflows right and down as well, so `scrollWidth`/`scrollHeight` still see it; a multi-line lyric box must stay `display: block`.
