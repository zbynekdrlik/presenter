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
# Consonants a name needs before its vowels may differ (Ram / Rím are too short).
MIN_CONSONANTS = 3
# Shapes this short must agree closer when their lengths differ.
SHORT_SHAPE = 3
SHORT_SIMILARITY = 0.9
NEAR_SHAPE = 0.75
CONSONANT_MATCH = 0.99
# The share of a stem's chapters that must belong to the place.
MIN_OWN_SHARE = 0.34
# README: "An overall total of 500 or higher represents high confidence."
HIGH_CONFIDENCE = 500
# Places with no Slovak form at all (#1056: 203 before the c / namesake /
# consonant rules, 85 after). The rest are names the Slovak Bibles spell too
# far apart (Rím, Judsko, Etiópia) or plain words (Tábor, Ai): a rule change
# that lets more slip past this floor is a regression, a lower count lowers it.
MAX_UNNAMED = 85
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


def skeleton(name: str, slovak: bool = False) -> str:
    """A spelling-blind shape of a name, for English vs Slovak forms.

    A ``c`` is a ``k`` or an ``s`` in English (Carmel, Damascus, Cilicia) but
    always ``ts`` in Slovak (Micpa = Mizpah): the two languages fold it apart
    (#1056: Damask, Karmel, Kána, Micpa were never matched)."""
    s = fold(name).replace("-", "")
    if slovak:
        s = s.replace("ch", "h").replace("c", "s")
    else:
        # Latin ae / oe read e (Caesarea = Cézarea, Phoenicia = Fenícia).
        s = s.replace("ae", "e").replace("oe", "e")
        s = re.sub(r"c(?=[eiy])", "s", s.replace("ch", "h").replace("ck", "k"))
        s = s.replace("c", "k")
        # A Latin / Greek ending Slovak drops or declines (Damascus = Damask,
        # Cyprus = Cypru): Cypr stays Cyprus's, never Syria's. English only:
        # a Slovak stem keeps its letters (Alúš, Arum, Chúš).
        s = re.sub(r"(?<=[^aeiou])(us|um|os)$", "", s)
    for a, b in (("ph", "f"), ("th", "t"), ("sh", "s"), ("qu", "kv"),
                 ("x", "ks"), ("w", "v"), ("y", "i"), ("j", "i"), ("z", "s"), ("q", "k")):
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


def similarity(slovak: str, english: str) -> float:
    """How close a Slovak form is to an English name (1.0 = the same shape).

    The same consonants in the same order (p = f) on a shape already near
    (``NEAR_SHAPE``) count as nearly the same shape when there are at least
    ``MIN_CONSONANTS`` of them: Slovak spells the vowels its own way (Ninive =
    Nineveh, #1056)."""
    x, y = skeleton(slovak, slovak=True), skeleton(english)
    # A Slovak form may keep a Greek ending (Patmos) or not (Damask): both
    # shapes are tried, never one that loses the stem's letters (Alúš).
    cut = re.sub(r"(?<=[^aeiou])(us|um|os)$", "", x)
    if len(cut) >= MIN_STEM and shape_similarity(cut, y) > shape_similarity(x, y):
        x = cut
    shape = shape_similarity(x, y)
    if min(len(x), len(y)) <= SHORT_SHAPE and len(x) != len(y) and shape < SHORT_SIMILARITY:
        # A short name a letter longer or shorter is another name (Kasluch is
        # the Casluhim, never Calah): only near-identical counts.
        return min(shape, SIMILARITY - 0.01)
    if (shape >= NEAR_SHAPE and len(consonants(x)) >= MIN_CONSONANTS
            and consonants(x) == consonants(y)):
        # Just below an exact shape: a place spelled exactly so keeps the
        # form (Gézer stays Gezer's, never Geshur's).
        return max(shape, CONSONANT_MATCH)
    return shape


def consonants(shape: str) -> str:
    return re.sub(r"[aeiou]", "", shape.replace("p", "f"))


def shape_similarity(x: str, y: str) -> float:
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
            shape = skeleton(stem, slovak=True)
            # The plain shape only: a rival's consonants alone never take a
            # form its own place spells closer (Salamín stays Salamis's).
            self.cache[stem] = max(
                (shape_similarity(shape, skeleton(name))
                 for name in self.names.get(shape[:1], ())),
                default=0.0,
            )
        return self.cache[stem]


