#!/usr/bin/env python3
"""Generate the study page's table of the people of the Bible (#1102).

Reads our reduced extract of STEPBible's TIPNR (``data/people/tipnr.jsonl``,
CC BY 4.0, see ``tipnr_people.py``) and the licensed SEB and Roháček modules
(``data/bibles-private/``, never committed) and writes ``data/people/people.json``.

    python3 scripts/dev/gen_study_people.py           # write the table
    python3 scripts/dev/gen_study_people.py --check   # CI: fail on drift

What leaves this script is data about people, never verse text: names, the
stems of their forms, relations and references.

How a Slovak form is found, per ENGLISH name over all its namesakes (their
verses together, so John and James separate): a capitalised word whose verses
agree with the name's. It is taken when it is spelled like the name
(``gen_study_places.similarity``) or, unlike it (Moses = Mojžiš, Solomon =
Šalamún), when the verses agree strongly and with no other name better.

The matching rule at run time is ``presenter_core::bible::people``: a stem at the
start of a word, the rest one of ``ENDINGS`` or nothing, tried for the people
the dataset names in that chapter, the verse's own first.
"""

from __future__ import annotations

import argparse
import json
import re
import sqlite3
import sys
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

import gen_study_places as places
import tipnr_people as tipnr

REPO = Path(__file__).resolve().parents[2]
CURATED = REPO / "data" / "people" / "curated.json"
OUTPUT = REPO / "data" / "people" / "people.json"

# The singular cases of a name; the places' plurals would cut Henoch to Hen.
CASES = "ovi eho emu iho ího imu ímu om em ou ov a e i o u y á é í ó ú ý".split()
# Whose somebody is (Dávidova, Sárin).
POSSESSIVE = "ovho ovmu ovom ovej ovou ových ovým ovými ova ove ovo ovu".split()
FEMININE = "iných iným inými inho inmu inom inej inou ina ine ino inu in".split()
STEM_ENDINGS = sorted([*CASES, *POSSESSIVE], key=lambda e: (-len(e), e))
ENDINGS = [*CASES, *POSSESSIVE, *FEMININE]
MIN_STEM = 2
# The share of a form's verses that must be the name's: low, because a form is
# looked for only in the person's own verses (Amalek and Gilead are mostly a
# people and a land).
MIN_OWN = 0.05
# Agreement (F1) of verses alone, for a form not spelled like the name.
MIN_ALIGNED = 0.6
MIN_ALIGNED_VERSES = 3
# The same beside a form that is spelled like the name (a companion in most verses).
MIN_ALIGNED_BESIDE = 0.75
# How much closer another name's spelling must be to take a form its verses fit
# better too (Joacház is Jehoahaz's, never his father's Joash).
CLOSER = 0.05
# What a similar spelling is worth against another name's better agreement.
SPELLING_BONUS = 0.35
# A form this rare against the name's best one is a slip, not a second spelling.
MIN_OF_BEST = 0.08
# Lower-case uses that make a stem a plain word ("No", "Dan"): whole forms only.
PLAIN_WORD = 3
# People with a relation and several verses, but no Slovak form (never
# underlined): a rule change that lets more slip is a regression.
MAX_UNNAMED = 0
# The dataset's fillers of a line's gaps (Matthew 1:15, Ithamar to Eli).
PLACEHOLDER = "unnamed-"

WELL_KNOWN = {
    "moses-exo-2-10": "Mojžiš", "solomon-2sa-5-14": "Šalamún", "david-rut-4-17": "Dávid",
    "jesus-isa-7-14": "Ježiš Kristus", "peter-mat-4-18": "Peter", "abraham-gen-11-26": "Abrahám",
}


class GeneratorError(RuntimeError):
    """A source is missing or a rule let a known name slip."""


Verse = tuple[str, int, int]


def verse(ref: str) -> Verse:
    book, chapter, number = ref.split(".")
    return book, int(chapter), int(number)


