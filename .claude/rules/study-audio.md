---
paths:
  - "crates/presenter-study/src/aloud/**"
  - "crates/presenter-server/src/router/study/aloud.rs"
  - "crates/presenter-ui/src/pages/study/audio.rs"
  - "crates/presenter-ui/src/state/study_audio.rs"
  - "crates/presenter-api/src/study/audio.rs"
  - "tests/e2e/study-audio*.ts"
---

# The Bible read aloud in Study (#1051)

Owner ROZHODNUTÉ 08.12.2026: option A (TTS on the first play, cached on the site box), mockup
`docs/mockups/study-audio-v1.html`; provider switched to **Soniox TTS** the same day (no Google
credit), voice **Adrian** for every translation (owner pick).

- **One key, already deployed:** `PRESENTER_LISTEN_SONIOX_API_KEY` from `<etc>/listen.env` (the
  listening's). No secret, no deploy step of its own. No key = `GET /bible/study/audio`
  `enabled:false` and the verse sheet's "Počúvať" disabled with `verse-listen-why`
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
  every verse's `spoken_text` — and the SAME key on every site for the same stored text. **Durable (owner
  08.12: a chapter is never paid twice):** no eviction by default; `PRESENTER_STUDY_TTS_CACHE_MB` is an opt-in LRU cap whose every eviction is a
  WARN. `usage.json` = characters this calendar month, never evicted.
