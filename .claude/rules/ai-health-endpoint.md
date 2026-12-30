---
paths:
  - "crates/presenter-server/src/router/ai.rs"
  - "crates/presenter-server/src/router.rs"
  - "crates/presenter-ai/src/status.rs"
  - "crates/presenter-ai/src/health.rs"
  - "crates/presenter-ai/src/record.rs"
---

# Whether the AI works: `/ai/status` and `/healthz.ai` (#760)

The AI at SNV was dead for 14 days and nothing outside the PC said so. `/healthz` therefore carries an `ai` object
(`{connected, error, model}`) that a watchdog can read.

- **One verdict for both: `Ai::status()`** (`presenter-ai`, `status.rs`). `/ai/status` asks live, `/healthz` through
  `HealthCache`.
- **`/healthz` never waits for the provider.** Every open page, the stage's reload guard and the deploy ask it, so it
  answers what is known. When that is older than 30 s, one new look runs beside the answer; a look that failed also
  counts as a look. The cache belongs to `AppState`, never a `static`: the tests build many states in one process.
- **A list of models is no proof that the provider answers (#764).** With an empty account or a withdrawn key OpenRouter
  still lists its models and refuses every question. So `CallRecord` remembers how the last call ended: a failure
  counts for 15 minutes or until a call is answered, and only when the list itself is all right. Every failed
  call of the chat counts, of the stories only the refusal for money (`Ai::ask`).
- **Deploy gates read `/ai/status` (not `/healthz`), right after deploy.** `modelValid:false`
  is a HARD-fail (`exit 1`); `connected:false` is an owner-visible `::error::` that does
  NOT fail the job (a dead AI login must not block unrelated deploys) — never a
  `::warning::` nobody reads. The three workflows (deploy/pipeline/release) must stay
  consistent. The `::error::`-without-`exit 1` is intentionally non-blocking and is NOT a
  `continue-on-error` violation (the else-branch is a bare `echo`, exit 0 under `set -e`).
- **The deploys ask one real question before they read the status** (`POST /ai/chat` + `/ai/clear`, conversation
  `deploy-ai-check`, never an operator's one, #1076), so an empty account is found at the deploy.
- The operator's chip (`presenter-ui/src/components/ai_status.rs`) is yellow, not red, when the AI answers and only its last
  call failed: `/ai/status` says so by `lastCallFailed` (#784). `error` is for people; nothing decides by its words.
