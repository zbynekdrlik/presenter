#!/usr/bin/env python3
"""Offline tests of the study places generator (#1048): no private module needed.

The whole table is checked against SEB / Roháček by ``--check`` in the CI job that
has them; here the rules run on synthetic chapters.
"""

from __future__ import annotations

import json
import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import gen_study_places as gen  # noqa: E402


def place(pid: str, friendly: str, usx: list[str], names: dict | None = None, **extra) -> dict:
    return {
        "id": pid,
        "friendly_id": friendly,
        "translation_name_counts": names or {friendly: 1},
        "verses": [{"usx": ref} for ref in usx],
        "types": ["settlement"],
        "identifications": extra.get("identifications", []),
    }


class MatchingTests(unittest.TestCase):
    def test_a_stem_takes_known_endings_only(self):
        text = "im Meteg-Ammu, Meteg-Amma a Meteg-Ammovci."
        self.assertEqual(gen.find(text, "Meteg-Amm", False), ["Meteg-Ammu", "Meteg-Amma"])
        self.assertEqual(gen.find("Gát a Gátu", "Gát", True), ["Gát"])

    def test_stems_strip_one_ending_and_keep_three_letters(self):
        self.assertEqual(gen.stem_of("Jeruzalema"), "Jeruzalem")
        self.assertEqual(gen.stem_of("Samárie"), "Samár")
        self.assertEqual(gen.stem_of("Ai"), "Ai")

    def test_the_skeleton_bridges_english_and_slovak_spelling(self):
        self.assertEqual(gen.skeleton("Metheg-ammah"), gen.skeleton("Meteg-Ammu".replace("u", "a")))
        self.assertGreaterEqual(gen.similarity("Jeruzalem", "Jerusalem"), gen.SIMILARITY)
        self.assertLess(gen.similarity("Gamaliel", "Galilee"), gen.SIMILARITY)

    def test_a_translations_other_word_is_no_name(self):
        jerusalem = place("a1", "Jerusalem", ["2SA.5.6"], {"Jerusalem": 600, "Jews": 2, "Zion": 3})
        self.assertEqual(gen.english_names(jerusalem), ["Jerusalem"])

    def test_a_closer_rival_takes_the_form(self):
        hebron = place("a1", "Hebron", ["JOS.10.3"])
        ekron = place("a2", "Ekron", ["JOS.13.3"])
        rivals = gen.Rivals([hebron, ekron])
        self.assertFalse(gen.similar("Ekrón", ["Hebron"], rivals))
        self.assertTrue(gen.similar("Ekrón", ["Ekron"], rivals))

    def test_slovak_forms_come_from_the_places_chapters_and_not_mostly_elsewhere(self):
        meteg = place("a0a52ec", "Metheg-ammah", ["2SA 8:1"])
        bibles = {
            "seb": {
                ("2SA", 8): "Potom Dávid porazil ich a vzal im Meteg-Ammu.",
                ("2SA", 9): "Dávid prišiel.",
            }
        }
        index = gen.StemIndex(bibles)
        surfaces, stems = gen.slovak_forms(meteg, bibles, index, gen.Rivals([meteg]))
        self.assertEqual(stems, {("Meteg-Amm", False)})
        self.assertEqual(surfaces, Counter({"Meteg-Ammu": 1}))

    def test_the_display_name_prefers_a_nominative_the_text_has(self):
        stems = {("Jeruzalem", False)}
        self.assertEqual(gen.display_name(Counter({"Jeruzalema": 5, "Jeruzalem": 2}), stems), "Jeruzalem")
        self.assertEqual(gen.display_name(Counter({"Galileu": 3, "Galilea": 1}), {("Galile", False)}), "Galilea")
        self.assertIsNone(gen.display_name(Counter(), set()))


