#!/usr/bin/env python3
"""Generate the study page's table of things: plants, metals, precious stones,
fabrics, scents and animals (#1129).

Reads ``data/things/curated.json`` (which things there are, how the Slovak
Bibles and the KJV write them, which words of the original they stand for), the
KJV with Strong's numbers and the licensed Slovak modules
(``data/bibles-private/``, never committed) and writes ``data/things/things.json``.

    python3 scripts/dev/gen_study_things.py           # write the table
    python3 scripts/dev/gen_study_things.py --check   # CI: fail on drift

What leaves this script is single words and references, never verse text.

A thing's verses (KJV numbering) are those with one of its Strong's numbers
where a Bible really writes the thing: the Hebrew "shen" is ivory only where
somebody translated it so. A word belongs to one thing; a word that mostly
means something else ("vlny" are waves) is marked in the thing's verses only.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

import gen_study_people as people
import gen_study_places as places

REPO = Path(__file__).resolve().parents[2]
CURATED = REPO / "data" / "things" / "curated.json"
OUTPUT = REPO / "data" / "things" / "things.json"

MYBIBLE = ("seb.bbl.mybible.zip", "rohacek.bbl.mybible.zip", "milost.bbl.mybible.zip")
USFM = ("ssv.usfm.zip", "botek.usfm.zip")
KINDS = ("plant", "metal", "gem", "material", "fabric", "scent", "animal")

WELL_KNOWN = {"cedar": "1KI.7.2", "bronze": "1KI.7.14", "lion": "1KI.7.29", "gold": "1KI.7.48"}


class GeneratorError(RuntimeError):
    """A source is missing or a curated line does not fit the texts."""


Verse = tuple[str, int, int]


def usfm_lines(path: Path):
    """((book, chapter, verse), raw line) of every line of a USFM module."""
    with zipfile.ZipFile(path) as archive:
        for name in archive.namelist():
            text = archive.read(name).decode("utf-8")
            book = re.search(r"^\\id (\w{3})", text, re.M)
            if not book or book.group(1) not in places.BOOKS:
                continue
            text = re.sub(r"\\(f|x) .*?\\\1\*", " ", text, flags=re.S)
            chapter = verse = 0
            for line in text.splitlines():
                if head := re.match(r"\\c (\d+)", line):
                    chapter, verse = int(head.group(1)), 0
                    continue
                if number := re.match(r"\\v (\d+)", line):
                    verse = int(number.group(1))
                if chapter and verse:
                    yield (book.group(1), chapter, verse), line


def plain(line: str) -> str:
    return re.sub(r'\|[^|\\]*?(?=\\)|\\v \d+\S*|\\\S+\*?', " ", line)


def words_of(text: str) -> set[str]:
    return {word.lower() for word in places.WORD.findall(text)}


class Words:
    """In which verses a translation, or several, write a word."""

    def __init__(self) -> None:
        self.verses: dict[str, set[Verse]] = defaultdict(set)

    def add(self, verse: Verse, text: str) -> None:
        for word in words_of(text):
            self.verses[word].add(verse)

    def of(self, patterns: list[str]) -> set[str]:
        """The words a list of patterns covers; every pattern must find one."""
        found: set[str] = set()
        for pattern in patterns:
            rule = re.compile(pattern)
            hits = {word for word in self.verses if rule.fullmatch(word)}
            if not hits:
                raise GeneratorError(f"no Bible writes {pattern!r}")
            found |= hits
        return found


def strongs_verses(path: Path = places.KJV) -> dict[str, set[Verse]]:
    found: dict[str, set[Verse]] = defaultdict(set)
    for verse, line in usfm_lines(path):
        for numbers in re.findall(r'strong="([^"]*)"', line):
            for number in numbers.split():
                found[number[0] + number[1:].lstrip("0")].add(verse)
    return found


def order(verse: Verse) -> tuple[int, int, int]:
    return places.BOOKS.index(verse[0]), verse[1], verse[2]


def build(things: list[dict], strongs: dict[str, set[Verse]], slovak: Words, english: Words) -> dict:
    rows = []
    owner: dict[str, str] = {}
    for thing in things:
        if thing["kind"] not in KINDS:
            raise GeneratorError(f"{thing['id']}: unknown kind {thing['kind']!r}")
        sk, en = slovak.of(thing["sk"]), english.of(thing["en"])
        for word in sorted(sk | en):
            if owner.setdefault(word, thing["id"]) != thing["id"]:
                raise GeneratorError(f"{word!r} is both {owner[word]} and {thing['id']}")
        written = {verse for word in en for verse in english.verses[word]}
        # A Slovak Bible may number the verse one off.
        written |= people.near({verse for word in sk for verse in slovak.verses[word]})
        missing = [number for number in thing["strongs"] if number not in strongs]
        if missing:
            raise GeneratorError(f"{thing['id']}: not in the KJV {missing}")
        verses = {v for number in thing["strongs"] for v in strongs[number]} & written
        if not verses:
            raise GeneratorError(f"{thing['id']} has no verse")
        rules = [re.compile(pattern) for pattern in thing.get("only", [])]
        only = {word for word in sk | en if any(rule.fullmatch(word) for rule in rules)}
        if rules and not only:
            raise GeneratorError(f"{thing['id']}: 'only' fits none of its words")
        row = {key: thing[key] for key in ("id", "name", "english", "kind", "also") if key in thing}
        row |= {"sk": sorted(sk - only), "en": sorted(en - only)}
        if only:
            row |= {"skOnly": sorted(only & sk), "enOnly": sorted(only & en)}
        row["verses"] = [f"{b}.{c}.{v}" for b, c, v in sorted(verses, key=order)]
        rows.append({key: value for key, value in row.items() if value != []})
    ids = Counter(row["id"] for row in rows)
    if twice := [i for i, n in ids.items() if n > 1]:
        raise GeneratorError(f"twice in the table: {twice}")
    return {"things": rows}


def checked(table: dict) -> dict:
    verses = {row["id"]: row["verses"] for row in table["things"]}
    wrong = [i for i, verse in WELL_KNOWN.items() if verse not in verses.get(i, [])]
    if wrong:
        raise GeneratorError(f"well-known verses lost: {wrong}")
    print(f"things: {len(verses)}, verses: {sum(map(len, verses.values()))}")
    return table


def render(table: dict) -> str:
    rows = [json.dumps(row, ensure_ascii=False, sort_keys=True) for row in table["things"]]
    return '{\n  "things": [\n' + ",\n".join(f"    {row}" for row in rows) + "\n  ]\n}\n"


def slovak_words() -> Words:
    held = Words()
    for file in (*MYBIBLE, *USFM):
        path = places.PRIVATE / file
        if not path.is_file():
            raise GeneratorError(f"{path} missing: check out the private Bible modules (#859)")
        if file in USFM:
            for verse, line in usfm_lines(path):
                held.add(verse, plain(line))
        else:
            for verse, text in people.module_verses(path).items():
                held.add(verse, text)
    return held


def english_words() -> Words:
    held = Words()
    for verse, line in usfm_lines(places.KJV):
        held.add(verse, plain(line))
    return held


def generate() -> str:
    curated = json.loads(CURATED.read_text(encoding="utf-8"))
    table = build(curated["things"], strongs_verses(), slovak_words(), english_words())
    return render(checked(table))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail when the committed table is stale")
    args = parser.parse_args(argv)
    try:
        text = generate()
    except GeneratorError as err:
        print(f"::error::{err}", file=sys.stderr)
        return 1
    if args.check:
        if not OUTPUT.is_file() or OUTPUT.read_text(encoding="utf-8") != text:
            print(f"::error::{OUTPUT.relative_to(REPO)} is stale: run scripts/dev/gen_study_things.py",
                  file=sys.stderr)
            return 1
        print("study things table OK")
        return 0
    OUTPUT.write_text(text, encoding="utf-8")
    print(f"wrote {OUTPUT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
