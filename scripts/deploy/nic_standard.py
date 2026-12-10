#!/usr/bin/env python3
"""Set a presenter PC's wired NICs to dstack's NIC standard, then prove it (#1045).

dstack owns the values (`docs/nic-standard.json`) and the judging
(`tools/linux/nic-standard-check.py`, read-only, exit 0 PASS / 1 FAIL / 2 the
standard unreadable); presenter owns only the WRITING (dstack#465,
docs/nic-standard.md "Setting the values stays the project's own setup").
No value of the standard is copied here.

    fetch --pin PIN --out DIR        (deploy runner) download the two files at the
                                     pinned dstack tag, refuse any whose sha256 differs
    apply --checker C --standard S   (the rig PC, root) run the checker, write every
                                     FAILing value it knows how to write from the
                                     checker's own `expected`, run the checker again
                                     and exit with ITS verdict

A value that PASSes is never written (no needless renegotiation of the
Dante/NDI uplink). A value with several allowed values, or a key with no
writer here (driver, firmware, link speed/duplex, usbcore:no_lpm), is never
guessed: the second checker run still FAILs it and the exit status is 1.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
import urllib.request
from dataclasses import dataclass
from pathlib import Path

RAW_BASE = "https://raw.githubusercontent.com"
SYSFS_NET = "/sys/class/net"
FETCH_TIMEOUT_S = 30
CHECKER_TIMEOUT_S = 120
ETHTOOL_TIMEOUT_S = 15
# A renegotiated 1G link is back in about 3 s; 20 s covers a slow switch port.
LINK_WAIT_S = 20.0
LINK_POLL_S = 0.5

# The checker's documented line (docs/nic-standard.md "The lines"), fields
# separated by two spaces: `FAIL  <iface>  <key>  expected=<a|b>  actual=<x>  (<note>)`.
FAIL_LINE = re.compile(
    r"^FAIL {2}(?P<iface>\S+) {2}(?P<key>\S+) {2}expected=(?P<expected>.*?) {2}actual=(?P<actual>.*?)(?: {2}\(.*\))?$"
)
# The checker's header of a NIC judged against its entry, `--    <if>  <chip> (<id>)`
# (the every-NIC rules' headers read `--    every wired NIC: ...`, one space), and
# its line for a Realtek NIC without an entry.
JUDGED_LINE = re.compile(r"^-- {4}(?P<iface>\S+) {2}\S")
NO_ENTRY_LINE = re.compile(r"^FAIL {2}(?P<iface>\S+) {2}(?:pci|usb) \S+: no standard ")
# The ethtool writes that renegotiate the link.
RENEGOTIATES = ("--set-eee", "-A", "-s")
# A Linux interface name (IFNAMSIZ 16 with the NUL) and an ethtool parameter name.
IFACE = re.compile(r"^[A-Za-z0-9_.:-]{1,15}$")
PARAM = re.compile(r"^[a-z0-9][a-z0-9-]*$")
NUMBER = re.compile(r"^[0-9]{1,10}$")
ON_OFF = ("on", "off")
# ethtool's command per key family whose value is ONE number / on|off.
NUMERIC = {"ring": "-G", "coalesce": "-C"}
POWER_KEYS = {"pci:power/control": "pci", "usb:power/control": "usb"}
POWER_VALUES = ("on", "auto")


class PinError(Exception):
    """The pin file is malformed or a fetched file does not match it."""


@dataclass(frozen=True)
class Fail:
    iface: str
    key: str
    expected: tuple[str, ...]
    actual: str


@dataclass(frozen=True)
class Write:
    """One write: an ethtool argv, or a sysfs node and its value."""

    argv: tuple[str, ...] = ()
    path: str = ""
    value: str = ""

    def describe(self) -> str:
        return " ".join(self.argv) if self.argv else f"echo {self.value} > {self.path}"


# ------------------------------------------------------------ fetch


def load_pin(path: Path) -> dict:
    try:
        pin = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        raise PinError(f"{path}: {e}") from e
    if not isinstance(pin, dict):
        raise PinError(f"{path}: not an object")
    for key in ("repo", "tag"):
        if not isinstance(pin.get(key), str) or not pin[key]:
            raise PinError(f"{path}: no {key}")
    files = pin.get("files")
    if not isinstance(files, dict) or not files:
        raise PinError(f"{path}: no files")
    for name, digest in files.items():
        if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
            raise PinError(f"{path}: {name}: sha256 must be 64 lower-case hex digits")
        if name.startswith("/") or ".." in name.split("/"):
            raise PinError(f"{path}: {name}: not a path inside the repo")
    return pin


def fetch(pin_path: Path, out: Path, base: str = RAW_BASE) -> list[Path]:
    """Download every pinned file into `out` (by its base name), verified
    before it is written; a mismatch writes nothing and raises."""
    pin = load_pin(pin_path)
    fetched: list[tuple[Path, bytes]] = []
    for name, digest in pin["files"].items():
        url = f"{base}/{pin['repo']}/{pin['tag']}/{name}"
        with urllib.request.urlopen(url, timeout=FETCH_TIMEOUT_S) as resp:
            data = resp.read()
        actual = hashlib.sha256(data).hexdigest()
        if actual != digest:
            raise PinError(f"{url}: sha256 {actual}, the pin says {digest} (a moved tag? refusing)")
        print(f"fetched {url} ({len(data)} bytes, sha256 ok)")
        fetched.append((out / Path(name).name, data))
    out.mkdir(parents=True, exist_ok=True)
    for dest, data in fetched:
        dest.write_bytes(data)
    return [dest for dest, _ in fetched]


# ------------------------------------------------------------ apply


def parse_fails(text: str) -> list[Fail]:
    """The checker's FAIL lines that name one value of one NIC."""
    out = []
    for line in text.splitlines():
        m = FAIL_LINE.match(line.rstrip())
        if m:
            expected = tuple(e.strip() for e in m["expected"].split("|"))
            out.append(Fail(m["iface"], m["key"], expected, m["actual"]))
    return out


