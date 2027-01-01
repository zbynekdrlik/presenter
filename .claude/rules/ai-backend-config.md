---
paths:
  - "crates/presenter-server/src/router/ai.rs"
  - "crates/presenter-server/src/ai/config.rs"
  - "crates/presenter-server/src/ai/mod.rs"
  - "crates/presenter-server/src/ai/service.rs"
  - "crates/presenter-ai/**"
  - "crates/presenter-server/src/router/ai_spend.rs"
  - "crates/presenter-server/src/ai/soniox_spend.rs"
  - "crates/presenter-ai/src/soniox_log.rs"
  - "crates/presenter-ui/src/pages/settings/ai_spend.rs"
  - ".github/workflows/deploy.yml"
  - ".github/workflows/pipeline.yml"
  - ".github/workflows/release.yml"
  - "scripts/deploy/presenter.service"
  - "scripts/deploy/presenter-dev.service"
---

# AI backend config — env precedence + `/etc/presenter/ai.env` (#761, bundled proxy removed #762)

**Why this exists:** the AI assistant was switched from the on-device CLIProxyAPI
proxy + Claude OAuth to **OpenRouter** (API key + model via env). The switch
would have been silently inert without the precedence fix below. #762 then
REMOVED the bundled proxy + Claude OAuth entirely — the effective `apiUrl` is now
simply env → DB → default `https://openrouter.ai/api/v1`, with no bundled-proxy
classification and no `requiresClaudeAuth`.

## Rules

- **Every call goes through `presenter_ai::Ai`, and `AppState::ai()` is the one place that makes it.** `complete` is
  for the chat with its tools, `ask` for one question with a shaped answer. Both log the real cause of a failure once, at
  `presenter::ai`; the sentence for the reader is made in `presenter-ai/src/told.rs` (empty account: `OUT_OF_CREDIT`, #1133).
- **Every paid call leaves one `presenter::ai::spend` line** (purpose, model, tokens, `cost_usd`, time, finish):
  `journalctl -u presenter.service | grep presenter::ai::spend` answers "what went the credit on". The same call is a
  row of `ai_calls` (#1137, `GET /ai/spend`, Settings → „Náklady AI"). A new
  structured schema name needs its Slovak word in `presenter-ui` `pages/settings/ai_spend.rs`. The OpenRouter account is shared with other projects; one key shows only its own part (#1136).
- **OpenRouter hears what each call is for (#1213):** the purpose goes out as `user` (and, for the chat, as `session_id`,
  which keeps its calls at one provider and so at that provider's discount). A fixed word, never a name or a text.
- **What nobody waits for goes by the model's cheapest line:** `ask` and `check` name the model `…:floor`, the chat
  (`complete`) does not. On 1.1.2027 `google/gemini-3.8-flash` went from 0.75 / 3.75 to 1.50 / 7.50 USD a million, and
  Google's `flex` tier kept the old price at the same speed. `service_tier: "flex"` was not taken: with no room there it
  fails, `:floor` goes on to the ordinary line. The log says `tier` and `cached_tokens`, so look there first when the
  spending grows.
- **Soniox names no price in its answers (#1187).** Each request carries `Account::call_name(purpose)`; once an hour
  the hall reads Soniox's usage log and writes its own requests into `ai_calls`, each once by `provider_id`. Each site
  has its own key and Soniox project (#1200), so a log holds one site's requests. The development keeps only its month's sum in memory.
  A new purpose needs its Slovak word in `ai_spend.rs` too. The log's window is 31 days, a page at most 1000 requests.
- **When the credit runs out, look at newer and cheaper models before asking for a top-up** (owner,
  26.12.2026): `GET https://openrouter.ai/api/v1/models` (public, prices and `structured_outputs`), compare
  Slovak and facts on our own prompts, and let the owner choose the model.
- **`PRESENTER_AI_{API_URL,API_KEY,MODEL}` win over the stored `ai-settings` row, and only in `AppState::ai()`.** Show
  and store `ai_service().stored()`, never what `ai()` holds: "open Settings → Save" would write the environment's
  address and key into the database (#679, #683). The rows at SNV and PP still hold the address of the old bundled
  proxy, so without the environment the AI there is off. An empty value is no override.

- **Deploy writes `/etc/presenter/ai.env` (0600 root-only), never the committed
  unit.** All three deploy workflows (`deploy.yml` SNV, `pipeline.yml` dev,
  `release.yml` PP) carry a "Configure AI backend" step modeled on "Configure TURN
  credentials": the API key is passed via the `printf` builtin over ssh stdin
  (never argv) and written under `umask 077`. An empty `OPENROUTER_API_KEY_<site>` (SNV, PP, DEV: one key each, so the spending is known) secret
  REMOVES the file (AI cleanly off / DB fallback), never half-configured. The
  committed units reference it as `EnvironmentFile=-/etc/presenter/ai.env` (leading
  `-` = optional). `release.yml` has no TURN step, so its AI step does its own
  `install -d /etc/presenter`. The step runs BEFORE the service (re)start so the
  started service reads the fresh file. Model changes in prod = edit the `AI_MODEL`
  GH Actions variable + redeploy, no code change.

- **The model's name must be in the backend's `/models` list**, or the check after the deploy (`modelValid`, #661)
  fails hard. Look a new one up at `https://openrouter.ai/api/v1/models` first. `Provider::DEFAULT_MODEL` is used when
  neither the environment nor the row names one.

- **Without a key only a loopback address is asked** (`Provider::check_key`, #762): a remote server would refuse, after
  our question has left. The reader sees "AI nie je nakonfigurované: chýba API kľúč (…)".

- **The E2E test server must NEVER point at a real metered backend.** Since #762
  the default `apiUrl` is OpenRouter, so an UNSET `PRESENTER_AI_API_URL` made the
  keyless CI test server egress to openrouter.ai and 401 (reddened Playwright E2E
  2/3, run 34720592378). `tests/e2e/support.ts::startTestServer` now defaults
  `PRESENTER_AI_API_URL=http://127.0.0.1:1/v1` (dead loopback) + NO key so no
  test depends on a third party; a loopback host is asked without a key, so
  a chat/`/ai/status` call attempts a real connection and cleanly fails
  ("AI neodpovedá"). **When you change `Provider::DEFAULT_ADDRESS` (or any AI
  backend default), re-check EVERY e2e spec that assumed the old dead proxy** —
  `wasm-ai-chat.spec.ts` (the "not configured" send asserts `AI neodpovedá`), `ai-status-chip.spec.ts` (mocks `/ai/status` via `page.route`, so it is
  insulated), `ai-bible-composition.spec.ts`. Never mock a non-2xx AI response in
  a zero-console spec (#598).
