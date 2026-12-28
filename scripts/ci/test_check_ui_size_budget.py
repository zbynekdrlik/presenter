"""Unit tests for check_ui_size_budget.py (#850 B1c, #1142)."""

import json
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))

from check_ui_size_budget import main, measure, over_budget  # noqa: E402


def put(dist: pathlib.Path, program: str, raw: int, br: int, gz: int, digest: str = "0a1b") -> None:
    wasm = dist / f"{program}-{digest}_bg.wasm"
    wasm.write_bytes(b"x" * raw)
    wasm.with_name(wasm.name + ".br").write_bytes(b"x" * br)
    wasm.with_name(wasm.name + ".gz").write_bytes(b"x" * gz)


class MeasureTests(unittest.TestCase):
    def test_reads_every_program_with_its_siblings(self):
        with tempfile.TemporaryDirectory() as tmp:
            dist = pathlib.Path(tmp)
            put(dist, "tablet", 100, 30, 40)
            put(dist, "study", 300, 90, 120)
            self.assertEqual(
                measure(dist),
                {
                    "tablet": {"raw": 100, "br": 30, "gz": 40},
                    "study": {"raw": 300, "br": 90, "gz": 120},
                },
            )

    def test_a_missing_sibling_a_second_file_or_a_foreign_name_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            dist = pathlib.Path(tmp)
            put(dist, "tablet", 1, 1, 1)
            (dist / "tablet-0a1b_bg.wasm.gz").unlink()
            with self.assertRaises(SystemExit):
                measure(dist)
            put(dist, "tablet", 1, 1, 1)
            put(dist, "tablet", 1, 1, 1, digest="ffff")
            with self.assertRaises(SystemExit):
                measure(dist)
        with tempfile.TemporaryDirectory() as tmp:
            (pathlib.Path(tmp) / "tablet.wasm").write_bytes(b"x")
            with self.assertRaises(SystemExit):
                measure(pathlib.Path(tmp))


class BudgetTests(unittest.TestCase):
    def test_only_sizes_above_the_budget_are_reported(self):
        budget = {"tablet": {"raw": 100, "br": 30}}
        self.assertEqual(over_budget({"tablet": {"raw": 100, "br": 30, "gz": 9}}, budget), [])
        self.assertEqual(
            over_budget({"tablet": {"raw": 101, "br": 30, "gz": 9}}, budget),
            ["tablet raw: 101 > budget 100"],
        )

    def test_a_program_without_a_budget_or_a_budget_without_a_program_is_reported(self):
        one = {"raw": 1}
        self.assertEqual(len(over_budget({"tablet": one, "study": one}, {"tablet": one})), 1)
        self.assertEqual(len(over_budget({"tablet": one}, {"tablet": one, "study": one})), 1)

    def test_main_exits_non_zero_over_budget(self):
        with tempfile.TemporaryDirectory() as tmp:
            dist = pathlib.Path(tmp)
            put(dist, "tablet", 10, 5, 6)
            budget = dist / "budget.json"
            budget.write_text(json.dumps({"tablet": {"raw": 9, "br": 5}}), encoding="utf-8")
            self.assertEqual(main([str(dist), "--budget", str(budget)]), 1)
            budget.write_text(json.dumps({"tablet": {"raw": 10, "br": 5}}), encoding="utf-8")
            self.assertEqual(main([str(dist), "--budget", str(budget)]), 0)


if __name__ == "__main__":
    unittest.main()
