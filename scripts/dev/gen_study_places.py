#!/usr/bin/env python3
"""Generate the study page's Bible places table (#1048).

Reads the pinned OpenBible.info geocoding data (``data/study/openbible-geocoding.zip``,
CC BY 4.0), the public KJV (``data/bibles/kjv.usfm.zip``) and the licensed SEB and
Roháček modules (``data/bibles-private/``, never committed) and writes
``data/places/places.json``.

    python3 scripts/dev/gen_study_places.py           # write the table
    python3 scripts/dev/gen_study_places.py --check   # CI: fail on drift

What leaves this script is data about places, never verse text: a place's Slovak
name and the stems of the forms found in its chapters, the KJV forms found there,
its location and the dataset's facts put into Slovak through the fixed templates
below (a fact with no template is left out, nothing is made up).

Matching rule (``presenter_core::bible::places`` does the same at run time): a
stem matches at the start of a word, case-sensitive, and the rest of the word
must be one of ``ENDINGS`` (or nothing). An exact form must be the whole word.
Only stems that the matcher finds in the place's own chapters are kept, and only
when they are not mostly found elsewhere (a person's name, a common word).
"""

from __future__ import annotations

import argparse
import difflib
import io
import json
import re
import sqlite3
import sys
import unicodedata
import zipfile
from collections import Counter, defaultdict
from pathlib import Path
from urllib.parse import quote, unquote

REPO = Path(__file__).resolve().parents[2]
SOURCE = REPO / "data" / "study" / "openbible-geocoding.zip"
KJV = REPO / "data" / "bibles" / "kjv.usfm.zip"
PRIVATE = REPO / "data" / "bibles-private"
SLOVAK = (("seb", "seb.bbl.mybible.zip"), ("roh", "rohacek.bbl.mybible.zip"))
CURATED = REPO / "data" / "places" / "curated.json"
OUTPUT = REPO / "data" / "places" / "places.json"

BOOKS = (
    "GEN EXO LEV NUM DEU JOS JDG RUT 1SA 2SA 1KI 2KI 1CH 2CH EZR NEH EST JOB PSA PRO ECC "
    "SNG ISA JER LAM EZK DAN HOS JOL AMO OBA JON MIC NAM HAB ZEP HAG ZEC MAL MAT MRK LUK "
    "JHN ACT ROM 1CO 2CO GAL EPH PHP COL 1TH 2TH 1TI 2TI TIT PHM HEB JAS 1PE 2PE 1JN 2JN "
    "3JN JUD REV"
).split()

# Slovak case endings a stem may carry, longest first where it matters.
ENDINGS = (
    "ovi ami ách ach och ích ých ými ého ému ím ým om ou ov ej mi ia ie iu ii "
    "a e i o u y á é í ó ú ý"
).split()
MIN_STEM = 3
# Stems shorter than this are kept as whole-word forms only.
MIN_FREE_STEM = 4
SIMILARITY = 0.82
# The share of a stem's chapters that must belong to the place.
MIN_OWN_SHARE = 0.34
# README: "An overall total of 500 or higher represents high confidence."
HIGH_CONFIDENCE = 500
MAX_FACTS = 4

LETTER = r"[^\W\d_]"
WORD = re.compile(rf"{LETTER}+(?:-{LETTER}+)*")
CAPITAL = re.compile(rf"(?<![\w-])[A-ZÁÄČĎÉÍĹĽŇÓÔŔŠŤÚÝŽ]{LETTER}*(?:-{LETTER}+)*")
TAG = re.compile(r'<(ancient|modern) id="([^"]+)">([^<]*)</\1>')

