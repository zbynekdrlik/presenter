#!/usr/bin/env python3
"""Unit tests for gen_reading_plan.py (#1067) on a synthetic workbook."""

from __future__ import annotations

import io
import os
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import gen_reading_plan  # noqa: E402

NS = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'


def shared(strings: list[str]) -> str:
    items = "".join(f"<si><t>{text}</t></si>" for text in strings)
    return f"<sst {NS}>{items}</sst>"


def sheet(rows: list[list[tuple[str, str, bool]]]) -> str:
    """rows of (cell ref, value, is_shared_string)."""
    body = []
    for index, cells in enumerate(rows, start=1):
        xml = "".join(
            f'<c r="{ref}" t="s"><v>{value}</v></c>' if text else f'<c r="{ref}"><v>{value}</v></c>'
            for ref, value, text in cells
        )
        body.append(f'<row r="{index}">{xml}</row>')
    return f"<worksheet {NS}><sheetData>{''.join(body)}</sheetData></worksheet>"


def workbook() -> bytes:
    strings = [
        "Deň",
        "Dátum",
        "Čítané verše",
        "1.1.2027",
        "Lk 1:1-4; Ján 1:1-5, 9-14",
        "2.1.2027",
        "Mk 10:1a;",
        "Lk 4,15.",
        "Video",
        "Obdobie",
        "1.1. - 2.1.2027",
        "Rečník A",
        "Téma A",
    ]
    days = [
        [("A1", "0", True), ("B1", "1", True), ("C1", "2", True)],
        [("A2", "1.0", False), ("B2", "3", True), ("C2", "4", True)],
        [("A3", "2.0", False), ("B3", "5", True), ("C3", "6", True), ("E3", "7", True)],
    ]
    weeks = [
        [("A1", "8", True), ("C1", "9", True)],
        [("A2", "1.0", False), ("B2", "46029.0", False), ("C2", "10", True), ("E2", "11", True), ("F2", "12", True)],
    ]
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as book:
        book.writestr("xl/sharedStrings.xml", shared(strings))
        book.writestr("xl/worksheets/sheet1.xml", sheet(days))
        book.writestr("xl/worksheets/sheet2.xml", sheet(weeks))
    return buffer.getvalue()


class GenReadingPlanTest(unittest.TestCase):
    def build(self) -> dict:
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "plan.xlsx")
            with open(path, "wb") as handle:
                handle.write(workbook())
            return gen_reading_plan.build(path, "p", "Plan", "slk-mil")

    def test_days_split_references_and_skip_side_notes(self) -> None:
        plan = self.build()
        self.assertEqual(
            plan["days"],
            [
                {"day": 1, "date": "2027-01-01", "refs": ["Lk 1:1-4", "Ján 1:1-5, 9-14"]},
                {"day": 2, "date": "2027-01-02", "refs": ["Mk 10:1a"]},
            ],
        )

    def test_weeks_read_their_days_from_the_period_not_the_mangled_column(self) -> None:
        plan = self.build()
        self.assertEqual(
            plan["weeks"],
            [{"week": 1, "firstDay": 1, "lastDay": 2, "speaker": "Rečník A", "topic": "Téma A"}],
        )

    def test_bad_date_fails_loudly(self) -> None:
        with self.assertRaises(ValueError):
            gen_reading_plan.parse_date("Video")

    def test_trailing_semicolon_adds_nothing(self) -> None:
        self.assertEqual(gen_reading_plan.split_refs("Lk 1:1; Mt 2:2;"), ["Lk 1:1", "Mt 2:2"])


if __name__ == "__main__":
    unittest.main()
