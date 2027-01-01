# Configuration Reference

All environment variables and feature flags for Presenter.

## Environment Variables

### Server

| Variable                    | Default                     | Description                                                                                                                                                        |
| --------------------------- | --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `PRESENTER_PORT`            | `80`                        | HTTP server port                                                                                                                                                   |
| `PRESENTER_DB_URL`          | `sqlite://presenter_dev.db` | SQLite connection string                                                                                                                                           |
| `RUST_LOG`                  | `info,tower_http=debug,sqlx=warn` | Tracing filter                                                                                                                                                     |
| `PRESENTER_LOCAL_PUBLIC_IP` | unset                       | Church's outbound public IP. When set, `/api/network-mode` classifies a tunnel request with matching `CF-Connecting-IP` as `local` (LAN). See `cloudflare-tunnel-setup.md`. |
| `PRESENTER_SYNC_PEER_URL`   | unset                       | Base URL of the peer Presenter instance for two-way song sync (#555). Set per env in the deploy units over Tailscale: SNV → `http://100.101.72.101` (PP), PP → `http://100.122.204.47` (SNV). Unset → sync disabled (dev + E2E). |
| `PRESENTER_STREAM_ASSETS_DIR` | unset                     | Override for the stream-graphics asset directory (#708). Unset → the `stream-assets/` sibling of the `PRESENTER_DB_URL` sqlite file (i.e. `$DEPLOY_DIR/stream-assets`), else `./stream-assets` (cwd). Made at every start (not in `validate` mode). |
| `PRESENTER_STARTUP_MODE`      | `normal`                    | `normal` (default) boots every integration + background task. `validate` (#771) is the deploy "Validate database schema" probe mode: run migrations, open the DB, and serve `/healthz` on `PRESENTER_PORT`, but start NO integration — no NDI source restore, Companion websocket, OSC listener, AbleSet/Resolume pollers, song-sync loop, Android stage launcher, or background tickers — and `/healthz` returns the cold AI placeholder without probing the AI backend. Lets the probe run against a COPY of the live DB while the real service is running, without colliding on the fixed Companion port (18175) or duplicating the NDI pipeline. Case-insensitive; any unrecognised value → `normal` (with a WARN). On a migration/DB failure the binary prints a `SCHEMA-VALIDATION-FAILED:` marker so the deploy step distinguishes a broken migration from another startup failure. |
| `PRESENTER_BUILD_CHANNEL` | unset | Read when the server is BUILT: `dev` or `release`, what `/healthz` and the pages show beside the version. |
| `PRESENTER_BIBLE_KJV`, `_SEB`, `_ROHACEK`, `_SEVP`, `_MILOST`, `_AMPC`, `_SSV`, `_BOTEK`, `_CSP` | the path of the deploy | Read by the importer (`ingest_bibles`): where the file of each translation is (`.claude/rules/bible-import.md`). |
| `PRESENTER_NDI_TEST_NAME` | `PRESENTER-TEST` | Read by `ndi_test_sender`: the name of the source it sends. |
| `PRESENTER_SKIP_MOCK_INTEGRATIONS` | unset | Set to anything, a test build leaves out its mock integrations, whose fixed ports another server on the same machine may hold. |

### AI Assistant

| Variable                             | Default                        | Description                                                                                                                                          |
| ------------------------------------- | ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PRESENTER_AI_API_URL`                | `https://openrouter.ai/api/v1` | OpenAI-compatible chat completions endpoint. Effective `apiUrl` = env → DB `ai-settings` row → this default (since #762 removed the bundled CLIProxyAPI proxy). **This variable wins over the stored `/ai/settings` row for every call and for the status** (`AppState::ai`, #761); the settings page shows and writes only the row. Deployed instances set it to `https://openrouter.ai/api/v1` via `/etc/presenter/ai.env` (see below). |
| `PRESENTER_AI_API_KEY`                | unset                           | Bearer token for the AI provider (sent as `Authorization: Bearer …`). Required for OpenRouter. Wins over the DB row on the effective path (#761). |
| `PRESENTER_AI_MODEL`                  | `google/gemini-3.8-flash`       | Model name sent on every chat completion request. Since #761 the default is the OpenRouter slug `google/gemini-3.8-flash` (owner ROZHODNUTÉ 2026-09-12); deployed instances set it from the GH Actions `AI_MODEL` variable via `/etc/presenter/ai.env`, so changing the model in production is a variable edit + redeploy (no code change). Wins over the DB row on the effective path (#761). |
| `PRESENTER_AI_CONTEXT_BUDGET_BYTES`   | `300000`                        | Conservative byte-size ceiling on the request-side conversation, enforced on every agent-loop iteration (#665). Invalid/zero falls back to default. |
| `PRESENTER_AI_MAX_TOKENS`             | `8192`                          | Cap on the PROVIDER's own reply size, sent as `max_tokens` on every chat completion request (#665). Invalid/zero falls back to default.             |
| `PRESENTER_AI_IDLE_CLEAR_MINUTES`     | `30`                            | Idle window after which a browser's AI conversation is auto-cleared on its next `/ai/chat` call (#665; per conversation since #1076). Invalid/zero falls back to default.          |
| `PRESENTER_AI_TURN_BUDGET_SECS`       | `90`                            | How long one answer of the AI chat may take in all, its tool calls included. Below the 120 s limit of one call, so the chat ends with a sentence and not with a broken connection. |
| `PRESENTER_SITE`                      | unset                           | The name the AI cost overview (`GET /ai/spend`, #1137) shows for this server: `SNV`, `PP`, or `DEV`, which tells only the month's sum of its own key. Written to `ai.env` by the deploy. |
| `PRESENTER_AI_SPEND_DEV_URL`          | unset                           | The development server the overview asks for its sum. Unset = no line for the development. |

#### OpenRouter backend via `/etc/presenter/ai.env` — #761

The deployed instances (SNV prod, dev, PP) run the AI assistant against
**OpenRouter** (`https://openrouter.ai/api/v1`, OpenAI-compatible, Bearer API
key). The deploy workflows (`deploy.yml`, `pipeline.yml`, `release.yml`) write a
0600 root-only `EnvironmentFile` at `/etc/presenter/ai.env` — mirroring the TURN
pattern — from the site's own GitHub secret `OPENROUTER_API_KEY_SNV`, `_PP` or `_DEV` (#1137) and the `AI_MODEL` GitHub
Actions variable:

```
PRESENTER_AI_API_URL=https://openrouter.ai/api/v1
PRESENTER_AI_API_KEY=<OPENROUTER_API_KEY_<site> secret>
PRESENTER_AI_MODEL=<AI_MODEL variable, e.g. google/gemini-3.8-flash>
PRESENTER_SITE=<SNV | PP | DEV>
PRESENTER_AI_SPEND_DEV_URL=<the development server, not on DEV itself>
```

The committed units (`scripts/deploy/presenter.service`,
`presenter-dev.service`) reference it as `EnvironmentFile=-/etc/presenter/ai.env`
(the leading `-` makes it optional). Because these `PRESENTER_AI_*` vars WIN over
the persisted DB `ai-settings` row on the effective call/status path (#761), the
switch takes effect with no DB write even though prod DBs still hold the old
bundled-proxy `apiUrl`. An empty `OPENROUTER_API_KEY_<site>` secret makes the deploy
REMOVE the file, so the AI cleanly falls back to the stored DB row / default rather
than running half-configured. Changing the model in production is a variable edit
+ redeploy — no code change.

### Bible — remote NLT translation (#826)

The New Living Translation (`eng-nlt`) is not a local file: it is fetched on
demand from Tyndale's NLT API and cached in memory only (never stored). It is
listed when `eng-kjv` is installed (the NLT reuses its books and chapters) and
needs internet. When the API is unavailable, a load with the NLT as MAIN
translation answers 503/502 with "NLT nedostupné, skús to o chvíľu"; with the NLT as
SECONDARY the main text still loads and the operator gets that message as a
toast. After the API was unreachable the server stops asking it for 30 s, so
later loads degrade at once. Every other translation keeps working.

| Variable                | Default              | Purpose |
| ----------------------- | -------------------- | ------- |
| `PRESENTER_NLT_API_KEY` | `TEST`               | Tyndale NLT API key. `TEST` = anonymous: ≤50 verses per request, ≤500 requests per day. A registered key raises this to ≤500 verses, ≤5000 requests. |
| `PRESENTER_NLT_API_URL` | `https://api.nlt.to` | API base URL. Tests point it at a mock; the E2E harness defaults it to a dead loopback. |

### Reader identity — Cloudflare Access + remembered device (#915)

The study bookmarks list and the sermon author label belong to the reader's
e-mail. The server takes it ONLY from a verified Cloudflare Access token
(`Cf-Access-Jwt-Assertion`: RS256 with the team's keys from
`https://<team>/cdn-cgi/access/certs`, `aud` = the site's Access app AUD, `iss` =
`https://<team>`), never from the bare `Cf-Access-Authenticated-User-Email`
header. After a verified login it sets the httpOnly cookie `presenter_device`
(HMAC-signed e-mail + issue time, 1 year, refreshed after 30 days; never on a
publicly cacheable response; a refused cookie is removed), so the same
browser is still known through the church's Access bypass, where Cloudflare sends
no login. No token and no valid cookie (the LAN address, another origin) = nobody
= the shared list.

Who may log in is kept by airuleset, not by this repository (#1108): a person is
added or removed by a message or a ticket to zbynekdrlik/airuleset, without the
address in the public ticket.

| Variable | Default | Purpose |
| --- | --- | --- |
| `PRESENTER_ACCESS_TEAM_DOMAIN` | unset | The Access team domain (`newlevelchurch.cloudflareaccess.com`). Unset → no reader is identified by a login (one WARN at start); cookies still work. |
| `PRESENTER_ACCESS_AUD` | unset | The site's Access app AUD tag (comma list allowed). Written per site by the deploy as the `access.conf` drop-in: SNV (deploy-site.yml), PRBA, PP (release.yml). |
| `PRESENTER_STUDY_HOST` | unset | The host name that serves the Bible study alone, at `/` (#1114: `bibliasnv` / `bibliapp`). Unset or empty → no such address. Same `access.conf` drop-in (deploy-site.yml input `study_host`). |
| `PRESENTER_ACCESS_CERTS_URL` | `https://<team>/cdn-cgi/access/certs` | Key URL override (tests). |
| `PRESENTER_ACCESS_DEVICE_KEY_FILE` | `access-device.key` next to the sqlite file | The 32-byte cookie key (hex, 0600, created on first start). **Deleting it and restarting forgets every remembered device.** An in-memory DB uses a key that lives until the restart. |

### Local HTTPS (#1011)

The main app can also be served over HTTPS on 443 for one public name, so a device
on the church network reaches the server directly. The server gets and renews the
certificate itself (Let's Encrypt, DNS-01 through the Cloudflare API) with the
shared crate `wstack-https` (#1138). Port 80 and
the tunnel stay as they are, and no failure here touches them: it is logged
(`presenter::https`) and shown on `/healthz` under `https`. Activation, checks and
rollback: `cloudflare-tunnel-setup.md`.

| Variable | Default | Purpose |
| --- | --- | --- |
| `PRESENTER_TLS_NAME` | unset | The one public name 443 answers. **Unset → no local HTTPS at all** (no listener, no file, no request, no `https` key on `/healthz`). Never the guests' name (`PRESENTER_GUEST_HOST`). Ignored in validate mode. |
| `PRESENTER_TLS_PORT` | `443` | The port. A taken port is retried every minute. Behind dcontroller's SNI proxy: `4443` (#1078). |
| `PRESENTER_TLS_BIND` | the main port's address (`0.0.0.0`) | #1078: the address the HTTPS port binds. Behind dcontroller's SNI proxy `127.0.0.1`, so only the proxy reaches it. Not an IP address → `misconfigured`. |
| `PRESENTER_TLS_PROXY_PROTOCOL` | unset | #1078: `v2` = every connection starts with a PROXY protocol v2 header (HAProxy `send-proxy-v2`), read before TLS and REQUIRED: no header, a broken one or none within 5 s closes the connection (the gated WARN `an HTTPS connection was not accepted`). The header's source becomes the request's client address (request log, stage displays, tablet taps); a `LOCAL` header (the proxy's own check) keeps the socket's. Unset = no header, as before. Any other value → `misconfigured`. With `v2` on an address the network reaches, a WARN at start: bind it to loopback. |
| `PRESENTER_TLS_DIR` | `tls` next to the sqlite file | The data folder. Each name has its own sub-folder, `tls/<name>/`, with the files of `wstack-https`, all 0600: `certificate.sealed` (the chain and the key), `waiting.sealed` (a new one that waits, because old devices would not trust it), `account.sealed`, `order.sealed` and `cloudflare-token.sealed`. `tls/acme-v02.api.letsencrypt.org/<name>/` is the folder of presenter 1.1 and older: its certificate is taken over at the first start, and it stays for a rollback (#1138). |
| `PRESENTER_ACME_DNS_TOKEN` | unset | The Cloudflare API token: Zone Read + DNS Edit on ONE zone, the one of the public name. The server only adds its challenge TXT record and only removes its own. Never logged or shown. Unset → a stored certificate is served, but none is obtained or renewed. |

A value that cannot be used turns local HTTPS off with a reason on `/healthz`
(`"state": "misconfigured"`).

`https` on `/healthz` (the states and what to do: `cloudflare-tunnel-setup.md`,
"What to watch"):

- `ok` (true or false) and `problem` (text or null): for a monitor. `problem` lists
  everything that is wrong.
- `state`: `serving`, or the worst problem: `taskFailed`, `misconfigured`,
  `noCertificate`, `notListening`, `certificateNotValid` or `certificateProblem`.
  `states`: every one of them, the worst first (empty while serving). A check must
  read the whole list.
- `certificate`: its end and the days left. `listenError`: a port problem.

`status` on `/healthz` stays `ok` whatever `https` says: port 80 works without it.

Outgoing requests: Let's Encrypt (`acme-v02.api.letsencrypt.org`) and
`api.cloudflare.com`, only with a name and a token.

#### The file `tls.env`

Deployed sites get these values from the 0600 root-only `/etc/presenter/tls.env`
(`EnvironmentFile=-` in `presenter.service`). The "Configure local HTTPS" step of
`deploy-site.yml` writes it on SNV and PP, and only when the site's repository
variable is set. Otherwise the step removes the file, and the token reaches no
host. PRBA and dev have none. A new file replaces the old one only when it has
arrived complete (its last line is `# end of tls.env`).

| GitHub setting | Becomes |
| --- | --- |
| variable `SNV_TLS_NAME` / `PP_TLS_NAME` | `PRESENTER_TLS_NAME` (unset = off; PP stays unset until SNV is proven) |
| variables `SNV_TLS_PORT` / `SNV_TLS_BIND` / `SNV_TLS_PROXY_PROTOCOL` (and `PP_…`) | `PRESENTER_TLS_PORT` / `PRESENTER_TLS_BIND` / `PRESENTER_TLS_PROXY_PROTOCOL` (#1078, optional; all unset = presenter itself on 443). Set all three together (`4443`, `127.0.0.1`, `v2`) only in the switch coordinated with dcontroller: presenter's deploy first, then `dcontroller-sni` binds 443. Rollback the other way round: `dcontroller-sni` releases 443 first, then the three variables are unset and presenter redeployed (while the proxy holds 443, presenter retries the taken port every minute and serves no HTTPS). |
| variable `SNV_TLS_CHECK_ADDRESS` / `PP_TLS_CHECK_ADDRESS` | nothing on the host: the address at which the job `verify-https` (`verify-https-pp`) checks local HTTPS from the runner after the deploy. Set it once the router entry exists (unset = no check). |
| secret `PRESENTER_ACME_DNS_TOKEN` | the same name; missing → a warning, never a failed deploy |

`scripts/ci/check_deploy_workflows.py` (invariant 8) fails CI when the step differs
from its canonical text or the secret appears anywhere else.

### Stream playback — uploaded files and Google Drive folders (#843, #1202)

A stream **playback** element plays photos and videos in a loop, with music under them. They are sent straight
into Presenter from the stream editor, or they come from a Google Drive folder. Uploaded files need no setting:
they lie beside the copies of the folders and count into the same budget; what no element uses is deleted after
30 days, or after an hour when there is no room for a new one.

For Drive the operator shares the folder as "anyone with the link" and pastes
the link — no Google Cloud project or API key. The server mirrors every
referenced folder with Drive's keyless endpoints (listing
`/embeddedfolderview`, download `/download?…&confirm=t`): at startup, every
5 minutes, after a stream config change and on the editor's „Obnoviť". Only
changed files are downloaded (HEAD size / last-modified), files that left the
folder are deleted 5 minutes later (until then outputs with an older playlist
still get them), and when Drive is unreachable the last mirrored playlist
keeps playing. A file that keeps failing is retried with a growing pause
(5 min … 6 h; „Obnoviť" retries at once) and its reason shows in the editor.
The whole mirror stops at a byte budget (all folders together,
`PRESENTER_PLAYBACK_MAX_GB`); a single file is capped at 2 GiB. There is no
free-space check. Films (`mp4`) and songs (`m4a`) get a second copy, made by `ffmpeg`, for browsers without the
licensed codecs. A copy is made only while the mirror stays under half of the budget, so it never takes the room of
an original. Set the budget well below the free disk space next to
`presenter.db` (the dev unit uses 2 GiB; the dev box is the CI runner host).
Needs internet only to sync.

| Variable                       | Default                                | Purpose |
| ------------------------------ | -------------------------------------- | ------- |
| `PRESENTER_DRIVE_URL`          | `https://drive.google.com`             | Folder-listing base URL. Tests point it at a mock; the E2E harness defaults it to a dead loopback. |
| `PRESENTER_DRIVE_DOWNLOAD_URL` | `https://drive.usercontent.google.com` | File-download base URL (same test treatment). |
| `PRESENTER_PLAYBACK_MAX_GB`    | `20`                                   | Byte budget of all files of playback, copied and uploaded, in whole GiB. A download or an upload that would pass it is refused and the editor shows „úložisko prehrávania je plné". |

### Sermon listening — the microphones (#852, #933)

Presenter has a Dante device of its own with four mono channels, `mic 1` … `mic 4`, one per handheld
microphone. What feeds them is patched in Dante; there is nothing to set up in Presenter. `GET
/listen/status` shows the device, and for every microphone what its channel is subscribed to, its level,
the pieces of sound received (one every 20 ms), the skipped stretches and its state (`waiting`,
`receiving`, `no_audio` 3 s after the last sound).

Recordings (spec §5.5, §12) live in day folders `<recordings folder>/<YYYY-MM-DD>/`. A day folder is
kept for 30 days and deleted on the 31st day after its day. The retention pass runs once per local
date: the first one 10 minutes after the service starts (so a box that boots with a wrong clock cannot
read a date weeks ahead and delete everything), then in the first minute after each midnight. It
deletes only the recorder's own `<mic id>_<HHMMSS>.wav` files, never a link or a foreign file, and
removes the folder once nothing else is left in it. There is no free-space check: recordings share
the disk with the database (four microphones left on all day ≈ 11 GB), so the switch is meant for the
service days only. The day boundary and the retention follow the box clock — keep NTP on (SNV's
`systemd-timesyncd` was inactive on 2026-10-15; enable it before the first recording).

The recorder is OFF by default and switched per day: `PUT /listen/recorder` `{"enabled": true}` stores
today's date in `listen.recorder` (`{"enabled": false}` stores `null`). It records only on that date,
so a restart the same day resumes and the switch turns itself off at midnight; a stored date AFTER
today (the clock was ahead when it was switched on) is cleared at the next startup, and a server that
keeps running gets the same rule when the clock is corrected under it (the recorder looks every
minute: it switches off, clears the stored date and logs one WARN).
While it is on, every microphone that receives audio is written to
`<folder>/<YYYY-MM-DD>/<mic id>_<HHMMSS>.wav` (16 kHz mono 16-bit, exactly what the speech recognition
gets; ≈ 115 MB per hour), named by the time its first sample was heard; a microphone without audio
leaves no file. A gap of more than 1 s between the audio in the file and the clock — either way: the
channel paused, the recorder fell behind, or the device's clock runs fast — starts a new file, so every
file is continuous audio from the time in its name. Frames heard after midnight are not written.
`GET /listen/status` → `recorder` shows the switch (`enabled`, `enabledFor`), the folder (`root`) and
one entry per microphone (`off`, `waiting` for its first audio, `recording`, `error`) with its current or
last `file`, the audio `bytes` in it, the `droppedFrames` lost when the disk fell behind (since the
server started) and a Slovak `error`. A failed write is tried again 1, 2, 4 … 60 minutes after the failure.
Settings → "Počúvanie" shows all of this and has the same switch, "Nahrávať dnes".

| Variable                          | Default                               | Purpose |
| --------------------------------- | ------------------------------------- | ------- |
| `PRESENTER_LISTEN_RECORDINGS_DIR` | `recordings` next to the sqlite file  | Folder of the listening recordings: prod / PP `/opt/presenter/recordings`, dev `/opt/presenter-dev/recordings` (inside the units' `ReadWritePaths`). Unit tests use a temp folder. |
| `PRESENTER_LISTEN_DANTE_IFACE` | unset | The box's Dante interface (SNV and PP: `enp2s0.70`, deploy-site drop-in `dante-listen.conf`): the in-process Dante device (dstack `dlink`) runs on it, microphones `dante-mic-1` … `dante-mic-4`. An unpatched channel is silent and logs nothing. Unset → no device and no microphones, `/listen/status` `dante.state = no_interface` (CI). `test` in a test build (dev, the browser tests) = a device that plays what `POST /test/listen/{mic}` gives it. |
| `PRESENTER_LISTEN_DANTE_NAME` | `presenter-listen` | #852: the Dante device's name in Dante Controller (1–31 of A–Z a–z 0–9 `-`). #1017, #1019: every site's name carries the site (owner 30.11): PP's deploy sets `presenter-listen-pp` (`release.yml`), SNV's `presenter-listen-snv` (`deploy.yml`), both as `dante_name` in the same `dante-listen.conf` drop-in; the two meet on one Dante network. The default stays for dev, CI and PRBA (no Dante device). dlink keeps a name set in Dante Controller in `dante-listen.toml` next to the DB; a changed setting wins at the next start. |
| `PRESENTER_LISTEN_DANTE_RATE` | `96000` | #852: the Dante network's sample rate (dstack #90: the site runs 96 kHz); dlink converts to the mics' 16 kHz on the device clock. Not a number → WARN, default. |

### Sermon listening — guest transcription, Soniox (#852 C3)

The live transcript of every microphone runs on Soniox real-time (`stt-rt-v6`, Slovak and English with language
identification, #852 T1; provider notes in [listen-providers.md](listen-providers.md)). Each variable is
read once at startup; an empty or whitespace-only value counts as unset. The
switch and the daily cap are settings (Settings → Počúvanie), not
env vars; the transcription ships OFF.

| Variable | Default | Purpose |
| -------- | ------- | ------- |
| `PRESENTER_LISTEN_SONIOX_API_KEY` | unset | The Soniox API key, sent only as the `Authorization: Bearer` header of the WebSocket upgrade (never in a log, status or `Debug`). Unset → status "Chýba kľúč služby prepisu (Soniox)", nothing connects. Deployed instances get it from `listen.env` (below). Every request carries the name `presenter <PRESENTER_SITE> <purpose>` (`listening`, `check`, `study-audio`, `talk`), under which its price stands in Soniox's log (#1187). |
| `PRESENTER_TALK_SUMMARY` | unset | #1080: `on` = this site makes the Study page's talk summaries (YouTube captions + one paid AI call). Written by deploy-site.yml's step "Install yt-dlp for talk summaries (#1080)" as the drop-in `talk-summary.conf` when the caller sets `talk_summary: true` (SNV only; PP stays off until the owner allows paid AI). |
| `PRESENTER_TALK_DAILY_MAX` | `20` | #1080: talk summaries started per local day at most (each is one paid AI call, ≈ $0.07 for a 2 h talk); past it the start answers 429 with a Slovak sentence, stored summaries still open. |
| `PRESENTER_TALK_YTDLP` | `yt-dlp` next to the server binary, else on `PATH` | #1080: the yt-dlp binary; the deploy installs the pinned one (`scripts/deploy/yt_dlp_pin.json`) as `<deploy dir>/yt-dlp`. |
| `PRESENTER_TALK_STT_MODEL` | `stt-async-v6` | #1080: the Soniox async model that transcribes the audio of a video without English captions (key: `PRESENTER_LISTEN_SONIOX_API_KEY`, the listening's own, from `listen.env`; unset = such a video is refused). |
| `PRESENTER_TALK_STT_URL` | `https://api.soniox.com` | #1080: the Soniox async API base (tests use a fake; the E2E default is a dead loopback). Its usage log, read once an hour for the prices, is asked at the same address (#1187). |
| `PRESENTER_STUDY_TTS_VOICES` | `sk:Adrian;en:Adrian;cs:Adrian` | #1051: the study read-aloud's Soniox voice per translation language (first = default). The key is `PRESENTER_LISTEN_SONIOX_API_KEY` above; unset = the study page says "Čítanie nahlas nie je nastavené". |
| `PRESENTER_STUDY_TTS_MODEL` | `tts-rt-v2` | #1051: the Soniox TTS model. |
| `PRESENTER_STUDY_TTS_MONTHLY_CHARS` | `100000` | #1051, #1213: characters synthesised per calendar month at most (≈ 2 h of speech, 1.5 USD); past it the page shows the Slovak limit message, cached chapters still play. |
| `PRESENTER_STUDY_TTS_DIR` / `PRESENTER_STUDY_TTS_CACHE_MB` | `study-audio` next to the sqlite file / unset | #1051: the chapter recordings (`<sha256>.mp3` + `.json`, `usage.json`), kept for good (paid once); a set size is an opt-in LRU cap, each eviction a WARN. Before any synthesis the site asks its `PRESENTER_SYNC_PEER_URL` for the same recording. |
| `PRESENTER_STUDY_TTS_URL` | `https://tts-rt.soniox.com` | #1051: the Soniox TTS base (tests: a fake). |
| `PRESENTER_STUDY_TTS_ANSWER_WITHIN_MS` | `20000` | #1051: how long a tap on play waits for a piece of a chapter; after that the page is told that it is being prepared and asks again, the synthesis goes on. |
| `PRESENTER_STUDY_PLACES_AI` | unset | `on` = this site makes the study's stories of places, people and things (one paid AI call each, stored for good). Written by deploy-site.yml. |
| `PRESENTER_STUDY_PLACES_DAILY_MAX` | `40` | Stories, translated captions and answered questions started per day at most, together. |
| `PRESENTER_STUDY_PLACES_WIKIDATA_URL` / `PRESENTER_STUDY_PLACES_COMMONS_URL` / `PRESENTER_STUDY_PLACES_OEMBED_URL` | Wikidata / Wikimedia Commons / YouTube | Where a story's facts, pictures and videos are looked up (tests: a fake). |
| `PRESENTER_LISTEN_SONIOX_MODEL` | `stt-rt-v6` | The real-time model id (`stt-rt-v5` is removed 2026-12-15, so a rename is a variable edit + redeploy). |
| `PRESENTER_LISTEN_SONIOX_URL` | `wss://stt-rt.soniox.com/transcribe-websocket` | The WebSocket endpoint; `ws://` allowed. Tests point it at a mock; the E2E harness defaults it to the dead loopback `ws://127.0.0.1:9` with no key. |
| `PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS` | unset | Unset → endpoint detection OFF (the measured config). Any whole number, `0` included, turns it ON (`enable_endpoint_detection: true`) with `max_endpoint_delay_ms` clamped to 500–3000. Not a whole number → WARN, stays off. |
| `PRESENTER_LISTEN_SONIOX_TRANSLATION` | on | #852 (owner 08.12.2026): the one-way translation into Slovak in the SAME Soniox stream (`translation: {"type": "one_way", "target_language": "sk"}`), shown when the interpreter taps a word of the English transcript (the sentence in Slovak). `off` / `0` / `false` / `no` (any case) switches it off — e.g. when it costs too much; `on` / `1` / `true` / `yes` or unset = on; any other value = on + WARN. Read at startup; not deployed (on by default where a Soniox key is). |

### The transcript of a recorded service (#1163)

| Variable | Default | Purpose |
| -------- | ------- | ------- |
| `PRESENTER_RECORDER_URL` | unset | The program that records the picture (vswitcher on the strih, SNV `http://strih-snv.lan:8780`). It is asked every 5 s (`GET /api/v1/state`, `recording.active`); while it records, the transcription runs with nobody else asking. Without an answer a running recording counts for 15 more minutes. Unset → a recording is no reason to transcribe. Drop-in `transcript.conf`, deploy-site.yml input `recorder_url`. |
| `PRESENTER_TRANSCRIPT_READERS` | unset | The programs that may read a day's transcript: `name:sha256` of each one's key, split by commas. Unset → `GET /listen/transcripts/{date}` is a 404. From the repository variable `TRANSCRIPT_READERS`; an entry that is no `name:sha256` lets nobody in (WARN with its position, never its text: it may be a key). |

`GET /listen/transcripts/2026-12-31` with `Authorization: Bearer <key>` answers

```
{"date": "2026-12-31", "sentences": [{"id", "micId", "language", "text", "translation", "closedAt",
  "words": [{"text", "startMs", "endMs"}]}]}
```

`startMs` and `endMs` are ms since 1970 by the server's clock (NTP), the same time vswitcher gives as
`atMs`, so a word is found in a recording by its start time, to about a quarter of a second. A sentence
stands under the server's local day on which it was finished: a service over midnight is read as two
days. A day is kept for 7 days. Only the handheld microphones are heard. The guests' port and the
study's own address do not have it.

**A new reader** makes a random key (`openssl rand -hex 32`), keeps it, and gives its hash
(`printf %s "$KEY" | sha256sum`). The hash goes into the variable `TRANSCRIPT_READERS`; the next
deploy lets it in.

### Guests' live translation, Gemini Live Translate (#999)

The root of the guest-only listener (the guests' public hostname points there)
plays the sermon translated into the guest's language. Read once at startup; an empty value counts as unset.

| Variable | Default | Purpose |
| -------- | ------- | ------- |
| `PRESENTER_LISTEN_GEMINI_API_KEY` | unset | The Gemini API key, sent only as the `x-goog-api-key` header of the WebSocket upgrade. Unset → guests are refused ("Translation is not set up here"). Deployed from `listen.env`. |
| `PRESENTER_LISTEN_GEMINI_MODEL` | `gemini-4-live-translate` | The Live Translate model id. |
| `PRESENTER_LISTEN_GEMINI_URL` | Gemini Live `BidiGenerateContent` (v1beta) | Tests point it at a fake; the E2E harness defaults it to `ws://127.0.0.1:9` with no key. |
| `PRESENTER_LISTEN_GEMINI_CONTEXT` | the built-in church context | The setup's `systemInstruction` — the translation context the model gets (glossary, terminology, register). The default says it is a live sermon at "Newlevel Church" (also written "New Level Church") and that the name stays "Newlevel Church" in every language; another site sets its own text (a systemd drop-in). Proven on Slovak speech (#999 L6c): without it the model writes "New Level Church", once "New Level Chair", and translates "zbor" as a choir. |
| `PRESENTER_LISTEN_GUEST_MIC` | `pulpit` | The mic whose 20 ms chunks are translated. `pulpit` (#852) forwards exactly one voiced Dante handheld at a time — it stays on the one speaking until it has been quiet 2 s, then takes the loudest other voiced one; never a mix (a guest and his interpreter on two handhelds). It exists whenever the box has microphones. |
| `PRESENTER_GUEST_PORT` | unset | The guest-only listener (per-site drop-in, SNV 8099): a second TCP port serving ONLY the guest surface — `/` (the guest page), `/manifest.json`, `/sw.js`, `/icon-*.png`, `/ui-pkg/*`, a version-only `/healthz`, `/listen/guest/languages`, `/listen/guest/ws` — and a 404 for every other path. The public no-login tunnel of the guests' hostname points HERE, so a missing setting means no listener (the tunnel answers 502), never the operator app. Unset → no guest page. |
| `PRESENTER_GUEST_HOST` | unset | The guests' public hostname, only printed by the operator's QR page `/ui/guest-qr` (`https://<host>/`); it routes nothing. |

Caps (constants, logged): at most 4 languages at once, 480 audio minutes sent
per local day over all languages; nothing is sent while the mic is silent.

#### The key file `listen.env` (#852 C3-8)

Every deploy path — `pipeline.yml` (dev), `deploy-site.yml` (SNV through
`deploy.yml`, and PRBA), `release.yml` (PP) — runs "Configure listening
transcription" before the service starts, the same shape as `ai.env`: a 0600
root-only `<etc dir>/listen.env` (`/etc/presenter`, PRBA `/etc/presenter-prba`)
written from the site's own GitHub secret `LISTEN_SONIOX_API_KEY_SNV`, `_PP` or
`_DEV` (#1200: Soniox counts the costs by key; PRBA, which is switched off, has
none), the secret `LISTEN_GEMINI_API_KEY` (#999) and the GitHub Actions
variables `LISTEN_SONIOX_MODEL` / `LISTEN_GEMINI_MODEL` — a line pair per key
that is set:

```
PRESENTER_LISTEN_SONIOX_API_KEY=<LISTEN_SONIOX_API_KEY_<site> secret>
PRESENTER_LISTEN_SONIOX_MODEL=<LISTEN_SONIOX_MODEL variable, default stt-rt-v6>
PRESENTER_LISTEN_GEMINI_API_KEY=<LISTEN_GEMINI_API_KEY secret>
PRESENTER_LISTEN_GEMINI_MODEL=<LISTEN_GEMINI_MODEL variable, default gemini-4-live-translate>
```

The units (`presenter.service`, `presenter-dev.service`, `presenter-prba.service`)
read it as `EnvironmentFile=-<etc dir>/listen.env`. Both secrets empty or
missing REMOVES the file and the deploy goes on: no key, transcription and
guest translation off. The key is
piped over ssh stdin (never an argv) and never printed.
`scripts/ci/check_deploy_workflows.py` (invariant 7) fails CI when a service
deploy job lacks this step, runs it after the start, or the step differs in any
way from the canonical text kept in the checker (`LISTEN_STEP_ENV` /
`LISTEN_STEP_RUN`; only the etc dir varies), and when the secret appears in any
other step or in a job-level `env`. An edit of the step is made in the checker
and the three workflows together.

After every SNV, PRBA and PP deploy a separate job checks these keys and models
live (`POST /listen/providers/check`, #852 C7a; not a balance): "Live gate" in
`docs/listen-providers.md`.

The dev deploy copies prod's database and then deletes the rows
`listen.transcription`, `listen.session`, `listen.usage` and `listen.aiTips`
(with `listen.recorder`): a dev server never inherits prod's switch, start
override, daily meter or the operators' AI-tips switches (#1043).

### NDI on a site with a Dante network (#925)

| Variable       | Default | Purpose |
| -------------- | ------- | ------- |
| `NSTACK_KEEP_OFF` | unset | Read by our NDI library, nstack: it leaves every interface with an address in these networks alone (CIDR, several with commas). The Dante VLAN of the site (dstack `docs/two-networks.md` §4): SNV, PP and dev `10.77.7.0/24` (deploy-site drop-in `dante-subnet.conf`, dev unit). |
| `NDI_RUNTIME_DIR_V6` | unset | The folder of the NDI library, and the only place it is looked for; unset, the system's library path. The unit files name `/usr/lib/nstack`, where the deploy puts the version of `scripts/deploy/nstack_pin.json`. |

### NDI video away from the church (#502)

| Variable | Default | Purpose |
| -------- | ------- | ------- |
| `PRESENTER_TURN_KEY_ID` / `PRESENTER_TURN_KEY_API_TOKEN` | unset | The Cloudflare Realtime TURN key. Both set = a viewer outside the church's network gets the video through the relay; one missing = no relay. |

### Notes from Ableton (OSC)

| Variable | Default | Purpose |
| -------- | ------- | ------- |
| `PRESENTER_OSC_LISTEN_PORT` | the stored setting, first `39051` | The port the notes come to, `oscPort` of the AbleSet settings. A set value is stored at every start, over the one in the settings. |

### Companion Integration

| Variable                      | Default | Description                      |
| ----------------------------- | ------- | -------------------------------- |
| `PRESENTER_COMPANION_ENABLED` | `0`     | Enable Companion WebSocket (0/1) |
| `PRESENTER_COMPANION_PORT`    | `18175` | Companion listener port          |
| `PRESENTER_COMPANION_TOKEN`   | (none)  | Shared secret for authentication |

**Precedence:** when `PRESENTER_COMPANION_ENABLED` / `PRESENTER_COMPANION_PORT` are
explicitly SET in the environment, they win over the runtime settings toggle
(`POST /settings/features`) on every boot — the env value is re-persisted over the
stored setting at startup. Leave them UNSET on hosts where the UI toggle should
survive restarts (production leaves them unset; the dev instance pins `=0`
deliberately, so a runtime enable on dev is reset by the next service restart).

### Stage Display

| Variable                          | Default | Description                    |
| --------------------------------- | ------- | ------------------------------ |
| `PRESENTER_HEARTBEAT_INTERVAL_MS` | `1500`  | Stage heartbeat frequency (ms) |
| `PRESENTER_HEARTBEAT_GRACE_MS` | `4500` | A stage display silent for this long is shown as late (ms) |
| `PRESENTER_HEARTBEAT_DISCONNECT_MS` | `12000` | A stage display silent for this long counts as disconnected (ms) |

### Android Stage Launchers

| Variable                    | Default      | Description            |
| --------------------------- | ------------ | ---------------------- |
| `PRESENTER_ANDROID_ADB_BIN` | `adb` (PATH) | Custom adb binary path |
| `PRESENTER_ANDROID_STAGE_URL` | unset | The address the site's stage TVs open. Unset or not an `http(s)` address = the launcher opens nothing |
| `PRESENTER_ANDROID_STAGE_APK` | `/opt/presenter/presenter-stage.apk` | The stage app installed on a TV that lacks it |

### Data & Backup

A site's songs are in its own database, where the operators write and edit them; SNV and PP exchange them
over the network. No deploy and no release carries songs, and a deploy to a site without a database is
refused (#1146).

The church's ProPresenter files are in the private repository `zbynekdrlik/presenter-songs`, one folder for
each library. Only the workflow **Import Data**, started by hand, reads them (deploy key
`SONGS_DEPLOY_KEY`): it copies them to `$DEPLOY_DIR/libraries` of the chosen site and imports them. **An
import replaces every library of the site that has the name of a folder, with the operators' edits in it and
its entries in playlists**; one new song is added in the operator page instead. The tests run on invented songs
in `tests/fixtures/libraries`.

Bible files are synced to `$DEPLOY_DIR/bibles/` during deploy. Only the public-domain KJV is
stored in this repo (`data/bibles/kjv.usfm.zip`). SEB, Roháček, SEVP and Milosť are
licence-restricted and live in the private repo `zbynekdrlik/presenter-bibles`; CI checks it out
into the gitignored `data/bibles-private/` with the read-only deploy key `BIBLES_DEPLOY_KEY`
(#859). Local dev: `git clone git@github.com:zbynekdrlik/presenter-bibles data/bibles-private`.

#### Stream-graphics assets (#708)

Uploaded stream-graphics images are stored content-addressed on disk as
`$DEPLOY_DIR/stream-assets/<sha256>.<ext>` (a sibling of `presenter.db`), with a
`stream_assets` metadata row per image. Unlike `video_sources` (wiped on every dev deploy),
these are authored content and **survive deploys**: no deploy step touches the folder, and Import Data's `rsync --delete` is scoped to
`$DEPLOY_DIR/libraries/`. The directory is made at every start; if ever lost, every asset is re-uploadable from the editor.

| Location     | Path                              |
| ------------ | --------------------------------- |
| Production   | `/opt/presenter/stream-assets`     |
| Dev          | `/opt/presenter-dev/stream-assets` |
| PP (release) | `/opt/presenter/stream-assets`     |

The playback element's files live in the same directory. The Drive mirror (#843) is under
`stream-assets/playback/<folder_id>/` (`manifest.json` + `<file_id>.<ext>`). It
is a cache the sync owns: it survives deploys like the assets, a folder no
element uses any more is removed a day after its last sync, and if the directory
is lost the next sync downloads everything again.
The uploaded files (#1202) are under `stream-assets/playback/uploaded/`. **They are not a cache:** what is lost there
has to be uploaded again.

#### Stream-graphics OBS browser source (#717)

The stream-graphics output (epic #718 — the Resolume replacement) renders as a
transparent web page you add to OBS as a **Browser Source**. It replaces a
Resolume composition: one exclusive base scene + independently-toggled overlay
scenes, all driven from Bitfocus Companion.

Add it in OBS: **Sources → + → Browser**, then:

| Setting            | Value                                          |
| ------------------ | ---------------------------------------------- |
| URL                | `http://<presenter-host>/stream/<output-name>` |
| Width              | `1920`                                         |
| Height             | `1080`                                         |
| Custom CSS         | *(leave empty — none needed)*                  |
| Shutdown when not visible | unchecked (keep it live so it stays in sync) |

- `<output-name>` is the output **slug**. The migration seeds one output whose
  slug is `stream`, so the default URL is
  `http://<presenter-host>/stream/stream` (e.g. production
  `http://presenter-snv.lan/stream/stream`, dev `http://dev2.lan:8080/stream/stream`).
- The page is **transparent** by design — no green screen, no chroma key. OBS
  composites it directly over your camera/video below it. Do NOT add a colour
  key filter.
- It is **chrome-free**: no version label, no controls (they would leak onto the
  broadcast). Operate it from `/ui/stream` (the editor) and from Companion.
- Fonts (Inter, Bebas Neue, Oswald) are **bundled** with the app, so the source
  renders identically even with no internet at the rig.
- 1920×1080 is assumed by the layout maths (`Frame` percentages map 1:1 to the
  16:9 canvas). Other sizes still work but element positions are relative to the
  actual browser-source dimensions.

Companion controls the show over the WebSocket (see **Companion WebSocket**
below): `stream_scene_set` switches the exclusive base scene by name,
`stream_overlay_on`/`_off`/`_toggle` flip overlays independently, and
`stream_clear` blanks the output back to transparent.

#### Stream-graphics demo scene set (dev/demo instance, #739)

The dev/demo instance ships the owner's ready-made scene set so `/ui/stream` and
`/stream/stream` are usable out of the box:

| Kind    | Scene              | Contents                                        |
| ------- | ------------------ | ----------------------------------------------- |
| base    | `ytfast`           | logo PNG + countdown (Oswald 10vh)              |
| base    | `5 min`            | countdown (Oswald 14vh)                         |
| base    | `1 min`            | countdown (Oswald 18vh)                         |
| base    | `chvaly`           | lyrics main + translation, fade content-transition |
| overlay | `Logo`             | logo PNG                                         |
| overlay | `Verš s prekladom` | verse text + translation + reference, fade       |
| overlay | `Verš bez prekladu`| verse text + reference (no translation), fade    |

**Durability — where the source of truth lives.** The dev deploy REPLACES the
whole dev DB with a fresh production snapshot on every deploy (pipeline.yml step
*"Replace dev database with production snapshot"*), and production carries no
stream demo scenes — so scenes created by hand on the dev instance are wiped by
the next deploy. The durable source of truth is therefore
`scripts/deploy/seed-stream-demo.sh` (+ `stream-demo-logo.png`), which the
`deploy-dev` job runs (best-effort) AFTER the DB replace. It is **authoritative +
convergent**: each demo scene is reseeded to spec (a same-name scene from the
prod snapshot is deleted and recreated), so the dev set always matches the spec
even when production carries a same-name scene of a different shape. It is
deliberately **dev-only, not a migration**: a migration would seed these scenes
onto production too, which still runs Resolume for the live walls. To change the
demo set, edit that script. The logo is a placeholder — replace it per scene via
the editor's asset picker (`/ui/stream`).

## Feature Flags

Managed via Settings UI (`/ui/settings`):

### Companion WebSocket

- **Enable/Disable**: Toggle WebSocket server
- **Port**: Configure listener port
- **Token**: Set authentication secret

### Android Stage Launchers

- **Device Roster**: Configure ADB endpoints
- **Health Reporting**: Per-device status

## Runtime Profiles

| Environment | Port    | Database                          | Service                 | Notes                     |
| ----------- | ------- | --------------------------------- | ----------------------- | ------------------------- |
| Production  | 80      | `/opt/presenter/presenter.db`     | `presenter.service`     | Release build from `main` |
| Dev deploy  | 8080    | `/opt/presenter-dev/presenter.db` | `presenter-dev.service` | Release build from `dev`  |
| Local dev   | 80      | `presenter_dev.db` (cwd)          | N/A                     | `cargo run`               |
| E2E testing | dynamic | temp DB                           | N/A                     | Playwright tests          |

## CI/CD Variables

GitHub Actions repository variables:

| Variable        | Purpose                                   |
| --------------- | ----------------------------------------- |
| `RUNNER_LABEL`  | Custom runner label (e.g., `self-hosted`) |

The deploy workflows also read the variables `AI_MODEL` (`ai.env`, #761) and
`LISTEN_SONIOX_MODEL` (`listen.env`, #852 C3-8), and the secrets
`OPENROUTER_API_KEY_SNV`, `_PP`, `_DEV` and `LISTEN_SONIOX_API_KEY_SNV`, `_PP`, `_DEV` (each optional: unset = that
service off, never a failed deploy). Local HTTPS has its own list, see
"The file `tls.env`" above (#1011).

## Related

- [Runbook](ops/runbook.md) - Operational procedures
