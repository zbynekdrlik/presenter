---
paths:
  - "crates/presenter-server/src/router/ai.rs"
  - "crates/presenter-server/src/router/ai_env.rs"
  - "crates/presenter-server/src/ai/mod.rs"
  - "crates/presenter-server/src/ai/client.rs"
  - "crates/presenter-server/src/ai/spend.rs"
  - "crates/presenter-server/src/router/ai_spend.rs"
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

- **Every paid call leaves one `presenter::ai::spend` line** (purpose, model, tokens, `cost_usd`), written in
  `call_with_limits`: `journalctl -u presenter.service | grep presenter::ai::spend` answers "what went the
  credit on". The same call is a row of `ai_calls` (#1137, `GET /ai/spend`, Settings → „Náklady AI"): the settings
  from `resolve_effective_settings` carry the `SpendLog`, so build `AiSettings` no other way for a paid call. A new
  structured schema name needs its Slovak word in `presenter-ui` `pages/settings/ai_spend.rs`. The OpenRouter account is shared with other projects; one key shows only its own part (#1136).
- **When the credit runs out, look at newer and cheaper models before asking for a top-up** (owner,
  26.12.2026): `GET https://openrouter.ai/api/v1/models` (public, prices and `structured_outputs`), compare
  Slovak and facts on our own prompts, and let the owner choose the model.
- **`PRESENTER_AI_{API_URL,API_KEY,MODEL}` WIN over the persisted DB `ai-settings`
  row — but ONLY on the EFFECTIVE call/status path.** The override is applied in
  `resolve_effective_settings` (`router/ai.rs`) via
  `router::ai_env::apply_env_overrides`, NEVER in `get_settings_internal`. The
  persist/display path (`get_settings`/`update_settings`) stays RAW so env never
  leaks into a saved or displayed DB row — leaking it would let the next ordinary
  "open Settings → Save" rewrite the stored `apiUrl` to the env value (the
  #679/#683 data-loss class). The root cause the precedence fixes:
  `get_settings_internal` reads the DB row first and only falls back to the
  env-aware `AiSettings::default()` when NO row exists, and every prod DB
  (SNV/PP/dev) still holds a pre-migration row pinning `apiUrl` to the old
  bundled proxy (`http://127.0.0.1:18787/v1`), so env was ignored.

- **Precedence helpers are PARAMETERIZED on the override values, not reading env
  themselves** (`apply_settings_overrides(settings, url, key, model)`), so they
  are unit-testable WITHOUT mutating process-global env — a mutated env var races
  every other test in this binary reading the same key (same rationale as
  `parse_idle_clear_minutes`). `apply_env_overrides` is the thin env-reading
  production wrapper. An empty env value (`…=`) maps to `None` (no override), so a
  deploy that clears the key does not send an empty key.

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

- **Model slug must exist in the backend's `/models` catalog** or the post-deploy
  `modelValid` gate (#661) hard-fails. Verify a new slug against the public
  `https://openrouter.ai/api/v1/models` before committing. `DEFAULT_AI_MODEL`
  (`ai/mod.rs`) is the fallback when `PRESENTER_AI_MODEL` is unset — since #761 an
  OpenRouter slug (`google/gemini-3.8-flash`), pinned by a regression test.

- **OpenRouter attribution headers** (`HTTP-Referer`, `X-Title: Presenter`) are
  sent unconditionally on every outbound AI request builder in `ai/client.rs`
  (chat + `list_models`) — harmless on any other OpenAI-compatible backend.

- **Keyless request to a REMOTE backend fails fast — never egresses (#762 CI
  follow-up, `ai/preflight.rs`).** `ai/client.rs::{call_chat_completions_with_options,
  list_models}` call `preflight::missing_key_for_remote_backend(settings)` BEFORE
  any HTTP: no API key AND a **non-loopback** `api_url` host → return the
  operator-facing `AI nie je nakonfigurované: chýba API kľúč (…)` with ZERO
  network call. Loopback (`127.0.0.1`/`::1`/`localhost`, brackets tolerated) is
  the legitimate keyless LOCAL backend (llama.cpp/CLIProxyAPI) and is exempt.
  The policy is host-classification, NOT a string match against
  `DEFAULT_AI_API_URL`, so a hand-edited remote URL or any future default is
  covered. This protects prod from silently billing a keyless call and makes
  `/ai/status` report the real reason.

- **The E2E test server must NEVER point at a real metered backend.** Since #762
  the default `apiUrl` is OpenRouter, so an UNSET `PRESENTER_AI_API_URL` made the
  keyless CI test server egress to openrouter.ai and 401 (reddened Playwright E2E
  2/3, run 34720592378). `tests/e2e/support.ts::startTestServer` now defaults
  `PRESENTER_AI_API_URL=http://127.0.0.1:1/v1` (dead loopback) + NO key so no
  test depends on a third party; a loopback host bypasses the preflight guard, so
  a chat/`/ai/status` call attempts a real connection and cleanly fails
  ("failed to reach AI API"). **When you change `DEFAULT_AI_API_URL` (or any AI
  backend default), re-check EVERY e2e spec that assumed the old dead proxy** —
  `wasm-ai-chat.spec.ts` (the "not configured" send asserts `failed to reach AI
  API`), `ai-status-chip.spec.ts` (mocks `/ai/status` via `page.route`, so it is
  insulated), `ai-bible-composition.spec.ts`. Never mock a non-2xx AI response in
  a zero-console spec (#598).