def friendly_name(place: dict) -> str:
    """``Ramah 3`` → ``Ramah``: the name several places share."""
    return re.sub(r" \d+$", "", place["friendly_id"])


def english_names(place: dict) -> list[str]:
    """The friendly name and the translations' names that spell the same name.

    ``translation_name_counts`` also holds what a translation wrote in its
    place ("Jews", "Judah" for Jerusalem; a king's name for his land): those
    are other words, never this place's name."""
    friendly = friendly_name(place)
    names = {friendly}
    for name in place.get("translation_name_counts", {}):
        if similar_names(name, friendly):
            names.add(name)
    return sorted(n for n in names if n)


def similar_names(a: str, b: str) -> bool:
    """Two English names of one place (the translations' spellings)."""
    return shape_similarity(skeleton(a), skeleton(b)) >= SIMILARITY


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
    place: dict,
    bibles: dict[str, dict],
    index: "StemIndex",
    rivals: Rivals,
    namesakes: set | None = None,
    per_code: dict[str, Counter] | None = None,
) -> tuple[Counter, set]:
    """(surface forms seen in the place's chapters, accepted (stem, exact) pairs).

    A short stem would match too much: its forms are kept whole (exact).
    ``namesakes``: the chapters of every place with the same name (seven
    Ramahs, four Mizpahs): their chapters are no "elsewhere" (#1056), the
    reader tells them apart by the verse. ``per_code`` (filled when given):
    the surface forms per translation."""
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
            ours = everywhere & (namesakes or set()) | own
            if len(ours) / max(len(everywhere), 1) < MIN_OWN_SHARE:
                continue
            stems.add((stem, exact))
            for key in sorted(own):
                found = find(texts[key], stem, exact)
                surfaces.update(found)
                if per_code is not None:
                    per_code.setdefault(code, Counter()).update(found)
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

    def known(self, word: str) -> bool:
        """The word is written somewhere in the SEB (the reader's spelling)."""
        words = self.words.get(SLOVAK[0][0], {})
        return word in words.get(word[:MIN_STEM], {})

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


COMMONS_FILE = "https://commons.wikimedia.org/wiki/File:"
# Wikimedia serves thumbnails at its standard widths only.
THUMB_WIDTH = 500
FULL_WIDTH = 1280
MAX_PHOTOS = 4


def photo(identification: dict) -> dict | None:
    """The identification's own thumbnail, when its modern site has no
    curated images (a Special:FilePath link at the standard widths)."""
    resolution = best_resolution(identification) or {}
    for holder in (resolution, identification):
        thumb = (holder.get("media") or {}).get("thumbnail") or {}
        url = thumb.get("credit_url", "")
        if url.startswith(COMMONS_FILE) and thumb.get("credit"):
            file = quote(unquote(url[len(COMMONS_FILE):]).replace(" ", "_"))
            path = "https://commons.wikimedia.org/wiki/Special:FilePath/" + file
            return {
                "url": f"{path}?width={THUMB_WIDTH}",
                "full": f"{path}?width={FULL_WIDTH}",
                "page": url,
                "credit": thumb["credit"],
                "licence": "",
                "caption": TAG.sub(lambda m: m.group(3), thumb.get("description", "")),
            }
    return None


def licence_label(raw: str) -> str:
    """`CC-BY-SA-4.0` → `CC BY-SA 4.0`; anything else as written."""
    match = re.fullmatch(r"CC-([A-Z-]+?)-(\d(?:\.\d)?)", raw)
    if match:
        return f"CC {match.group(1)} {match.group(2)}"
    return raw.replace("-", " ") if raw.upper().startswith("CC0") else raw


