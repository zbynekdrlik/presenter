#!/usr/bin/env python3
"""Offline tests of the study people generator (#1102): no private module needed.

The whole table is checked against SEB / Roháček by ``--check`` in the CI job that
has them; here the rules run on made-up lines.
"""

from __future__ import annotations

import json
import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import gen_study_people as gen  # noqa: E402
import tipnr_people as tipnr  # noqa: E402

CURATED = {
    "names": {}, "stems": {}, "notRelated": {}, "nations": [], "ownChapters": [],
    "roles": {"King": ["kráľ", "kráľovná"]}, "tribes": {}, "lived": {}, "reigned": {},
    "unnamed": {"wife": "nemenovaná manželka"}, "tribeOf": {}, "roleOf": {}, "appears": {},
    "legalFather": [], "namedFather": [], "forefather": [], "otherPerson": {}, "otherNames": {},
}


def person(pid: str, english: str, refs: list[str], sex: str = "m", **relations) -> dict:
    empty = {"father": None, "mother": None, "partners": [], "siblings": [], "children": []}
    return {
        "id": pid, "en": english, "sex": sex, "about": "", "tribe": "",
        "names": [{"name": english, "en": [english], "refs": refs}],
        **empty, **relations,
    }


def texts(lines: dict[str, str]) -> dict[str, gen.Text]:
    """The same made-up lines as both translations."""
    verses = {gen.verse(ref): text for ref, text in lines.items()}
    return {code: gen.Text(verses) for code, _ in gen.places.SLOVAK}


class StemTests(unittest.TestCase):
    def test_one_ending_goes(self):
        self.assertEqual(gen.stem_of("Dávidovho", Counter()), "Dávid")
        self.assertEqual(gen.stem_of("Izaja", Counter()), "Izaj")

    def test_a_name_that_itself_declines_keeps_its_letters(self):
        words = Counter({"Absalom": 9, "Absaloma": 4})
        self.assertEqual(gen.stem_of("Absalom", words), "Absalom")
        self.assertEqual(gen.stem_of("Absalom", Counter()), "Absal")