def module_verses(path: Path) -> dict[Verse, str]:
    """A MySword module read in memory: no copy of the text lands on disk."""
    with zipfile.ZipFile(path) as archive:
        member = next(n for n in archive.namelist() if n.lower().endswith(".bbl.mybible"))
        data = archive.read(member)
    db = sqlite3.connect(":memory:")
    db.deserialize(data)
    out: dict[Verse, str] = {}
    for book, chapter, number, text in db.execute(
        "SELECT Book, Chapter, Verse, Scripture FROM Bible"
    ):
        try:
            key = places.BOOKS[int(book) - 1], int(chapter), int(number)
        except (TypeError, ValueError, IndexError):
            continue
        if text:
            text = re.sub(r"<(TS|RF)>.*?<(Ts|Rf)>", " ", text, flags=re.S)
            out[key] = re.sub(r"<[^>]+>", " ", text).replace("\xa0", " ")
    db.close()
    return out


def stem_of(form: str, words: Counter) -> str:
    """The form without its ending; a name that itself declines in the text
    (Absalom, Absaloma) keeps its letters."""
    if not form.endswith("ov") and any(words[form + e] for e in ("a", "ovi", "om")):
        return form
    for ending in STEM_ENDINGS:
        if form.endswith(ending) and len(form) - len(ending) >= MIN_STEM:
            return form[: -len(ending)]
    return form


def near(verses: set[Verse]) -> set[Verse]:
    """A translation numbers a verse off (a psalm's title, a split)."""
    return {(b, c, v + off) for b, c, v in verses for off in (-1, 0, 1)}


class Text:
    """One translation: which verses hold a capitalised word's stem."""

    def __init__(self, verses: dict[Verse, str]):
        self.verses = verses
        self.stems: dict[str, set[Verse]] = defaultdict(set)
        self.words: Counter = Counter()
        self.lower: Counter = Counter()
        for text in verses.values():
            self.words.update(places.WORD.findall(text))
        self.stem_of = {w: stem_of(w, self.words) for w in self.words if w[0].isupper()}
        for word, count in self.words.items():
            if not word[0].isupper():
                self.lower[word] += count
        for key, text in verses.items():
            for word in places.WORD.findall(text):
                if word in self.stem_of:
                    self.stems[self.stem_of[word]].add(key)

    def in_verses(self, verses: set[Verse]) -> set[str]:
        return {
            self.stem_of[word]
            for key in verses
            for word in places.WORD.findall(self.verses.get(key, ""))
            if word in self.stem_of
        }

    def agreement(self, stem: str, verses: set[Verse]) -> tuple[float, float]:
        """(F1, precision) of a stem's verses against the name's."""
        held = self.stems[stem]
        around = near(verses)
        recall = sum(1 for b, c, v in verses if any((b, c, v + o) in held for o in (-1, 0, 1)))
        recall /= len(verses)
        precision = len(held & around) / len(held)
        both = recall + precision
        return (2 * recall * precision / both if both else 0.0), precision


def spelled(stem: str, english: str) -> float:
    return places.similarity(stem, english)


