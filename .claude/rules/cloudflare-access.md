---
paths:
  - "ops/cloudflare/**"
---

# Cloudflare Access for the public Presenter hosts (#850 §9)

- **The repo is PUBLIC.** Only `ops/cloudflare/presenter-access.example.json` (placeholders) is
  committed; `.gitignore` refuses any other `ops/cloudflare/*.json`. The real config (account id,
  e-mails, hosts, on-site bypass IPs) is `~/.config/presenter/presenter-access.json` (0600) on dev2.
  The Cloudflare token stays in the vault file `cloudflare-presenter-access` and reaches the script
  only through `secret exec` (the vault hook refuses hand reads/writes under the vault dir, so the
  non-secret config does not live there).
- **Run — dry run first, always:**
  `python3 ~/devel/airuleset/airuleset.py secret exec --file <vault>/cloudflare-presenter-access --env CF_TOKEN -- python3 ops/cloudflare/presenter_access.py --config ~/.config/presenter/presenter-access.json`
  The live state is applied, so a clean run prints four `ok` lines. Add `--apply` only when the dry
  run shows exactly the intended `create` / `update_*` lines, then dry-run again (4× `ok`).
- **Adding a person** = one more e-mail in `allowed_emails` → the dry run shows
  `update_policy … changed=include` for both hosts → `--apply`. Verified live 2026-10-14 (a second
  owner e-mail): 2× `update_policy` → `done`, then the dry run printed 4× `ok`.
- **A person for ONE site only** (#918 PRBA) = the site's own `"extra_emails": [...]` in its
  `sites[]` entry; it is added to the shared `allowed_emails` for that host only (duplicates
  dropped). The dry run shows one `update_policy … changed=include` for that host alone. Applied
  live 2026-11-09 for PRBA: `done`, then 6× `ok`.
- The script never deletes: a policy the config does not name is printed as `extra_policy` and kept.
- `update_app` (a session-duration change) PUTs the existing app with its policy ids kept —
  **[unverified]** against the live API (the 2026-10-13 apps were created, never updated). The first
  real `update_app` must be followed by a dry run that prints `ok`.
- `desired_apps()` / `plan()` are pure and unit-tested in `test_presenter_access.py` (CI `quality` job).
- **A site's bypass IP drifts when its ISP changes the address (#977):** PP's address changed
  (18.11.2026) and every PP device got the e-mail + PIN page. `egress_sync.py`
  (dev2 user timer `presenter-access-egress.timer`, every 3 min, units in `ops/cloudflare/systemd/`)
  asks two IP services over `ssh <site egress_ssh>`; both must agree on a public IPv4, then it
  rewrites the site's `bypass_ips` (atomic, 0600), applies and dry-runs. A site without
  `egress_ssh` (PRBA) is skipped; an unreachable box keeps its bypass. A failed update puts the old
  address back in the config, so the next run tries again (a saved new one reads "unchanged").
  The SNV kit moves between networks: on 30.11.2026 the hourly timer missed its return and the
  whole SNV LAN got the login. Check a site by hand:
  `ssh <box> curl -s https://api.ipify.org` vs the config. Logs: `journalctl --user -u presenter-access-egress`.