class Media:
    """OpenBible's modern sites and curated images (the same pinned commit as
    ancient.jsonl): every photo of a place's identified site, its Wikidata id."""

    def __init__(self, modern: dict[str, dict], images: dict[str, dict]):
        self.modern = modern
        self.images = images

    def site(self, identification: dict) -> dict | None:
        resolution = best_resolution(identification) or {}
        for key in (resolution.get("modern_basis_id"), identification.get("id")):
            if key and key in self.modern:
                return self.modern[key]
        return None

    def photos(self, identification: dict) -> list[dict]:
        site = self.site(identification)
        media = (site or {}).get("media") or {}
        ids = [(media.get("thumbnail") or {}).get("image_id")]
        ids += [alt.get("image_id") for alt in media.get("alternate", [])]
        found = []
        for image_id in ids:
            image = self.images.get(image_id or "")
            if not image or not image.get("credit_url", "").startswith(COMMONS_FILE):
                continue
            found.append(self.image_row(image, site["id"]))
            if len(found) == MAX_PHOTOS:
                break
        if not found:
            single = photo(identification)
            return [single] if single else []
        return found

    @staticmethod
    def image_row(image: dict, site_id: str) -> dict:
        pattern = image.get("thumbnail_url_pattern", "")
        width = int(image.get("width") or 0)

        def sized(px: int) -> str:
            if not pattern or (width and width <= px):
                return image["file_url"]
            return pattern.replace("####", str(px))

        description = image.get("descriptions", {}).get(site_id) or next(
            iter(image.get("descriptions", {}).values()), ""
        )
        return {
            "url": sized(THUMB_WIDTH),
            "full": sized(FULL_WIDTH),
            "page": image["credit_url"],
            "credit": image.get("credit") or image.get("author", ""),
            "licence": licence_label(image.get("license", "")),
            "caption": TAG.sub(lambda m: m.group(3), description),
        }

    def wikidata(self, identification: dict) -> str | None:
        site = self.site(identification) or {}
        source = site.get("coordinates_source") or {}
        if source.get("type") == "wikidata" and source.get("id"):
            return source["id"]
        for secondary in site.get("secondary_sources", []):
            if secondary.get("type") == "wikidata" and secondary.get("id"):
                return secondary["id"]
        return None


def load_media(path: Path = SOURCE) -> Media:
    with zipfile.ZipFile(path) as archive:
        def rows(name: str) -> dict[str, dict]:
            lines = archive.read(name).decode("utf-8").splitlines()
            return {row["id"]: row for row in (json.loads(line) for line in lines if line.strip())}

        return Media(rows("modern.jsonl"), rows("image.jsonl"))


def lonlat(resolution: dict) -> list[float]:
    lon, lat = (float(v) for v in resolution["lonlat"].split(","))
    return [round(lon, 5), round(lat, 5)]


# ---------------------------------------------------------------- table


def build(
    places: list[dict], kjv: dict, bibles: dict[str, dict], curated: dict, media: Media | None = None
) -> dict:
    index = StemIndex(bibles)
    rivals = Rivals(places)
    named: dict[str, dict] = {}
    namesakes: dict[str, set] = defaultdict(set)
    for place in places:
        namesakes[friendly_name(place)] |= place_chapters(place)
    for place in places:
        per_code: dict[str, Counter] = {}
        surfaces, stems = slovak_forms(
            place, bibles, index, rivals, namesakes[friendly_name(place)], per_code
        )
        override = curated.get("names", {}).get(place["friendly_id"])
        known = {stem for stem, _ in stems}
        if override and stem_of(override) not in known and override not in surfaces:
            raise GeneratorError(f"{place['friendly_id']}: curated name {override!r} is not in its verses")
        # The title is the SEB's spelling (what the reader reads), the
        # Roháček's only for a place the SEB never names (Damask, not Damaškus).
        name = override or title(per_code, surfaces, stems, friendly_name(place), index.known)
        named[place["id"]] = {"place": place, "name": name, "stems": stems}
    # The word for who lives there is too far from the place's English name for
    # the rules (Týrčan, Tyre): by hand, and only as a word the Bibles write.
    listed = {place["friendly_id"] for place in places}
    for friendly, people in curated.get("inhabitants", {}).items():
        unknown = [stem for stem in people if not any(index.chapters(code, stem, False) for code in bibles)]
        if friendly not in listed or unknown:
            raise GeneratorError(f"curated inhabitants of {friendly!r}: not in the text {unknown}")
    names = {pid: entry["name"] for pid, entry in named.items() if entry["name"]}
    rows = []
    for pid, entry in sorted(named.items()):
        row = place_row(entry["place"], entry["name"], entry["stems"], kjv, names, media)
        if row:
            people = curated.get("inhabitants", {}).get(entry["place"]["friendly_id"])
            if people:
                row["inhabitants"] = people
            rows.append(row)
    return {
        "source": "OpenBible.info Bible-Geocoding-Data (CC BY 4.0), commit 7eb18a5e",
        "endings": ENDINGS,
        "places": rows,
    }