class Names:
    """The Slovak stems of every English name, per translation."""

    def __init__(self, people: list[dict], texts: dict[str, Text], curated: dict):
        self.texts = texts
        self.curated = curated
        self.verses: dict[str, set[Verse]] = defaultdict(set)
        for person in people:
            for name in person["names"]:
                self.verses[name["name"]] |= {verse(ref) for ref in name["refs"]}
        self.scores: dict[tuple[str, str], list[tuple[float, float, float, str]]] = {}
        self.owner: dict[tuple[str, str], tuple[float, str]] = {}
        self.claims: dict[tuple[str, str], list[tuple[float, float]]] = defaultdict(list)
        for english in sorted(self.verses):
            for code in sorted(texts):
                self.score(english, code)

    def score(self, english: str, code: str) -> None:
        text, verses = self.texts[code], self.verses[english]
        found = []
        for stem in sorted(text.in_verses(near(verses) if len(verses) < 4 else verses)):
            if len(stem) < MIN_STEM:
                continue
            like = spelled(stem, english)
            agreed, own = text.agreement(stem, verses)
            if agreed < 0.3 and like < places.SIMILARITY:
                continue
            found.append((agreed, like, own, stem))
            self.claims[(code, stem)].append((like, agreed))
            value = agreed + (SPELLING_BONUS if like >= places.SIMILARITY else 0)
            if value > self.owner.get((code, stem), (0.0, ""))[0]:
                self.owner[(code, stem)] = (value, english)
        self.scores[(english, code)] = sorted(found, reverse=True)

    def stems(self, english: str, code: str) -> list[str]:
        """The name's stems in a translation, the best first."""
        fixed = self.curated["stems"].get(english, {}).get(code)
        if fixed is not None:
            return fixed
        scores = self.scores[(english, code)]
        taken = [
            (agreed + SPELLING_BONUS, stem) for agreed, like, own, stem in scores
            if like >= places.SIMILARITY and own >= MIN_OWN
            and not any(l > like + CLOSER and a > agreed for l, a in self.claims[(code, stem)])
        ]
        enough = MIN_ALIGNED_BESIDE if taken else MIN_ALIGNED
        if len(self.verses[english]) >= MIN_ALIGNED_VERSES:
            taken += [
                (agreed, stem) for agreed, like, _, stem in scores
                if like < places.SIMILARITY and agreed >= enough
                and self.owner[(code, stem)][1] == english and not places.adjective(stem)
            ]
        taken.sort(key=lambda pair: (-pair[0], pair[1]))
        held = self.texts[code].stems
        most = max((len(held[stem]) for _, stem in taken), default=0)
        return [stem for _, stem in taken if len(held[stem]) >= most * MIN_OF_BEST]


def seen_forms(text: Text, stems: list[str], verses: set[Verse]) -> Counter:
    forms: Counter = Counter()
    for key in near(verses):
        for word in places.WORD.findall(text.verses.get(key, "")):
            if text.stem_of.get(word) in stems:
                forms[word] += 1
    return forms


# A declined man's name whose stem is the whole name: (its end, the English end).
BARE = ((r"[uú]$", r"hu$"), (r"[aeiouáéíóú]j$", r"i$"), (r"ch$", r"[aeo]h$"),
        (r"[ie]áš$", r"(a|ah)$"), (r"š$", r"sh$"))


def nominative(text: Text, stem: str, name: dict, sex: str, forms: Counter) -> str:
    """The name itself, not a declined hit: the bare stem when the Bible writes
    it (Dávid, Mojžiš), else with the vowel the English name ends in (Jozua,
    Noe, Omri); a woman's ends in -a (Dína, known only as Dínu)."""
    english = places.fold(name["name"])
    if forms[stem]:
        return stem
    if sex == "m" and any(
        re.search(mine, stem) and re.search(theirs, english) for mine, theirs in BARE
    ):
        return stem
    vowel = "a" if re.search(r"[ae]h$", english) else english[-1].replace("y", "i")
    if sex == "f" and forms[stem + "a"]:
        return stem + "a"
    if vowel not in "aeiou":
        return stem + "a" if sex == "f" else stem
    known = [stem + v for v in "aeiouáéí" if forms[stem + v]]
    if not known and stem.endswith(vowel):
        return stem
    if stem + vowel in known or not known:
        return stem + vowel
    return stem + "a" if sex == "f" or known == [stem + "u"] else known[0]


def name_row(name: dict, sex: str, names: Names) -> dict:
    """One name of a person: its forms in both Slovak translations."""
    english, verses = name["name"], {verse(ref) for ref in name["refs"]}
    stems: set[str] = set()
    exact: set[str] = set()
    title = None
    for code, _ in places.SLOVAK:
        text = names.texts[code]
        found = names.stems(english, code)
        forms = seen_forms(text, found, verses)
        used = [s for s in found if any(text.stem_of[form] == s for form in forms)]
        for stem in used:
            if text.lower[stem.lower()] > PLAIN_WORD:
                exact |= {form for form in forms if text.stem_of[form] == stem}
            else:
                stems.add(stem)
        if used and title is None:
            title = nominative(text, used[0], name, sex, forms)
    row = {"en": sorted(name["en"]), "refs": name["refs"]}
    if title:
        row["sk"] = title
    if stems:
        row["stems"] = sorted(stems)
    if exact:
        row["exact"] = sorted(exact)
    return row