KINDS = {
    "settlement": "mesto",
    "region": "územie",
    "mountain": "hora",
    "mountain range": "pohorie",
    "mountain ridge": "horský hrebeň",
    "mountain pass": "horský priesmyk",
    "hill": "vrch",
    "river": "rieka",
    "valley": "údolie",
    "wadi": "vádí",
    "campsite": "táborisko",
    "gate": "brána",
    "island": "ostrov",
    "spring": "prameň",
    "well": "studňa",
    "pool": "rybník",
    "body of water": "vodná plocha",
    "natural area": "prírodná oblasť",
    "structure": "stavba",
    "tree": "strom",
    "road": "cesta",
    "people group": "skupina ľudí",
    "altar": "oltár",
    "district in settlement": "štvrť mesta",
    "field": "pole",
    "garden": "záhrada",
    "hall": "sieň",
    "ford": "brod",
    "cliff": "útes",
    "rock": "skala",
    "stone heap": "kopa kameňov",
    "room": "miestnosť",
    "fortification": "opevnenie",
    "mine": "baňa",
    "promontory": "výbežok",
    "canal": "kanál",
    "forest": "les",
}

# The dataset's description templates (X = a linked place) in Slovak. The
# linked name follows a colon so it needs no declension.
TEMPLATES = (
    (re.compile(r"^X$"), "Poloha: {x}"),
    (re.compile(r"^another name for (?:the )?X$"), "Iné meno pre: {x}"),
    (re.compile(r"^in (?:the )?(?:region )?X$"), "Leží v oblasti: {x}"),
    (re.compile(r"^along (?:the )?X$"), "Leží pozdĺž: {x}"),
    (re.compile(r"^on X$"), "Leží na: {x}"),
    (re.compile(r"^region around X$"), "Oblasť okolo: {x}"),
    (re.compile(r"^within ([\d.]+) (km|m) of (?:the )?X$"), "Do {0} {1} od: {x}"),
    (re.compile(r"^about ([\d.]+) (km|m) around X$"), "Približne {0} {1} okolo: {x}"),
    (re.compile(r"^unknown location$"), "Poloha nie je známa"),
)
NOT_A_PLACE = {
    "person": "osoba",
    "people group": "skupina ľudí",
    "scribal error": "chyba pisára",
    "poetic": "básnický výraz",
    "symbolic": "symbol",
    "deity": "božstvo",
    "name of deity": "meno božstva",
    "textual corruption": "poškodený text",
    "adjective": "prídavné meno",
    "cipher": "šifra",
    "unit of measure or metaphor": "miera alebo obraz",
}


class GeneratorError(RuntimeError):
    """A source is missing or malformed: the table must not be written."""


# ---------------------------------------------------------------- sources


def load_places(path: Path = SOURCE) -> list[dict]:
    with zipfile.ZipFile(path) as archive:
        lines = archive.read("ancient.jsonl").decode("utf-8").splitlines()
    return [json.loads(line) for line in lines if line.strip()]


def usfm_chapters(path: Path = KJV) -> dict[tuple[str, int], str]:
    """(book code, chapter) -> the chapter's words, notes and markers gone."""
    chapters: dict[tuple[str, int], list[str]] = defaultdict(list)
    with zipfile.ZipFile(path) as archive:
        for name in archive.namelist():
            text = archive.read(name).decode("utf-8")
            book = re.search(r"^\\id (\w{3})", text, re.M)
            if not book or book.group(1) not in BOOKS:
                continue
            text = re.sub(r"\\(f|x) .*?\\\1\*", " ", text, flags=re.S)
            text = re.sub(r"\\w ([^|\\]*)\|[^\\]*\\w\*", r"\1", text)
            chapter = 0
            for line in text.splitlines():
                head = re.match(r"\\c (\d+)", line)
                if head:
                    chapter = int(head.group(1))
                    continue
                if chapter:
                    chapters[(book.group(1), chapter)].append(re.sub(r"\\\S+\*?", " ", line))
    return {key: " ".join(lines) for key, lines in chapters.items()}


