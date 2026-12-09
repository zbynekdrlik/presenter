---
paths:
  - "crates/presenter-server/src/study_audio/**"
  - "crates/presenter-server/src/state/study_audio.rs"
  - "crates/presenter-server/src/router/bible/study_audio*.rs"
  - "crates/presenter-ui/src/pages/study/audio.rs"
  - "crates/presenter-ui/src/pages/study/audio/**"
  - "crates/presenter-ui/src/pages/study/header.rs"
  - "crates/presenter-ui/src/state/study_audio.rs"
  - "crates/presenter-ui/src/api/study_audio.rs"
  - "tests/e2e/study-audio*.ts"
---

# The Bible read aloud in Study (#1051)

Owner ROZHODNUTÉ 08.12.2026: option A (TTS on the first play, cached on the site box), mockup
`docs/mockups/study-audio-v1.html`; provider switched to **Soniox TTS** the same day (no Google
credit), voice **Adrian** for every translation (owner pick).

- **One key, already deployed:** `PRESENTER_LISTEN_SONIOX_API_KEY` from `<etc>/listen.env` (the
  listening's). No secret, no deploy step of its own. No key = `GET /bible/study/audio`
  `enabled:false` and the verse sheet's "▶ Počúvať" disabled with `verse-listen-why`
  "Čítanie nahlas nie je nastavené" (no dead button). The NLT is never read (never stored).
- **Soniox REST `POST /tts`** (`model`, `language` = the translation's `language` sk/en/cs, `voice`,
  `audio_format: mp3`), Bearer key, answer = raw MP3 (24 kHz mono). Verse BY VERSE, 3 at a time
  (Soniox: 3 concurrent streams, 100 requests/min), a 429 asked again (`Retry-After`, ≤ 20 s, 3×).
  The WebSocket's character timestamps were rejected: a stream is capped at 2 min of audio and they
  map to Soniox's preprocessed text.
- **One MP3 per chapter** (iOS 12 keeps ONE playing file going while locked): `mp3::audio_frames`
  drops ID3v2/ID3v1 and each answer's Xing/Info/VBRI frame (a first Xing header would make the
  browser read the whole chapter as one verse long), the verse start = frames × samples ÷ rate, exact.
- **Cache** `study-audio/` next to the DB (`PRESENTER_STUDY_TTS_DIR`): `<sha256>.mp3` + `.json`
  (voice, duration, characters, verse starts), key = translation + book + chapter + MODEL + voice +
  every verse's text, so a re-import, another voice or model is another file — and the SAME key on
  every site for the same stored text. **Durable (owner 08.12: a chapter is never paid twice):** no
  eviction by default; `PRESENTER_STUDY_TTS_CACHE_MB` is an opt-in LRU cap whose every eviction is a
  WARN. `usage.json` = characters this calendar month, never evicted.
- **Shared between sites (owner 08.12):** before any synthesis the site asks its sync peer
  (`PRESENTER_SYNC_PEER_URL`, the song sync's link, plain HTTP over the tailnet like the library sync)
  `GET /bible/study/audio/timing/<key>` (4 s) + `…/file/<key>.mp3` (30 s); a copy is kept only when
  its frames last what its timing says and its starts are in order (`peer::check_copy`). A peer
  404 / timeout / broken copy is logged (`peer-miss` INFO, `peer-failed` WARN) and the site
  synthesises. The peer routes read ONLY the cache, never synthesise. A peer that predates #1051 (PP
  until its next release) answers 404: a miss.
- **Money:** one synthesis at a time (tokio mutex, cache re-read under it: two phones pay once); the
  monthly cap (`PRESENTER_STUDY_TTS_MONTHLY_CHARS`, characters) is checked BEFORE any request → 429
  "Mesačný limit čítania nahlas je vyčerpaný …"; every verse Soniox answered is counted even when
  the chapter fails later. Logs `presenter::study::audio`: one INFO per synthesis (characters, ms,
  outcome), WARN on cap / failure with Soniox's `error_message (error_type)`. Never the key, never
  the verse text (licensed translations).
- **API** (`router/bible/study_audio.rs`): `GET /bible/study/audio`, `POST …/chapter`
  `{translation, bookCode, chapter, voice?}` (a POST: a prefetch never pays),
  `GET …/file/<64 hex>.mp3` Range-aware (`stream_playback::parse_range`; Safari needs 206).
  Refusals: off/NLT 409, voice/empty 422, cap 429, Soniox 502.
