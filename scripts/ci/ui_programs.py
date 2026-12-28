#!/usr/bin/env python3
"""The interface's programs and the page each one starts from (#1142).

`crates/presenter-ui/programs.json` lists every program (`src/bin/<name>.rs`)
with its style sheets in their order. This writes `.build/pages/<name>.html` for
Trunk from the one `page.html` and prints the names.

Usage: ui_programs.py <crates/presenter-ui>
"""

import json
import pathlib
import sys

STYLE = '<link data-trunk rel="css" href="../../styles/{}.css" />'


def programs(ui: pathlib.Path) -> dict:
    """{program: [sheet, …]}; a program without its file, or a sheet nobody lists, is a mistake."""
    listed = json.loads((ui / "programs.json").read_text(encoding="utf-8"))
    built = {path.stem for path in (ui / "src" / "bin").glob("*.rs")}
    if set(listed) != built:
        raise SystemExit(f"programs.json and src/bin differ: {sorted(set(listed) ^ built)}")
    sheets = {path.stem for path in (ui / "styles").glob("*.css")}
    used = {sheet for one in listed.values() for sheet in one}
    if used != sheets:
        raise SystemExit(f"programs.json and styles/ differ: {sorted(used ^ sheets)}")
    return listed


def page(template: str, program: str, sheets: list) -> str:
    for mark in ("{{styles}}", "{{program}}"):
        if template.count(mark) != 1:
            raise SystemExit(f"page.html must have {mark} exactly once")
    styles = "\n    ".join(STYLE.format(sheet) for sheet in sheets)
    return template.replace("{{styles}}", styles).replace("{{program}}", program)


def main(argv: list) -> int:
    if len(argv) != 1:
        raise SystemExit("usage: ui_programs.py <crates/presenter-ui>")
    ui = pathlib.Path(argv[0])
    template = (ui / "page.html").read_text(encoding="utf-8")
    pages = ui / ".build" / "pages"
    pages.mkdir(parents=True, exist_ok=True)
    for program, sheets in programs(ui).items():
        (pages / f"{program}.html").write_text(page(template, program, sheets), encoding="utf-8")
        print(program)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
