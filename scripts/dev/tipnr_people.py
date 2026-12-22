#!/usr/bin/env python3
"""The people of the Bible out of STEPBible's TIPNR, reduced (#1102).

TIPNR ("Translators Individualised Proper Names with all References",
STEPBible.org, CC BY 4.0) tells namesakes apart, gives each person's parents,
siblings, partners and offspring and every verse naming them. Its header allows
reformatting and asks not to re-post the raw file, so the repository holds this
extract only (``data/people/tipnr.jsonl``): the people, their relations and
their references, none of its articles.

    python3 scripts/dev/tipnr_people.py <TIPNR file>    # write the extract

The upstream file is pinned by its commit and SHA-256; another file is refused.
"""

from __future__ import annotations

import hashlib
import json
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
EXTRACT = REPO / "data" / "people" / "tipnr.jsonl"
COMMIT = "be4191f0082aeedddb0eff0c02c966292b2bd641"
SHA256 = "d595b9163d32a400bb0ef96b27a6de58335a63da840b82531fe9f5e1d16a318c"
SOURCE = "STEPBible.org TIPNR (CC BY 4.0)"

BOOKS = (
    "GEN EXO LEV NUM DEU JOS JDG RUT 1SA 2SA 1KI 2KI 1CH 2CH EZR NEH EST JOB PSA PRO ECC "
    "SNG ISA JER LAM EZK DAN HOS JOL AMO OBA JON MIC NAM HAB ZEP HAG ZEC MAL MAT MRK LUK "
    "JHN ACT ROM 1CO 2CO GAL EPH PHP COL 1TH 2TH 1TI 2TI TIT PHM HEB JAS 1PE 2PE 1JN 2JN "
    "3JN JUD REV"
).split()

# A form of the name meaning the person. "Group" is the people descended from
# them, "Mentioned" has no name in the text, a "with Variant" row of the same
# references repeats another person's verses ("David" under Judah).
NAMING = ("Named", "Greek", "Aramaic", "Spelled", "Name combined", "(same form with Variant)")
REFERENCE = re.compile(r"^(\w{3})\.(\d+)\.(\d+)")
UNIQUE = re.compile(r"[^,+\t]+?@[^,+\t(]+")


class ExtractError(RuntimeError):
    """The upstream file is not the pinned one, or not as expected."""


def unique_names(cell: str) -> list[str]:
    """``Amram@Exo.6.18-1Ch + Jochebed@Exo.6.20-Num`` as its ids."""
    return [person_id(raw) for raw in UNIQUE.findall(cell)]


def person_id(unique: str) -> str:
    """``Aaron@Exo.4.14-Heb`` -> ``aaron-exo-4-14``: a stable id for a link.
    An unnamed person (``Unnamed#9@Mat.1.15``) keeps the number."""
    head = unique.strip().split("=")[0]
    name, _, where = head.partition("@")
    where = re.match(r"\w{3}\.\d+\.\d+[a-z]?", where)
    if not where:
        raise ExtractError(f"no first reference in {unique!r}")
    return re.sub(r"[^a-z0-9]+", "-", f"{name}-{where.group(0)}".lower()).strip("-")


def english_forms(cell: str) -> list[str]:
    """``Peter =ESV,NIV,KJV; he =ESV,NIV`` -> ``["Peter"]``."""
    forms = []
    for part in cell.split(";"):
        for form in re.sub(r"\s*=.*", "", part).split(","):
            form = form.strip()
            if form[:1].isupper() and form not in forms:
                forms.append(form)
    return forms


def references(cell: str) -> list[str]:
    refs = []
    for raw in cell.split(";"):
        match = REFERENCE.match(raw.strip())
        if match and match.group(1).upper() in BOOKS:
            ref = f"{match.group(1).upper()}.{int(match.group(2))}.{int(match.group(3))}"
            if ref not in refs:
                refs.append(ref)
    return refs


def person(block: str) -> dict | None:
    lines = [line.rstrip("\t\r") for line in block.split("\n") if line.strip()]
    if not lines or "@" not in lines[0]:
        return None
    cells = lines[0].split("\t") + [""] * 9
    kind = next((c.strip() for c in cells[7:] if c.strip() in ("Male", "Female")), "")
    if not kind:
        return None  # a people ("Amorites"), not a person
    father, _, mother = cells[2].partition("+")
    names: dict[str, dict] = {}
    for line in lines[1:]:
        row = line.split("\t") + [""] * 5
        if not row[0].startswith("–"):
            break
        if row[0].strip("– ") not in NAMING:
            continue
        forms, refs = english_forms(row[3]), references(row[4])
        if not forms or not refs:
            continue
        # "Abram|Abraham@..." = a second name; else the person's own.
        key = row[1].split("|")[0] if "|" in row[1] else cells[0].split("@")[0]
        entry = names.setdefault(key.strip(), {"en": [], "refs": []})
        entry["en"] += [f for f in forms if f not in entry["en"]]
        entry["refs"] += [r for r in refs if r not in entry["refs"]]
    return {
        "id": person_id(cells[0]),
        "en": cells[0].split("@")[0].strip(),
        "sex": "f" if kind == "Female" else "m",
        "about": cells[1].strip(),
        "tribe": cells[6].strip().strip(">").strip(),
        "father": (unique_names(father) or [None])[0],
        "mother": (unique_names(mother) or [None])[0],
        "siblings": unique_names(cells[3]),
        "partners": unique_names(cells[4]),
        "children": unique_names(cells[5]),
        "names": [{"name": name, **entry} for name, entry in names.items()],
    }


def extract(text: str) -> list[dict]:
    people = []
    for record in text.split("$=========="):
        head, _, body = record.partition("\n")
        if head.strip().startswith("PERSON"):
            found = person(body)
            if found:
                people.append(found)
    ids = [p["id"] for p in people]
    double = sorted({i for i in ids if ids.count(i) > 1})
    if double:
        raise ExtractError(f"ids used twice: {double[:5]}")
    return sorted(people, key=lambda p: p["id"])


def with_titles(refs: list[str]) -> list[str]:
    """The dataset counts a psalm's title as verse 0; nobody can open that, the
    KJV has the title at verse 1."""
    return list(dict.fromkeys(re.sub(r"\.0$", ".1", ref) for ref in refs))


def load(path: Path = EXTRACT) -> list[dict]:
    lines = path.read_text(encoding="utf-8").splitlines()
    people = [json.loads(line) for line in lines[1:]]
    for person in people:
        for name in person["names"]:
            name["refs"] = with_titles(name["refs"])
    return people


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    data = Path(argv[0]).read_bytes()
    if hashlib.sha256(data).hexdigest() != SHA256:
        print(f"::error::{argv[0]} is not the pinned TIPNR (commit {COMMIT[:8]})", file=sys.stderr)
        return 1
    people = extract(data.decode("utf-8-sig"))
    head = {"source": SOURCE, "commit": COMMIT, "sha256": SHA256}
    lines = [json.dumps(row, ensure_ascii=False) for row in [head, *people]]
    EXTRACT.parent.mkdir(parents=True, exist_ok=True)
    EXTRACT.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"wrote {len(people)} people to {EXTRACT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
