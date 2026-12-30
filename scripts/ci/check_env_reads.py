#!/usr/bin/env python3
"""The server and its parts read the process environment in one file, ``Env``'s own.

Every part gets its settings from an ``Env``. A second read is a setting that
``ServerConfig`` does not know, with its own idea of an empty or a wrong value,
and a test that changes the environment changes it for the tests beside it too.

``EXCEPTIONS`` names the reads that cannot go through it. One that is no longer
used is a problem as well, so the list never allows more than the code needs.

Every variable the server names stands in ``docs/configuration.md``: the person
who sets up a site has only that page.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
PARTS = (
    "presenter-ai",
    "presenter-cameras",
    "presenter-graphics",
    "presenter-kit",
    "presenter-library",
    "presenter-listen",
    "presenter-program",
    "presenter-scripture",
    "presenter-sermons",
    "presenter-server",
    "presenter-study",
)
PAGE = "docs/configuration.md"
READER = "presenter-kit/src/env.rs"

BEFORE_THE_LOG = "the log takes it from the environment, so it is set before anything else"
ONCE = "the program makes its one snapshot here"

# (file, what it may name) -> why.
EXCEPTIONS = {
    ("presenter-server/src/main.rs", '"RUST_LOG"'): BEFORE_THE_LOG,
    ("presenter-server/src/main.rs", "of_process"): ONCE,
    ("presenter-server/src/bin/ai_eval/main.rs", '"RUST_LOG"'): BEFORE_THE_LOG,
    ("presenter-server/src/bin/ai_eval/main.rs", "of_process"): ONCE,
    ("presenter-server/src/panic_policy.rs", "VAR"): "a test runs itself again in a child process and tells it so",
    ("presenter-server/src/recordings/text.rs", "RECORD"): "the person who runs the tests asks for new recordings",
}

# No setting of a running server -> why.
NOT_SETTINGS = {
    "PRESENTER_BUILD_CHANNEL": "the build puts it into the binary",
    "PRESENTER_PANIC_POLICY_CHILD": "a test tells its own child process",
    "PRESENTER_RECORD": "the person who runs the tests asks for new recordings",
}

NAME = re.compile(r'"(PRESENTER_[A-Z0-9_]+)"')
COMMENT = re.compile(r"^[ \t]*//.*$", re.MULTILINE)
FUNCTIONS = r"(?:vars?|vars?_os|set_var|remove_var)\b"
READ = re.compile(
    rf"""\benv::{FUNCTIONS}(?:\(\s*("?\w+"?))?  # env::var("NAME"), use std::env::var
    | \benv::\{{[^}}]*\b{FUNCTIONS}             # use std::env::{{self, var}}
    | \benv::\*
    | \bstd::env\s+as\b
    | \bEnv::(of_process)\b
    """,
    re.VERBOSE,
)


def problems(files: dict) -> list:
    """One line per read outside the reader; `files` maps a path to its text."""
    found, used = [], set()
    for path, text in sorted(files.items()):
        if path == READER:
            continue
        text = COMMENT.sub("", text)
        for read in READ.finditer(text):
            exception = (path, read.group(1) or read.group(2))
            if exception in EXCEPTIONS:
                used.add(exception)
                continue
            line = text.count("\n", 0, read.start()) + 1
            found.append(f"{path}:{line}: `{read.group(0).strip()}` reads the environment")
    for path, name in sorted(EXCEPTIONS.keys() - used):
        found.append(f"{path}: the exception for {name} is no longer used, remove it")
    return found


def undocumented(files: dict, page: str) -> list:
    """One line per variable the server names and the page does not."""
    named = {}
    for path, text in sorted(files.items()):
        for name in NAME.findall(COMMENT.sub("", text)):
            named.setdefault(name, path)
    known = set(re.findall(r"`(\w+)`", page)) | NOT_SETTINGS.keys()
    return [
        f"{path}: {name} is not described in {PAGE}"
        for name, path in sorted(named.items())
        if name not in known
    ]


def main() -> int:
    files = {
        path.relative_to(CRATES).as_posix(): path.read_text(encoding="utf-8")
        for part in PARTS
        for path in (CRATES / part / "src").rglob("*.rs")
    }
    missing = undocumented(files, (ROOT / PAGE).read_text(encoding="utf-8"))
    found = problems(files)
    for line in found + missing:
        print(f"ERROR: {line}", file=sys.stderr)
    if found:
        print(
            "Take the value from the `Env` in the part's `read(env)` (crates/presenter-server/src/"
            "config/mod.rs); a test makes its own with `Env::of(&[(name, value)])`.",
            file=sys.stderr,
        )
    if found or missing:
        return 1
    print(f"OK: only {READER} and {len(EXCEPTIONS)} named exceptions read the environment")
    return 0


if __name__ == "__main__":
    sys.exit(main())