def nominative(
    base: str, english: str, surfaces: Counter, known=lambda word: True
) -> str | None:
    """A stem's nominative by the English name's ending: -ia → +ia (Samária;
    +a after i / y: Sýri → Sýria), -a / -ah → +a (Ráma, Micpa, Chóba, Tekóa), a
    consonant → the bare stem (Damask, Kedeš, Gát), -us / -os → +us / +os
    unless the bare stem is in the text (Cyprus, but Efez, Týr, Samos). A
    bare stem (or +ia / +a) and any vowel ending (Galilea, Betánia, Jericho)
    only as a word ``known`` from the Bibles' text, else ``None``."""
    tail = fold(english)
    if tail.endswith("ia"):
        if fold(base).endswith(("sk", "ck")):
            return base + "o"  # Filištínsko, Macedónsko
        return base + ("a" if fold(base)[-1:] in ("i", "y") else "ia")
    if re.search(r"(a|ah)$", tail):
        # A Hebrew -ah the Slovak writes -ach is the bare stem (Kálach).
        return base if tail.endswith("ah") and fold(base).endswith("ch") else base + "a"
    base = base.rstrip("-")
    ending = re.search(r"[^aeiou](us|os)$", tail)
    if ending:
        if surfaces.get(base) or fold(base).endswith(ending.group(1)):
            return base  # Efez, Samos
        return base + ending.group(1)
    if tail.endswith("um"):
        for form in (base + "on", base + "um", base):
            if surfaces.get(form) or known(form):
                return form
        return None
    if re.search(r"([^aeiouyh]|[tsckp]h)$", tail):
        # The bare stem only when the Bibles write it as a word (Kedeš, Gát);
        # Antioch is no Slovak word: Antiochie / Antiochii decline Antiochia.
        for form in (base, base + "ia", base + "a"):
            if surfaces.get(form) or known(form):
                return form
        if any(f in surfaces for f in (base + "ie", base + "ii", base + "iu")):
            return base + "ia"
        return None
    # -e / -ee / -y / -o (Galilee, Bethany, Jericho): a form the Bibles write.
    for form in (base + tail[-1:], base + "a", base + "ia", base + "o", base):
        if known(form):
            return form
    return None


def adjective(form: str) -> bool:
    """Akrabímskeho, Jorkeámovho, Gibbárových, a cut stem Gedersk: a word
    made from the name (never a land in -sko: Filištínsko; never Damask)."""
    return bool(re.search(
        r"(sk|ck)(ý|á|é|ej|ého|ému|ým|om|ou|ých|ými|eho|eh|i|ia)$"
        r"|[^aeiouáéíóúýä](sk|ck)$|ov(a|u|e|i|o|ej|ho|h|ých|ým|ými|ou)?$|(ťan|čan|ďan|ťania|čania|ďania)$",
        form,
    ))


def spelled_like(form: str, english: str) -> float:
    """How close the letters are, an English sh read as š (Šeba, not Seba,
    for Sheba)."""
    english = english.lower().replace("sh", "š")
    return difflib.SequenceMatcher(None, form.lower(), english).ratio()


def title(
    per_code: dict[str, Counter], surfaces: Counter, stems: set, english: str,
    known=lambda word: True,
) -> str | None:
    """The SEB's spelling (what the reader reads: Damask, not the Roháček's
    Damašek) when the SEB names the place about as often and gives a real
    name; else every translation's forms (one stray SEB hit — Chakmóniho for
    Ammon, Dalmanutského — is no title)."""
    seb = per_code.get(SLOVAK[0][0], Counter())
    rest = sum(surfaces.values()) - sum(seb.values())
    if seb and sum(seb.values()) * 3 >= rest:
        name = display_name(seb, stems, english, known)
        if name and not adjective(name):
            return name
    name = display_name(surfaces, stems, english, known)
    # Only a possessive or a demonym in the text (Abiezerova, Azmáveťanov):
    # the English name is the better title.
    return None if name and adjective(name) else name