def mybible_chapters(path: Path) -> dict[tuple[str, int], str]:
    """A MySword module read in memory: no copy of the text lands on disk."""
    with zipfile.ZipFile(path) as archive:
        member = next(n for n in archive.namelist() if n.lower().endswith(".bbl.mybible"))
        data = archive.read(member)
    db = sqlite3.connect(":memory:")
    db.deserialize(data)
    chapters: dict[tuple[str, int], list[str]] = defaultdict(list)
    for book, chapter, scripture in db.execute(
        "SELECT Book, Chapter, Scripture FROM Bible ORDER BY Book, Chapter, Verse"
    ):
        try:
            book, chapter = int(book), int(chapter)
        except (TypeError, ValueError):
            continue
        if not 1 <= book <= len(BOOKS) or scripture is None:
            continue
        text = re.sub(r"<(TS|RF)>.*?<(Ts|Rf)>", " ", scripture, flags=re.S)
        text = re.sub(r"<[^>]+>", " ", text).replace("\xa0", " ")
        chapters[(BOOKS[book - 1], chapter)].append(text)
    db.close()
    return {key: " ".join(lines) for key, lines in chapters.items()}


# ---------------------------------------------------------------- matching


def fold(text: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", text.lower()) if not unicodedata.combining(c)
    )


def skeleton(name: str) -> str:
    """A spelling-blind shape of a name, for English vs Slovak forms."""
    s = fold(name).replace("-", "")
    for a, b in (("ph", "f"), ("th", "t"), ("sh", "s"), ("ch", "h"), ("ck", "k"), ("qu", "kv"),
                 ("x", "ks"), ("w", "v"), ("y", "i"), ("j", "i"), ("z", "s"), ("c", "s"),
                 ("q", "k")):
        s = s.replace(a, b)
    s = s.replace("h", "")
    s = re.sub(r"(.)\1+", r"\1", s)
    return re.sub(r"[aeiou]+$", "", s)


def stem_of(form: str) -> str:
    for ending in sorted(ENDINGS, key=len, reverse=True):
        if form.endswith(ending) and len(form) - len(ending) >= MIN_STEM:
            return form[: -len(ending)]
    return form


def find(text: str, stem: str, exact: bool) -> list[str]:
    """Every word of ``text`` the matcher takes for ``stem`` (the run-time rule)."""
    found = []
    for word in WORD.finditer(text):
        w = word.group(0)
        if exact:
            if w == stem:
                found.append(w)
        elif w.startswith(stem) and (w[len(stem):] in ENDINGS or w == stem):
            found.append(w)
    return found


def similarity(a: str, b: str) -> float:
    x, y = skeleton(a), skeleton(b)
    if not x or not y or x[0] != y[0]:
        return 0.0
    return difflib.SequenceMatcher(None, x, y).ratio()


def similar(form: str, english: list[str], rivals: "Rivals") -> bool:
    """Like one of the place's names, and no closer to another place's name
    (Ekron's forms never land on Hebron)."""
    stem = stem_of(form)
    own = max((similarity(stem, name) for name in english), default=0.0)
    return own >= SIMILARITY and own >= rivals.best(stem)


class Rivals:
    """Every place's names by first skeleton letter: the closest one wins a form."""

    def __init__(self, places: list[dict]):
        self.names: dict[str, set] = defaultdict(set)
        for place in places:
            # "Valley of Achor" still owns "Achor" against Hazor.
            words = [w for name in english_names(place) for w in name.split(" ")]
            for name in words:
                shape = skeleton(name)
                if shape and name[:1].isupper():
                    self.names[shape[0]].add(name)
        self.cache: dict[str, float] = {}

    def best(self, stem: str) -> float:
        if stem not in self.cache:
            shape = skeleton(stem)
            self.cache[stem] = max(
                (similarity(stem, name) for name in self.names.get(shape[:1], ())),
                default=0.0,
            )
        return self.cache[stem]