def of_the_person(person: dict, refs: list[str], curated: dict, with_fathers: set[str]) -> list[str]:
    """The fathers of the tribes: only the verses about the man. The dataset
    gives them their tribe's and their kingdom's verses too (Judah 811 times)."""
    if person["id"] not in curated["nations"]:
        return refs
    own = tuple(curated["ownChapters"])
    return [
        ref for ref in refs
        if ref in with_fathers or f"{ref.rsplit('.', 1)[0]}.".startswith(own)
    ]


def without_placeholders(people: list[dict]) -> dict[str, list]:
    """The dataset fills the gaps of a line with nameless people. They go, and
    whoever stood below a gap gets the forefather above it."""
    known = {person["id"]: person for person in people}
    below: dict[str, list] = {}
    for person in people:
        father = person["father"]
        while father in known and father.startswith(PLACEHOLDER):
            father = known[father]["father"]
        if father != person["father"]:
            below[person["id"]] = [person["father"], father]
    return below


def relations(person: dict, known: dict[str, dict], curated: dict) -> dict:
    # Said once, of either of the two.
    drop = {
        other for one, others in curated["notRelated"].items() for pair in others
        for me, other in ((one, pair), (pair, one)) if me == person["id"]
    }
    row: dict = {}
    for key in ("father", "mother"):
        if person[key] in known and person[key] not in drop:
            row[key] = person[key]
    for key in ("partners", "siblings", "children"):
        kept = [other for other in person[key] if other in known and other not in drop]
        if kept:
            row[key] = kept
    return row


def unnamed_title(person: str, curated: dict) -> str | None:
    """``a-wife-of-lot-gen-19-15`` stands in a tree by what she was."""
    match = re.match(r"(?:a-)?([a-z0-9]+)-of-", person) or re.match(r"(unnamed)-", person)
    return curated["unnamed"].get(match.group(1)) if match else None


def known_ids(curated: dict, known: dict) -> None:
    """A curated line about nobody is a typo or a dataset change."""
    ids = [*curated["nations"], *curated["legalFather"],
           *curated["namedFather"], *curated["forefather"]]
    for key in ("names", "otherNames", "notRelated", "lived", "reigned", "appears", "tribeOf", "roleOf"):
        ids += curated[key]
    for others in (*curated["notRelated"].values(), *curated["otherPerson"].values()):
        ids += others
    lost = sorted(i for i in ids if i not in known)
    if lost:
        raise GeneratorError(f"curated.json names people the dataset lacks: {lost}")


def with_moved_verses(people: list[dict], curated: dict) -> list[dict]:
    """A verse the dataset gives to a namesake (Mark 15:47, the mother of Joses)."""
    for ref, (wrong, right) in curated["otherPerson"].items():
        known = {person["id"]: person for person in people}
        taken = [name for name in known[wrong]["names"] if ref in name["refs"]]
        if not taken:
            raise GeneratorError(f"{wrong} is not named in {ref}")
        first = known[right]["names"][0]
        moved = {
            wrong: [{**name, "refs": [r for r in name["refs"] if r != ref]}
                    for name in known[wrong]["names"]],
            right: [{**first, "refs": [*first["refs"], ref]}, *known[right]["names"][1:]],
        }
        people = [{**p, "names": moved.get(p["id"], p["names"])} for p in people]
    return people


def as_titled(forms: list[dict], title: str) -> None:
    """A curated title has the first case of a name the texts only decline
    ("Zebedeja"), so the name itself is written that way too."""
    for form in forms:
        for word in title.split(" "):
            if any(places.fold(word).startswith(places.fold(s)) for s in form.get("stems", [])):
                form["sk"] = word