def display_name(
    surfaces: Counter, stems: set, english: str = "", known=lambda word: True
) -> str | None:
    """The place's nominative, never an inflected hit as the title (#1056:
    "Chóbu", "Rámy", "Sýr").

    When the English name's ending gives the stems' ``nominative``, the
    candidates are those and every form the place's verses hold: the one
    closest to the English name wins (English names are nominatives), on a
    tie the stem's nominative, then the most frequent form — the title even
    when only declined forms are in its verses. Otherwise the bare stem,
    then -a, -ia, -o as found, else the most frequent form."""
    if not surfaces:
        return None
    ordered = sorted(stems, key=lambda pair: (-sum(
        n for form, n in surfaces.items() if form.startswith(stem_of(pair[0]))), pair))
    # Only stems whose forms are in the shown text (the SEB's Damask, never
    # the Roháček's Damašk).
    shown = [(stem, exact) for stem, exact in ordered
             if any(form.startswith(stem_of(stem) if exact else stem) for form in surfaces)]
    ruled = [
        form
        for stem, exact in shown
        if (form := nominative(stem_of(stem) if exact else stem, english, surfaces, known))
    ] if english else []
    if ruled:
        candidates: dict[str, int] = {
            re.sub(r"-[a-zá-ž]{1,3}$", "", form).rstrip("-"): 1
            for form in surfaces if not adjective(form)
        }
        candidates.update({form: 0 for form in ruled if not adjective(form)})
        if candidates:
            ranked = sorted(
                candidates.items(),
                key=lambda item: (-round(similarity(item[0], english), 6), item[1],
                                  -surfaces.get(item[0], 0),
                                  -round(spelled_like(item[0], english), 6), item[0]),
            )
            best = ranked[0][0]
            tied = [f for f, _ in ranked if round(similarity(f, english), 6)
                    == round(similarity(best, english), 6)]
            # A stem cut too short (Šešach → Šeš): a form spelled clearly
            # closer to the English name wins the tie.
            closer = max(tied, key=lambda f: (spelled_like(f, english), -len(f)))
            if spelled_like(closer, english) >= spelled_like(best, english) + 0.15:
                return closer
            return best
    vowel = fold(english)[-1:] if english and fold(english)[-1:] in "aeiouy" else ""
    for stem, exact in ordered:
        base = stem_of(stem) if exact else stem
        for form in dict.fromkeys((base + vowel, base, base + "a", base + "ia", base + "o")):
            if surfaces.get(form):
                return form
    best = min(surfaces.items(), key=lambda item: (-item[1], item[0]))[0]
    return re.sub(r"-[a-zá-ž]{1,3}$", "", best)  # Chadrach-u = Chadrach


def place_row(
    place: dict, name: str | None, stems: set, kjv: dict, names: dict, media: Media | None = None
) -> dict | None:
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
        media = media or Media({}, {})
        pictures = media.photos(top)
        if pictures:
            row["photos"] = pictures
        wikidata = media.wikidata(top)
        if wikidata:
            row["wikidata"] = wikidata
    return row


def lost_places(before: dict, after: dict) -> list[str]:
    """Places the committed table named in Slovak that the new one does not
    (#1056 review: a net count hid Caesarea dropping out and five places
    losing every form)."""
    named = {row["id"]: row for row in after["places"]}
    return sorted(
        f"{row['id']} {row['name']}"
        for row in before["places"]
        if (row["sk"] or row["skExact"])
        and not (named.get(row["id"], {}).get("sk") or named.get(row["id"], {}).get("skExact"))
    )


def unnamed_count(table: dict) -> int:
    """The places no Slovak word can open (never underlined in SEB / ROH)."""
    return sum(1 for row in table["places"] if not row["sk"] and not row["skExact"])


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
    table = build(load_places(), usfm_chapters(), bibles, curated, load_media())
    unnamed = unnamed_count(table)
    print(f"places: {len(table['places'])}, with no Slovak form: {unnamed} (floor {MAX_UNNAMED})")
    if unnamed > MAX_UNNAMED:
        raise GeneratorError(f"{unnamed} places have no Slovak form, the floor is {MAX_UNNAMED}")
    if OUTPUT.is_file():
        lost = lost_places(json.loads(OUTPUT.read_text(encoding="utf-8")), table)
        allowed = set(curated.get("unnamedOk", {}))
        lost = [entry for entry in lost if entry.split(" ")[0] not in allowed]
        if lost:
            raise GeneratorError(
                "places lost every Slovak form (fix the rule, or list the id in curated.json "
                f"unnamedOk with a reason): {', '.join(lost)}"
            )
    return render(table)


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