def english_names(place: dict) -> list[str]:
    """The friendly name and the translations' names that spell the same name.

    ``translation_name_counts`` also holds what a translation wrote in its
    place ("Jews", "Judah" for Jerusalem; a king's name for his land): those
    are other words, never this place's name."""
    friendly = re.sub(r" \d+$", "", place["friendly_id"])
    names = {friendly}
    for name in place.get("translation_name_counts", {}):
        if similar_names(name, friendly):
            names.add(name)
    return sorted(n for n in names if n)


def similar_names(a: str, b: str) -> bool:
    return similarity(a, b) >= SIMILARITY


def place_chapters(place: dict) -> set[tuple[str, int]]:
    chapters = set()
    for verse in place.get("verses", []):
        book, _, rest = verse["usx"].partition(" ")
        if book in BOOKS:
            chapters.add((book, int(rest.split(":")[0])))
    return chapters


def kjv_forms(place: dict, kjv: dict) -> list[str]:
    chapters = place_chapters(place)
    forms = []
    for name in english_names(place):
        if " " in name:
            continue
        if any(find(kjv.get(key, ""), name, True) for key in chapters):
            forms.append(name)
    return forms


def slovak_forms(
    place: dict, bibles: dict[str, dict], index: "StemIndex", rivals: Rivals
) -> tuple[Counter, set]:
    """(surface forms seen in the place's chapters, accepted (stem, exact) pairs).

    A short stem would match too much: its forms are kept whole (exact)."""
    english = [n for n in english_names(place) if " " not in n]
    chapters = place_chapters(place)
    surfaces: Counter = Counter()
    stems: set[tuple[str, bool]] = set()
    for code, texts in bibles.items():
        hits: dict[tuple[str, bool], set] = defaultdict(set)
        for key in sorted(chapters):
            for match in CAPITAL.finditer(texts.get(key, "")):
                form = match.group(0)
                if similar(form, english, rivals):
                    stem = stem_of(form)
                    exact = len(stem) < MIN_FREE_STEM
                    hits[(form if exact else stem, exact)].add(key)
        for (stem, exact), own in sorted(hits.items()):
            everywhere = index.chapters(code, stem, exact)
            if len(own) / max(len(everywhere), 1) < MIN_OWN_SHARE:
                continue
            stems.add((stem, exact))
            for key in sorted(own):
                surfaces.update(find(texts[key], stem, exact))
    return surfaces, stems


class StemIndex:
    """Which chapters of a translation hold a stem (cached)."""

    def __init__(self, bibles: dict[str, dict]):
        self.cache: dict[tuple, set] = {}
        self.words: dict[str, dict[str, dict[str, set]]] = {}
        for code, texts in bibles.items():
            words: dict[str, dict[str, set]] = defaultdict(lambda: defaultdict(set))
            for key, text in texts.items():
                for word in WORD.finditer(text):
                    w = word.group(0)
                    words[w[:MIN_STEM]][w].add(key)
            self.words[code] = words

    def chapters(self, code: str, stem: str, exact: bool) -> set:
        cache_key = (code, stem, exact)
        if cache_key not in self.cache:
            found: set = set()
            for word, keys in self.words[code].get(stem[:MIN_STEM], {}).items():
                if word == stem or (
                    not exact and word.startswith(stem) and word[len(stem):] in ENDINGS
                ):
                    found |= keys
            self.cache[cache_key] = found
        return self.cache[cache_key]


# ---------------------------------------------------------------- facts


def best_resolution(identification: dict) -> dict | None:
    with_place = [r for r in identification.get("resolutions", []) if r.get("lonlat")]
    return max(with_place, key=lambda r: r.get("best_path_score", 0), default=None)


def score(identification: dict) -> int:
    return int(identification.get("score", {}).get("time_total", 0))


