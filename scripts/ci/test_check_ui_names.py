"""What `check_ui_names.py` finds and what it lets be."""

import pathlib
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).parent))

import check_ui_names  # noqa: E402
from check_ui_names import by_hand  # noqa: E402


def words(css: str) -> list:
    return [what for _, what in by_hand(css)]


class ByHand(unittest.TestCase):
    def test_a_size_and_a_corner_need_a_name(self):
        for says in ("font-size: 13.5px", "font-size: 0.9rem", "font: 600 14px/20px var(--ui)",
                     "font-size: calc(15px * var(--scale, 1))", "border-radius: 10px",
                     "border-radius: 0 0 14px 14px", "border-top-left-radius: 8px",
                     "font-size: 18px !important", "FONT-SIZE: 13PX", "font-size: 1cm", "font-size: 0.2in",
                     "font-size: small", "font: x-large/1.2 var(--ui)", "font-size: calc(13px + 0vw)",
                     "border-radius: 1vw 10px", "-webkit-border-radius: 8px"):
            self.assertEqual(words(f".a {{ {says}; }}"), [f"a size without a name, `{says}`"])

    def test_a_named_size_and_one_that_follows_something_are_free(self):
        for says in ("font-size: var(--text-note)", "font: 600 var(--text-base)/20px var(--ui)",
                     "font-size: calc(var(--text-read) * var(--scale, 1))", "font-size: 0.8em",
                     "font-size: clamp(14px, calc(4.1vw / var(--in-row)), 24px)", "font: inherit",
                     "border-radius: 50%", "border-radius: 0", "font: small-caps 600 var(--text-note)/1.2 var(--ui)", "border-radius: inherit",
                     "--clock: 104px", "height: 44px", "border: 1px solid var(--line)"):
            self.assertEqual(words(f".a {{ {says}; }}"), [])

    def test_a_colour_stands_only_where_it_gets_its_name(self):
        for says in ("color: #fff", "background: rgba(0, 0, 0, 0.35)", "border: 1px solid #222d40",
                     "box-shadow: 0 0 0 2px hsl(0, 0%, 100%)", "color: RGB(0 0 0)", "color: white",
                     "border-top: 1px solid Red", "background: oklch(0.7 0.1 200)", "color: hwb(90 10% 10%)",
                     "background: color-mix(in srgb, white 20%, transparent)"):
            self.assertEqual(words(f".a {{ {says}; }}"), [f"a colour without a name, `{says}`"])
        self.assertEqual(words(".a { --pin: #fb923c; color: var(--pin); fill: currentColor; }"), [])
        for says in ("color: var(--red)", "animation: tan-line 1s", "mask: url(#fade)", "content: '#123 red'",
                     "background: color-mix(in srgb, var(--line) 20%, transparent)"):
            self.assertEqual(words(f".a {{ {says}; }}"), [])

    def test_a_name_that_wstack_does_not_have_is_an_error(self):
        self.assertEqual(words(".a { font-size: var(--text-small); }"),
                         ["--text-small is not a name of wstack-look"])
        self.assertEqual(words(".a { --mine: var(--round-big); }"),
                         ["--round-big is not a name of wstack-look"])

    def test_the_value_of_a_name_is_wstacks(self):
        self.assertEqual(words(":root { --text-base: 15px; }"), ["wstack-look says what --text-base is, not a page"])

    def test_the_line_is_the_one_of_the_sheet_and_a_comment_says_nothing(self):
        css = "/* 13px\n #fff */\n@media (max-width: 900px) {\n  .a,\n  .b:hover {\n    color: inherit;\n    font-size: 13px\n  }\n}\n"
        self.assertEqual(by_hand(css), [(7, "a size without a name, `font-size: 13px`")])

    def test_every_rule_of_a_sheet_is_read(self):
        css = "#main { color: #fff } .b { font-size: 1px; } @media print { .c { border-radius: 2px } }"
        self.assertEqual(len(by_hand(css)), 3)


class Main(unittest.TestCase):
    def run_in(self, sheets: dict) -> int:
        with tempfile.TemporaryDirectory() as root:
            for name, css in sheets.items():
                sheet = pathlib.Path(root) / name
                sheet.parent.mkdir(parents=True, exist_ok=True)
                sheet.write_text(css, encoding="utf-8")
            with mock.patch.object(sys, "argv", ["check", root]):
                return check_ui_names.main()

    def test_pages_are_checked_and_screens_are_not(self):
        ui, server = check_ui_names.SHEETS
        bad = ".a { font-size: 13px; }"
        self.assertEqual(self.run_in({f"{ui}/songs.css": bad}), 1)
        self.assertEqual(self.run_in({f"{ui}/songs.css": "", f"{server}/home.css": bad}), 1)
        self.assertEqual(self.run_in({f"{ui}/songs.css": "", f"{ui}/stage.css": bad}), 0)

    def test_no_sheet_at_all_is_a_failure(self):
        self.assertEqual(self.run_in({}), 1)

    def test_the_pages_of_this_repository_take_everything_by_name(self):
        root = pathlib.Path(__file__).resolve().parents[2]
        with mock.patch.object(sys, "argv", ["check", str(root)]):
            self.assertEqual(check_ui_names.main(), 0)


if __name__ == "__main__":
    unittest.main()
