#!/usr/bin/env python3
"""Does every program of the interface have the style sheets it needs (#1142)?

A program carries only the sheets `programs.json` lists for it, and one left out
shows up as an ugly page and nowhere else. The class names a page can set are
texts in its .wasm, after the linker threw away what the program does not reach.
So for every program:

- a sheet that styles a class of the program is listed, unless a listed one styles
  that class too;
- a listed sheet styles at least one class of the program, or defines a variable
  that another listed one uses (else it is a download for nothing);
- a rule for bare elements (`input`, `html`) stands in `base`: it is meant for
  every page, and elsewhere only some programs would have it;
- a variable (`--x`) and an animation that a listed sheet uses, and some sheet
  defines, is defined in a listed one.

Only names of several words count (`stage__current-slide`, `scene-name`): `empty`
or `stage` are also words of other texts. `base` is every program's.

And for all sheets together: a class, a `data-role` and a variable that nothing
names any more is a leftover of an older page, and goes away with it. A name put
together at run time (`format!("row__dot--{state}")`) is known by its beginning.

Usage: check_ui_styles.py <crates/presenter-ui> <dist dir>
"""

import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).parent))

from ui_programs import programs  # noqa: E402

COMMENT = re.compile(r"/\*.*?\*/", re.DOTALL)
CLASS = re.compile(r"\.([A-Za-z_]\w*(?:__|-)[\w-]*)")

# Classes of one program that are a `data-role` in another one, or the end of one.
ROLES = {"sermon-bar", "slide-main", "stream-element", "stream-scene"}
# Classes of wstack's parts: the program brings their sheet itself (`state/theme.rs`),
# ours only say more about one of them.
PARTS = "ws-"

WORD = re.compile(r"-?[A-Za-z_][\w-]*")
ANY_CLASS = re.compile(r"\.(-?[A-Za-z_][\w-]*)")
ROLE = re.compile(r"\[data-role=\"?([\w-]+)\"?\]")
# What the pages' own libraries set: the map of the study.
LIBRARIES = (PARTS, "maplibregl")

# What stands before a `{`, without `@media …`, and a selector of element names alone.
HEAD = re.compile(r"(?:^|(?<=[{};]))\s*([^@{};][^{};]*)\{")
BARE = re.compile(r":root|\*|[a-z][a-z0-9]*(?:[\s>+~]+[a-z][a-z0-9]*)*(?::[a-z-]+)?")


class Sheet:
    """What one style sheet defines and uses."""

    def __init__(self, css: str):
        code = COMMENT.sub("", css)
        heads = re.sub(r"\{[^{}]*\}", "{}", code)
        self.classes = {name for name in CLASS.findall(heads) if not name.startswith(PARTS)}
        flat = re.sub(r"\([^()]*\)", "", re.sub(r"\([^()]*\)", "", code))  # `:is(a, b)`, also one in another
        heads = [head for head in HEAD.findall(flat) if not head.lstrip().startswith("@")]
        selectors = [part.strip() for head in heads for part in head.split(",")]
        self.all_classes = set(ANY_CLASS.findall(re.sub(r"\[[^\]]*\]", "", ",".join(selectors + heads))))
        self.roles = set(ROLE.findall(code))
        self.bare = sorted({s for s in selectors if BARE.fullmatch(s) and s not in ("from", "to")})
        self.defines = set(re.findall(r"(?<![\w-])(--[\w-]+)\s*:", code))
        self.uses = set(re.findall(r"var\(\s*(--[\w-]+)", code))
        self.keyframes = set(re.findall(r"@keyframes\s+([\w-]+)", code))
        named = re.findall(r"animation(?:-name)?\s*:\s*([^;}]+)", code)
        self.animations = {word for value in named for word in re.findall(r"[A-Za-z][\w-]*", value)}


def has_class(program: bytes, name: str) -> bool:
    """`name` stands in the program's texts, also glued to another text (the
    linker puts them side by side), but not as the beginning of a longer name."""
    wanted = name.encode()
    at = program.find(wanted)
    while at >= 0:
        after = program[at + len(wanted) : at + len(wanted) + 1]
        if after not in (b"_", b"-"):
            return True
        at = program.find(wanted, at + 1)
    return False