# English words that turn a modern name into an English phrase ("near the
# mouth of the Jordan River", "Church of the Holy Sepulchre"): such a text is
# not shown in the Slovak sheet. Transliterated Arabic / Hebrew articles
# (es, el, ed, esh, abu, umm …) are no English words.
ENGLISH_WORDS = frozenset(
    "near between of the and or north south east west northeast northwest southeast "
    "southwest northern southern eastern western mouth road from to in on at area "
    "region around side part upper lower valley river sea city hills hill plain coast "
    "shore site ruins probably possibly unknown lake church holy sepulchre mount "
    "mountain mountains desert brook wilderness island gulf tower temple field well "
    "springs spring gate pool bay range ridge plateau quarter wall".split()
)


def proper_name(text: str) -> bool:
    """A place's own name (Tell es Safi, Khirbet Ai), not an English phrase."""
    words = [w for w in re.split(r"[\s,;()]+", text) if w]
    return bool(words) and not any(w.lower() in ENGLISH_WORDS for w in words)


def translate(description: str, names: dict[str, str], own: tuple[str, str] = ("", "")) -> str | None:
    """A dataset description in Slovak, or None when no template fits."""
    links = TAG.findall(description)
    plain = TAG.sub("X", description).strip()
    if plain.startswith("not a place") or plain.startswith("not a proper name"):
        reason = re.search(r"\((.*)\)", plain)
        head = "Možno nejde o miesto" if plain.startswith("not a place") else "Možno nejde o meno miesta"
        what = NOT_A_PLACE.get(reason.group(1)) if reason else None
        return f"{head} ({what})" if what else head
    if len(links) > 1:
        return None
    linked = ""
    if links:
        kind, ref, text = links[0]
        if kind == "modern" and text == own[0]:
            linked = own[1]
        elif kind == "ancient":
            # An ancient place with no Slovak name would put English here.
            if ref not in names:
                return None
            linked = names[ref]
        elif proper_name(text):
            linked = text
        else:
            return None
    for pattern, template in TEMPLATES:
        match = pattern.match(plain)
        if match:
            return template.format(*match.groups(), x=linked)
    return None


def photo(identification: dict) -> dict | None:
    resolution = best_resolution(identification) or {}
    for holder in (resolution, identification):
        thumb = (holder.get("media") or {}).get("thumbnail") or {}
        url = thumb.get("credit_url", "")
        prefix = "https://commons.wikimedia.org/wiki/File:"
        if url.startswith(prefix) and thumb.get("credit"):
            file = unquote(url[len(prefix):])
            return {
                "url": "https://commons.wikimedia.org/wiki/Special:FilePath/"
                + quote(file.replace(" ", "_"))
                + "?width=480",
                "page": url,
                "credit": thumb["credit"],
                "caption": TAG.sub(lambda m: m.group(3), thumb.get("description", "")),
            }
    return None


def lonlat(resolution: dict) -> list[float]:
    lon, lat = (float(v) for v in resolution["lonlat"].split(","))
    return [round(lon, 5), round(lat, 5)]


# ---------------------------------------------------------------- table


def build(places: list[dict], kjv: dict, bibles: dict[str, dict], curated: dict) -> dict:
    index = StemIndex(bibles)
    rivals = Rivals(places)
    named: dict[str, dict] = {}
    for place in places:
        surfaces, stems = slovak_forms(place, bibles, index, rivals)
        override = curated.get("names", {}).get(place["friendly_id"])
        known = {stem for stem, _ in stems}
        if override and stem_of(override) not in known and override not in surfaces:
            raise GeneratorError(f"{place['friendly_id']}: curated name {override!r} is not in its verses")
        name = override or display_name(surfaces, stems)
        named[place["id"]] = {"place": place, "name": name, "stems": stems}
    names = {pid: entry["name"] for pid, entry in named.items() if entry["name"]}
    rows = []
    for pid, entry in sorted(named.items()):
        row = place_row(entry["place"], entry["name"], entry["stems"], kjv, names)
        if row:
            rows.append(row)
    return {
        "source": "OpenBible.info Bible-Geocoding-Data (CC BY 4.0), commit 7eb18a5e",
        "endings": ENDINGS,
        "places": rows,
    }


