"""The dstack NIC standard writer (#1045): fetch + apply, end to end with stand-in tools.

The real dstack checker and ethtool need the rig PC's NICs, so the apply tests
run the script's real subprocess path against a stand-in checker (prints the
checker's documented lines from a state file) and a stand-in ethtool (updates
that state), so every write is proven by the second checker run as on the PC.

Run: python3 -m unittest discover -s scripts/deploy -p 'test_nic_standard.py' -v
"""

from __future__ import annotations

import hashlib
import io
import json
import os
import stat
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import nic_standard as ns  # noqa: E402

HERE = Path(__file__).resolve().parent

FAKE_CHECKER = r'''
import json, os, sys
state = json.load(open(os.environ["NICSTD_STATE"]))
at = sys.argv.index("--standard")
std = json.load(open(sys.argv[at + 1]))
named = sys.argv[at + 2:]
if std.get("broken"):
    print("FAIL  /x/nic-standard.json: unknown key(s) typo")
    sys.exit(2)
print(f"nic-standard v{std['version']} (stand-in), profile normal")
for line in std.get("extra_lines", []):
    print(line)
failed = 0
for iface, keys in std["want"].items():
    if named and iface not in named:
        continue
    operstate = open(os.path.join(os.environ["NICSTD_SYSFS"], iface, "operstate")).read().strip()
    if operstate != "up" and not named:
        print(f"SKIP  {iface}  pci 10ec:8168 is {operstate}")
        continue
    print(f"--    {iface}  RTL8168 (rtl8168-linux)")
    if operstate != "up":
        print(f"INFO  {iface}  link:speed  expected=1000Mb/s  actual=no link  (no carrier)")
    for key, expected in keys.items():
        if key.endswith("power/control"):
            node = os.path.join(os.environ["NICSTD_SYSFS"], iface, "device", "power", "control")
            actual = open(node).read().strip()
        else:
            actual = state.get(iface, {}).get(key, "(absent)")
        ok = actual.casefold() in [e.casefold() for e in expected.split("|")]
        line = f"{'PASS' if ok else 'FAIL'}  {iface}  {key}  expected={expected}  actual={actual}"
        print(line if ok else line + "  (evidence, dstack #465)")
        failed += not ok
sys.exit(1 if failed else 0)
'''

FAKE_ETHTOOL = r'''#!/usr/bin/env python3
import json, os, sys
RELINK = """
import fcntl, os, sys, time
base, stays_down = sys.argv[1], sys.argv[2]
# One NIC has one link: renegotiations queue behind each other (the lock is
# held for the whole drop and return), so a later write's drop comes after
# the earlier one's return, never overlapping it (#1062 CI: overlapping
# fakes let the wait end between two flaps).
lock = open(os.path.join(base, "relink.lock"), "w")
fcntl.flock(lock, fcntl.LOCK_EX)
def edge(state):
    path = os.path.join(base, "carrier_changes")
    count = int(open(path).read()) + 1
    open(os.path.join(base, "operstate"), "w").write(state)
    open(path, "w").write(str(count))
time.sleep(0.15)
edge("down")
if not stays_down:
    time.sleep(0.5)
    edge("up")
"""
args = sys.argv[1:]
with open(os.environ["NICSTD_LOG"], "a") as log:
    log.write(json.dumps(args) + "\n")
if os.environ.get("NICSTD_REFUSE") and os.environ["NICSTD_REFUSE"] in args:
    print("Cannot set: Operation not supported", file=sys.stderr)
    sys.exit(76)
path = os.environ["NICSTD_STATE"]
state = json.load(open(path))
flag, iface, rest = args[0], args[1], args[2:]
nic = state.setdefault(iface, {})
family = {"--set-eee": "eee", "-A": "pause", "-G": "ring", "-C": "coalesce", "-K": "feature", "-s": "link"}[flag]
for name, value in zip(rest[0::2], rest[1::2]):
    if flag == "--set-eee":
        nic["eee:status"] = "disabled" if value == "off" else "enabled - inactive"
    else:
        nic[f"{family}:{name}"] = value
json.dump(state, open(path, "w"))
if flag in ("--set-eee", "-A", "-s"):
    # A renegotiation: ethtool returns, the link drops a moment later and comes
    # back up (never, when the test says the link stays down); carrier_changes
    # counts both edges, as the kernel's does.
    import subprocess
    base = os.path.join(os.environ["NICSTD_SYSFS"], iface)
    subprocess.Popen(
        [sys.executable, "-c", RELINK, base, "1" if os.environ.get("NICSTD_LINK_STAYS_DOWN") else ""],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True,
    )
'''