class FactTests(unittest.TestCase):
    def test_templates_put_the_dataset_into_slovak(self):
        names = {"a18873f": "Gát"}
        cases = {
            'another name for <ancient id="a18873f">Gath 1</ancient>': "Iné meno pre: Gát",
            '<modern id="m1">Tell es Safi</modern>': "Poloha: Tell es Safi",
            'within 5 km of <modern id="m1">Tel X</modern>': "Do 5 km od: Tel X",
            "not a place (unit of measure or metaphor)": "Možno nejde o miesto (miera alebo obraz)",
            "not a place (something new)": "Možno nejde o miesto",
            "unknown location": "Poloha nie je známa",
        }
        for english, slovak in cases.items():
            self.assertEqual(gen.translate(english, names), slovak, english)

    def test_english_phrases_and_untranslated_places_are_left_out(self):
        self.assertTrue(gen.proper_name("Tell es Safi"))
        self.assertTrue(gen.proper_name("Khirbet el Maqatir"))
        self.assertFalse(gen.proper_name("near the mouth of the Jordan River"))
        self.assertFalse(gen.proper_name("Church of the Holy Sepulchre"))
        self.assertIsNone(gen.translate('<modern id="m1">road between A and B</modern>', {}))
        self.assertIsNone(gen.translate('another name for <ancient id="a9">Rome</ancient>', {}))
        self.assertEqual(
            gen.translate('<modern id="m1">Jerusalem</modern>', {}, ("Jerusalem", "Jeruzalem")),
            "Poloha: Jeruzalem",
        )

    def test_an_unknown_template_is_left_out(self):
        self.assertIsNone(gen.translate('north of <modern id="m1">X</modern>', {}))
        self.assertIsNone(gen.translate('between <ancient id="a">A</ancient> and <ancient id="b">B</ancient>', {}))

    def test_a_wikimedia_photo_keeps_its_author(self):
        identification = {
            "resolutions": [{
                "lonlat": "34.8,31.7",
                "best_path_score": 1,
                "media": {"thumbnail": {
                    "credit": "Ori~",
                    "credit_url": "https://commons.wikimedia.org/wiki/File:Cafit024.jpg",
                    "description": 'panorama of <modern id="m1">Tell es Safi</modern>',
                }},
            }],
        }
        photo = gen.photo(identification)
        self.assertEqual(photo["credit"], "Ori~")
        self.assertEqual(photo["caption"], "panorama of Tell es Safi")
        self.assertEqual(
            photo["url"], "https://commons.wikimedia.org/wiki/Special:FilePath/Cafit024.jpg?width=480"
        )

    def test_a_satellite_image_without_a_commons_page_is_no_photo(self):
        identification = {"resolutions": [{"lonlat": "1,2", "media": {"thumbnail": {
            "credit": "Contains modified Copernicus Sentinel data 2019"}}}]}
        self.assertIsNone(gen.photo(identification))


class TableTests(unittest.TestCase):
    def test_the_committed_table_has_the_owners_example_and_no_verse_text(self):
        table = json.loads(gen.OUTPUT.read_text(encoding="utf-8"))
        self.assertEqual(table["endings"], gen.ENDINGS)
        rows = {row["id"]: row for row in table["places"]}
        meteg = rows["a0a52ec"]
        self.assertEqual(meteg["name"], "Meteg-Amma")
        self.assertIn("Meteg-Amm", meteg["sk"])
        self.assertFalse(meteg["sure"])
        allowed = {"id", "name", "english", "kind", "sk", "skExact", "en", "verses", "facts",
                   "lonlat", "sure", "radius", "today", "photo"}
        for row in table["places"]:
            self.assertLessEqual(set(row), allowed, row["id"])
            for form in row["sk"] + row["skExact"] + row["en"]:
                self.assertNotIn(" ", form, row["id"])

    def test_render_is_one_place_per_line(self):
        text = gen.render({"source": "s", "endings": ["a"], "places": [{"id": "a1"}, {"id": "a2"}]})
        self.assertEqual(json.loads(text)["places"], [{"id": "a1"}, {"id": "a2"}])
        self.assertEqual(text.count('{"id"'), 2)


if __name__ == "__main__":
    unittest.main()
