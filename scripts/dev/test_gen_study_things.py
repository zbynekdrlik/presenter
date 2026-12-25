#!/usr/bin/env python3
"""Offline tests of the study things generator (#1129): made-up lines only."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import gen_study_things as gen  # noqa: E402

FIRST, SECOND, THIRD = ("GEN", 1, 1), ("GEN", 1, 5), ("GEN", 1, 9)


def words(lines: dict) -> gen.Words:
    held = gen.Words()
    for verse, text in lines.items():
        held.add(verse, text)
    return held


def thing(**fields) -> dict:
    row = {"id": "wool", "name": "Vlna", "english": "wool", "kind": "fabric",
           "sk": ["vln[ay]", r"vlnen\w+"], "en": ["wool"], "strongs": ["H1"]}
    return {**row, **fields}


SLOVAK = words({FIRST: "Vlnený plášť, vlna.", THIRD: "Morské vlny."})
ENGLISH = words({FIRST: "wool", SECOND: "a sheep"})
STRONGS = {"H1": {FIRST, SECOND}}


def build(*things: dict) -> list[dict]:
    return gen.build(list(things), STRONGS, SLOVAK, ENGLISH)["things"]


class Table(unittest.TestCase):
    def test_whole_words_and_the_verses_where_a_bible_writes_the_thing(self):
        row = build(thing())[0]
        self.assertEqual(row["sk"], ["vlna", "vlnený", "vlny"])
        self.assertEqual(row["verses"], ["GEN.1.1"])
        self.assertNotIn("strongs", row)

    def test_a_word_with_another_meaning_is_kept_apart(self):
        row = build(thing(only=["vln[ay]"]))[0]
        self.assertEqual((row["sk"], row["skOnly"]), (["vlnený"], ["vlna", "vlny"]))
        self.assertNotIn("enOnly", row)

    def test_a_curated_line_that_does_not_fit_the_texts_fails(self):
        for wrong in (
            {"sk": ["hodváb"]}, {"en": ["silk"]}, {"strongs": ["H9"]},
            {"kind": "stone"}, {"only": ["hodváb"]},
        ):
            with self.subTest(wrong), self.assertRaises(gen.GeneratorError):
                build(thing(**wrong))

    def test_a_word_belongs_to_one_thing(self):
        with self.assertRaisesRegex(gen.GeneratorError, "both"):
            build(thing(), thing(id="waves", sk=["vlny"]))


class Usfm(unittest.TestCase):
    def test_the_markers_are_no_words(self):
        line = r'\v 2 \w cedar|strong="H730"\w* \add beams\add*'
        self.assertEqual(gen.words_of(gen.plain(line)), {"cedar", "beams"})


if __name__ == "__main__":
    unittest.main()
