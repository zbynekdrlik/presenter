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


class CoverageTests(unittest.TestCase):
    """#1056 (owner 09.12.2026): Damask, Karmel, Kána … were never underlined,
    and a title could be a declined hit ("Chóbu")."""

    def test_a_c_is_k_or_s_in_english_but_ts_in_slovak(self):
        for slovak, english in (("Damask", "Damascus"), ("Karmel", "Carmel"), ("Kán", "Cana"),
                                ("Micp", "Mizpah"), ("Cilíc", "Cilicia"), ("Niniv", "Nineveh")):
            self.assertGreaterEqual(gen.similarity(slovak, english), gen.SIMILARITY, (slovak, english))
        # Cyprus keeps its Cypr, Syria never takes it.
        self.assertGreater(gen.similarity("Cypr", "Cyprus"), gen.similarity("Cypr", "Syria"))

    def test_review_round_spellings(self):
        # Latin ae (Caesarea), a Slovak stem keeps its letters (Alúš), a Greek
        # -os kept in Slovak (Patmos).
        for slovak, english in (("Cézare", "Caesarea"), ("Alúš", "Alush"), ("Patmos", "Patmos"),
                                ("Arum", "Arumah"), ("Chúš", "Hushah")):
            self.assertGreaterEqual(gen.similarity(slovak, english), gen.SIMILARITY, (slovak, english))
        # A short name a letter longer is another name: the Casluhim are not Calah.
        self.assertLess(gen.similarity("Kasluch", "Calah"), gen.SIMILARITY)

    def test_a_place_never_loses_its_slovak_forms(self):
        before = {"places": [{"id": "a1", "name": "Cézarea", "sk": ["Cézare"], "skExact": []},
                             {"id": "a2", "name": "X", "sk": [], "skExact": []}]}
        after = {"places": [{"id": "a2", "name": "X", "sk": ["X"], "skExact": []}]}
        self.assertEqual(gen.lost_places(before, after), ["a1 Cézarea"])
        self.assertEqual(gen.lost_places(after, after), [])

    def test_damask_is_found_in_its_chapter(self):
        damascus = place("a69c1d4", "Damascus", ["GEN 14:15"])
        hobah = place("a6779cd", "Hobah", ["GEN 14:15"])
        bibles = {"seb": {
            ("GEN", 14): "a prenasledoval až po Chóbu, ktorá leží na sever od Damasku.",
            ("GEN", 15): "Eliezer z Damasku.",
        }}
        index = gen.StemIndex(bibles)
        rivals = gen.Rivals([damascus, hobah])
        _, stems = gen.slovak_forms(damascus, bibles, index, rivals)
        self.assertEqual(stems, {("Damask", False)})

    def test_namesakes_share_their_chapters(self):
        ramah = [place(f"a{n}", f"Ramah {n}", [f"JOS {n}:1"]) for n in (1, 2, 3)]
        bibles = {"seb": {("JOS", n): "Prišli do Rámy a do Rámu." for n in (1, 2, 3)}}
        index = gen.StemIndex(bibles)
        rivals = gen.Rivals(ramah)
        everyone = set().union(*(gen.place_chapters(p) for p in ramah))
        for each in ramah:
            _, stems = gen.slovak_forms(each, bibles, index, rivals, everyone)
            self.assertTrue(stems, each["friendly_id"])

    def test_the_title_is_the_nominative_never_a_declined_hit(self):
        cases = (
            (Counter({"Chóbu": 1}), {("Chób", False)}, "Hobah", "Chóba"),
            (Counter({"Damasku": 45, "Damask": 8}), {("Damask", False)}, "Damascus", "Damask"),
            (Counter({"Sýrie": 9, "Sýriu": 4}), {("Sýr", False)}, "Syria", "Sýria"),
            (Counter({"Rámy": 3, "Ráme": 2}), {("Rám", False)}, "Ramah", "Ráma"),
            (Counter({"Kedeša": 2}), {("Kedeš", False)}, "Kedesh", "Kedeš"),
            (Counter({"Káne": 2}), {("Kán", False)}, "Cana", "Kána"),
            (Counter({"Filištínsko": 4, "Filištínskom": 2}), {("Filištínsk", False)},
             "Philistia", "Filištínsko"),
            (Counter({"Samose": 1}), {("Samos", False)}, "Samos", "Samos"),
            (Counter({"Kálach": 2, "Kálachom": 1}), {("Kálach", False)}, "Calah", "Kálach"),
            (Counter({"Chadrach-u": 1}), {("Chadrach-", False)}, "Hadrach", "Chadrach"),
        )
        for surfaces, stems, english, title in cases:
            self.assertEqual(gen.display_name(surfaces, stems, english), title, english)
        # A stem the SEB never writes as a word is no title (Antioch): only a
        # nominative the text knows (Kedeš).
        known = {"Kedeš"}.__contains__
        self.assertEqual(
            gen.display_name(Counter({"Kedeša": 2}), {("Kedeš", False)}, "Kedesh", known), "Kedeš"
        )
        # The SEB never writes "Antioch": its declined forms give Antiochia.
        self.assertEqual(
            gen.display_name(Counter({"Antiochie": 9, "Antiochii": 4}), {("Antioch", False)},
                             "Antioch", lambda word: False),
            "Antiochia",
        )
        # Sheba is Šeba, not Seba.
        self.assertEqual(
            gen.display_name(Counter({"Šebu": 1, "Sebu": 1}), {("Šeb", False), ("Seb", False)}, "Sheba"),
            "Šeba",
        )

    def test_a_possessive_is_never_a_title(self):
        for form in ("Abiezerova", "Nimródovu", "Gibbárových", "Azmáveťanov", "Abiezerovej"):
            self.assertTrue(gen.adjective(form), form)
        for form in ("Damask", "Filištínsko", "Kedeš", "Bášan"):
            self.assertFalse(gen.adjective(form), form)
        per_code = {"seb": Counter({"Abiezerova": 2})}
        self.assertIsNone(gen.title(per_code, per_code["seb"], {("Abiezer", False)}, "Abiezer",
                                    lambda word: False))

    def test_the_seb_spelling_is_the_title(self):
        per_code = {"seb": Counter({"Damasku": 45, "Damask": 8}),
                    "roh": Counter({"Damašku": 49, "Damašek": 8})}
        surfaces = per_code["seb"] + per_code["roh"]
        stems = {("Damask", False), ("Damašk", False)}
        self.assertEqual(gen.title(per_code, surfaces, stems, "Damascus"), "Damask")

    def test_the_unnamed_places_stay_under_the_floor(self):
        table = json.loads(gen.OUTPUT.read_text(encoding="utf-8"))
        self.assertLessEqual(gen.unnamed_count(table), gen.MAX_UNNAMED)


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
        # #1089: Wikimedia serves thumbnails at its standard widths only.
        self.assertEqual(
            photo["url"], "https://commons.wikimedia.org/wiki/Special:FilePath/Cafit024.jpg?width=500"
        )
        self.assertEqual(
            photo["full"], "https://commons.wikimedia.org/wiki/Special:FilePath/Cafit024.jpg?width=1280"
        )

    def test_a_satellite_image_without_a_commons_page_is_no_photo(self):
        identification = {"resolutions": [{"lonlat": "1,2", "media": {"thumbnail": {
            "credit": "Contains modified Copernicus Sentinel data 2019"}}}]}
        self.assertIsNone(gen.photo(identification))


