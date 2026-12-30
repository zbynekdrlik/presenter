# Listening providers

The cloud services the sermon-listening feature (#852) sends audio to: which
provider, which model, where its credential lives, what was measured and what is
still unverified. Spec: `docs/design/2026-10-14-sermon-listening-interpreter-assist-design.md`
§14 and §22.

## Guest transcript (English) — Soniox real-time

| | |
|---|---|
| Provider | Soniox, real-time WebSocket API |
| Model | `stt-rt-v6` (`PRESENTER_LISTEN_SONIOX_MODEL`; `stt-rt-v5` is removed 2026-12-15) |
| Endpoint | `wss://stt-rt.soniox.com/transcribe-websocket` (`PRESENTER_LISTEN_SONIOX_URL`) |
| Credential | the site's GitHub secret `LISTEN_SONIOX_API_KEY_SNV`, `_PP` or `_DEV` → deploy step "Configure listening transcription" → 0600 root-only `<etc dir>/listen.env` → `PRESENTER_LISTEN_SONIOX_API_KEY` (`docs/configuration.md`). Sent only as `Authorization: Bearer` on the upgrade request. |
| Code | crate `presenter-listen`: `soniox/` (wire, machine, connection, session), `asr.rs` (the `StreamingAsr` trait), `transcription/` (supervisor) |
| What is sent | every microphone somebody speaks into, 16 kHz mono `pcm_s16le`, only while the switch is on and someone needs the transcript: an interpreter screen, an operator's AI tips, or a service that is being recorded (#1163) |
| Price | $0.12 per streamed hour; the daily cap (Settings, default 240 min) counts connected time |
| Live gate | a separate job after every SNV, PRBA and PP deploy ("Live gate" below, #852 C7a); it does not prove that the account has a balance |

### Config sent (the measured one, spec §22.3)

`audio_format: "pcm_s16le"`, `sample_rate: 16000`, `num_channels: 1`,
`language_hints: ["en"]` (since #852 T1: `["sk", "en"]` + `enable_language_identification: true`), `context.general` (domain "Christian church sermon",
topic "preacher reads and cites Bible books, chapters and verses"),
`context.terms` (the 66 English book names from the resolver table, Christian
terms, today's prepared references, today's šepkár source terms). Since
#852 tap-a-word (owner 08.12.2026): `translation: {"type": "one_way",
"target_language": "sk"}` unless `PRESENTER_LISTEN_SONIOX_TRANSLATION=off`.
Endpoint detection off unless `PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS`
is set.

### Translation into Slovak (measured 2026-12-08, #852)

Docs read 2026-12-08: `docs.soniox.com/stt/rt/real-time-translation`,
`/translation/stt-translation`, `/stt/api-reference/websocket-api`. A translated
token carries `translation_status: "translation"`, `language: "sk"`,
`source_language: "en"` and NO `start_ms` / `end_ms`; spoken tokens carry
`translation_status: "original"`. The docs say only that translations "follow
their spoken tokens" and are "not 1-to-1 mapped"; they do not say whether a
translation token can be non-final, nor how it meets `finalize`. So it was
measured: two live probes from dev2 (key through sudo into the child env only,
never printed), the production config + translation, 150 s and 170 s of an
English guest sermon at 1× real time (`~/.claude/work-products/presenter/852-soniox-translate/`,
never committed):

| Finding | Value |
|---|---|
| Final originals vs translations | strictly alternating runs (179 + 106 runs, never two runs of one kind in a row, no response holds both) |
| A run = | a clause ending at `,` `.` `?` `:` (e.g. "Are you glad for all the folks" / "watching online right now?") |
| Translation after its originals | ~50 ms (one response later) |
| Non-final translation tokens | none (0 of 1 104 tokens in probe 1) |
| `finalize` | the last run's translation arrives BEFORE `<fin>` |
| Quality | e.g. "Are you glad to be in God's house today?" → "Tešíte sa, že ste dnes v Božom dome?" |

So a segment = the final originals since the last translation token; the
assembler (core `listen/transcript.rs`) gives each sentence the translations of
every segment that touched it. No word alignment exists and none is guessed.
**[unverified]** what Slovak speech gets (the probe was English only): a token
already in the target language may come back as `none` or as a translation of
itself. A `none` token joins no segment, so its sentence never waits; a
self-translation is aligned like any other. A segment belongs to one
connection: a reconnect or rollover ends it without its translation (a dead
connection's translation never comes, a draining one's late one is dropped).
**Price:** the owner's figure (08.12.2026) is about $0.18 per hour with
translation vs $0.12 without; soniox.com/pricing says in one FAQ answer that
translation is included and in another that it is billed by token usage. Every
transcribed handheld carries it, so `PRESENTER_LISTEN_SONIOX_TRANSLATION=off`
is the switch when it costs too much.

### Measured (spec §22.2, 2026-11-14, 1.0× real-time replay on dev2)

10-minute slice of an English-only guest sermon, against three batch references
(their own disagreement 1.9–2.8 % = the noise floor):

| Engine | WER | Word visible p50 / p90 | Bible citations (38 real) | $/h |
|---|---|---|---|---|
| **Soniox stt-rt-v6 + context** | **1.9 %** | 0.76 / 1.55 s | **38 / 38** | 0.12 |
| Soniox stt-rt-v6, no context | 2.1 % | 0.72 / 1.51 s | — | 0.12 |
| AssemblyAI Universal-3.6 Pro (second) | 2.1 % | 0.65 / 1.61 s (finals late) | — | 0.45 |

Response cadence while audio flows: p50 0.19 s, p90 0.41 s, max 1.19 s (the
basis of the 15 s stall rule).

### Behaviour the client relies on

- Soniox does NOT answer WebSocket pings promptly (a pinging client died at
  234 s): the client never sends one; `{"type":"keepalive"}` while no audio
  flows.
- Lazy connect on the first voiced frame; 10 s of silence → `finalize` once,
  then keepalives; 5 min gated → the connection ends.
- 401 / 402 / 403 / 400 stop without retry; more than 20 connections in 10 min
  stop; ≤ 300 min per stream, the client rolls over from 280 min.

### Unverified

- **[unverified]** that a kept-alive stream with no audio is not billed — the
  client bounds it anyway (5 min gated → disconnect, the cap counts connected
  time). Checked in the C3-10 acceptance from Soniox's usage page.
- **[unverified]** that a kept-alive stream resumes with its context after the
  silence gate — checked in C3-10; the fallback is a reconnect with the same
  context.
- **[unverified]** the endpoint-detection setting: off ships; C3-10 measures it on
  (`max_endpoint_delay_ms` 1000–1500) and keeps it only if finals come sooner
  without hurting WER.
- **[unverified]** end-to-end latency on the Presenter path (Dante →
  Soniox → `/listen/ws`), target p50 ≤ 0.9 s / p90 ≤ 1.8 s (spec §22.7) — C3-10.

## Guest live translation — Gemini Live Translate (#999)

| | |
|---|---|
| Provider | Google Gemini Live API (WebSocket `BidiGenerateContent`, v1beta) |
| Model | `gemini-4-live-translate` (`PRESENTER_LISTEN_GEMINI_MODEL`; a preview id churns) |
| Credential | GitHub secret `LISTEN_GEMINI_API_KEY` → the same deploy step and `listen.env` → `PRESENTER_LISTEN_GEMINI_API_KEY`. Sent only as `x-goog-api-key` on the upgrade request. |
| Code | crate `presenter-listen`: `translate/`; wire, prices and measurements: `.claude/rules/listen-guest-translate.md` |
| Live gate | the same one, below; it does not prove a balance either |

## Live gate (#852 C7a)

Soniox connects only when a mic is voiced and Gemini only when a guest listens,
so a bad key or a removed model would otherwise show only during a service. So
after its deploy, each site (SNV, PRBA, PP) has a job of its own: `check-providers`
and `check-providers-prba` in deploy.yml, `check-providers-pp` in release.yml.
All three call `check-listen-providers.yml`, whose script
(`scripts/deploy/check_listen_providers.py`) asks the running version on the
host: `POST /listen/providers/check`. The dev deploy has no such job.

Each job needs only its own site's deploy, and no job needs it. So a failed check
makes the run red, but it **fails no deploy job** and skips nothing: not PRBA's
deploy, not an HTTPS check.

After the cause is fixed, **re-run only the check job** (its own re-run button, or
`gh run rerun --job <job id>`). That deploys and restarts nothing, and it asks the
version running then. "Re-run all jobs" deploys again, and "Re-run failed jobs"
also runs any deploy that failed. Do it when no Deploy run is running or waiting:
it is not known whether a re-run joins that queue, where it could cancel a waiting
deploy. A new key or model reaches a site only with its next deploy, so in that
case deploy first.

The server (`presenter-listen`, `providers.rs`) makes one short connection per provider that
has a key, with the same URL, key, model, start message and error classes as
the sessions, and sends **no audio**:

```json
{"soniox": {"result": "ok", "model": "stt-rt-v6", "error": null},
 "gemini": {"result": "rejected", "model": "…", "error": "closed 1007 \"API key not valid. …\""}}
```

| Result | Meaning | Check job |
|---|---|---|
| `ok` | the provider accepted the start (**not** that the account has a balance) | passes |
| `notConfigured` | no key on this site, nothing was opened | a notice |
| `rejected` | the key, model, balance or our request was refused | **fails**; the deploy is done, nothing is rolled back |
| `unreachable` | network, timeout (10 s), rate limit or quota, provider fault | an `::error::`, does not fail (#760) |
| no or unreadable answer | | fails |

### What each provider answers (raw probe 30.11.2026, #852 "FINDING C7a")

- **Soniox, config + end:** it never ends normally without audio. An accepted
  start gets an empty response, then 400 `invalid_request` **"No audio
  received."**. In the probe that came only once the key, model and sample rate
  were accepted, so exactly that answer is the pass. The upgrade proves nothing
  (it succeeds with a bad key), and neither does the empty response (a bad
  sample rate gets one too). Any other 400 is `rejected`, and so is "No audio
  received." in other words: read the quoted text, probe again and change
  `SonioxError::is_no_audio`. A bad key = 401 `unauthenticated`, an unknown
  model = 400 `model_not_available`.
- **Gemini, setup:** accepted = `setupComplete`. A bad key = close 1007, an
  unknown model = close 1008 "… is not found …".

### What the gate cannot see

- **An empty Soniox balance: not proven, so do not rely on it.** A 402 answer
  would be `rejected`. But nobody has seen what Soniox answers to this check on
  an empty account, and one cannot be produced on purpose. Its documentation
  says `organization_balance_exhausted` is "raised before the request runs",
  but does not mention a start without audio. The only recorded 402 (27.11.2026)
  came from the text-to-speech socket. The transcription stream already open in
  that run went on to its normal end.
- **An empty Gemini balance: not proven either.** HTTP 402 or a reason with
  Google's documented "prepayment credits are depleted" is `rejected` (neither
  was ever seen on the Live WebSocket). 1011 "You exceeded your current quota"
  is also the limit of parallel sessions, so it is `unreachable`, with the
  reason quoted.
- **Anything that happens between deploys**, such as a balance running out.
- Whether speech is really transcribed or translated: no audio is sent.

### Limits

- It shares no state with the running sessions and touches neither the daily
  caps nor the cost meter. A connection still counts towards the provider's own
  limit of parallel connections while it is open.
- One check runs at a time. Callers meanwhile get its result, and any result
  (good or bad) is reused for 60 s.
- Main port only: the guest listener answers 404. Validate mode answers 503 and
  contacts nobody. By default E2E has no keys and its URLs are dead loopbacks. A
  spec that needs a provider uses a local fake and a test key.
- The Soniox context is the one a session starting now would get. If the
  database has not answered after 2 s, the check uses the fixed terms (WARN).
- Logs on `presenter::listen::providers`: INFO for `ok` / `notConfigured`, WARN
  for `rejected` / `unreachable`, never the key.
