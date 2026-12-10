#!/usr/bin/env python3
"""Turn the owner's reading-plan workbook into `data/reading-plans/<id>.json` (#1067).

The workbook ("Evanjelia za 8 tyzdnov.xlsx") holds REFERENCES only: sheet 1 = day,
date, "Čítané verše"; sheet 2 = the weeks (video, period, release date, speaker,
topic). No Bible text is ever read or written here: the plan is public data, the
MIL text stays in the private bibles repo.

Standard library only (no openpyxl on the boxes): an .xlsx is a zip of XML.

    python3 scripts/dev/gen_reading_plan.py <workbook.xlsx> <out.json> \
        --id evanjelia-chronologicky --title "Evanjeliá chronologicky" --translation slk-mil --fallback slk-seb
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import re
import sys
import zipfile
import xml.etree.ElementTree as ET

NS = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
CELL_REF = re.compile(r"^([A-Z]+)(\d+)$")
DAY_DATE = re.compile(r"^\s*(\d{1,2})\.(\d{1,2})\.(\d{4})\s*$")


def shared_strings(book: zipfile.ZipFile) -> list[str]:
    try:
        root = ET.fromstring(book.read("xl/sharedStrings.xml"))
    except KeyError:
        return []
    tag = "{%s}t" % NS["m"]
    return ["".join(t.text or "" for t in si.iter(tag)) for si in root.findall("m:si", NS)]


def sheet_rows(book: zipfile.ZipFile, name: str, strings: list[str]) -> list[dict[str, str]]:
    """Every row as {column letter: text}, empty cells left out."""
    root = ET.fromstring(book.read(f"xl/worksheets/{name}.xml"))
    rows = []
    for row in root.iter("{%s}row" % NS["m"]):
        cells: dict[str, str] = {}
        for cell in row.findall("m:c", NS):
            match = CELL_REF.match(cell.get("r", ""))
            if match is None:
                raise ValueError(f"{name}: cell without a reference: {cell.attrib}")
            if cell.get("t") == "inlineStr":
                text = "".join(t.text or "" for t in cell.iter("{%s}t" % NS["m"]))
            else:
                value = cell.find("m:v", NS)
                if value is None:
                    continue
                text = strings[int(value.text)] if cell.get("t") == "s" else value.text or ""
            if text.strip():
                cells[match.group(1)] = text.strip()
        if cells:
            rows.append(cells)
    return rows


def parse_date(text: str) -> str:
    match = DAY_DATE.match(text)
    if match is None:
        raise ValueError(f"not a d.m.yyyy date: {text!r}")
    day, month, year = (int(part) for part in match.groups())
    return dt.date(year, month, day).isoformat()


def split_refs(text: str) -> list[str]:
    """`Lk 1:1-4; Ján 1:1-5, 9-14` → two references; a trailing `;` adds nothing."""
    return [part.strip() for part in text.split(";") if part.strip()]


def plan_days(rows: list[dict[str, str]]) -> list[dict]:
    """Sheet 1: a numbered A column is a day; column E (side notes) is ignored."""
    days = []
    for cells in rows:
        number = cells.get("A", "")
        try:
            day = int(float(number))
        except ValueError:
            continue
        refs = split_refs(cells.get("C", ""))
        if not refs:
            raise ValueError(f"day {day} has no references")
        days.append({"day": day, "date": parse_date(cells.get("B", "")), "refs": refs})
    expected = list(range(1, len(days) + 1))
    if [d["day"] for d in days] != expected:
        raise ValueError("days are not numbered 1..N in order")
    return days


PERIOD = re.compile(r"^\s*(\d{1,2})\.(\d{1,2})\.\s*-\s*(\d{1,2}\.\d{1,2}\.\d{4})\s*$")


def week_days(period: str, days: list[dict]) -> tuple[int, int]:
    """`1.1. - 7.1.2027` → the first and last plan day it covers (by date, so the
    sheet's "Dni" column, which the spreadsheet turned into dates, is never read)."""
    match = PERIOD.match(period)
    if match is None:
        raise ValueError(f"not a d.m. - d.m.yyyy period: {period!r}")
    end = parse_date(match.group(3))
    start = parse_date(f"{match.group(1)}.{match.group(2)}.{end[:4]}")
    covered = [d["day"] for d in days if start <= d["date"] <= end]
    if not covered:
        raise ValueError(f"period {period!r} covers no plan day")
    return covered[0], covered[-1]


def plan_weeks(rows: list[dict[str, str]], days: list[dict]) -> list[dict]:
    """Sheet 2: Video, Dni, Obdobie, Vydanie videa, Rečník, Téma; header skipped."""
    weeks = []
    for cells in rows:
        try:
            week = int(float(cells.get("A", "")))
        except ValueError:
            continue
        first, last = week_days(cells.get("C", ""), days)
        weeks.append(
            {
                "week": week,
                "firstDay": first,
                "lastDay": last,
                "speaker": cells.get("E", ""),
                "topic": cells.get("F", ""),
            }
        )
    return weeks


def build(path: str, plan_id: str, title: str, translation: str, fallbacks: list[str] | None = None) -> dict:
    with zipfile.ZipFile(path) as book:
        strings = shared_strings(book)
        days = plan_days(sheet_rows(book, "sheet1", strings))
        weeks = plan_weeks(sheet_rows(book, "sheet2", strings), days)
    return {
        "id": plan_id,
        "title": title,
        "translation": translation,
        "fallbackTranslations": fallbacks or [],
        "days": days,
        "weeks": weeks,
    }


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("workbook")
    parser.add_argument("out")
    parser.add_argument("--id", required=True)
    parser.add_argument("--title", required=True)
    parser.add_argument("--translation", required=True)
    parser.add_argument(
        "--fallback", action="append", default=[], help="read what the translation lacks here"
    )
    args = parser.parse_args(argv)
    plan = build(args.workbook, args.id, args.title, args.translation, args.fallback)
    with open(args.out, "w", encoding="utf-8") as handle:
        json.dump(plan, handle, ensure_ascii=False, indent=2)
        handle.write("\n")
    print(f"{args.out}: {len(plan['days'])} days, {len(plan['weeks'])} weeks")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