class TableTests(unittest.TestCase):
    def test_the_committed_table_names_damask_and_chobu(self):
        rows = {row["id"]: row for row in json.loads(gen.OUTPUT.read_text(encoding="utf-8"))["places"]}
        self.assertEqual(rows["a69c1d4"]["name"], "Damask")
        self.assertIn("Damask", rows["a69c1d4"]["sk"])
        self.assertEqual(rows["a6779cd"]["name"], "Chóba")

    def test_the_committed_table_has_the_owners_example_and_no_verse_text(self):
        table = json.loads(gen.OUTPUT.read_text(encoding="utf-8"))
        self.assertEqual(table["endings"], gen.ENDINGS)
        rows = {row["id"]: row for row in table["places"]}
        meteg = rows["a0a52ec"]
        self.assertEqual(meteg["name"], "Meteg-Amma")
        self.assertIn("Meteg-Amm", meteg["sk"])
        self.assertFalse(meteg["sure"])
        allowed = {"id", "name", "english", "kind", "sk", "skExact", "en", "verses", "facts",
                   "lonlat", "sure", "radius", "today", "photos", "wikidata",  # #1089
                   "inhabitants"}  # #1130: stems of the words for who lives there
        for row in table["places"]:
            self.assertLessEqual(set(row), allowed, row["id"])
            for form in row["sk"] + row["skExact"] + row["en"] + row.get("inhabitants", []):
                self.assertNotIn(" ", form, row["id"])

    def test_render_is_one_place_per_line(self):
        text = gen.render({"source": "s", "endings": ["a"], "places": [{"id": "a1"}, {"id": "a2"}]})
        self.assertEqual(json.loads(text)["places"], [{"id": "a1"}, {"id": "a2"}])
        self.assertEqual(text.count('{"id"'), 2)