def build(people: list[dict], texts: dict[str, Text], curated: dict) -> dict:
    known = {person["id"]: person for person in people}
    known_ids(curated, known)
    people = with_moved_verses(people, curated)
    known = {person["id"]: person for person in people}
    names = Names(people, texts, curated)
    with_fathers = {
        ref
        for person in people if person["id"] in ("abraham-gen-11-26", "isaac-gen-17-19")
        for name in person["names"] for ref in name["refs"]
    }
    below = without_placeholders(people)
    rows, alone = [], []
    lone: set[str] = set()
    for person in people:
        if person["id"].startswith(PLACEHOLDER):
            continue
        if person["id"] in below:
            person = {**person, "father": below[person["id"]][1]}
        children = [
            next((i for i in curated["namedFather"] if below.get(i, [0, 0])[1] == person["id"]), None)
            if child.startswith(PLACEHOLDER) else child
            for child in person["children"]
        ]
        person = {**person, "children": [child for child in children if child]}
        related = relations(person, known, curated)
        forms = []
        for name in person["names"]:
            refs = of_the_person(person, name["refs"], curated, with_fathers)
            if refs:
                forms.append(name_row({**name, "refs": refs}, person["sex"], names))
        row = {"id": person["id"], "english": person["en"], "sex": person["sex"]}
        title = curated["names"].get(person["id"]) or next(
            (form["sk"] for form in forms if "sk" in form), None
        ) or unnamed_title(person["id"], curated)
        if title:
            row["name"] = title
        if person["id"] in curated["names"]:
            as_titled(forms, title)
        for wrong, right in curated["otherNames"].get(person["id"], {}).items():
            for form in forms:
                if form.get("sk") == wrong:
                    if right:
                        form["sk"] = right
                        continue
                    # Another word of those verses was taken for the name.
                    for key in ("sk", "stems", "exact"):
                        form.pop(key, None)
                        if key in forms[0]:
                            form[key] = forms[0][key]
        role = curated["roles"].get(person["about"].split(" living")[0])
        if person["id"] in curated["roleOf"]:
            row["role"] = curated["roleOf"][person["id"]]
        elif role:
            row["role"] = role[0 if person["sex"] == "m" else 1]
        tribe = curated["tribes"].get(person["tribe"])
        if tribe:
            row["tribe"] = tribe
        for years in ("lived", "reigned"):
            if person["id"] in curated[years]:
                row[years] = curated[years][person["id"]]
        if person["id"] in curated["appears"]:
            years = curated["appears"][person["id"]]
            row.update({"appears": years} if years else {"undated": True})
        if person["id"] in curated["tribeOf"]:
            row.pop("tribe", None)
            if curated["tribeOf"][person["id"]]:
                row["tribe"] = curated["tribeOf"][person["id"]]
        if person["id"] in curated["legalFather"]:
            row["fatherIs"] = "legal"
        elif person["id"] in curated["forefather"] or (
            person["id"] in below and person["id"] not in curated["namedFather"]
        ):
            row["fatherIs"] = "forefather"
        # Without a relative somebody is worth a tap only by name (#1130).
        opens = related or ("name" in row and tappable({"names": forms}))
        (rows if opens else alone).append({**row, **related, "names": forms})
        if not related:
            lone.add(row["id"])
    # Who only descends from somebody is not among the children there.
    descend = {row["id"] for row in rows if row.get("fatherIs") == "forefather"}
    for row in rows:
        children = [child for child in row.pop("children", []) if child not in descend]
        if children:
            row["children"] = children
    return {
        "source": f"{tipnr.SOURCE}, commit {tipnr.COMMIT[:8]}",
        "endings": ENDINGS,
        "people": with_namesakes_forms(rows, lone),
        "namesakes": namesakes(alone, rows),
    }


def chapters(name: dict) -> set[str]:
    return {ref.rsplit(".", 1)[0] for ref in name["refs"]}


def forms_of(name: dict) -> set[str]:
    return {places.fold(form) for key in ("en", "stems", "exact") for form in name.get(key, [])}


def names_by_chapter(rows: list[dict]) -> dict[str, list[dict]]:
    held: dict[str, list[dict]] = defaultdict(list)
    for row in rows:
        for name in row["names"]:
            for chapter in chapters(name):
                held[chapter].append(name)
    return held


