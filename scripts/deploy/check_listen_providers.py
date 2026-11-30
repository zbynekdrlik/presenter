#!/usr/bin/env python3
"""The live check of one site's listening providers after its deploy (#852 C7a).

Usage: check_listen_providers.py <ssh config file> <ssh host> <http port>

Run by check-listen-providers.yml, a job of its own per site: a failure makes the
run red, but it fails no deploy job and skips no other job, and re-running only
that job deploys and restarts nothing. The SSH config file is that job's own, never the shared
~/.ssh/config (#795).

Asks the running version on the host (POST /listen/providers/check). It makes one
short connection per provider that has a key, with its own settings and no
audio, so no provider key is needed here. Then, for each provider:
  ok             a line (it does NOT prove that the account has a balance)
  notConfigured  a notice: the site has no key
  rejected       an error, and the check fails: a person must fix the key, the
                 model, the balance or the request
  unreachable    an error without a failure (the #760 rule): the network, a
                 timeout, a limit or a provider fault
A missing or unreadable answer fails the check.
"""

from __future__ import annotations

import json
import subprocess
import sys

PROVIDERS = ("soniox", "gemini")
RESULTS = ("ok", "notConfigured", "rejected", "unreachable")
# The server needs at most 10 s: both providers are checked side by side, and a
# caller that waits for another one's check takes that result.
CURL_SECONDS = 30
SSH_SECONDS = 60


class CheckError(Exception):
    """No answer, or one that cannot be read."""


def one_line(text: object) -> str:
    """Text from outside as one line that holds no workflow command: `::` counts only at the
    start of a line, the old `##[command]` form anywhere in it."""
    line = " ".join("".join(c if c.isprintable() else " " for c in str(text)).split())
    return line.replace("##[", "# #[")


def annotate(level: str, text: str) -> None:
    print(f"::{level}::{one_line(text).replace('%', '%25')}")


def ask(config: str, host: str, port: int) -> str:
    """The server's answer, asked on the host itself."""
    curl = (
        f"curl -sS --fail --noproxy '*' --max-time {CURL_SECONDS} "
        f"-X POST http://localhost:{port}/listen/providers/check"
    )
    try:
        done = subprocess.run(
            ["ssh", "-F", config, host, curl],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            encoding="utf-8",
            errors="replace",
            timeout=SSH_SECONDS,
            check=False,
        )
    except subprocess.TimeoutExpired as error:
        raise CheckError(f"no answer within {SSH_SECONDS} s") from error
    if done.returncode != 0:
        raise CheckError(f"no answer (exit {done.returncode}): {one_line(done.stderr)[:300]}")
    return done.stdout


def read(answer: str) -> dict[str, dict]:
    """The answer, checked: every provider, each with a known result."""
    if not answer.strip():
        raise CheckError("an empty answer")
    try:
        report = json.loads(answer)
    except (ValueError, RecursionError) as error:
        raise CheckError(f"not JSON: {one_line(answer)[:300]}") from error
    if not isinstance(report, dict):
        raise CheckError("not a report")
    missing = [name for name in PROVIDERS if name not in report]
    if missing:
        raise CheckError(f"no result for {', '.join(missing)}")
    for name, entry in report.items():
        if (
            not isinstance(entry, dict)
            or entry.get("result") not in RESULTS
            or not isinstance(entry.get("model"), str)
            or not isinstance(entry.get("error"), (str, type(None)))
        ):
            raise CheckError(f"an unknown result for {one_line(name)}: {one_line(entry)[:300]}")
    return report


def show(report: dict[str, dict]) -> bool:
    """Prints every result; whether one is rejected."""
    rejected = False
    for name, entry in report.items():
        what = f"Listening provider {name} (model {entry['model']})"
        said = entry["error"] or "no reason given"
        match entry["result"]:
            case "ok":
                print(one_line(f"{what}: ok (its start was accepted, which does not prove a balance)"))
            case "notConfigured":
                annotate("notice", f"{what}: no key on this site, not checked")
            case "rejected":
                rejected = True
                annotate(
                    "error",
                    f"{what}: REJECTED, a person must fix it (the deploy is done, nothing is rolled back): {said}",
                )
            case _:
                annotate("error", f"{what}: unreachable, not failing the check (#760): {said}")
    return rejected


def main(args: list[str]) -> int:
    if len(args) != 3 or not args[0] or args[1].startswith("-") or not (args[2].isascii() and args[2].isdigit()):
        print("usage: check_listen_providers.py <ssh config file> <ssh host> <http port>", file=sys.stderr)
        return 2
    config, host, port = args
    try:
        report = read(ask(config, host, int(port)))
    except CheckError as error:
        annotate("error", f"The listening providers could not be checked: {error}")
        return 1
    return 1 if show(report) else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