def _single(fail: Fail) -> str | None:
    return fail.expected[0] if len(fail.expected) == 1 else None


def plan_write(fail: Fail, sysfs: str = SYSFS_NET, ethtool: str = "ethtool") -> Write | None:
    """The write that gives `fail` its standard value, or None when this
    script has no writer for the key or the value is not one value."""
    if not IFACE.match(fail.iface) or fail.iface in (".", ".."):
        return None
    iface = fail.iface
    folded = tuple(e.casefold() for e in fail.expected)
    family, _, name = fail.key.partition(":")
    if fail.key == "eee:status":
        # The rule's and the entries' accepted values: `disabled|not supported`.
        return Write((ethtool, "--set-eee", iface, "eee", "off")) if "disabled" in folded else None
    if family == "pause" and name in ("rx", "tx"):
        return Write((ethtool, "-A", iface, name, "off")) if "off" in folded else None
    value = _single(fail)
    if value is None:
        return None
    if family in NUMERIC and PARAM.match(name) and NUMBER.match(value):
        return Write((ethtool, NUMERIC[family], iface, name, value))
    if family == "feature" and PARAM.match(name) and value in ON_OFF:
        return Write((ethtool, "-K", iface, name, value))
    if fail.key == "link:autoneg" and value in ON_OFF:
        return Write((ethtool, "-s", iface, "autoneg", value))
    if fail.key in POWER_KEYS and value in POWER_VALUES:
        # The NIC's own runtime-PM node, as the checker reads it (power_node):
        # a USB NIC's is its USB device's, a PCI NIC's its own.
        parts = ["device", ".."] if POWER_KEYS[fail.key] == "usb" else ["device"]
        return Write(path=os.path.join(sysfs, iface, *parts, "power", "control"), value=value)
    return None


def merge(writes: list[Write]) -> list[Write]:
    """Every write once (the checker lists `eee:status` under the every-NIC
    rule AND the chip's entry), and pause rx + tx of one NIC in ONE `-A` call
    (one renegotiation, not two). Rings, coalescing and offloads stay one
    call per value, so a value the driver refuses names itself and never
    takes the others down with it."""
    out: list[Write] = []
    for w in writes:
        if w in out:
            continue
        head = w.argv[:3]
        if w.argv and w.argv[1] == "-A":
            at = next((i for i, o in enumerate(out) if o.argv[:3] == head), None)
            if at is not None:
                if w.argv[3] not in out[at].argv[3::2]:
                    out[at] = Write(out[at].argv + w.argv[3:])
                continue
        out.append(w)
    return out


def perform(write: Write) -> bool:
    """Do one write; a failure is printed (the second checker run judges it)."""
    if write.argv:
        try:
            r = subprocess.run(
                list(write.argv), capture_output=True, text=True, check=False, timeout=ETHTOOL_TIMEOUT_S
            )
        except (OSError, subprocess.TimeoutExpired) as e:
            print(f"WRITE-FAILED  {write.describe()}: {e}")
            return False
        if r.returncode != 0:
            print(f"WRITE-FAILED  {write.describe()}  exit {r.returncode}: {(r.stderr or r.stdout).strip()}")
            return False
        return True
    try:
        with open(write.path, "w", encoding="ascii") as f:
            f.write(write.value)
    except OSError as e:
        print(f"WRITE-FAILED  {write.describe()}: {e}")
        return False
    return True


def run_checker(checker: Path, standard: Path, ifaces: list[str] | None = None) -> tuple[int, str]:
    """The checker's exit status and its lines; a checker that cannot run or
    hangs counts as an unreadable standard (2)."""
    try:
        r = subprocess.run(
            [sys.executable, "-I", str(checker), "--standard", str(standard), *(ifaces or [])],
            capture_output=True,
            text=True,
            check=False,
            timeout=CHECKER_TIMEOUT_S,
        )
    except (OSError, subprocess.TimeoutExpired) as e:
        return 2, f"FAIL  the checker did not finish: {e}\n"
    return r.returncode, r.stdout + r.stderr


