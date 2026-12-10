---
paths:
  - "scripts/deploy/nic_standard*"
  - "scripts/deploy/test_nic_standard.py"
  - "scripts/deploy/presenter-nic-standard*.service"
  - ".github/workflows/deploy-site.yml"
---

# Rig PC NICs = dstack's NIC standard (#1045, dstack#465)

- **dstack owns the values and the verdict, presenter only writes.** Never copy a value of
  `docs/nic-standard.json` into presenter (no `ethtool -A/-G/-C/-K/--set-eee` line in a workflow
  or unit; `test_deploy_site_workflow.py` pins that). A value that must change is asked of dstack
  (`peer_send` to dstack), never changed here.
- **Moving to a newer standard = one pin edit:** `scripts/deploy/nic_standard_pin.json` = tag + the
  sha256 of `docs/nic-standard.json` and `tools/linux/nic-standard-check.py` at that tag
  (`curl -s https://raw.githubusercontent.com/zbynekdrlik/dstack/<tag>/<path> | sha256sum`). A moved
  tag fails `fetch` on purpose (the file runs as root on the rig PC).
- **`nic_standard.py apply`** reads the checker's documented lines (`FAIL  <if>  <key>  expected=…`),
  writes only FAILs with ONE value (or EEE/pause `off`), never guesses (`15|15000`, link speed,
  driver, firmware → the second run still FAILs, exit 1). A key family with no writer FAILs the deploy
  step until a writer is added in `plan_write`.
- **Checker gotchas (v0.6.253):** it SKIPs a chip entry on a NIC that is not `up` unless the NIC is
  NAMED; `--all` FAILs a never-opened r8169 (PP's unplugged enp1s0: firmware `(none)`, autoneg
  absent), so never run it with `--all`. EEE / pause / autoneg writes renegotiate the link and the
  drop comes AFTER ethtool returns: the second run names the NICs judged first and waits on
  `carrier_changes`.
- **Two boot units:** `presenter-nic-standard-early.service` (no default deps, before
  network-pre/network/presenter: EEE + pause off before the first negotiation, as #988 did; chip
  entries SKIP there) and `presenter-nic-standard.service` (after network-online: the full pass).
  Both rig PCs have cloud-init installed (disabled by a marker), so the early unit must keep
  `DefaultDependencies=no` or it loops with cloud-init.
- Read-only live check on a rig PC (non-root writes nothing): copy the fetched pair +
  `nic_standard.py` to `/tmp`, `python3 -I nic_standard.py apply --checker … --standard …`, remove.
- Several renegotiating writes (EEE, pause, autoneg) flap ONE link one after another: the apply wait
  counts a NIC settled only when it is up with a moved `carrier_changes` that held still over one more
  poll (#1062 CI caught the old "first return to up" ending mid-flap). The test fake models one link
  (a flock per NIC holds each drop+return), never overlapping flaps.