class MediaTests(unittest.TestCase):
    """#1089: every curated photo of the identified site, and its Wikidata id."""

    def media(self) -> "gen.Media":
        pattern = "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/{0}/####px-{0}"
        def image(image_id: str, file: str, width: int, licence: str) -> dict:
            return {
                "id": image_id, "credit": "Autor " + image_id, "license": licence, "width": width,
                "credit_url": "https://commons.wikimedia.org/wiki/File:" + file,
                "file_url": "https://upload.wikimedia.org/wikipedia/commons/a/ab/" + file,
                "thumbnail_url_pattern": pattern.format(file),
                "descriptions": {"m1": 'ruins at <modern id="m1">Tell Hum</modern>'},
            }
        modern = {"m1": {
            "id": "m1",
            "coordinates_source": {"type": "wikidata", "id": "Q59174"},
            "secondary_sources": [{"type": "wikidata", "id": "Q1"}],
            "media": {
                "thumbnail": {"image_id": "i1"},
                "alternate": [{"image_id": "i2"}, {"image_id": "i3"}, {"image_id": "missing"}],
            },
        }}
        images = {
            "i1": image("i1", "A.jpg", 4000, "CC-BY-SA-4.0"),
            "i2": image("i2", "B.jpg", 900, "GFDL"),
            "i3": image("i3", "C.jpg", 300, "CC-BY-3.0"),
        }
        return gen.Media(modern, images)

    @staticmethod
    def identification() -> dict:
        return {"id": "m1", "resolutions": [{"lonlat": "35.5,32.8", "best_path_score": 1, "modern_basis_id": "m1"}]}

    def test_photos_take_the_thumbnail_then_the_alternates(self):
        photos = self.media().photos(self.identification())
        self.assertEqual([p["credit"] for p in photos], ["Autor i1", "Autor i2", "Autor i3"])
        self.assertTrue(photos[0]["url"].endswith("/500px-A.jpg"))
        self.assertTrue(photos[0]["full"].endswith("/1280px-A.jpg"))
        self.assertEqual(photos[0]["licence"], "CC BY-SA 4.0")
        self.assertEqual(photos[0]["caption"], "ruins at Tell Hum")
        # Never a thumbnail wider than the original: its own file then.
        self.assertEqual(photos[1]["full"], "https://upload.wikimedia.org/wikipedia/commons/a/ab/B.jpg")
        self.assertTrue(photos[1]["url"].endswith("/500px-B.jpg"))
        self.assertEqual(photos[2]["url"], "https://upload.wikimedia.org/wikipedia/commons/a/ab/C.jpg")
        self.assertEqual(photos[1]["licence"], "GFDL")

    def test_wikidata_from_the_modern_site(self):
        media = self.media()
        self.assertEqual(media.wikidata(self.identification()), "Q59174")
        del media.modern["m1"]["coordinates_source"]
        self.assertEqual(media.wikidata(self.identification()), "Q1")
        self.assertIsNone(gen.Media({}, {}).wikidata(self.identification()))

    def test_a_site_without_curated_images_keeps_its_own_thumbnail(self):
        identification = {"resolutions": [{"lonlat": "1,2", "best_path_score": 1, "media": {"thumbnail": {
            "credit": "Ori~", "credit_url": "https://commons.wikimedia.org/wiki/File:X.jpg"}}}]}
        photos = gen.Media({}, {}).photos(identification)
        self.assertEqual(len(photos), 1)
        self.assertEqual(photos[0]["credit"], "Ori~")

    def test_the_committed_table_has_capernaums_photos_and_wikidata(self):
        rows = {row["id"]: row for row in json.loads(gen.OUTPUT.read_text(encoding="utf-8"))["places"]}
        capernaum = rows["af2161c"]
        self.assertGreaterEqual(len(capernaum["photos"]), 3)
        self.assertEqual(capernaum["wikidata"], "Q59174")



if __name__ == "__main__":
    unittest.main()