def display_name(surfaces: Counter, stems: set) -> str | None:
    """The likeliest nominative the text has: the bare stem (Jeruzalem, Egypt),
    then -a (Galilea), -ia (Samária), -o (Filištínsko), else the most frequent
    form found."""
    if not surfaces:
        return None
    for stem, exact in sorted(stems, key=lambda pair: (-sum(
            n for form, n in surfaces.items() if form.startswith(stem_of(pair[0]))), pair)):
        base = stem_of(stem) if exact else stem
        for form in (base, base + "a", base + "ia", base + "o"):
            if surfaces.get(form):
                return form
    return min(surfaces.items(), key=lambda item: (-item[1], item[0]))[0]


def place_row(place: dict, name: str | None, stems: set, kjv: dict, names: dict) -> dict | None:
    english = re.sub(r" \d+$", "", place["friendly_id"])
    en_forms = kjv_forms(place, kjv)
    free = sorted(stem for stem, exact in stems if not exact)
    exact = sorted(stem for stem, exact in stems if exact)
    if not (free or exact or en_forms):
        return None
    identifications = sorted(place["identifications"], key=score, reverse=True)
    located = [(i, best_resolution(i)) for i in identifications if best_resolution(i)]
    facts = []
    for identification in identifications[:MAX_FACTS]:
        text = translate(identification.get("description", ""), names, (english, name or english))
        if text:
            facts.append({"text": text, "sure": score(identification) >= HIGH_CONFIDENCE})
    row: dict = {
        "id": place["id"],
        "name": name or english,
        "english": english,
        "kind": next((KINDS[t] for t in place.get("types", []) if t in KINDS), "miesto"),
        "sk": free,
        "skExact": exact,
        "en": en_forms,
        "verses": [v["usx"].replace(" ", ".").replace(":", ".") for v in place.get("verses", [])],
        "facts": facts,
    }
    if located:
        top, resolution = located[0]
        row["lonlat"] = lonlat(resolution)
        row["sure"] = score(top) >= HIGH_CONFIDENCE
        radius = resolution.get("geometry_radius_meters") or top.get("geometry_radius_meters")
        if radius:
            row["radius"] = int(radius)
        modern = TAG.findall(resolution.get("description", ""))
        if modern and modern[0][0] == "modern" and proper_name(modern[0][2]):
            row["today"] = modern[0][2]
        picture = photo(top)
        if picture:
            row["photo"] = picture
    return row


def render(table: dict) -> str:
    lines = ["{", f'  "source": {json.dumps(table["source"], ensure_ascii=False)},',
             f'  "endings": {json.dumps(table["endings"], ensure_ascii=False)},', '  "places": [']
    rows = [json.dumps(row, ensure_ascii=False, sort_keys=True) for row in table["places"]]
    lines += [f"    {row}," for row in rows[:-1]] + [f"    {rows[-1]}"] if rows else []
    lines += ["  ]", "}"]
    return "\n".join(lines) + "\n"


def generate() -> str:
    bibles = {}
    for code, file in SLOVAK:
        path = PRIVATE / file
        if not path.is_file():
            raise GeneratorError(f"{path} missing: check out the private Bible modules (#859)")
        bibles[code] = mybible_chapters(path)
    curated = json.loads(CURATED.read_text(encoding="utf-8"))
    return render(build(load_places(), usfm_chapters(), bibles, curated))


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
            print(f"::error::{OUTPUT.relative_to(REPO)} is stale: run scripts/dev/gen_study_places.py",
                  file=sys.stderr)
            return 1
        print("study places table OK")
        return 0
    OUTPUT.write_text(text, encoding="utf-8")
    print(f"wrote {OUTPUT.relative_to(REPO)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