def judged_nics(text: str) -> list[str]:
    """The Realtek NICs the checker judged against an entry (`--    <if>  <chip> (<id>)`)
    or failed for having none (`FAIL  <if>  pci <id>: no standard ...`)."""
    out = []
    for line in text.splitlines():
        m = JUDGED_LINE.match(line) or NO_ENTRY_LINE.match(line)
        if m and IFACE.match(m["iface"]) and m["iface"] not in out:
            out.append(m["iface"])
    return out


def _read(path: Path) -> str | None:
    try:
        return path.read_text(encoding="ascii").strip()
    except OSError:
        return None


def link_state(iface: str, sysfs: str) -> tuple[str | None, str | None]:
    """(operstate, carrier_changes) of a NIC."""
    base = Path(sysfs, iface)
    return _read(base / "operstate"), _read(base / "carrier_changes")


def wait_for_links(before: dict[str, tuple[str | None, str | None]], sysfs: str, wait_s: float) -> set[str]:
    """After a write that renegotiates a link (EEE, pause, autoneg), wait
    (bounded) until each such NIC that was up has gone through its
    renegotiation (carrier_changes moved; the drop comes a moment after
    ethtool returns) and is up again, so the second run judges the
    negotiated link. Several renegotiating writes flap the link one after
    another, so a NIC counts as settled only when it is up with a moved
    carrier_changes that did not move again over one more poll. A link
    that never drops (nothing to renegotiate) passes at the deadline when
    it is up. Returns the NICs not up then."""
    pending = {i for i, (state, _) in before.items() if state == "up"}
    last: dict[str, str | None] = {}
    deadline = time.monotonic() + wait_s
    while pending:
        for iface in sorted(pending):
            state, changes = link_state(iface, sysfs)
            moved = state == "up" and changes != before[iface][1]
            if moved and last.get(iface) == changes:
                pending.discard(iface)
            last[iface] = changes if moved else None
        if not pending or time.monotonic() >= deadline:
            break
        time.sleep(LINK_POLL_S)
    return {i for i in pending if link_state(i, sysfs)[0] != "up"}


def apply(
    checker: Path,
    standard: Path,
    sysfs: str = SYSFS_NET,
    ethtool: str = "ethtool",
    link_wait_s: float = LINK_WAIT_S,
) -> int:
    code, text = run_checker(checker, standard)
    print("== before")
    print(text, end="")
    if code == 0:
        print("every value already holds the standard: nothing written")
        return 0
    if code != 1:
        print(f"::error::the NIC standard could not be read (checker exit {code}): nothing written")
        return 2
    writes = []
    for fail in parse_fails(text):
        write = plan_write(fail, sysfs, ethtool)
        if write is None:
            print(f"NO-WRITER  {fail.iface}  {fail.key}  expected={'|'.join(fail.expected)}  (left to the checker's verdict)")
        else:
            writes.append(write)
    # The link state of each NIC before its first renegotiating write that
    # went through (a refused write renegotiates nothing to wait for).
    before: dict[str, tuple[str | None, str | None]] = {}
    for write in merge(writes):
        relink = write.argv[2] if write.argv and write.argv[1] in RENEGOTIATES else None
        state = link_state(relink, sysfs) if relink and relink not in before else None
        if perform(write):
            print(f"WROTE  {write.describe()}")
            if state is not None:
                before[relink] = state
    down = wait_for_links(before, sysfs, link_wait_s)
    # The NICs judged the first time are NAMED now: the checker judges a named
    # NIC even when its link is down, never SKIPs it (the eee / every_nic rules
    # still cover every wired NIC).
    code, text = run_checker(checker, standard, judged_nics(text))
    print("== after")
    print(text, end="")
    if down:
        print(f"::error::{', '.join(sorted(down))} not up again within {link_wait_s:g} s after its renegotiation")
        return 2 if code == 2 else 1
    if code == 0:
        return 0
    print(f"::error::a NIC still FAILs dstack's NIC standard (checker exit {code})")
    return 2 if code == 2 else 1


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("fetch", help="download the pinned standard + checker (sha256-verified)")
    f.add_argument("--pin", type=Path, required=True)
    f.add_argument("--out", type=Path, required=True)
    f.add_argument("--base-url", default=RAW_BASE)
    a = sub.add_parser("apply", help="write the FAILing values, then the checker's verdict")
    a.add_argument("--checker", type=Path, required=True)
    a.add_argument("--standard", type=Path, required=True)
    a.add_argument("--sysfs", default=SYSFS_NET)
    a.add_argument("--ethtool", default="ethtool")
    a.add_argument("--link-wait", type=float, default=LINK_WAIT_S, help="seconds to wait for a renegotiated link")
    args = ap.parse_args(argv)
    if args.cmd == "fetch":
        try:
            fetch(args.pin, args.out, args.base_url)
        except (PinError, OSError) as e:
            print(f"::error::{e}")
            return 1
        return 0
    return apply(args.checker, args.standard, args.sysfs, args.ethtool, args.link_wait)


if __name__ == "__main__":
    sys.exit(main())
