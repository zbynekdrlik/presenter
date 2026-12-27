#!/usr/bin/env python3
"""Keep licence-restricted Bibles and the church's songs out of this PUBLIC repo.

The SEB, Roháček, SEVP and Milosť modules may not be distributed publicly (the
SEB module itself says "Nešíriť bez povolenia"; the rights of the other three
are unclear, #859), and the songs belong to many authors (#1146). Both live in
PRIVATE repos (``PRIVATE``); a job that needs one checks it out with its
read-only deploy key into its gitignored folder. Git history is never
rewritten, so older commits still hold the files; this guard keeps them from
coming back.

Invariants:

1. Every tracked file under ``data/bibles/`` is on the public-domain allow-list
   (``PUBLIC_MODULES``). Anything else (a ``*.mybible.zip``, a nested copy, a
   stray file) fails: once pushed it stays in the public history for good.
   A song file (``*.pro``) is tracked only among the invented ones of the tests:
   in ``INVENTED_FOLDER`` with the mark its generator writes, or
   ``INVENTED_FILE``. ProPresenter's other forms and a database
   (``SONG_ARCHIVES``) are never tracked.
2. Nothing under a private folder is tracked. The paths are gitignored; a
   ``git add -f`` would publish the files.
3. Nothing public is built from the private files. A job that publishes a
   GitHub Release asset (``softprops/action-gh-release``, ``gh release
   create|upload``) never checks out a private repo and never names a private
   folder (the release tarball is a public download), and no
   ``actions/upload-artifact`` or ``actions/cache`` step takes a path under one,
   or above one that the job checked out (the artifacts of a public repo can be
   downloaded by any GitHub user, its caches read by any pull request).
4. A job that needs private files checks their repo out in an EARLIER step,
   into its folder with ``persist-credentials: false`` (the deploy key must not
   stay in the checkout's git config on the shared self-hosted runner). A job
   needs the Bibles when a step names ``data/bibles-private``, runs the Playwright suite
   (``playwright test``, ``npm test`` / ``npm run test:playwright*``,
   ``tests/e2e``, ``refresh-dev-data.sh``: ``tests/e2e/support.ts`` reads
   ``data/bibles-private``), or runs ``ingest_bibles`` with a repo-relative
   ``PRESENTER_BIBLE_*`` path. A forgotten checkout fails here instead of as a
   confusing "failed to read bible archive" deep inside an E2E run.
5. Every checkout of the Bibles is PINNED: ``ref:`` is a full 40-hex commit of
   the private repo, and every checkout in every workflow carries the SAME one.
   Without a pin, any push to the private repo would reach SNV on the next
   deploy, and redeploying an old release would ship today's modules. Updating
   a module = push to the private repo, then bump the pin in every workflow in
   one reviewed commit here. The songs are not pinned: only a person starts
   their import, and wants what was pushed last.
6. ``PRESENTER_BIBLE_SEB/ROHACEK/SEVP/MILOST`` never point at the old public
   path ``data/bibles/<module>`` (step / job / workflow ``env`` or a
   ``VAR=value`` in a ``run`` script).

Workflows are every ``.github/workflows/*.yml`` and ``*.yaml``.

Usage: check_public_data.py [--root DIR]   (default: the current directory)
Exit 0 when clean, 1 on any violation (each printed as a GitHub ::error::).
"""

from __future__ import annotations

import argparse
import glob
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from typing import Any

import yaml

PUBLIC_DIR = "data/bibles"
# Public-domain modules that may stay in the public repo, relative to PUBLIC_DIR.
PUBLIC_MODULES = frozenset({"kjv.usfm.zip"})
# The song files of the tests, every word made up: the generated libraries, whose
# ids all begin like this (make_test_songs.rs), and one empty song that
# ProPresenter itself wrote.
INVENTED_FOLDER = "tests/fixtures/libraries/"
INVENTED_MARK = b"00001146-0000-4000-8000-"
INVENTED_FILE = "tests/e2e/fixtures/test-import.pro"
SONG_ARCHIVES = (".pro4", ".pro5", ".pro6", ".pro6x", ".probundle", ".proplaylist", ".db", ".sqlite", ".sqlite3")
PRIVATE_VARS = (
    "PRESENTER_BIBLE_SEB",
    "PRESENTER_BIBLE_ROHACEK",
    "PRESENTER_BIBLE_SEVP",
    "PRESENTER_BIBLE_MILOST",
    "PRESENTER_BIBLE_AMPC",
    "PRESENTER_BIBLE_SSV",
    "PRESENTER_BIBLE_BOTEK",
    "PRESENTER_BIBLE_CSP",
)
GH_RELEASE_RE = re.compile(r"\bgh\s+release\s+(?:create|upload)\b")
PIN_RE = re.compile(r"^[0-9a-f]{40}$")
# `VAR=value` / `export VAR=value` in a run script, value up to the next blank.
RUN_ASSIGN_RE = re.compile(r"\b(PRESENTER_BIBLE_[A-Z0-9_]+)=(\"[^\"]*\"|'[^']*'|\S*)")
PLAYWRIGHT_RE = re.compile(
    r"\bplaywright\s+test\b"
    r"|\bnpm\s+(?:run(?:-script)?\s+)?test(?::playwright\S*)?(?=[\s;&|)]|$)"
    r"|\btests/e2e\b"
    r"|\brefresh-dev-data\.sh\b",
    re.MULTILINE,
)
INGEST_RE = re.compile(r"\bingest_bibles\b")
WORKFLOW_GLOBS = ("*.yml", "*.yaml")


