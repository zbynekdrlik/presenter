# Presenter

<!-- Global rules applied via airuleset modules (~/devel/airuleset/):
     core/complete-planned-work, core/completion-report, core/autonomous-verification,
     core/ci-monitoring, core/ci-push-discipline, core/pr-merge-policy,
     core/tdd-workflow, core/git-fetch-first, core/version-bumping,
     git/two-branch-workflow, git/commit-conventions,
     ci/test-strictness, ci/no-continue-on-error, ci/e2e-real-user-testing,
     ci/browser-console-zero-errors, quality/rust-web-stack, quality/mvp-philosophy,
     quality/architecture-first, quality/security-basics,
     deploy/post-deploy-verification, deploy/ssh-deployment
-->

Presenter runs the church's screens during services: song lyrics, Bible verses, timers, stage displays,
stream graphics, and the interpreter's and guests' live text. It is one Rust server (Axum, SQLite through
SeaORM) with a Leptos WASM interface in `crates/presenter-ui`. Operators use a computer, a tablet or a
phone; AbleSet, Resolume Arena, Companion and NDI cameras are connected to it.

It is live in front of a congregation, so a crash, a wrong song or a late verse is seen by everybody.
A verse tapped on the tablet must reach the wall in about 300 ms.

| Instance | Address | Runs on | Deployed by |
|---|---|---|---|
| SNV (production) | http://presenter-snv.lan | its own PC, `presenter.service` | push to `main` |
| PRBA | https://prba.newlevel.media | dev1 port 8081, `presenter-prba.service` | **switched off** (#1103); variable `PRBA_DEPLOY` |
| PP | http://companion-pp.lan | its own PC, `presenter.service` | a GitHub Release |
| dev | http://dev2.lan:8080 | dev2, `presenter-dev.service` | push to `dev` |

## Commands

```bash
cargo fmt --all --check && (cd crates/presenter-ui && cargo fmt --check)
cargo clippy --workspace --all-targets --all-features -- -D warnings -W clippy::all
cargo test --workspace --all-features
(cd crates/presenter-ui && cargo test --lib && cargo clippy --target wasm32-unknown-unknown --all-targets -- -D warnings)
bash scripts/build-ui.sh                                          # WASM interface
scripts/dev/quality-check.sh --strict --against origin/main       # the CI quality gate; run before a push
npm run typecheck && npm run test:companion && npm run test:guest-player
npm run test:playwright                                           # needs a built server, see local-e2e.md
cargo run -p presenter-server                                     # PRESENTER_PORT, PRESENTER_DB_URL
```

`crates/presenter-ui` is outside the workspace, so the root commands never check it. Rust is normally
compiled in CI: dev2 also hosts the CI runner and the dev instance, and a local build starves both. The
repo's scripts refuse to compile locally unless `PRESENTER_ALLOW_LOCAL_CARGO=1` is set.

## Version, CI and deploy

- The version is `X.Y.Z` in the root `Cargo.toml`, the same form on both branches. CI refuses one that is
  not higher than the latest GitHub release.
- After a merge to `main`, merge `main` back into `dev` first. CI stops at once when `dev` is behind.
- Push to `dev`: `pipeline.yml` runs all checks, the browser tests and the NDI tests, then deploys dev. It
  takes about 30 minutes. Push to `main`: `deploy.yml` builds and deploys SNV (and PRBA when it is on) in about 25.
- **PP follows SNV without a question** (owner, 27.12.2026; replaces the rule of 5.11.2026). A version that is
  verified at SNV goes to PP with a GitHub Release, outside PP's events. A release is done when it runs at both.
- `deploy-watch.yml` compares SNV (and PRBA when it is on) with `main` every 15 minutes and redeploys or reports.
- Proof of a deploy: `/healthz` returns the new `version` and `channel` (`dev` or `release`), the page shows the
  same version (operator: menu Pripojenia, on a phone "Viac"; tablet: "Viac"; other pages: at the top or the bottom), and the changed feature
  works in a browser on that instance.
- NDI latency is tested only on demand (`ndi-latency.yml`), because load on dev2 breaks its timing. Run it
  after a change to the NDI or WebRTC pipeline.
- Rollback and hotfix steps are in the `deploy` skill.

## Limits and owner decisions

- **Never change the size or position of stage layout boxes** without the owner's instruction. Explain the
  constraint and ask which dimensions he wants.
- **Banned patterns** in server code: `unwrap()`, `expect()` and `panic!`, because a panic takes the service
  down mid-service, and `std::thread::sleep`, which blocks the async runtime. Tests and `presenter-ui` are exempt.
- **Size limits, checked in CI:** a file at most 1000 lines, a function at most 120. Migrations and tests are
  exempt; for functions also UI renders and router builders.
- **The repository is public.** Only the public-domain KJV may be in `data/bibles/`. The other translations
  come from the private repo `presenter-bibles` into `data/bibles-private/`, which is git-ignored. The church's
  songs are in the private repo `presenter-songs`; the tests use invented ones, also in a pasted text. No keys,
  e-mails or site secrets in the repo; those reach a site through deploy secrets.
- **Production databases hold the church's own songs and edits.** Every schema change is a new incremental
  migration, which the server runs at startup. A deploy backs the database up first and never deletes it.
  Restoring a backup loses edits, so ask the owner.
- **Paid AI and transcription are switched on per site** through deploy inputs and secrets. Talk summaries
  never run on PP.
- **A trial or a bulk job with a paid AI or voice says its price first** (owner, 1.1.2027). Count it from the
  tokens or characters; above about 1 USD airuleset hears it (`peer_send`) before it runs. Nothing is made ahead,
  and what was paid once is never paid again.
