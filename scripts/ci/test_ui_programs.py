"""Unit tests for ui_programs.py and check_ui_styles.py (#1142)."""

import json
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))

import check_ui_styles  # noqa: E402
import ui_programs  # noqa: E402
from check_ui_styles import Sheet, has_class, leftovers, problems  # noqa: E402

UI = pathlib.Path(__file__).resolve().parents[2] / "crates" / "presenter-ui"
TEMPLATE = "<head>\n    {{styles}}\n    <link data-bin=\"{{program}}\"/>\n</head>"


def interface(root: str, listed: dict, bins: list, sheets: dict) -> pathlib.Path:
    ui = pathlib.Path(root)
    (ui / "src" / "bin").mkdir(parents=True)
    (ui / "styles").mkdir()
    (ui / "programs.json").write_text(json.dumps(listed), encoding="utf-8")
    (ui / "page.html").write_text(TEMPLATE, encoding="utf-8")
    for name in bins:
        (ui / "src" / "bin" / f"{name}.rs").write_text("fn main() {}", encoding="utf-8")
    for name, css in sheets.items():
        (ui / "styles" / f"{name}.css").write_text(css, encoding="utf-8")
    return ui


class ProgramsTests(unittest.TestCase):
    def test_the_repository_lists_every_program_and_every_sheet(self):
        listed = ui_programs.programs(UI)
        self.assertTrue(all(sheets[0] == "base" for sheets in listed.values()), listed)
        page = ui_programs.page((UI / "page.html").read_text(encoding="utf-8"), "tablet", listed["tablet"])
        self.assertIn('data-bin="tablet"', page)
        self.assertNotIn("{{", page)

    def test_the_page_names_the_sheets_in_their_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            ui = interface(tmp, {"tablet": ["b", "a"]}, ["tablet"], {"a": "", "b": ""})
            self.assertEqual(ui_programs.main([tmp]), 0)
            page = (ui / ".build" / "pages" / "tablet.html").read_text(encoding="utf-8")
            self.assertLess(page.index("styles/b.css"), page.index("styles/a.css"))

    def test_a_forgotten_program_or_sheet_fails(self):
        for listed, bins, sheets in (
            ({"tablet": ["a"]}, ["tablet", "study"], {"a": ""}),
            ({"tablet": ["a"], "study": ["a"]}, ["tablet"], {"a": ""}),
            ({"tablet": ["a"]}, ["tablet"], {"a": "", "b": ""}),
            ({"tablet": ["a", "b"]}, ["tablet"], {"a": ""}),
        ):
            with tempfile.TemporaryDirectory() as tmp, self.assertRaises(SystemExit):
                ui_programs.programs(interface(tmp, listed, bins, sheets))