@dataclass(frozen=True)
class Private:
    """A private repo and the gitignored folder every reader expects it in."""

    repo: str
    folder: str
    pinned: bool
    checkout: str

    @property
    def mark(self) -> str:
        return self.folder.rsplit("/", 1)[-1]


BIBLES = Private("zbynekdrlik/presenter-bibles", "data/bibles-private", True, "Check out the private Bible modules (#859)")
SONGS = Private("zbynekdrlik/presenter-songs", "data/songs-private", False, "Check out the church's songs (#1146)")
PRIVATE = (BIBLES, SONGS)


@dataclass(frozen=True)
class Violation:
    file: str
    message: str

    def render(self) -> str:
        return f"::error file={self.file}::{self.message}"


@dataclass(frozen=True)
class Checkout:
    """One checkout of the Bibles, for the cross-workflow pin check."""

    workflow: str
    job: str
    step: str
    ref: str


def tracked_files(root: str, pathspec: str) -> list[str]:
    """Tracked files under `pathspec`, as git prints them (repo-relative, `/`)."""
    result = subprocess.run(
        ["git", "-C", root, "ls-files", "-z", "--", pathspec],
        check=True,
        capture_output=True,
        text=True,
    )
    return [path for path in result.stdout.split("\0") if path]


def public_dir_violations(paths: list[str]) -> list[Violation]:
    """Invariant 1: only allow-listed modules are tracked under data/bibles/."""
    prefix = PUBLIC_DIR + "/"
    violations: list[Violation] = []
    for path in paths:
        if not path.startswith(prefix):
            continue
        if path[len(prefix):] in PUBLIC_MODULES:
            continue
        violations.append(Violation(path, f"only public-domain Bible modules may be in this public repo ({', '.join(sorted(PUBLIC_MODULES))}); this file belongs in the private repo {BIBLES.repo} (checked out to {BIBLES.folder}/), or on the allow-list in scripts/ci/check_public_data.py if it is public domain (#859)"))
    return violations


def _is_song(root: str, path: str) -> bool:
    """A tracked file with songs in it that the tests' generator did not write."""
    if path.lower().endswith(SONG_ARCHIVES):
        return True
    if not path.lower().endswith(".pro") or path == INVENTED_FILE:
        return False
    if not path.startswith(INVENTED_FOLDER):
        return True
    with open(os.path.join(root, path), "rb") as handle:
        return INVENTED_MARK not in handle.read()


def song_violations(root: str, paths: list[str]) -> list[Violation]:
    """Invariant 1 for the songs: a tracked `.pro` file is an invented one."""
    return [
        Violation(path, f"a song file may not be in this public repo; the church's songs belong in the private repo {SONGS.repo}, and the tests' invented ones are written by crates/presenter-importer/examples/make_test_songs.rs (#1146)")
        for path in paths
        if _is_song(root, path)
    ]


def private_dir_violations(paths: list[str]) -> list[Violation]:
    """Invariant 2: nothing under a private folder is tracked."""
    return [
        Violation(path, f"{private.folder}/ is the gitignored checkout of the private repo {private.repo}; a tracked file there publishes it")
        for path in paths
        for private in PRIVATE
        if path.startswith(private.folder + "/")
    ]


def _script(step: dict[str, Any]) -> str:
    """The step's `run` script without shell comment lines (a comment may
    explain the private files without touching them); backslash
    continuations are joined so one command is one line."""
    lines = re.sub(r"\\\n", " ", str(step.get("run", ""))).splitlines()
    return "\n".join(line for line in lines if not line.lstrip().startswith("#"))


def _text(value: Any) -> str:
    """Every string inside a mapping / list (env, with), joined."""
    if isinstance(value, dict):
        return "\n".join(_text(item) for item in value.values())
    if isinstance(value, list):
        return "\n".join(_text(item) for item in value)
    return "" if value is None else str(value)


def _mapping(value: Any) -> dict[str, Any]:
    return value if isinstance(value, dict) else {}


def _uses(step: dict[str, Any], action: str) -> bool:
    return str(step.get("uses", "")).split("@", 1)[0] == action


