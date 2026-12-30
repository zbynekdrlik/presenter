---
paths:
  - ".github/workflows/deploy.yml"
  - ".github/workflows/deploy-site.yml"
  - ".github/workflows/pipeline.yml"
  - ".github/workflows/release.yml"
  - ".github/workflows/check-listen-providers.yml"
  - ".github/workflows/import-data.yml"
  - "scripts/ci/check_deploy_workflows.py"
  - "scripts/deploy/ensure_cloudflared.sh"
  - "scripts/deploy/nstack.sh"
  - "scripts/deploy/smoke_test.sh"
  - ".github/workflows/deploy-watch.yml"
  - "scripts/ci/deploy_watch.py"
---

# Deploy workflow SSH alias safety (#795)

**Why this exists:** the ONE self-hosted runner (`presenter-local`) shares a single
`~/.ssh/config` across every job. In the v0.4.288 release, release.yml's PP
keyscan failed, the setup step exited before rewriting `Host deploy-target`, and
the `if: always()` "Start service" step (#469) then ran `ssh deploy-target` against
the PREVIOUS job's alias — SNV prod (10.77.9.205). Harmless only because auth failed.

## Rules (enforced by `scripts/ci/check_deploy_workflows.py` in the `quality` job)

- **Every SSH setup step that defines `Host deploy-target` has `id: ssh_setup` and
  does `rm -f ~/.ssh/config` + `cat > ~/.ssh/config` (truncate, never `>>`) BEFORE
  any `ssh-keyscan`.** A later failure then leaves an alias pointing at THIS job's
  `DEPLOY_HOST`, never another job's host. Extra aliases for the same job
  (`prod-server`, `companion-snv`/`companion-pp`) are APPENDED after it with `>>`.
- **A remote step (`ssh deploy-target`, `scp`/rsync `deploy-target:`) whose `if:`
  uses `always()` / `failure()` / `cancelled()` MUST also require
  `steps.ssh_setup.outcome == 'success'`.** The #469 "always bring the service back"
  intent only applies once the job actually touched the host. Steps with no status
  function get implicit `success()` and are skipped after any failure — no gate needed.
  The gate must be AND-ed: a condition containing `||` is rejected (an OR-ed gate
  gates nothing). Single or double quotes around `success` are both accepted.
- **Any executable mention of `deploy-target` counts as remote use** (backslash
  continuations are joined, so `ssh -o X \` + `deploy-target "..."` is caught).
- **The checker ignores shell comment lines** (comments freely mention
  `ssh-keyscan` / `ssh deploy-target`). Run it locally:
  `python3 -m unittest discover -s scripts/ci -p 'test_check_deploy_workflows.py'`
  and `python3 scripts/ci/check_deploy_workflows.py` (delete `scripts/ci/__pycache__`
  afterwards — it is not gitignored).
- Adding a new deploy workflow/job with a `deploy-target` alias: it is picked up
  automatically (every `.github/workflows/*.yml` is scanned).
- **Replace a host's known_hosts entry only AFTER a successful `ssh-keyscan`.** The shared
  runner's `~/.ssh/known_hosts` is also what local sessions on dev2 use. Removing the entry
  (`ssh-keygen -R`) BEFORE a scan that then fails (the host is offline) leaves the host out of
  the file, so every later `ssh` to it fails "Host key verification failed" (PP internet
  outage 2026-10-14). Scan into a `mktemp` file, and only when it is non-empty run
  `ssh-keygen -R` + append. Recovery by hand: compare the fingerprint of a fresh scan with
  `ssh-keygen -F <host> -f ~/.ssh/known_hosts.old` before re-adding it.
- **Staged deploy (deploy.yml): until "Swap staged binaries", the tools in the deploy dir are the
  PREVIOUS release's** (invariants 3–4 of the checker, #851 D1). Before the swap run only
  `staging.new/<tool>`; `ingest_bibles` runs only after the swap AND after the step that waits for
  `/healthz` — it opens the DB with its own build's migrations, so earlier it would migrate the DB
  under the old service (an aborted deploy leaves it unable to boot) or race the new service's
  migration run. pipeline.yml / release.yml stop the service and copy the binaries first, so the
  rule does not apply there.
- **No Companion deploy in a dev-push workflow** (invariant 5, #850). Companion runs only on the
  production hosts; `scripts/deploy/deploy_companion_module.sh` runs from deploy.yml (SNV) and
  release.yml (PP) as the "Deploy Companion module" step, through the job's `deploy-target`
  alias. pipeline.yml (every dev push) never runs it, `repin-presenter-connection.py` or
  `systemctl stop|start|restart companion` (running the repin unit-test file is fine).
- **The SEB / Roháček / SEVP / Milosť modules come from the private repo (#859).** A job that
  scps them or sets `PRESENTER_BIBLE_*` to them has the step "Check out the private Bible modules
  (#859)" right after its main checkout (`path: data/bibles-private`,
  `persist-credentials: false`) and reads `data/bibles-private/<file>`; release.yml
  `build-release` (the public tarball) never checks it out. Enforced by
  `scripts/ci/check_public_data.py`; details in `.claude/rules/bible-import.md`.
- **Every service deploy job has the canonical "Configure listening transcription" step before the
  start** (invariant 7, #852 C3-8): the step must equal `LISTEN_STEP_ENV` / `LISTEN_STEP_RUN` in the
  checker line for line (only the etc dir varies: `/etc/presenter`, `/etc/presenter-prba`,
  `${{ env.ETC_DIR }}`, ONE per step), has only `name`/`env`/`run`, and the secret (any spelling,
  `toJSON(secrets)` too) appears in no other step, job key or workflow key; no `defaults.run.shell`
  or shell-tracing env (`SHELLOPTS`, `BASH_ENV` …) around it. It is a shape comparison on purpose — a heuristic shell check passed `tee`, `set -x`, `>&2`
  and argv leaks (round-2 review); change the canonical text and the three workflows together. A job
  is a "service deploy" by `systemctl enable ${{ env.SERVICE_NAME }}`: keep that `enable … && start`
  shape in a new deploy job, or it is not checked.

- **The provider check is a job of its own per site** (invariant 10, #852 C7a): `check-providers`,
  `check-providers-prba` (deploy.yml) and `check-providers-pp` (release.yml) call the one
  `check-listen-providers.yml`. As a deploy-site.yml step, a refused provider key would fail SNV's
  deploy job and skip PRBA's deploy and `verify-https`, and a re-run would deploy again. Re-run ONLY
  the check job (`gh run rerun --job <job id>`): "Re-run all jobs" deploys again, and "Re-run failed
  jobs" also runs any deploy that failed.
  - Each job needs ONLY its own site's deploy, has no `if`, and **no job may need it**. A new site
    deploy needs its own check job.
  - Host, user and port repeat the deploy job's values, and the checker compares them. Plain values
    need no output of the deploy job, so an empty or masked one can never reach the check. The site's
    own SSH key is the only secret passed.
  - Call both workflows as `./.github/workflows/…`. The checker also recognises `$/…` and
    `owner/repo/…@ref`, and refuses them. The shared workflow's steps equal `PROVIDER_STEPS`: change
    both together.
  - **Its SSH never touches `~/.ssh`:** the `provider-check` alias, key and `known_hosts` are in the
    job's `RUNNER_TEMP`, used with `ssh -F`. It can neither break another job's `deploy-target` nor use
    an old one. The alias comes before the key scan all the same. This job gets
    no provider key.
- **The `PRESENTER_ACME_DNS_TOKEN` secret lives in one step only** (invariant 8, #1011): "Configure
  local HTTPS" of deploy-site.yml (`if: inputs.hardware`, before the start), equal to `TLS_STEP_ENV` /
  `TLS_STEP_RUN` in the checker. It writes the 0600 `tls.env` only when the site's `tls_name` is set, and
  removes the file otherwise. `test_deploy_site_workflow.py` runs the real script with a fake `ssh`.
- **A deploy never restarts a running tunnel whose token did not change** (invariant 9, #1009). On
  2026-11-29 the unconditional `cloudflared service uninstall` + `install` hung for 90 s and cut the
  public hostname during the service. Only `scripts/deploy/ensure_cloudflared.sh` touches a tunnel:
  - It leaves the tunnel alone when it is active and BOTH the running process (`/proc/<pid>`) and
    the next start (systemd's merged `ExecStart` + `Environment`, so after the drop-ins) use the
    configured token. The unit file alone says nothing: SNV has a drop-in that replaces `ExecStart`
    (`--protocol http2`).
  - **The token of the shared `cloudflared.service` is only in `/etc/cloudflared/token`** (root,
    0600; `--token-file`, #1176). Every user of a host can read units, drop-ins and command lines, so
    the script moves a token it finds there, and refuses a form it does not know. The unit is the
    script's own (`service_unit`). Never use `cloudflared service install`: it needs the token as an
    argument and before 2026.7.2 writes it into the unit.
  - The script reads a token in cloudflared's own order: `--token` / `TUNNEL_TOKEN`, else
    `--token-file` / `TUNNEL_TOKEN_FILE`.
  - **A file with the right token does not prove that the process read it.** It must be unchanged
    since the process started: its ctime is before the start systemd recorded AND before the one
    counted back from now with the kernel's start time of the process (`/proc/<pid>/stat` field 22,
    clock ticks since boot, read after the LAST `) ` because the name may hold brackets; two ticks
    of margin), so a clock set after boot cannot fake it. Never systemd's `…Monotonic` stamp: it
    leaves out the time the host slept, `/proc/uptime` does not (a slept host restarted its tunnel
    on every deploy). The limit: a clock set BACK after the start, by more than the time between the
    file's change and the start, restarts a healthy tunnel once.
  - **The token's structure is checked first** (base64 of a JSON object with `a`, `t`, `s`; JSON may
    write `/` as `\/`): a truncated one changes nothing.
  - **Every change can be undone.** Root-only copies of the unit, the drop-ins and the token file are
    in `/run` while it runs and are always removed. On any failure the files go back and the tunnel
    is put back as it was:
    running OR being restarted by systemd (`activating`) is started again, and so is an enabled one
    that had failed; one that cannot connect is left retrying (`Restart=on-failure`). The deploy
    FAILS and the message says what happened ("running again" / "NOT running yet: systemd keeps
    trying" / "NOT running" / "was not running before"). `systemctl is-active --quiet` alone counts
    `activating` as stopped: read the state word.
  - **A tunnel systemd is restarting is not changed** when its files are right and hold the configured
    token: the script waits for it (25 s: `RestartSec=5` + `TimeoutStartSec=15`) or starts it, and
    fails without changing anything when it cannot connect.
  - **One run at a time:** a root-only `flock` on `/run/ensure-cloudflared.lock`, taken before any
    state is read and held to the end, the way back included; a run waits 180 s, then fails and
    names the lock. The commands that can leave a process behind (`systemctl`, `dpkg`, `wget`) get
    neither the lock nor the deploy's connection.
  - **The commands' output goes to the root-only `/var/log/ensure-cloudflared.log`** (cut to its
    newest 2000 lines at the start of every run, under the lock), only the
    script's own lines also to the deploy: a command that writes to a lost connection fails, and the
    change with it. Signals cannot stop the script half way.
  - **A revoked but well-formed token** is noticed because the units are `Type=notify` and
    cloudflared is "ready" only once it is connected. PRBA's own unit must stay `notify`; with
    `simple` it counted as started without a connection.
  - A drop-in that repeats the installed or the configured token gets the file in its place and keeps
    everything else. A drop-in with any other token, or with a token file of its own, stops the
    step before anything is touched and is named, and so does a token in a form the script cannot
    replace, or an `EnvironmentFile` (its token shows only in the running process: the change would be
    undone on every deploy, a cut each time). The drop-ins are systemd's own list (`DropInPaths`), so
    one in `/run` counts too. A drop-in is never deleted.
  - PRBA had the same defect (`systemctl restart` on every deploy), so it uses the same script
    (`prba` mode, its own unit and EnvironmentFile). It restarts only for a new token or unit, when
    it is not running, or when the unit was written after its process started (a change that
    stopped before its restart).
  - The token and the script go through ssh stdin into `sudo bash -s`; the token is in no argument
    of any command and in no log.
  - **Only the exact approved steps may hold a tunnel token** (`TUNNEL_STEPS` in the checker: name,
    `if`, `env`, `run` and nothing else; change a step and its copy together). The secret is in no
    other step, job key or workflow key, and nothing traces or replaces the shell around it.
  - Tests: `python3 -m unittest discover -s scripts/deploy -p 'test_ensure_cloudflared.py'` (a host
    model in place of `systemctl` / `cloudflared`; extend the model from cloudflared's source,
    never from memory).

## One reusable site deploy (#918)

- **deploy.yml only CALLS `deploy-site.yml` (`workflow_call`) once per site**: SNV (`hardware: true`),
  then PRBA on dev1 (`needs: [build, deploy]`, `hardware: false`). Every SNV path/port/service is an input (`/opt/presenter`, `80`,
  `presenter`, `/etc/presenter`), so a step edit lands in `deploy-site.yml`, never deploy.yml.
- **PRBA is switched off (#1103, owner 22.12.2026: nobody used it).** `deploy-prba` and the deploy watch run
  for it only while the repository variable `PRBA_DEPLOY` is `true`. Its database stays on dev1. To switch it on:
  set the variable, `systemctl enable cloudflared-prba presenter-prba` on dev1, run Deploy.
- **PRBA deploys even when SNV failed (#1030):** `deploy-prba` keeps `needs: [build, deploy]` (SNV
  first on the one runner) with `if: ${{ !cancelled() && needs.build.result == 'success' && … }}` — an
  offline SNV PC never keeps PRBA on the old version (PRBA's own deploy validates its schema). Pinned
  by `test_prba_deploys_even_when_the_snv_deploy_failed`. `check-providers-prba` keeps no `if:`
  (invariant 10), so on such a run GitHub skips it (its default `success()` counts SNV's failure
  upstream); the provider check is no deploy gate, re-run that job alone once SNV is back.
- **release.yml (PP) CALLS it too (#1004)**: job `deploy-pp` = site `PP`, `hardware: true`,
  `service_user: presenter`, `vaapi_required: false` (GPU-less: vah264enc
  missing is a `::warning::`), guest port 8099 + `vars.PP_GUEST_HOST`, `stage_url` /
  `sync_peer_url` inputs (SNV's come from deploy.yml). Site-name branches inside deploy-site.yml:
  the SSH key (`DEPLOY_SSH_KEY_PP` for PP) and the cloudflared token (`_PROD` / `_PP`) are picked
  in the SHELL from env — never `cond && secrets.A || secrets.B`, which falls back to ANOTHER
  site's key/token when the wanted secret is empty. The caller job needs `permissions:
  actions: read` (release.yml's workflow-level `contents: write` zeroes every other scope, and the
  staged pull lists the run's artifacts); its artifact is named `build-artifacts`.
- `scripts/ci/test_deploy_site_workflow.py` pins SNV's exact step list (PP runs the same list) and PRBA's skips; the
  shell guards `tests/ci/adb-install-set-e.test.sh` and `tests/deploy/deploy-config.test.sh` read
  `deploy-site.yml` (a guard that greps deploy.yml for a step finds nothing since #918).
- No deploy brings songs, and every site must already hold its database (`require_site_db.sh`, #1146; PRBA's
  was seeded once by `scripts/ops/seed_prba_from_snv.sh`). PRBA's tunnel is `cloudflared-prba.service` (never
  `cloudflared service install` on dev1). A Cloudflare firewall rule blocks non-GET requests to
  the device / AI / sync routes on `prba.newlevel.media` — dev1 sits on the SNV LAN.

**What a site must serve is checked by one script** (`scripts/deploy/smoke_test.sh`), at dev too. A check that
runs only at SNV fails only there, with the new version already on: 1.15.0's home page got a font from
`/ui-pkg/`, by which the old check knew the guests' page. Name a page by what it is, not by what else is in it.

## Service user per site (#929)

- **The service runs as `service_user`, the deploy SSHs in as `deploy_user`** (SNV: `presenter` /
  `newlevel`; PRBA: `presenter-prba` for both). dcontroller's dante-guard lets a Dante app (dlink)
  onto the Dante leg by socket uid, so the admin login must never be the process (dstack
  two-networks.md §3). The committed `presenter.service` (SNV + PP) keeps `User=newlevel`;
  deploy-site.yml writes the site's `service-user.conf` drop-in at the swap (PP migrates on its
  first release with #1004).
- **`scripts/deploy/ensure_service_user.sh`** creates the system user (home = deploy dir, the unit's
  only `ReadWritePaths`), never modifies an existing account (PRBA's is its SSH login — a moved
  home loses its authorized_keys), and on a device site seeds `<deploy_dir>/.android/adbkey` from
  the deploy user's key: the stage TVs trust THAT key, a fresh one pops "Allow USB debugging?" on
  every TV after the next reboot.
- **Ownership:** nothing takes a file the running service WRITES away from it before the stop (on
  the first deploy it still runs as the old user): no `chown -R` before the swap, and an existing
  deploy dir keeps its owner (only `bibles/`, which the server only reads, is
  re-owned early). `staging.new` is the deploy user's; every other write goes through
  `sudo` (backups, Bible files via `staging.new/bibles` + `install`); the swap step does `sudo mv` + `sudo chown -R <service_user>:` between stop and start;
  the DB writer `ingest_bibles` runs `sudo -u <service_user> env …`. "Verify
  deployment" fails unless the unit User and the MainPID's user are the service user.
- **Other writers of SNV's tree follow it:** `import-data.yml` reads the service user from the
  host's unit (`systemctl show -p User --value`, step "Read the service user", #1004 — right before
  and after a site's migration) and uses the same sudo / `sudo -u … env` shapes; pipeline.yml's prod-DB snapshot
  for dev runs as the DB file's OWNER (`sudo -n -u "$(stat -c %U …)"`) — never as root (a -wal/-shm
  created by root locks the service out) and never as newlevel (no write on the -shm). A command
  run via `sudo -u` starts with `cd /` (the deploy user's home may be closed to the service user).

## Deploy watch (#1038)

- **`deploy-watch.yml` (every 15 min + after every Deploy run on main + by hand, self-hosted runner)
  runs `scripts/ci/deploy_watch.py`**: each site of `SITES` (SNV, PRBA = exactly deploy.yml's
  `deploy` / `deploy-prba`, pinned by `test_deploy_watch.py`) is read at `/healthz` and compared
  with main's `[workspace.package].version`. Why: 2026-12-04 SNV's deploy failed on an offline
  (packed) rig and SNV ran an old build at the next service with nobody told.
- **Answers with an older version → `deploy.yml` dispatched on `main`**, never while a Deploy run is
  queued / running or main's commit has no Deploy run yet (waited for at most 30 min after the
  commit: a dropped push event or `[skip ci]` must not hide a stale site), at most 3
  bot dispatches per main commit (then reported "retry limit"). Main's version but the last deploy of
  main's commit failed for the site (a commit that kept the version) counts as behind too.
  **Newer than main → reported, never redeployed** (a redeploy would be a rollback). `deploy.yml`
  redeploys and restarts EVERY site, so while any site is `ahead` / `unknown-version` a behind site's
  dispatch is HELD and reported (`behind-held`): it would roll the other site back.
  **No answer → reported only when the latest finished Deploy run of main's commit did not deploy
  the site** (an offline site that was deployed is just switched off); the first tick that gets an
  answer redeploys it.
- **NEVER PP.** PP is deployed only by a GitHub Release, made after SNV is verified; the watch's only action
  is `POST …/workflows/deploy.yml/dispatches {"ref":"main"}`. Adding a site to deploy.yml means
  adding it to `SITES` (the test fails otherwise); never add release.yml's PP.
- **Report = ONE open issue per site, `Deploy watch: <SITE> is not on main's version`** (created by
  `github-actions[bot]`), commented only when the state changes (the state key sits in a
  `<!-- deploy-watch-state: … -->` marker of the body), closed by the watch once the site runs main's
  version (an offline site whose deploy succeeded closes only a `behind` / `offline-failed` report).
  `/healthz` text reaches a `::warning::` and the issue only when it is `[0-9A-Za-z.+_-]{1,40}`. Don't close it by hand while the site is still behind: the next tick reopens a new one.
- A site behind/offline is NOT a failure of the watch (exit 0 + `::warning::`); an error of the
  watch itself (GitHub API, Cargo.toml) is (exit 1). Local check without writes:
  `GH_TOKEN=$(gh auth token) GITHUB_REPOSITORY=zbynekdrlik/presenter python3 scripts/ci/deploy_watch.py --cargo-toml Cargo.toml --main-sha $(git rev-parse origin/main) --commit-time $(git log -1 --format=%ct origin/main) --dry-run`.