- **UI** (`pages/study/audio.rs`, pure half `state/study_audio.rs`): `VerseAction::Listen` FIRST in
  the verse sheet; ONE page-level `<audio data-role="study-audio">`, unlocked by a 48 ms silent clip
  INSIDE the tap (iOS refuses a `play()` after an await otherwise); every `play()` promise is awaited
  (an interrupted play would be an unhandled rejection in the console). The player bar replaces the
  chapter bar while on (the bar stays MOUNTED, hidden by `.study[data-player=on]` — a `Show` swap
  panicked on a view change, see `bible-study.md`); `data-reading="now|done"` on the verses of the chapter on screen; the follow
  scrolls only a verse off screen and pauses 10 s after a pointer/wheel on the text; a text tap while
  that chapter is read jumps there; `ended` → `nav::go` to the next chapter (if the reader is on it)
  and reads from verse 1 (toggle in `s=citanie`, stored `study.audioContinue`). Speed = `playbackRate`
  (0,8 / 1,0 / 1,2 / 1,5, `study.audioSpeed`), voice per translation (`study.audioVoices`, a change
  asks the chapter again from the verse read). Media Session (lock screen title + ⏮ ⏭) where it
  exists, not on iOS 12. Keys Space / ← → only while a recording is loaded and no field has focus.
- **Review fixes (round 1):** the synthesis runs as its own `tokio::spawn` task (a dropped request
  still counts and stores what Soniox billed; `chapter(self: &Arc<Self>)`), every paid verse part is
  stored at once under `verses/` (a chapter that failed half way pays only the missing verses next
  time; the parts go once the chapter is stored), 5xx / network are asked again like a 429, the joined
  file leads with a Xing frame + TOC (`mp3::seekable`: a browser seeks right even if Soniox's MP3
  were VBR), an unreadable `usage.json` refuses instead of counting from 0, the peer is asked outside
  the synthesis lock (≤ 64 MB answer). UI: Space on a focused button is the button's
  (`utils::keyboard::focus_kind`, shared with the operator), no key while a sheet is open, the lock
  screen's ▶ only for a loaded recording, ✕ clears its metadata, Retry / a voice change read on from
  the verse asked, a failed settings read is asked again when the verse sheet opens.
- **The 🎧 in the header is part of the approved design (owner bounce 09.12.2026: "nevidím žiadne
  tlačidlo počúvať po otvorení study linku").** v0.4.428 shipped Počúvať ONLY in the verse sheet —
  the worker had dropped the mockup's header button on its own ("no room at 360 px"), and without
  it there was no entry point in sight. NEVER drop an element of an approved mockup without the
  owner; no room = make room. `audio/header_button.rs` (`data-role="study-listen-header"`,
  `aria-label="Počúvať"`), FIRST in `.study-head__actions`, reader view only: a tap reads the
  chapter from verse 1 (the same `listen_from` = unlock in the tap + `start`), a tap while this
  chapter is read = `toggle` (a recording still being prepared ignores it: never asked twice),
  `aria-pressed="true"` = the mockup's `on` (prepared counts as on, as does playing); a tap while
  ANOTHER chapter is read reads this one from verse 1. Mounted ONCE with the header, `hidden` off
  the reader — never inside a `Show` (it owns memos: the disposed panic of `bible-study.md`;
  `.study-icon[hidden]` needs its own `display: none`, `.study-icon` is a grid). Pure
  `header_listen()`: hidden (no button) for the NLT, `enabled:false`, no voice for the language;
  shown DISABLED while the settings (a failed read is asked again 3× 5 s apart,
  `audio::load_config`) / translations / chapter are still coming. At ≤ 400 px and on a phone on
  its side the icons KEEP 44 × 44 (`study-reader` asserts it); the room comes from the header's and
  Kázne's padding and the title (16 px at ≤ 400 px, 96 px max on its side), whose book name
  ellipsizes (its chapter never) — the button never gives way. E2E (Psalm 18, 50 verses, so pause/resume never race
  the end; `v=5` in the link proves verse 1): visible + enabled with NO tap at 360 px, landscape
  and 1280 px, every header button inside the screen, title left of the actions, verse 1
  `data-reading=now` after the tap, hidden on Kázne and back on Biblia; `study-audio-off` asserts it
  is absent without a key.
- **Auto-continue on a locked iPad (iOS 12):** the next chapter is a NEW file (and maybe a fresh
  synthesis); iOS 12 may not start it with the screen locked. Accepted: no prefetch of the next
  chapter (it could pay for a chapter nobody hears). Android Chrome continues.
- **E2E:** `study-audio.spec.ts` (a node fake Soniox answering 30 silent MPEG-2 frames = 0.72 s per
  verse, `PRESENTER_STUDY_TTS_URL` + a fake key + a fresh `PRESENTER_STUDY_TTS_DIR`, so a retry pays
  again), `study-audio-off.spec.ts` (no key). `support.ts` defaults the URL to a dead loopback.