def _with(step: dict[str, Any]) -> dict[str, Any]:
    return _mapping(step.get("with"))


def _private_checkout(step: dict[str, Any]) -> Private | None:
    """The private repo this step checks out, or None."""
    if not _uses(step, "actions/checkout"):
        return None
    repository = str(_with(step).get("repository", ""))
    return next((private for private in PRIVATE if private.repo == repository), None)


def _mentioned(step: dict[str, Any]) -> list[Private]:
    text = "\n".join((_script(step), _text(step.get("env")), _text(_with(step))))
    return [private for private in PRIVATE if private.mark in text]


def _bible_assignments(step: dict[str, Any]) -> list[tuple[str, str]]:
    """(variable, value) for every PRESENTER_BIBLE_* the step sets: its env
    mapping and `VAR=value` in its run script."""
    pairs = [(str(name), str(value)) for name, value in _mapping(step.get("env")).items() if str(name).startswith("PRESENTER_BIBLE_")]
    pairs.extend((m.group(1), m.group(2).strip("\"'")) for m in RUN_ASSIGN_RE.finditer(_script(step)))
    return pairs


def _needs_private(step: dict[str, Any]) -> list[tuple[Private, str]]:
    """The private repos this step needs, each with the reason (invariant 4)."""
    needs = [(private, f"reads {private.folder}/") for private in _mentioned(step)]
    if any(private is BIBLES for private, _ in needs):
        return needs
    script = _script(step)
    if PLAYWRIGHT_RE.search(script):
        needs.append((BIBLES, f"runs the Playwright suite (tests/e2e/support.ts reads {BIBLES.folder}/)"))
    elif INGEST_RE.search(script) and any(PUBLIC_DIR in value for _, value in _bible_assignments(step)):
        needs.append((BIBLES, "runs ingest_bibles with a repo-relative PRESENTER_BIBLE_* path"))
    return needs


def _publishes_release(step: dict[str, Any]) -> bool:
    return _uses(step, "softprops/action-gh-release") or bool(GH_RELEASE_RE.search(_script(step)))


def _step_name(step: dict[str, Any], index: int) -> str:
    return str(step.get("name") or step.get("id") or step.get("uses") or f"step #{index + 1}")


def _takes(paths: str, folder: str) -> bool:
    """Whether an upload or a cache of `paths` (one a line) takes `folder` with it."""
    for line in paths.splitlines():
        line = line.strip().replace("${{ github.workspace }}/", "")
        if not line or line.startswith("!"):
            continue
        start = line.split("*", 1)[0]
        whole = os.path.normpath(start) if start and not start.endswith("*") else "."
        if whole == "." or f"{folder}/".startswith(f"{whole}/"):
            return True
    return False


def _old_public_path(name: str, value: str) -> bool:
    return name in PRIVATE_VARS and f"{PUBLIC_DIR}/" in value


def env_path_violations(workflow: str, where: str, env: Any) -> list[Violation]:
    """Invariant 6 for one `env` mapping (workflow or job level)."""
    return [
        Violation(workflow, f"{where}: {name} points at the old public path {PUBLIC_DIR}/; the module lives in {BIBLES.folder}/ since #859")
        for name, value in _mapping(env).items()
        if _old_public_path(str(name), str(value))
    ]


def _pin_violation(workflow: str, job: str, name: str, ref: str) -> Violation | None:
    if PIN_RE.match(ref):
        return None
    return Violation(workflow, f"[{job}] {name}: pin the private modules with `ref: <40-hex commit of {BIBLES.repo}>` (got {ref or 'no ref'}); an unpinned checkout ships whatever was pushed last, to prod too (#859)")