def with_shared_forms(name: dict, held: dict[str, list[dict]]) -> dict | None:
    """The name with the Slovak forms of its namesakes in the same chapters:
    the data knows Mary Magdalene as "Magdalene" alone. `None` = has none."""
    shared = [
        other for chapter in sorted(chapters(name)) for other in held[chapter]
        if other is not name and forms_of(name) & forms_of(other)
    ]
    if not shared:
        return None
    forms = {
        key: sorted({form for one in (name, *shared) for form in one.get(key, [])})
        for key in ("stems", "exact")
    }
    return {**name, **{key: some for key, some in forms.items() if some}}


def namesakes(alone: list[dict], rows: list[dict]) -> list[dict]:
    """People who open nothing, but whose name in the chapter of somebody of
    the table is not that somebody's (one of the two Ananiases of the Acts)."""
    held = names_by_chapter(rows)
    kept = []
    for row in alone:
        names = [name for name in (with_shared_forms(one, held) for one in row["names"]) if name]
        if names:
            kept.append({**row, "names": names})
    return kept


def with_namesakes_forms(rows: list[dict], lone: set[str]) -> list[dict]:
    held = names_by_chapter(rows)
    return [
        {**row, "names": [with_shared_forms(name, held) or name for name in row["names"]]}
        if row["id"] in lone else row
        for row in rows
    ]


def tribes_agree(rows: list[dict]) -> None:
    tribe = {row["id"]: row.get("tribe") for row in rows}
    wrong = [
        row["id"] for row in rows
        if row.get("tribe") and tribe.get(row.get("father")) not in (None, row["tribe"])
    ]
    if wrong:
        raise GeneratorError(f"another tribe than the father's: {wrong}")


def tappable(row: dict) -> bool:
    return len({ref for name in row["names"] for ref in name["refs"]}) > 1


def unnamed(table: dict) -> list[str]:
    return [row["id"] for row in table["people"] if tappable(row) and "name" not in row]


def checked(table: dict) -> dict:
    found = {row["id"]: row.get("name") for row in table["people"]}
    wrong = {i: found.get(i) for i, name in WELL_KNOWN.items() if found.get(i) != name}
    if wrong:
        raise GeneratorError(f"well-known names changed: {wrong}")
    tribes_agree(table["people"])
    missing = unnamed(table)
    print(f"people: {len(found)}, named in several verses with no Slovak form: "
          f"{len(missing)} (floor {MAX_UNNAMED})")
    if len(missing) > MAX_UNNAMED:
        raise GeneratorError(f"no Slovak form: {', '.join(missing)}")
    return table


def render(table: dict) -> str:
    rows = [json.dumps(row, ensure_ascii=False, sort_keys=True) for row in table["people"]]
    others = [json.dumps(row, ensure_ascii=False, sort_keys=True) for row in table["namesakes"]]
    return "\n".join([
        "{",
        f'  "source": {json.dumps(table["source"], ensure_ascii=False)},',
        f'  "endings": {json.dumps(table["endings"], ensure_ascii=False)},',
        '  "people": [',
        ",\n".join(f"    {row}" for row in rows),
        "  ],",
        '  "namesakes": [',
        ",\n".join(f"    {row}" for row in others),
        "  ]",
        "}",
    ]) + "\n"


def generate() -> str:
    texts = {}
    for code, file in places.SLOVAK:
        path = places.PRIVATE / file
        if not path.is_file():
            raise GeneratorError(f"{path} missing: check out the private Bible modules (#859)")
        texts[code] = Text(module_verses(path))
    curated = json.loads(CURATED.read_text(encoding="utf-8"))
    return render(checked(build(tipnr.load(), texts, curated)))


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
            print(f"::error::{OUTPUT.relative_to(REPO)} is stale: run scripts/dev/gen_study_people.py",
                  file=sys.stderr)
            return 1
        print("study people table OK")
        return 0
    OUTPUT.write_text(text, encoding="utf-8")
    print(f"wrote {OUTPUT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
