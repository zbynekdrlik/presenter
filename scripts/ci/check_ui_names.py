#!/usr/bin/env python3
"""Does a page take its colours, sizes of text and corners by name (#1142)?

The names are wstack's (`wstack-look`) and those of `styles/theme.css`. While a size
could be written by hand, 13, 13.5, 14 and 14.5 px stood side by side, and there were
22 of them. So in the sheets of the pages:

- a colour stands only where it is given a name (`--pin: #fb923c`);
- so does a size of text and a corner in `px` or `rem`. One that follows the window
  (`clamp(14px, 4vw, 24px)`), the text beside it (`0.8em`) or the box (`50%`) is free;
- a name `--text-…` or `--round-…` is one that wstack has: with another one the
  browser says nothing and takes the size of what is around.

The displays on the stage and the pictures of the stream are not pages: they are drawn
for one place, in parts of the screen.

Usage: check_ui_names.py [repository]
"""

import pathlib
import re
import sys

SHEETS = ("crates/presenter-ui/styles", "crates/presenter-server/src/ui/styles")
SCREENS = {"stage.css", "stage_ambient.css", "stream_output.css"}
NAMES = {f"--text-{name}" for name in ("tiny", "note", "base", "read", "head", "big")}
NAMES |= {f"--round-{name}" for name in ("mark", "key", "panel", "sheet")}

COMMENT = re.compile(r"/\*.*?\*/", re.DOTALL)
# `property: value`, after a `{`, a `;` or a `}`.
SAYS = re.compile(r"(?<=[{;}])\s*(--[\w-]+|[a-z-]+)\s*:\s*([^;{}]+)(?=[;}])")
COLOUR = re.compile(r"#[0-9a-fA-F]{3,8}\b|\b(?:rgb|hsl)a?\(")
LENGTH = re.compile(r"(?<![\w.-])\d*\.?\d+(?:px|rem|pt)\b")
WINDOW = re.compile(r"\d(?:vw|vh|vmin|vmax)\b")
NAMED = re.compile(r"var\(\s*(--(?:text|round)-[\w-]+)")


def by_hand(css: str) -> list:
    """What the sheet writes by hand: (line, what)."""
    code = COMMENT.sub(lambda comment: "\n" * comment.group().count("\n"), css)
    found = []
    for says in SAYS.finditer(code):
        what, value = says.group(1), " ".join(says.group(2).split())
        line = code.count("\n", 0, says.start(1)) + 1
        wrong = [f"{name} is not a name of wstack-look" for name in NAMED.findall(value) if name not in NAMES]
        if not what.startswith("--"):
            if COLOUR.search(value):
                wrong.append(f"a colour without a name, `{what}: {value}`")
            # Of `font` only what stands before the height of the line.
            size = value.split("/")[0] if what == "font" else value
            is_size = what in ("font", "font-size") or re.fullmatch(r"border-(?:[a-z-]+-)?radius", what)
            if is_size and LENGTH.search(size) and not WINDOW.search(size):
                wrong.append(f"a size without a name, `{what}: {value}`")
        found += [(line, one) for one in wrong]
    return found


def main() -> int:
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    sheets = [sheet for place in SHEETS for sheet in sorted((root / place).glob("*.css"))]
    if not sheets:
        print("check_ui_names: no style sheet found", file=sys.stderr)
        return 1
    found = [
        f"{sheet.relative_to(root)}:{line}: {what}"
        for sheet in sheets
        if sheet.name not in SCREENS
        for line, what in by_hand(sheet.read_text(encoding="utf-8"))
    ]
    if found:
        print("\n".join(found), file=sys.stderr)
        print("Take a name of wstack-look (its README) or of styles/theme.css.", file=sys.stderr)
        return 1
    print(f"check_ui_names: {len(sheets)} style sheets take their colours and sizes by name")
    return 0


if __name__ == "__main__":
    sys.exit(main())