class Rig:
    """A temp 'PC': state file, sysfs tree, stand-in checker + ethtool, a standard."""

    def __init__(self, test: unittest.TestCase, want: dict, state: dict, **std_extra):
        tmp = tempfile.TemporaryDirectory()
        test.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.state = self.dir / "state.json"
        self.state.write_text(json.dumps(state))
        self.log = self.dir / "ethtool.log"
        self.log.write_text("")
        self.sysfs = self.dir / "sys"
        for iface in want:
            node = self.sysfs / iface / "device" / "power"
            node.mkdir(parents=True)
            (self.sysfs / iface / "operstate").write_text("up\n")
            (self.sysfs / iface / "carrier_changes").write_text("4\n")
            (node / "control").write_text(state.get(iface, {}).get("pci:power/control", "auto") + "\n")
        self.checker = self.dir / "checker.py"
        self.checker.write_text(FAKE_CHECKER)
        self.ethtool = self.dir / "ethtool"
        self.ethtool.write_text(FAKE_ETHTOOL)
        self.ethtool.chmod(self.ethtool.stat().st_mode | stat.S_IXUSR)
        self.standard = self.dir / "nic-standard.json"
        self.standard.write_text(json.dumps({"version": 10, "want": want, **std_extra}))
        env = {"NICSTD_STATE": str(self.state), "NICSTD_LOG": str(self.log), "NICSTD_SYSFS": str(self.sysfs)}
        saved = {k: os.environ.get(k) for k in [*env, "NICSTD_REFUSE", "NICSTD_LINK_STAYS_DOWN"]}
        os.environ.update(env)
        os.environ.pop("NICSTD_REFUSE", None)
        os.environ.pop("NICSTD_LINK_STAYS_DOWN", None)
        test.addCleanup(self._restore, saved)

    @staticmethod
    def _restore(saved: dict) -> None:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v

    def apply(self, link_wait_s: float = 10.0) -> tuple[int, str]:
        out = io.StringIO()
        with redirect_stdout(out):
            code = ns.apply(self.checker, self.standard, str(self.sysfs), str(self.ethtool), link_wait_s)
        return code, out.getvalue()

    def calls(self) -> list[list[str]]:
        return [json.loads(line) for line in self.log.read_text().splitlines()]

    def power(self, iface: str) -> str:
        return (self.sysfs / iface / "device" / "power" / "control").read_text().strip()


# The rtl8168-linux entry's shape at v10 plus the every-NIC rules, as the checker prints them.
WANT = {
    "enp2s0": {
        "eee:status": "disabled|not supported",
        "pause:rx": "off",
        "pause:tx": "off",
        "ring:rx": "256",
        "coalesce:rx-usecs": "0",
        "feature:rx-checksumming": "on",
        "link:autoneg": "on",
        "pci:power/control": "on",
    },
    "enp1s0": {"eee:status": "disabled|not supported", "pause:rx": "off|not supported"},
}
GOOD = {
    "enp2s0": {
        "eee:status": "not supported",
        "pause:rx": "off",
        "pause:tx": "off",
        "ring:rx": "256",
        "coalesce:rx-usecs": "0",
        "feature:rx-checksumming": "on",
        "link:autoneg": "on",
        "pci:power/control": "on",
    },
    "enp1s0": {"eee:status": "disabled", "pause:rx": "off"},
}