- **NDI must not use the Dante network** (`NSTACK_KEEP_OFF`).
- **A feature that needs hardware** (NDI, cameras, audio) is not done on green CI alone. Test the real
  pipeline, and ask the owner first whether the hardware is available.
- **Read the current official documentation** before you write code against an external API.
- Decide what a screen shows from the usage log (`GET /ui/usage` on SNV), and design for the phone first.

## Where to read more

- What the church needs: `docs/functional-needs.md`. System design: `docs/architecture.md`.
- Environment variables: `docs/configuration.md`, the newest also in their area's rule file. Decisions: `docs/adr/` (copy `template.md`).
- Older text of this file: `.claude/rules-reference/claude-md-2026-12.md`.

Skills in `.claude/skills/`, loaded by name: `deploy`, `ci` (runner, GPU, CI traps), `ndi`, `ui` (Leptos
traps), `companion`, `database` (schema, import, reading production).

## Playbook router

Rule files load by themselves when a matching file is read.

Songs and the operator
- operator slide grid and edit mode → `.claude/rules/operator-slide-grid.md`
- song start with AbleSet → `.claude/rules/song-start.md`
- nameplates → `.claude/rules/nameplates-ui.md`
- saving what somebody writes (slides, nameplates, saved places, sermons) → `.claude/rules/saving-texts.md`
- phone layout → `.claude/rules/phone-shell.md`
- settings page → `.claude/rules/settings-ui.md`
- usage log → `.claude/rules/ui-usage.md`
- interface size and compression → `.claude/rules/ui-payload.md`

Bible
- verse console → `.claude/rules/bible-console.md`
- Bible page → `.claude/rules/bible-page.md`
- slide composer → `.claude/rules/bible-slide-composer.md`
- reference resolver → `.claude/rules/bible-resolver.md`
- translation import → `.claude/rules/bible-import.md`
- NLT over the internet → `.claude/rules/bible-remote-translations.md`
- verse switching on the tablet → `.claude/rules/tablet-verse-switch.md`
- verse suggestions from the microphones → `.claude/rules/verse-suggestions.md`
- sermon preparation → `.claude/rules/sermon-prep.md`

Study pages
- study reader → `.claude/rules/bible-study.md`
- reading aloud → `.claude/rules/study-audio.md`
- reading plan → `.claude/rules/reading-plan.md`
- places and maps → `.claude/rules/study-places.md`
- people and family trees → `.claude/rules/study-people.md`
- plants, metals, animals and lengths in the text → `.claude/rules/study-things.md`
- talk summaries → `.claude/rules/talk-summary.md`

Listening and interpreting
- microphones (Dante), recorder, test sound → `.claude/rules/listen-mics.md`
- transcription → `.claude/rules/listen-asr.md`
- live translation for guests → `.claude/rules/listen-guest-translate.md`
- interpreter tips → `.claude/rules/interpreter-tips.md`
- interpreter places → `.claude/rules/interpreter-places.md`
- interpreter word translation → `.claude/rules/interpreter-words.md`

Stage, stream and video
- what is on the screens now, the LED wall → `.claude/rules/program.md`
- stage displays and Android launcher → `.claude/rules/stage-live-sync.md`
- stage layouts for external apps → `.claude/rules/api-stage-layouts.md`
- Android app signing → `.claude/rules/android-stage-signing.md`
- stream graphics server → `.claude/rules/stream-graphics.md`
- the page that OBS shows → `.claude/rules/stream-output-page.md`
- stream editor → `.claude/rules/stream-editor-ui.md`
- where an NDI source is, and why it is silent → `.claude/rules/ndi-source-address.md`
- NDI manager locking → `.claude/rules/ndi-manager-locking.md`
- NDI encoder timestamps → `.claude/rules/ndi-encoder-timestamps.md`
- NDI live flag in the page → `.claude/rules/ndi-frames-live-desync.md`

Resolume and Companion
- clip triggers and Bible clear → `.claude/rules/resolume-clip-triggers.md`
- clip mapping refresh → `.claude/rules/resolume-mapping-refresh.md`
- port changes → `.claude/rules/resolume-port-drift.md`
- Companion dropdowns → `.claude/rules/companion-catalog.md`
- Companion upgrade scripts → `.claude/rules/companion-upgrade-scripts.md`

Server
- requests between the server and the pages → `.claude/rules/api-contract.md`
- errors and HTTP status → `.claude/rules/repository-error-pattern.md`
- live events → `.claude/rules/live-events.md`
- recordings of what each command does on the screens → `.claude/rules/recordings.md`
- sync between sites → `.claude/rules/sync-lww.md`
- AI chat loop → `.claude/rules/ai-agent-loop.md`
- AI conversations → `.claude/rules/ai-conversations.md`
- AI backend settings → `.claude/rules/ai-backend-config.md`
- AI health → `.claude/rules/ai-health-endpoint.md`
- AI evaluation → `.claude/rules/ai-eval-harness.md`
- request log → `.claude/rules/observability.md`
- repeated log lines → `.claude/rules/log-flood-backoff.md`
- reader identity → `.claude/rules/access-identity.md`
- local HTTPS → `.claude/rules/local-https.md`

Build, tests and deploy
- quality gate → `.claude/rules/quality-gates.md`
- browser tests on dev2 → `.claude/rules/local-e2e.md`
- dependencies and advisories → `.claude/rules/dependency-updates.md`
- deploy workflows → `.claude/rules/deploy-workflow-ssh.md`
- network cards of the PCs → `.claude/rules/nic-standard.md`
- Cloudflare Access setup → `.claude/rules/cloudflare-access.md`
