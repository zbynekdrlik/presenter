---
paths:
  - "crates/presenter-core/src/talk_summary.rs"
  - "crates/presenter-core/src/talk_summary/**"
  - "crates/presenter-server/src/talk_summary/**"
  - "crates/presenter-server/src/state/talk_summary.rs"
  - "crates/presenter-server/src/router/talk_summary.rs"
  - "crates/presenter-server/src/router/talk_summary/**"
  - "crates/presenter-persistence/src/repository/talk_summaries.rs"
  - "crates/presenter-ui/src/pages/study/talk_summary.rs"
  - "crates/presenter-ui/src/api/talk_summary.rs"
  - "scripts/deploy/yt_dlp_pin.json"
  - "tests/e2e/study-talk-summary.spec.ts"
---

# Talk summaries in Study (#1080)

Owner 14.12.2026 (songplayer#390 → presenter): the points, Bible verses and meaning of a preached
YouTube talk (English) as Slovak text, before a service. Study ☰ "Zhrnutie videa".

- **Pipeline = captions → ONE model call.** yt-dlp (`--write-subs --write-auto-subs --sub-langs en.*
  --sub-format json3 --print-json`, manual captions win, `<id>.en.json3` first) → core
  `caption_lines` → ~30 s paragraphs with one `[m:ss]` stamp each (`PARAGRAPH_SECONDS`; a 2 h 17 min
  talk = 23 k words, 262 paragraphs ≈ 29 k prompt tokens, 108 s, $0.07 measured 14.12.2026) → `ai::client::call_structured` (the site's OpenRouter backend,
  `response_format` = core `answer_schema()`, 32 k reply cap (the live call used 14 k, 10 k of them reasoning), 5 min wait — its own `CallLimits`,
  chat keeps 8 k / 120 s) → `parse_answer` (tidied, time-sorted, ≤ 60 points / 12 verses, a time
  past the video's end = the end) → verses bound by `bind_verse` (the #1067 `bind_passage` with the
  ONE resolver; `1 Corinthians` is retried as `1Corinthians`, the binder splits at the first space)
  against the main translation, then the KJV. An unbound verse stays text (`translation: null`).
- **Only a checked 11-character id reaches yt-dlp** (`video_id`: watch / youtu.be / live / shorts /
  embed / a bare id, YouTube hosts only); the command line ends `-- https://www.youtube.com/watch?v=<id>`
  and `--ignore-config`. A run is 3 min max (`kill_on_drop`), in a fresh temp folder removed after.
- **A summary never rides one request** (the tunnel cuts at 100 s): `POST /study/talk-summaries`
  creates the row `running` and spawns the job; the page re-reads `GET …/{id}` every 3 s (a quiet
  GET in `request_log.rs`). One job at a time (`TalkSummaries::job`). Every end is stored (ready /
  failed + a Slovak reason the page shows); a restart fails the rows left `running`
  (`close_cut_off_talk_summaries`, not in validate mode). The same video is handed back (running or
  ready, never failed) unless `again` ("Zhrnúť znova").
- **Paid AI gate:** `PRESENTER_TALK_SUMMARY=on` only where the deploy caller sets `talk_summary: true`
  (deploy.yml SNV). Off = `GET` says `enabled: false` (the page shows the note, field disabled),
  `POST` 409, nothing reaches YouTube or OpenRouter. PP stays off until the owner allows paid AI.
- **yt-dlp is pinned** (`scripts/deploy/yt_dlp_pin.json`: version, release URL, sha256 from the
  release's `SHA2-256SUMS`), checked on the runner, copied only when the host's sha differs, into
  `<deploy dir>/yt-dlp` (`PRESENTER_TALK_YTDLP` in the `talk-summary.conf` drop-in). When YouTube
  breaks it: bump the pin and redeploy. Captions need no JS runtime (only a warning) and no cookie
  from SNV's egress (14.12.2026).
- **No captions = a clear refusal** ("Video nemá anglické titulky (prepis zvuku zatiaľ nie je).").
  The audio + Soniox fallback is the ticket's open checklist line: measure it against captions on
  the same video before building it.
- **Tests never reach YouTube or OpenRouter:** Rust = `talk_summary::test_support::fake_ytdlp` (a sh
  script honouring `-o` + the URL's id) + wiremock AI via the DB `ai-settings` row; E2E =
  `study-talk-summary.spec.ts` (its own sh fake + node fake AI, `PRESENTER_TALK_*` +
  `PRESENTER_AI_API_URL` set only for its server); `support.ts` gives every other server summaries
  OFF and a yt-dlp path that cannot exist.
