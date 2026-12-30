#!/usr/bin/env python3
"""What the server refuses, a person reads: every refusal is a Slovak sentence.

A page shows the words of a refusal as they are (#1142). Until 1.19.0 half of
them were English, and some were the raw text of a failed database statement.
This goes through every sentence that can become the answer to a page: the text
given to ``AppError``, ``Refusal`` and the refusing ``RepositoryError``s, and the
``#[error("…")]`` of each rule whose words the routes pass on.

A sentence is refused when it has an English word that no Slovak sentence has, or
when it has neither a Slovak letter nor a Slovak word. One that is put together
before the call (``let words = …``) is read there.
What is broken inside the server goes to the log, so ``AppError::fault`` and the
``detail`` for programmers stay English. So does a rule that has a constant
``TOLD``: the page gets that sentence, and the rule's own words are for the log.

``LEFT_OUT`` names the files whose answers no page shows. One that has nothing to
leave out any more is a problem as well.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
CRATES = ROOT / "crates"
ROUTES = "presenter-server/src/router"

LEFT_OUT = {
    f"{ROUTES}/integrations/ndi.rs": "a display's program reads the status",
    f"{ROUTES}/integrations/ndi_whep.rs": "a display's program reads the status",
    f"{ROUTES}/listen.rs": "a microphone of the test builds",
    f"{ROUTES}/sync.rs": "the presenter of the other hall asks",
    f"{ROUTES}/transcripts.rs": "a program with a key asks",
}

# Passed on in another way than `by_rule::<…>` or `downcast_ref::<…>` in a route.
PASSED_ON = {
    "AiError",
    "DriveError",
    "DriveLinkError",
    "FontParseError",
    "NoCopy",
    "SlideValidationError",
    "StreamValidationError",
    "TipValidationError",
}

CALL = re.compile(
    r"\b(?:AppError::(?:new|bad_request|not_found|unprocessable|conflict|service_unavailable)"
    r"|Refusal::(?:new|unfit|not_there)"
    r"|RepositoryError::(?:NotFound|TargetNotFound|Conflict|ConflictDetail|Invalid))\("
)
NAMED = re.compile(r"\b(?:by_rule|downcast_ref|downcast)::<(?:\w+::)*(\w+)>")
TYPE = re.compile(r"\b(?:enum|struct) (\w+)\b[^{;]*\{")
ERROR = re.compile(r"#\[error\(")
TEXT = re.compile(r'"((?:[^"\\]|\\.)*)"', re.DOTALL)
NAME = re.compile(r"\b(?:(\w+)::)?([A-Z][A-Z_]{2,})\b")
CONSTANT = re.compile(r'\bconst ([A-Z_]+): &str\s*=\s*"((?:[^"\\]|\\.)*)"')
TOLD = re.compile(r'\bimpl (\w+) \{\s*pub const TOLD: &str = "((?:[^"\\]|\\.)*)"')
TESTS = re.compile(r"^#\[cfg\(test\)\]\nmod \w+ \{", re.MULTILINE)
COMMENT = re.compile(r"^[ \t]*//.*$", re.MULTILINE)
VALUE = re.compile(r"\{[^{}]*\}")
ENGLISH = re.compile(
    r"\b(?:the|an|and|or|of|is|are|was|not|no|must|cannot|could|only|with|without|between|this|that|it"
    r"|found|missing|invalid|unknown|unsupported|already|empty|failed|error|expected|required|requires"
    r"|does|exist|exists|exceeds|too|value|name|request)\b",
    re.IGNORECASE,
)
WORD = re.compile(r"[a-z]{3,}", re.IGNORECASE)
SLOVAK = re.compile(
    r"[áäčďéíĺľňóôŕšťúýž]"
    r"|\b(?:je|nie|na|sa|tu|tam|do|si|pre|alebo|neexistuje|potrebuje|odpovedala|neodpovedal|zadaj)\b",
    re.IGNORECASE,
)
# The last argument, when it is a bare name.
BARE = re.compile(r"(?:^|,)\s*([a-z]\w*),?\s*\)$")
PAIR = {"(": ")", "{": "}"}


def closed(text, start):
    """The place after the bracket that closes the one before ``start``."""
    opening = text[start - 1]
    depth, at, quoted = 1, start, False
    while at < len(text) and depth:
        mark = text[at]
        if quoted:
            at += mark == "\\"
            quoted = mark != '"'
        elif mark == '"':
            quoted = True
        else:
            depth += (mark == opening) - (mark == PAIR[opening])
        at += 1
    return at


def code_of(path):
    """The file without its comments and its tests; every line stays in place."""
    text = COMMENT.sub(lambda found: " " * len(found[0]), path.read_text(encoding="utf-8"))
    tests = TESTS.search(text)
    return text[: tests.start()] if tests else text


def english(sentence):
    """What in the sentence is not Slovak; None when all of it is."""
    said = VALUE.sub(" ", sentence)
    word = ENGLISH.search(said)
    if word is None and not SLOVAK.search(said):
        word = WORD.search(said)
    return word and word[0]


def made_before(text, start, end):
    """Where the sentence is put together that the call at ``start`` gets by a name."""
    bare = BARE.search(text[start:end])
    function = text.rfind("\nfn ", 0, start)
    made = bare and text.rfind(f"let {bare[1]} = ", max(function, 0), start)
    if not made or made < 0:
        return None
    at = made
    while text[at] != ";":
        at = closed(text, at + 1) if text[at] in PAIR else at + 1
    return made, at


def places(text, passed_on):
    """Where in the file sentences for a page stand."""
    by_a_sentence = {told[1] for told in TOLD.finditer(text)}
    for call in CALL.finditer(text):
        place = call.end(), closed(text, call.end())
        yield made_before(text, *place) or place
    for kind in TYPE.finditer(text):
        if kind[1] not in passed_on or kind[1] in by_a_sentence:
            continue
        # A struct has its `#[error(…)]` above, an enum inside.
        above = text.rfind("\n\n", 0, kind.start())
        for error in ERROR.finditer(text, max(above, 0), closed(text, kind.end())):
            yield error.end(), closed(text, error.end())
    for told in TOLD.finditer(text):
        if told[1] in passed_on:
            yield told.start(2) - 1, told.end()


def is_a_test(path):
    in_tests = "tests" in path.parts or path.is_relative_to("presenter-server/src/recordings")
    return in_tests or path.stem.endswith("tests") or path.stem == "fixture"


class Constants:
    """The sentences that have a name; two files may give the same one to two of them."""

    def __init__(self, files):
        self.of = {name: {one[1]: one[2] for one in CONSTANT.finditer(text)} for name, text in files.items()}

    def told(self, file, module, name):
        def among(names):
            return next((self.of[one][name] for one in names if name in self.of[one]), None)

        in_module = [one for one in self.of if one.endswith((f"/{module}.rs", f"/{module}/mod.rs"))]
        return among(in_module) or among([file]) or among(self.of) or ""


def problems(crates, left_out=None):
    left_out = LEFT_OUT if left_out is None else left_out
    files = {}
    for path in sorted(crates.glob("presenter-*/src/**/*.rs")):
        name = path.relative_to(crates).as_posix()
        ours = not name.startswith("presenter-ui/") and "/bin/" not in name and "/mock_integrations/" not in name
        if ours and not is_a_test(path.relative_to(crates)):
            files[name] = code_of(path)
    routes = [text for name, text in files.items() if name.startswith(ROUTES) and name not in left_out]
    passed_on = PASSED_ON | {kind for text in routes for kind in NAMED.findall(text)}
    # A stored row that is broken is a fault; its refusals are found by their calls.
    passed_on.discard("RepositoryError")

    constants = Constants(files)

    found, needless = [], set(left_out)
    for name, text in files.items():
        for start, end in places(text, passed_on):
            said = [(one.start(), one[1]) for one in TEXT.finditer(text, start, end)]
            named = NAME.finditer(TEXT.sub(lambda one: " " * len(one[0]), text[start:end]))
            said += [(start + one.start(), constants.told(name, one[1], one[2])) for one in named]
            for at, sentence in said:
                word = english(sentence)
                if not word:
                    continue
                if name in left_out:
                    needless.discard(name)
                    continue
                line = text.count("\n", 0, at) + 1
                found.append(f"{name}:{line}: {word!r} in {sentence!r}")
    found += [f"{name}: nothing to leave out here any more" for name in sorted(needless)]
    return found


def main():
    found = problems(CRATES)
    for problem in found:
        print(f"::error::a refusal that a person reads is not Slovak: {problem}")
    if found:
        return 1
    print("every refusal that a page can show is a Slovak sentence")
    return 0


if __name__ == "__main__":
    sys.exit(main())