class BuildTests(unittest.TestCase):
    LINES = {
        "RUT.4.17": "Obéd bol otec Izaja",
        "RUT.4.21": "Bóaz splodil Obéda",
        "RUT.4.22": "Obéd splodil Izaja, Izaj splodil Dávida",
        "1CH.2.12": "Bóaz splodil Obéda a Obéd Izaja",
    }

    def people(self) -> list[dict]:
        obed = ["RUT.4.17", "RUT.4.21", "RUT.4.22", "1CH.2.12"]
        return [
            person("obed", "Obed", obed, children=["jesse", "a-people"]),
            person("jesse", "Jesse", ["RUT.4.17", "RUT.4.22", "1CH.2.12"], father="obed"),
            person("alone", "Tibni", ["1KI.16.21"]),
        ]

    def test_names_and_relations(self):
        table = gen.build(self.people(), texts(self.LINES), CURATED)
        rows = {row["id"]: row for row in table["people"]}
        self.assertEqual(rows["obed"]["name"], "Obéd")
        self.assertIn("Obéd", rows["obed"]["names"][0]["stems"])
        self.assertEqual(rows["obed"]["children"], ["jesse"], "a people is nobody's child")
        self.assertEqual(rows["jesse"]["father"], "obed")
        self.assertNotIn("alone", rows, "one verse and no relation: nothing to open")

    def test_somebody_of_several_verses_needs_no_relative(self):
        """Hiram, Paul and Elijah have no relative in the data (#1130)."""
        lines = {**self.LINES, "1KI.7.13": "si najal Chírama", "1KI.7.45": "zhotovil Chíram"}
        people = [*self.people(), person("hiram", "Hiram", ["1KI.7.13", "1KI.7.45"])]
        table = gen.build(people, texts(lines), CURATED)
        hiram = next(row for row in table["people"] if row["id"] == "hiram")
        self.assertEqual(hiram["name"], "Chíram")
        self.assertNotIn("father", hiram)
        self.assertEqual(table["namesakes"], [])

    def test_a_stem_with_its_last_vowel_gets_no_second(self):
        """"Chatítaa" stood for Hatita."""
        title = gen.nominative(None, "Chatíta", {"name": "Hatita"}, "m", Counter())
        self.assertEqual(title, "Chatíta")

    def test_no_verse_text_leaves_the_script(self):
        rendered = gen.render(gen.build(self.people(), texts(self.LINES), CURATED))
        self.assertNotIn("splodil", rendered)
        self.assertEqual(json.loads(rendered)["people"][0]["id"], "obed")

    def test_curated_lines_must_name_somebody(self):
        curated = {**CURATED, "lived": {"nobody-gen-1-1": [-1, 1]}}
        with self.assertRaises(gen.GeneratorError):
            gen.build(self.people(), texts(self.LINES), curated)

    def test_a_nameless_wife_has_a_title(self):
        self.assertEqual(
            gen.unnamed_title("a-wife-of-lot-gen-19-15", CURATED), "nemenovaná manželka"
        )
        self.assertIsNone(gen.unnamed_title("david-rut-4-17", CURATED))

    def test_a_tribal_father_keeps_the_verses_about_the_man(self):
        curated = {**CURATED, "nations": ["judah"], "ownChapters": ["GEN.38."]}
        kept = gen.of_the_person(
            {"id": "judah"}, ["GEN.38.1", "JER.7.2", "MAT.1.2"], curated, {"MAT.1.2"}
        )
        self.assertEqual(kept, ["GEN.38.1", "MAT.1.2"])

    def test_a_namesake_without_a_relative_stays_a_rival(self):
        people = [*self.people(), person("other", "Obed", ["RUT.4.17"])]
        table = gen.build(people, texts(self.LINES), CURATED)
        self.assertEqual([row["id"] for row in table["namesakes"]], ["other"])

    def test_a_gap_in_a_line_gives_the_forefather(self):
        people = [
            person("obed", "Obed", ["RUT.4.17"], children=["unnamed-1", "son"]),
            person("son", "Son", ["RUT.4.17"], father="obed"),
            person("unnamed-1", "Unnamed", [], father="obed", children=["jesse"]),
            person("jesse", "Jesse", ["RUT.4.17"], father="unnamed-1"),
        ]
        rows = gen.build(people, texts(self.LINES), CURATED)["people"]
        jesse = next(row for row in rows if row["id"] == "jesse")
        self.assertEqual((jesse["father"], jesse["fatherIs"]), ("obed", "forefather"))
        obed = next(row for row in rows if row["id"] == "obed")
        self.assertEqual(obed["children"], ["son"], "a descendant is no child")
        self.assertNotIn("unnamed-1", [row["id"] for row in rows])

    def test_another_tribe_than_the_fathers_fails(self):
        rows = [{"id": "heli", "tribe": "a"}, {"id": "mary", "father": "heli", "tribe": "b"}]
        with self.assertRaises(gen.GeneratorError):
            gen.tribes_agree(rows)

    def test_a_curated_title_gives_the_declined_name_its_first_case(self):
        forms = [{"sk": "Zebedeja", "stems": ["Zebede"]}, {"sk": "Kéfas", "stems": ["Kéf"]}]
        gen.as_titled(forms, "Zebedeus")
        self.assertEqual([form["sk"] for form in forms], ["Zebedeus", "Kéfas"])

    def test_a_verse_moves_to_the_namesake_it_means(self):
        people = [person("one", "Mary", ["MRK.6.3", "MRK.15.47"]), person("two", "Mary", ["MRK.15.40"])]
        moved = gen.with_moved_verses(people, {"otherPerson": {"MRK.15.47": ["one", "two"]}})
        refs = [row["names"][0]["refs"] for row in moved]
        self.assertEqual(refs, [["MRK.6.3"], ["MRK.15.40", "MRK.15.47"]])

    def test_a_lost_name_fails(self):
        with self.assertRaises(gen.GeneratorError):
            gen.checked({"people": [{"id": "moses-exo-2-10", "name": "Moše", "names": []}]})


class ExtractTests(unittest.TestCase):
    def test_a_psalms_title_is_its_first_verse(self):
        self.assertEqual(
            tipnr.with_titles(["PSA.3.0", "PSA.3.1", "PSA.10.10"]), ["PSA.3.1", "PSA.10.10"]
        )


class CommittedTableTests(unittest.TestCase):
    """The committed table alone, so it runs without the modules."""

    @classmethod
    def setUpClass(cls):
        cls.table = json.loads(gen.OUTPUT.read_text(encoding="utf-8"))

    def test_it_names_its_source_and_nobody_twice(self):
        self.assertIn("CC BY 4.0", self.table["source"])
        ids = [row["id"] for row in self.table["people"]]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertTrue(all(len(i) <= 40 for i in ids), "the page's ids fit its route")

    def test_everybody_has_a_slovak_name(self):
        """A tree shows them all: "Jerusalem_wives" stood in David's."""
        self.assertEqual([row["id"] for row in self.table["people"] if "name" not in row], [])

    def test_every_verse_can_be_opened(self):
        refs = {r for p in self.table["people"] for n in p["names"] for r in n["refs"]}
        self.assertFalse([r for r in refs if r.endswith(".0")])

    def test_a_father_and_his_child_agree(self):
        people = {row["id"]: row for row in self.table["people"]}
        lost = [
            (row["id"], child)
            for row in people.values()
            for child in row.get("children", [])
            if row["id"] not in (people[child].get("father"), people[child].get("mother"))
        ]
        self.assertEqual(lost, [])


if __name__ == "__main__":
    unittest.main()
