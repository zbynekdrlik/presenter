#!/usr/bin/env python3
"""Does a page take its colours, sizes of text and corners by name (#1142)?

The names are wstack's (`wstack-look`) and those of `styles/theme.css`. While a size
could be written by hand, 13, 13.5, 14 and 14.5 px stood side by side, and there were
22 of them. So in the sheets of the pages:

- a colour stands only where it is given a name (`--pin: #fb923c`);
- so does a size of text and a corner in `px` or another fixed unit. A text that
  follows the window (`clamp(14px, 4vw, 24px)`) or the text beside it (`0.8em`) is
  free, and so is a corner that follows its box (`50%`);
- a name `--text-…` or `--round-…` is one that wstack has: with another one the
  browser says nothing and takes the size of what is around. Its value is wstack's
  too, or its own parts would change with the page.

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

# The colours that CSS knows by a word. `transparent` and `currentcolor` are none.
WORDS = """
aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown
burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan
darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid
darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet
deeppink deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro
ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki
lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow
lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray
lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine
mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise
mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab
orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru
pink plum powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown
seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen steelblue tan
teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen
""".split()

COMMENT = re.compile(r"/\*.*?\*/", re.DOTALL)
# `property: value`, after a `{`, a `;` or a `}`.
SAYS = re.compile(r"(?<=[{;}])\s*(--[\w-]+|[a-z-]+)\s*:\s*([^;{}]+)(?=[;}])", re.IGNORECASE)
# Texts and addresses: `url(#fade)` is no colour.
QUOTED = re.compile(r"""url\([^)]*\)|"[^"]*"|'[^']*'""", re.IGNORECASE)
COLOUR = re.compile(
    rf"#[0-9a-f]{{3,8}}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(|(?<![\w-])(?:{'|'.join(WORDS)})(?![\w-])",
    re.IGNORECASE,
)
LENGTH = re.compile(r"(?<![\w.-])\d*\.?\d+(?:px|rem|pt|pc|cm|mm|in|q)\b", re.IGNORECASE)
WORD_SIZE = re.compile(r"(?<![\w-])(?:xx?-small|small|medium|large|x{1,3}-large)(?![\w-])", re.IGNORECASE)
FOLLOWS = re.compile(r"\bclamp\(.*\d(?:vw|vh|vmin|vmax)\b", re.IGNORECASE)
CORNER = re.compile(r"(?:-\w+-)?border-(?:[a-z-]+-)?radius")
NAMED = re.compile(r"var\(\s*(--(?:text|round)-[\w-]+)", re.IGNORECASE)


def is_by_hand(what: str, value: str) -> bool:
    """Is this a size of text or a corner that is said by a number?"""
    if CORNER.fullmatch(what):
        return bool(LENGTH.search(value))
    if what not in ("font", "font-size"):
        return False
    # Of `font` only what stands before the height of the line.
    size = value.split("/")[0]
    return bool(WORD_SIZE.search(size) or LENGTH.search(size)) and not FOLLOWS.search(size)


def by_hand(css: str) -> list:
    """What the sheet writes by hand: (line, what)."""
    code = COMMENT.sub(lambda comment: "\n" * comment.group().count("\n"), css)
    found = []
    for says in SAYS.finditer(code):
        what, value = says.group(1), " ".join(says.group(2).split())
        line = code.count("\n", 0, says.start(1)) + 1
        wrong = [f"{name} is not a name of wstack-look" for name in NAMED.findall(value) if name not in NAMES]
        if what in NAMES:
            wrong.append(f"wstack-look says what {what} is, not a page")
        if not what.startswith("--"):
            if COLOUR.search(QUOTED.sub("", value)):
                wrong.append(f"a colour without a name, `{what}: {value}`")
            if is_by_hand(what.lower(), QUOTED.sub("", value)):
                wrong.append(f"a size without a name, `{what}: {value}`")
        found += [(line, one) for one in wrong]
    return found


def main() -> int:
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    sheets = [sheet for place in SHEETS for sheet in sorted((root / place).glob("*.css"))]
    if not sheets:
        print("check_ui_names: no style sheet found", file=sys.stderr)
        return 1
    sheets = [sheet for sheet in sheets if sheet.name not in SCREENS]
    found = [
        f"{sheet.relative_to(root)}:{line}: {what}"
        for sheet in sheets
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