class ApplyTest(unittest.TestCase):
    def test_a_pc_that_already_holds_the_standard_is_not_touched(self):
        rig = Rig(self, WANT, GOOD)
        code, out = rig.apply()
        self.assertEqual(code, 0, out)
        self.assertEqual(rig.calls(), [])
        self.assertIn("nothing written", out)

    def test_every_failing_value_is_written_from_the_checker_and_proven(self):
        bad = json.loads(json.dumps(GOOD))
        bad["enp2s0"].update(
            {
                "eee:status": "enabled - inactive",
                "pause:tx": "on",
                "ring:rx": "4096",
                "coalesce:rx-usecs": "50",
                "feature:rx-checksumming": "off",
                "link:autoneg": "off",
                "pci:power/control": "auto",
            }
        )
        bad["enp1s0"]["pause:rx"] = "on"
        rig = Rig(self, WANT, bad)
        code, out = rig.apply()
        self.assertEqual(code, 0, out)
        eth = str(rig.ethtool)
        self.assertEqual(
            rig.calls(),
            [
                ["--set-eee", "enp2s0", "eee", "off"],
                ["-A", "enp2s0", "tx", "off"],
                ["-G", "enp2s0", "rx", "256"],
                ["-C", "enp2s0", "rx-usecs", "0"],
                ["-K", "enp2s0", "rx-checksumming", "on"],
                ["-s", "enp2s0", "autoneg", "on"],
                ["-A", "enp1s0", "rx", "off"],
            ],
        )
        self.assertEqual(rig.power("enp2s0"), "on")
        # A PASSing value (pause:rx of enp2s0) is never re-written.
        self.assertNotIn(["-A", "enp2s0", "rx", "off"], rig.calls())
        self.assertIn(f"WROTE  {eth} --set-eee enp2s0 eee off", out)
        after = out.split("== after", 1)[1]
        # The renegotiated links dropped AFTER ethtool returned and were up
        # again before the second run, which judged every value with a link.
        self.assertIn("PASS  enp2s0  ring:rx", after)
        self.assertIn("PASS  enp1s0  pause:rx", after)
        self.assertNotIn("SKIP", after)
        self.assertNotIn("actual=no link", after)
        # Three renegotiations of enp2s0 (EEE, pause, autoneg): two edges each.
        self.assertEqual((rig.sysfs / "enp2s0" / "carrier_changes").read_text(), "10")
        self.assertNotIn("::error::", out)

    def test_a_link_that_stays_down_is_never_passed_unjudged(self):
        rig = Rig(self, WANT, {**GOOD, "enp2s0": {**GOOD["enp2s0"], "pause:tx": "on"}})
        os.environ["NICSTD_LINK_STAYS_DOWN"] = "1"
        code, out = rig.apply(link_wait_s=1.0)
        self.assertEqual(code, 1, out)
        after = out.split("== after", 1)[1]
        # Named in the second run, the down NIC is still judged, never SKIPped.
        self.assertNotIn("SKIP", after)
        self.assertIn("PASS  enp2s0  pause:tx", after)
        self.assertIn("actual=no link", after)
        self.assertIn("::error::enp2s0 not up again within 1 s after its renegotiation", out)

    def test_a_write_that_does_not_renegotiate_waits_for_nothing(self):
        rig = Rig(self, {"enp2s0": {"ring:rx": "256"}}, {"enp2s0": {"ring:rx": "4096"}})
        started = time.monotonic()
        code, out = rig.apply(link_wait_s=30.0)
        self.assertLess(time.monotonic() - started, 10.0)
        self.assertEqual(code, 0, out)
        self.assertEqual(rig.calls(), [["-G", "enp2s0", "rx", "256"]])

    def test_the_nics_judged_first_are_named_in_the_second_run(self):
        text = "\n".join(
            [
                "--    every wired NIC: Energy-Efficient Ethernet off on every wired NIC (eee)",
                "--    enp2s0  RTL8168 (rtl8168-linux)",
                "FAIL  enp3s0  pci 10ec:8126: no standard for this Realtek chip on Linux",
                "SKIP  enp1s0  pci 10ec:8168 is down",
                "--    enp2s0  RTL8168 (rtl8168-linux)",
            ]
        )
        self.assertEqual(ns.judged_nics(text), ["enp2s0", "enp3s0"])

    def test_each_value_once_pause_in_one_call(self):
        def w(*argv):
            return ns.Write(("ethtool", *argv))

        power = ns.Write(path="/sys/class/net/enp2s0/device/power/control", value="on")
        merged = ns.merge(
            [
                w("--set-eee", "enp2s0", "eee", "off"),
                w("-A", "enp2s0", "rx", "off"),
                power,
                w("--set-eee", "enp2s0", "eee", "off"),
                w("-A", "enp2s0", "tx", "off"),
                w("-A", "enp1s0", "rx", "off"),
                power,
                w("-G", "enp2s0", "rx", "256"),
                w("-G", "enp2s0", "tx", "256"),
            ]
        )
        self.assertEqual(
            merged,
            [
                w("--set-eee", "enp2s0", "eee", "off"),
                w("-A", "enp2s0", "rx", "off", "tx", "off"),
                power,
                w("-A", "enp1s0", "rx", "off"),
                # A refused ring value must not take the other one down with it.
                w("-G", "enp2s0", "rx", "256"),
                w("-G", "enp2s0", "tx", "256"),
            ],
        )

    def test_the_checker_listing_eee_twice_writes_it_once(self):
        extra = ["FAIL  enp2s0  eee:status  expected=disabled|not supported  actual=enabled - inactive  (every-NIC rule)"]
        rig = Rig(
            self,
            {"enp2s0": {"eee:status": "disabled|not supported", "pause:rx": "off", "pause:tx": "off"}},
            {"enp2s0": {"eee:status": "enabled - inactive", "pause:rx": "on", "pause:tx": "on"}},
            extra_lines=extra,
        )
        code, out = rig.apply()
        self.assertEqual(code, 0, out)
        self.assertEqual(
            rig.calls(), [["--set-eee", "enp2s0", "eee", "off"], ["-A", "enp2s0", "rx", "off", "tx", "off"]]
        )

    def test_a_missing_ethtool_is_a_failed_write_not_a_crash(self):
        rig = Rig(self, {"enp2s0": {"ring:rx": "256"}}, {"enp2s0": {"ring:rx": "4096"}})
        rig.ethtool = rig.dir / "no-such-ethtool"
        code, out = rig.apply()
        self.assertEqual(code, 1, out)
        self.assertIn("WRITE-FAILED", out)

    def test_a_value_without_one_standard_value_or_writer_is_never_guessed(self):
        want = {"rig0": {"coalesce:rx-usecs": "15|15000", "link:speed": "1000Mb/s", "eee:status": "disabled|not supported"}}
        state = {"rig0": {"coalesce:rx-usecs": "50", "link:speed": "100Mb/s", "eee:status": "enabled - active"}}
        rig = Rig(self, want, state)
        code, out = rig.apply()
        self.assertEqual(code, 1, out)
        self.assertEqual(rig.calls(), [["--set-eee", "rig0", "eee", "off"]])
        self.assertIn("NO-WRITER  rig0  coalesce:rx-usecs  expected=15|15000", out)
        self.assertIn("NO-WRITER  rig0  link:speed", out)
        self.assertIn("::error::a NIC still FAILs dstack's NIC standard (checker exit 1)", out)

    def test_an_unreadable_standard_writes_nothing(self):
        bad = {"enp2s0": {"eee:status": "enabled - active"}}
        rig = Rig(self, {"enp2s0": {"eee:status": "disabled|not supported"}}, bad, broken=True)
        code, out = rig.apply()
        self.assertEqual(code, 2, out)
        self.assertEqual(rig.calls(), [])
        self.assertIn("could not be read", out)

    def test_a_refused_write_fails_the_run_loudly(self):
        rig = Rig(self, {"enp2s0": {"pause:rx": "off"}}, {"enp2s0": {"pause:rx": "on"}})
        os.environ["NICSTD_REFUSE"] = "-A"
        code, out = rig.apply()
        self.assertEqual(code, 1, out)
        self.assertIn("WRITE-FAILED", out)
        self.assertIn("Operation not supported", out)

    def test_a_fail_line_without_a_value_gets_no_write(self):
        extra = ["FAIL  enp3s0  pci 10ec:8126: no standard for this Realtek chip on Linux"]
        rig = Rig(self, {"enp2s0": {"pause:rx": "off"}}, {"enp2s0": {"pause:rx": "on"}}, extra_lines=extra)
        code, out = rig.apply()
        # The stand-in judges only `want`, so the write makes it pass; the
        # chip line is not a value line and gets no write.
        self.assertEqual(rig.calls(), [["-A", "enp2s0", "rx", "off"]])
        self.assertEqual(code, 0, out)