def lends(name: str, listed: list, sheets: dict) -> bool:
    """Does the sheet define a variable that another listed one uses and none of them has?"""
    others = [sheets[one] for one in listed if one != name]
    wanted = set().union(*(sheet.uses for sheet in others)) - set().union(*(sheet.defines for sheet in others))
    return bool(sheets[name].defines & wanted)


def problems(program: str, wasm: bytes, listed: list, sheets: dict) -> list:
    found = []
    for name, sheet in sheets.items():
        if name == "base":
            continue
        if sheet.bare and name in listed:
            found.append(f"{program}: {name}.css styles bare {', '.join(sheet.bare)}, which belongs in base.css")
        if not sheet.classes:
            continue
        hits = sorted(cls for cls in sheet.classes if has_class(wasm, cls))
        styled = ROLES.union(*(sheets[one].classes for one in listed))
        missing = [cls for cls in hits if cls not in styled]
        if missing and name not in listed:
            found.append(f"{program}: {name}.css is not listed, but the program sets {', '.join(missing[:5])}")
        if not hits and name in listed and not lends(name, listed, sheets):
            found.append(f"{program}: {name}.css is listed, but the program sets none of its classes")
    for what, uses, defines in (("variable", "uses", "defines"), ("animation", "animations", "keyframes")):
        everywhere = set().union(*(getattr(sheet, defines) for sheet in sheets.values()))
        here = set().union(*(getattr(sheets[name], defines) for name in listed))
        needed = set().union(*(getattr(sheets[name], uses) for name in listed))
        for name in sorted((needed & everywhere) - here):
            found.append(f"{program}: the {what} {name} is defined only in a sheet that is not listed")
    return found


def leftovers(sheets: dict, source: str) -> list:
    """What the sheets carry and nothing names: not the source, and for a variable no sheet either."""
    words = set(WORD.findall(source)) | set(re.findall(r"--[\w-]+", source))
    # Only a state may be put together: `block__part--{state}`. Any other class is written whole.
    beginnings = set(re.findall(r"\b([a-z][\w-]*__[\w-]*--)\{", source))
    used = set().union(*(sheet.uses for sheet in sheets.values()))

    def named(name: str) -> bool:
        return name in words or any(name.startswith(beginning) for beginning in beginnings)

    found = []
    for sheet, holds in sheets.items():
        old = [f".{name}" for name in holds.all_classes if not name.startswith(LIBRARIES) and not named(name)]
        old += [f'[data-role="{name}"]' for name in holds.roles if not named(name)]
        found += [f"{sheet}.css styles {name}, which nothing names" for name in sorted(old)]
        unused = sorted(name for name in holds.defines - used if name not in words)
        found += [f"{sheet}.css defines {name}, which nothing uses" for name in unused]
    return found


def sheets_of(ui: pathlib.Path) -> dict:
    return {path.stem: Sheet(path.read_text(encoding="utf-8")) for path in sorted((ui / "styles").glob("*.css"))}


def sources_of(ui: pathlib.Path) -> str:
    """The pages, and the server, which writes some of them itself."""
    rust = [*(ui / "src").rglob("*.rs"), *(ui.parent / "presenter-server" / "src").rglob("*.rs")]
    pages = [path for path in sorted(rust) if not path.name.endswith("tests.rs") and "tests" not in path.parts]
    return "\n".join(path.read_text(encoding="utf-8") for path in [ui / "page.html", *pages])


def main(argv: list) -> int:
    if len(argv) != 2:
        raise SystemExit("usage: check_ui_styles.py <crates/presenter-ui> <dist dir>")
    ui, dist = map(pathlib.Path, argv)
    sheets = sheets_of(ui)
    found = leftovers(sheets, sources_of(ui))
    for program, listed in programs(ui).items():
        wasm = sorted(dist.glob(f"{program}-*.wasm"))
        if len(wasm) != 1:
            raise SystemExit(f"expected one {program}-*.wasm in {dist}, found {len(wasm)}")
        found += problems(program, wasm[0].read_bytes(), listed, sheets)
    for line in found:
        print(f"ERROR: {line}", file=sys.stderr)
    if not found:
        print("every program has the style sheets it needs, and nothing is left over in them")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