- **What is stored is never paid again (#1213; owner 1.1.2027: "nekontrolovane platim automaticky neprichadza v
  uvahu").** On 10.12. a change of `spoken_text` renamed the chapters with a verse that ends open, and they were paid a
  second time. So the key stays what it is (`the_name_of_a_paid_recording_never_changes` holds the names of known verses;
  another way to SAY something belongs into `read_verse`, after the key), and before a synthesis the chapter is looked for
  in every voice and model that stored recordings have (`Wanted::others`), here and then at the peer, which says itself
  which those are. Only a voice the reader chose is that voice. After a change of the default voice the stored chapters
  therefore go on in the old one, and so does the sentence with their place.
- **No recordings ahead:** nothing records a chapter before somebody plays it, also no script. In December 2026 a script did
  (776 000 characters).
- **Shared between sites (owner 08.12):** before any synthesis the site asks its sync peer
  (`PRESENTER_SYNC_PEER_URL`, the song sync's link, plain HTTP over the tailnet like the library sync)
  `GET /bible/study/audio/timing/<key>` + `…/file/<key>.mp3` (30 s) for the wanted voice, then `…/voices` and the same
  for each other name that will do (4 s for all but the files together, 1 s for a place); a copy is kept only when
  its frames last what its timing says and its starts are in order (`peer::check_copy`). A peer
  404 / timeout / broken copy is logged (`peer-miss` INFO, `peer-failed` WARN) and the site
  synthesises. The peer routes read ONLY the cache, never synthesise. A peer
  that predates 1.24.2 has no `voices` (404) and is asked for the wanted voice only.
- **Money:** one synthesis at a time (tokio mutex, cache re-read under it: two phones pay once); the
  monthly cap (`PRESENTER_STUDY_TTS_MONTHLY_CHARS`, characters; 100 000 = about 1.5 USD, no site sets
  another) is checked BEFORE any request → 429
  "Mesačný limit čítania nahlas je vyčerpaný …"; every verse Soniox answered is counted even when
  the chapter fails later. Logs `presenter::study::audio`: one INFO per synthesis (characters, ms,
  outcome), WARN on cap / failure with Soniox's `error_message (error_type)`. Never the key, never
  the verse text (licensed translations).
- **A place is a recording of its own (#1171)**, one sentence with 0.5 s of silence after it, made,
  counted, cached and copied from the other site like a chapter (`aloud/place.rs`). Heard on
  28.12.2026: "Lukáš 7:36-50." loses the word "verše", "1 Korinťanom" is read as a number, and a
  recording has no silence at its end; so numbers are words ("Prvý Korinťanom") and the parts have
  commas ("Lukáš, kapitola 7, verše 36 až 50."). A place that cannot be recorded (the month's
  limit, Soniox) is a WARN and the verses are read without it: `ChapterAudio.place` is then empty.
  It has a turn of its own beside the chapters' and a chapter that is there waits for it 4 s at most
  (`AloudConfig::place_within`); the place is then made to its end, for the next time. All
  recordings are 24 kHz (`SAMPLE_RATE`, sent with every ask): two in one file must match.
- **API** (`router/study/aloud.rs`): `GET /bible/study/audio`, `POST …/chapter`
  `{translation, bookCode, chapter, voice?}` (a POST: a prefetch never pays),
  `GET …/file/<64 hex>.mp3` Range-aware (`router/ranges.rs::parse_range`; Safari needs 206).
  Refusals: off/NLT 409, voice/empty 422, cap 429, Soniox 502.
- **A synthesis never rides one request (#1067):** a chapter can take 120 s and the Cloudflare tunnel
  cuts an origin request at 100 s. `POST …/chapter` goes through `Aloud::chapter`: cache → peer →
  a synthesis in its own task (the same `fill`: one at a time, cache re-read under the lock, cap
  checked first); the ask waits `answer_within` (20 s; `PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS`, the
  plan spec sets 0) and then answers **202** `{preparing: true, message: "Pripravujem čítanie…"}`.
  A later ask finds it running (202, no second synthesis, no peer re-ask), stored (200) or failed
  (its refusal, told to EVERY ask for 30 s so two polling phones both hear it and none restarts a
  failing synthesis at the poll rate — then the chapter is simply tried again). A task that ends
  without recording its end (a panic, an abort) is marked failed by `crate::jobs::JobBoard`, never
  left "running". The page stops asking after 5 min ("Nahrávka sa nepripravila — skús znova", ↻). The page asks
  again every 2 s while `Recording::Preparing`, the bar says "Pripravujem čítanie…", and only
  the newest ask (`ticket`) may land.
- **UI** (`pages/study/audio.rs`, pure half `state/study_audio.rs`): `VerseAction::Listen` LAST in
  the verse sheet, the ONLY entry point (owner 09.12.2026: "za mna je hore uz hrozne malo miesta
  cize ak by to bolo len cez kliknutie na vers tak je to ok … a to iste pocuvat sa dostalo na prve
  miesto v podrzat vers menu!!!"). The mockup's 🎧 header button and its "Počúvať first" are
  OVERRULED by the owner — never add them back. The sheet's actions are ordered by `GET /ui/usage`
  (phone first, see `VERSE_ACTIONS`); re-read the counters before reordering, a new action goes
  last until it has counts; ONE page-level `<audio data-role="study-audio">`, unlocked by a 48 ms silent clip
  INSIDE the tap (iOS refuses a `play()` after an await otherwise); every `play()` promise is awaited
  (an interrupted play would be an unhandled rejection in the console). The player bar replaces the
  chapter bar while on (the bar stays MOUNTED, hidden by `.study[data-player=on]` — a `Show` swap
  panicked on a view change, see `bible-study.md`); `data-reading="now|done"` on the verses of the chapter on screen; the follow
  scrolls only a verse off screen and pauses 10 s after a pointer/wheel on the text; a text tap while
  that chapter is read jumps there; `ended` → `nav::go` to the next chapter (if the reader is on it)
  and reads from verse 1 (toggle in `s=citanie`, stored `study.audioContinue`). Speed = `playbackRate`
  (0,8 / 1,0 / 1,2 / 1,5, `study.audioSpeed`), voice per translation (`study.audioVoices`, a change
  asks the chapter again from the verse read). **The player bar (#1067, owner 10.12.2026: "naco mi tam je rychlost hlas a nejake
  pretacanie") = ONE row: ▶/❚❚ (or ↻), what is read (`study-player-place` "Lukáš 7" +
  `study-player-verse` "verš 3 z 80") and ✕, fitting a 360 px phone.** No speed, voice, ⏮ ⏭,
  times or progress in the bar — never add them back; speed and voice live in ☰ → Čítanie nahlas
  (`s=citanie`), the keys ← → and the lock screen's ⏮ ⏭ still step. A reader tap on a verse while
  the player is on reads from that verse (its chapter's recording, a seek when it is the one
  playing); with the player off a tap only highlights (#913). **"Počúvať" from verse N (N > first)
  plays the server's cut from N to the chapter's end** (`from_verse`, `slice_url`, `FileClock`) —
  the same frame-exact start as a plan range (#1067: a seek into the MP3 is approximate on iOS); still
  ONE file to the chapter's end (lock screen, `ended` → next chapter unchanged). A seek to a verse
  before the cut's start reads that verse anew (`seek_chapter`). Every play goes through `play_now`
  (resumes a suspended Web Audio context first). Media Session (lock screen title + ⏮ ⏭) where it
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
- **Auto-continue on a locked iPad (iOS 12):** the next chapter is a NEW file (and maybe a fresh
  synthesis); iOS 12 may not start it with the screen locked. Accepted: no prefetch of the next
  chapter (it could pay for a chapter nobody hears). Android Chrome continues.
- **E2E:** `study-audio.spec.ts` (a node fake Soniox answering 30 silent MPEG-2 frames = 0.72 s per
  verse, `PRESENTER_STUDY_TTS_URL` + a fake key + a fresh `PRESENTER_STUDY_TTS_DIR`, so a retry pays
  again), `study-audio-off.spec.ts` (no key). `support.ts` defaults the URL to a dead loopback.