def check_job(workflow: str, job: str, spec: dict[str, Any]) -> list[Violation]:
    """Invariants 3, 4, 6 and the per-checkout half of 5 for one job."""
    steps = [step for step in spec.get("steps") or [] if isinstance(step, dict)]
    violations: list[Violation] = env_path_violations(workflow, f"[{job}] env", spec.get("env"))

    if any(_publishes_release(step) for step in steps):
        for index, step in enumerate(steps):
            checked_out = _private_checkout(step)
            cloned = [private for private in PRIVATE if private.repo in _script(step)]
            for private in [checked_out] if checked_out else _mentioned(step) or cloned:
                violations.append(Violation(workflow, f"[{job}] {_step_name(step, index)}: this job publishes a GitHub Release asset (a public download) and must never check out {private.repo} or read {private.folder}/"))
    there = {private.repo for private in map(_private_checkout, steps) if private}
    for index, step in enumerate(steps):
        if not (_uses(step, "actions/upload-artifact") or str(step.get("uses", "")).startswith("actions/cache")):
            continue
        paths = _text(_with(step).get("path"))
        for private in PRIVATE:
            if private.mark in paths or (private.repo in there and _takes(paths, private.folder)):
                violations.append(Violation(workflow, f"[{job}] {_step_name(step, index)}: takes {private.folder}/ into a workflow artifact or cache, which others can read in a public repo"))

    checked_out_before: set[str] = set()
    for index, step in enumerate(steps):
        name = _step_name(step, index)
        for variable, value in _bible_assignments(step):
            if _old_public_path(variable, value):
                violations.append(Violation(workflow, f"[{job}] {name}: {variable} points at the old public path {PUBLIC_DIR}/; the module lives in {BIBLES.folder}/ since #859"))
        private = _private_checkout(step)
        if private is not None:
            options = _with(step)
            if str(options.get("path", "")).rstrip("/") != private.folder:
                violations.append(Violation(workflow, f"[{job}] {name}: check {private.repo} out into `path: {private.folder}` (the gitignored path every consumer reads)"))
            if options.get("persist-credentials") is not False:
                violations.append(Violation(workflow, f"[{job}] {name}: set `persist-credentials: false` so the deploy key does not stay in the checkout's git config on the shared runner"))
            pin = _pin_violation(workflow, job, name, str(options.get("ref") or "")) if private.pinned else None
            if pin is not None:
                violations.append(pin)
            checked_out_before.add(private.repo)
            continue
        for needed, reason in _needs_private(step):
            if needed.repo not in checked_out_before:
                violations.append(Violation(workflow, f"[{job}] {name}: {reason} but no earlier step checks out {needed.repo} into it (add the '{needed.checkout}' step after the main checkout)"))
    for private in PRIVATE:
        if private.mark in _text(spec.get("env")) and private.repo not in checked_out_before:
            violations.append(Violation(workflow, f"[{job}]: its env reads {private.folder}/ but no step checks out {private.repo}"))
    return violations


def private_checkouts(workflow: str, document: Any) -> list[Checkout]:
    """Every checkout of the Bibles in a workflow, with its `ref`."""
    found: list[Checkout] = []
    if not isinstance(document, dict):
        return found
    for job, spec in _mapping(document.get("jobs")).items():
        for index, step in enumerate(_mapping(spec).get("steps") or []):
            if isinstance(step, dict) and _private_checkout(step) is BIBLES:
                found.append(Checkout(workflow, str(job), _step_name(step, index), str(_with(step).get("ref") or "")))
    return found


def pin_consistency_violations(checkouts: list[Checkout]) -> list[Violation]:
    """Invariant 5, cross-workflow half: one pin for every checkout."""
    pins = sorted({checkout.ref for checkout in checkouts if PIN_RE.match(checkout.ref)})
    if len(pins) <= 1:
        return []
    return [
        Violation(checkout.workflow, f"[{checkout.job}] {checkout.step}: pins {BIBLES.repo} at {checkout.ref}, but the workflows use {len(pins)} different pins ({', '.join(pins)}); bump every checkout to the same commit in one commit (#859)")
        for checkout in checkouts
        if PIN_RE.match(checkout.ref)
    ]


def check_workflow(path: str, document: Any) -> list[Violation]:
    if not isinstance(document, dict):
        return []
    violations = env_path_violations(path, "workflow env", document.get("env"))
    for job, spec in _mapping(document.get("jobs")).items():
        if isinstance(spec, dict):
            violations.extend(check_job(path, str(job), spec))
    return violations


def workflow_paths(root: str) -> list[str]:
    paths: set[str] = set()
    for pattern in WORKFLOW_GLOBS:
        paths.update(glob.glob(os.path.join(root, ".github", "workflows", pattern)))
    return sorted(paths)


def check_repository(root: str) -> list[Violation]:
    violations = public_dir_violations(tracked_files(root, PUBLIC_DIR))
    violations.extend(song_violations(root, tracked_files(root, ".")))
    for private in PRIVATE:
        violations.extend(private_dir_violations(tracked_files(root, private.folder)))
    checkouts: list[Checkout] = []
    for path in workflow_paths(root):
        with open(path, encoding="utf-8") as handle:
            document = yaml.safe_load(handle)
        relative = os.path.relpath(path, root)
        violations.extend(check_workflow(relative, document))
        checkouts.extend(private_checkouts(relative, document))
    violations.extend(pin_consistency_violations(checkouts))
    return violations


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", default=".", help="repository root (default: the current directory)")
    args = parser.parse_args(argv)
    violations = check_repository(args.root)
    for violation in violations:
        print(violation.render())
    if violations:
        print(f"{len(violations)} violation(s): files that may not be public", file=sys.stderr)
        return 1
    print(f"public data OK: {PUBLIC_DIR}/ holds only {', '.join(sorted(PUBLIC_MODULES))}, no church song is tracked, and nothing private is published")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