class StylesTests(unittest.TestCase):
    SHEETS = {
        "base": Sheet(":root{--ink:#fff}"),
        "stage": Sheet(".stage__line{color:var(--ink)}"),
        "tablet": Sheet(".tablet__row{color:var(--gap)} .tablet__row--on{animation:turn 1s}"),
        "study": Sheet(".study__verse{--gap:1px} @keyframes turn{from{top:0}}"),
    }

    def test_a_class_counts_glued_to_other_texts_but_not_as_the_start_of_a_longer_one(self):
        self.assertTrue(has_class(b"abcstage__lineclass", "stage__line"))
        self.assertFalse(has_class(b"stage__line-top stage__line_x", "stage__line"))
        self.assertTrue(has_class(b"stage__line-top stage__line", "stage__line"))

    def test_a_sheet_left_out_and_a_sheet_for_nothing_are_told(self):
        wasm = b"..stage__line.."
        self.assertEqual(problems("display", wasm, ["base", "stage"], self.SHEETS), [])
        self.assertIn("stage.css is not listed", problems("display", wasm, ["base"], self.SHEETS)[0])
        extra = problems("display", wasm + b"study__verse", ["base", "stage", "study", "tablet"], self.SHEETS)
        self.assertEqual(len(extra), 1)
        self.assertIn("tablet.css is listed, but", extra[0])

    def test_a_plain_name_counts_unless_a_listed_sheet_styles_it_too(self):
        sheets = {
            "base": Sheet(""),
            "controls": Sheet(".ui-button{} .is-active{}"),
            "guest": Sheet(".guest-line{} .is-active{} .empty{}"),
            "study": Sheet(".sermon-bar{} .is-active{}"),
        }
        self.assertEqual(sheets["guest"].classes, {"guest-line", "is-active"})
        found = problems("listen", b"guest-line ui-button is-active", ["base", "guest"], sheets)
        self.assertEqual(found, ["listen: controls.css is not listed, but the program sets ui-button"])
        self.assertEqual(problems("listen", b"guest-line is-active", ["base", "guest"], sheets), [])
        # In another program it is a `data-role`.
        self.assertEqual(problems("listen", b"guest-line sermon-bar", ["base", "guest"], sheets), [])

    def test_a_part_of_wstack_asks_for_no_sheet_of_ours(self):
        sheets = {"base": Sheet("html {}"), "songs": Sheet(".song-title {} .ws-button.song-key {}")}
        self.assertEqual(problems("settings", b"\0ws-button\0", ["base"], sheets), [])
        self.assertEqual(len(problems("operator", b"\0song-key\0", ["base"], sheets)), 1)

    def test_a_rule_for_bare_elements_belongs_in_base(self):
        css = "@media (pointer: coarse){ input, select { font-size: 16px } .stage__line input {} } @keyframes a{from{} to{}}"
        self.assertEqual(Sheet(css).bare, ["input", "select"])
        self.assertEqual(Sheet("body.stage .stage__line{} :where(.stage__line) :is(input, select){}").bare, [])
        # A list of screens is no selector.
        self.assertEqual(Sheet(".a{}\n@media (max-height: 1px), (width: 1px) and (height: 1px) { .b {} }").bare, [])
        sheets = {"base": Sheet(css), "stage": Sheet(css)}
        found = problems("display", b"stage__line", ["base", "stage"], sheets)
        self.assertEqual(found, ["display: stage.css styles bare input, select, which belongs in base.css"])

    def test_a_variable_and_an_animation_of_another_sheet_are_told(self):
        found = problems("tablet", b"tablet__row", ["base", "tablet"], self.SHEETS)
        self.assertEqual(len(found), 2, found)
        self.assertIn("--gap", found[0])
        self.assertIn("turn", found[1])

    def test_a_sheet_that_only_lends_its_variables_is_not_for_nothing(self):
        sheets = {
            "base": Sheet(":root{--ink:#fff}"),
            "theme": Sheet("[data-theme]{--ink:#eee;--ground:#000} .tap-shield{top:0}"),
            "tablet": Sheet(".tablet__row{color:var(--ground)}"),
            "display": Sheet(".stage__line{color:var(--ink)}"),
        }
        self.assertEqual(problems("tablet", b"tablet__row", ["base", "theme", "tablet"], sheets), [])
        # `--ink` is in base too: for that alone nobody needs the theme.
        found = problems("display", b"stage__line", ["base", "theme", "display"], sheets)
        self.assertEqual(found, ["display: theme.css is listed, but the program sets none of its classes"])

    def test_the_end_of_a_class_is_no_variable(self):
        self.assertEqual(Sheet(".study__row--ok::before{} .study__row--ok:hover{}").defines, set())
        self.assertEqual(Sheet(".study__row{--ok:#0f0;--gap : 1px}").defines, {"--ok", "--gap"})

    def test_a_brace_or_a_class_in_a_comment_is_no_class(self):
        self.assertEqual(Sheet("/* .old__name { */ .new__name{}").classes, {"new__name"})

    def test_what_nobody_names_is_a_leftover(self):
        source = 'view! { <p class="row" data-role="row-open" style:--wide=w></p> } format!("row__dot--{state} ")'
        named = {"a": Sheet('.row{} [data-role="row-open"]{--wide:1px} .row__dot--on{color:var(--ink)} .ws-row{}')}
        self.assertEqual(leftovers({**named, "b": Sheet(":root{--ink:#fff}")}, source), [])
        old = {"a": Sheet('.rows{--ink:#fff} [data-role="row-shut"]{} .row__dots--on{}')}
        self.assertEqual(
            leftovers(old, source),
            [
                "a.css styles .row__dots--on, which nothing names",
                "a.css styles .rows, which nothing names",
                'a.css styles [data-role="row-shut"], which nothing names',
                "a.css defines --ink, which nothing uses",
            ],
        )

    def test_a_class_is_put_together_only_for_a_state(self):
        # A name in a log or an address made of a word and a number names no class.
        source = 'log!("slide-{id}"); format!("/stage-{n}"); format!("scene{n}"); format!("card__dot--{state}")'
        sheets = {"a": Sheet(".slide-gone{} .stage-gone{} .scene-gone{} .card__line--gone{} .card__dot--on{}")}
        self.assertEqual(
            leftovers(sheets, source),
            [
                f"a.css styles .{name}, which nothing names"
                for name in ("card__line--gone", "scene-gone", "slide-gone", "stage-gone")
            ],
        )

    def test_the_repository_has_no_leftovers(self):
        sheets = check_ui_styles.sheets_of(UI)
        self.assertEqual(leftovers(sheets, check_ui_styles.sources_of(UI)), [])

    def test_main_reads_the_build(self):
        with tempfile.TemporaryDirectory() as tmp:
            sheets = {"base": ":root{}", "a": ".a__b{}"}
            ui = interface(tmp, {"tablet": ["base", "a"]}, ["tablet"], sheets)
            (ui / "src" / "page.rs").write_text('class="a__b"', encoding="utf-8")
            dist = ui / "dist"
            dist.mkdir()
            wasm = dist / "tablet-0a1b_bg.wasm"
            wasm.write_bytes(b"a__b")
            self.assertEqual(check_ui_styles.main([tmp, str(dist)]), 0)
            wasm.write_bytes(b"other")
            self.assertEqual(check_ui_styles.main([tmp, str(dist)]), 1)
            wasm.unlink()
            with self.assertRaises(SystemExit):
                check_ui_styles.main([tmp, str(dist)])


if __name__ == "__main__":
    unittest.main()