class ParseAndPlanTest(unittest.TestCase):
    def test_the_checkers_documented_lines(self):
        text = "\n".join(
            [
                "nic-standard v10 (x), profile normal",
                "PASS  enp2s0  ring:rx  expected=256  actual=256",
                "FAIL  enp1s0  eee:status  expected=disabled|not supported  actual=enabled - inactive  (driver r8169; power saving off (owner))",
                "FAIL  rig0  pause:tx  expected=off  actual=on  (dstack #425)",
                "FAIL  enp9s0  ring:rx  expected=256  actual=(absent)",
                "FAIL  eth7: no such Realtek NIC",
                "INFO  enp2s0  driver:version  expected=(no standard yet)  actual=7.0.0-44-generic  (...)",
            ]
        )
        self.assertEqual(
            ns.parse_fails(text),
            [
                ns.Fail("enp1s0", "eee:status", ("disabled", "not supported"), "enabled - inactive"),
                ns.Fail("rig0", "pause:tx", ("off",), "on"),
                ns.Fail("enp9s0", "ring:rx", ("256",), "(absent)"),
            ],
        )

    def test_writers_refuse_odd_names_and_values(self):
        def plan(iface, key, expected):
            return ns.plan_write(ns.Fail(iface, key, tuple(expected.split("|")), "x"), "/sys/class/net")

        self.assertIsNone(plan("../../etc", "pci:power/control", "on"))
        self.assertIsNone(plan("..", "pci:power/control", "on"))
        self.assertIsNone(plan(".", "ring:rx", "256"))
        self.assertIsNone(plan("enp2s0", "ring:rx;rm", "256"))
        self.assertIsNone(plan("enp2s0", "ring:rx", "-1"))
        self.assertIsNone(plan("enp2s0", "feature:tso", "maybe"))
        self.assertIsNone(plan("enp2s0", "pause:rx", "on"))
        self.assertIsNone(plan("enp2s0", "eee:status", "enabled"))
        self.assertIsNone(plan("enp2s0", "driver", "r8169"))
        self.assertIsNone(plan("enp2s0", "usbcore:no_lpm", "on"))
        self.assertEqual(
            plan("rig0", "usb:power/control", "on"),
            ns.Write(path="/sys/class/net/rig0/device/../power/control", value="on"),
        )
        self.assertEqual(
            plan("enp2s0", "pci:power/control", "on"),
            ns.Write(path="/sys/class/net/enp2s0/device/power/control", value="on"),
        )


class FetchTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.repo = self.dir / "srv" / "o" / "dstack" / "v1"
        (self.repo / "docs").mkdir(parents=True)
        (self.repo / "tools" / "linux").mkdir(parents=True)
        self.std = b'{"schema": "dstack-nic-standard/2"}'
        self.chk = b"print('checker')\n"
        (self.repo / "docs" / "nic-standard.json").write_bytes(self.std)
        (self.repo / "tools" / "linux" / "nic-standard-check.py").write_bytes(self.chk)
        self.base = (self.dir / "srv").as_uri()
        self.out = self.dir / "out"

    def pin(self, std_digest=None) -> Path:
        path = self.dir / "pin.json"
        path.write_text(
            json.dumps(
                {
                    "repo": "o/dstack",
                    "tag": "v1",
                    "files": {
                        "docs/nic-standard.json": std_digest or hashlib.sha256(self.std).hexdigest(),
                        "tools/linux/nic-standard-check.py": hashlib.sha256(self.chk).hexdigest(),
                    },
                }
            )
        )
        return path

    def test_verified_files_land_by_their_base_name(self):
        with redirect_stdout(io.StringIO()):
            code = ns.main(["fetch", "--pin", str(self.pin()), "--out", str(self.out), "--base-url", self.base])
        self.assertEqual(code, 0)
        self.assertEqual((self.out / "nic-standard.json").read_bytes(), self.std)
        self.assertEqual((self.out / "nic-standard-check.py").read_bytes(), self.chk)

    def test_a_moved_tag_is_refused_and_nothing_is_written(self):
        out = io.StringIO()
        with redirect_stdout(out):
            code = ns.main(["fetch", "--pin", str(self.pin("0" * 64)), "--out", str(self.out), "--base-url", self.base])
        self.assertEqual(code, 1)
        self.assertIn("refusing", out.getvalue())
        self.assertFalse(self.out.exists())

    def test_a_malformed_pin_is_refused(self):
        bad = self.dir / "bad.json"
        for body in ('{"repo": "o/d", "tag": "v1", "files": {"../x": "' + "a" * 64 + '"}}', '{"repo": "o/d"}', "[]"):
            bad.write_text(body)
            with self.assertRaises(ns.PinError):
                ns.load_pin(bad)


