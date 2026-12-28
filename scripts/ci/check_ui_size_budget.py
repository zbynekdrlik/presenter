#!/usr/bin/env python3
"""Fail when a program of the interface outgrows its committed budget (#850 B1c, #1142).

A phone on the church Wi-Fi downloads the .wasm on every cold load, so its size
is a release criterion (S8/S9), not a curiosity. `ui_size_budget.json` has one
line for each program; raising one is a reviewed edit, never a silent drift.
Both siblings count: Chrome offers brotli only on HTTPS and on loopback, so a
phone on the LAN (plain http) gets the gzip one and only the public host brotli.

Usage: check_ui_size_budget.py <dist dir> [--budget <json>]
"""

import argparse
import json
import pathlib
import re
import sys

DEFAULT_BUDGET = pathlib.Path(__file__).with_name("ui_size_budget.json")
# What Trunk calls a program's file: `tablet-1a2b3c4d5e6f7a8b_bg.wasm`.
WASM = re.compile(r"(?P<program>[a-z_]+)-[0-9a-f]+_bg\.wasm")


def measure(dist: pathlib.Path) -> dict:
    """{program: its raw, brotli and gzip sizes}."""
    measured = {}
    for wasm in sorted(dist.glob("*.wasm")):
        name = WASM.fullmatch(wasm.name)
        if not name:
            raise SystemExit(f"{wasm.name} is no program of the interface: did Trunk change its names?")
        program = name["program"]
        if program in measured:
            raise SystemExit(f"two .wasm files of {program} in {dist}")
        sizes = {"raw": wasm.stat().st_size}
        for key, suffix in (("br", ".br"), ("gz", ".gz")):
            sibling = wasm.with_name(wasm.name + suffix)
            if not sibling.is_file():
                raise SystemExit(f"{sibling} is missing: scripts/build-ui.sh precompresses every asset")
            sizes[key] = sibling.stat().st_size
        measured[program] = sizes
    return measured


def over_budget(measured: dict, budget: dict) -> list:
    """One line per size above its budget, and per program only one side knows."""
    found = [f"{program} is in the budget or in the build, not in both" for program in sorted(set(measured) ^ set(budget))]
    for program in sorted(set(measured) & set(budget)):
        found += [
            f"{program} {key}: {measured[program][key]} > budget {most}"
            for key, most in sorted(budget[program].items())
            if measured[program][key] > most
        ]
    return found


def main(argv: list) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("dist", type=pathlib.Path)
    parser.add_argument("--budget", type=pathlib.Path, default=DEFAULT_BUDGET)
    args = parser.parse_args(argv)
    measured = measure(args.dist)
    budget = json.loads(args.budget.read_text(encoding="utf-8"))
    for program, sizes in measured.items():
        print(json.dumps({program: sizes}))
    found = over_budget(measured, budget)
    for line in found:
        print(f"ERROR: UI size {line}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