class RepoPinTest(unittest.TestCase):
    def test_the_committed_pin_names_the_standard_and_the_linux_checker(self):
        pin = ns.load_pin(HERE / "nic_standard_pin.json")
        self.assertEqual(pin["repo"], "zbynekdrlik/dstack")
        self.assertEqual(set(pin["files"]), {"docs/nic-standard.json", "tools/linux/nic-standard-check.py"})

    def test_the_boot_unit_runs_apply_on_the_installed_files(self):
        unit = (HERE / "presenter-nic-standard.service").read_text()
        lib = "/usr/local/lib/presenter-nic-standard"
        self.assertIn(
            f"ExecStart=/usr/bin/python3 -I {lib}/nic_standard.py apply"
            f" --checker {lib}/nic-standard-check.py --standard {lib}/nic-standard.json",
            unit,
        )
        self.assertIn("After=network-online.target", unit)
        self.assertIn("Type=oneshot", unit)
        self.assertIn("TimeoutStartSec=", unit)
        early = (HERE / "presenter-nic-standard-early.service").read_text()
        exec_line = next(line for line in unit.splitlines() if line.startswith("ExecStart="))
        self.assertIn(exec_line, early.splitlines())
        # EEE and pause off before the uplink's first negotiation (#988).
        self.assertIn("Before=network-pre.target network.target presenter.service", early)
        # No default dependencies: after basic.target it would sit in a loop with
        # cloud-init (Before=sysinit.target, after networkd-wait-online).
        self.assertIn("DefaultDependencies=no", early)
        self.assertIn("Conflicts=shutdown.target", early)
        self.assertIn("TimeoutStartSec=", early)


if __name__ == "__main__":
    unittest.main()
