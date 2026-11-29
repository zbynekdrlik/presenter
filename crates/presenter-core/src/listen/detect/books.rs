//! A book named in speech (#852 C4, spec §7.1): the A resolver's name table
//! (`resolver::parse`), never a second one. Speech is not typing, so only an
//! EXACT match of a whole phrase counts (no prefix, no fuzzy: "general" is
//! not Genesis), a key of at least three letters, never a common word that
//! happens to be a key ("mal" = Malachi, "sám" = Samuel in Slovak).

use crate::bible::resolver::names_table::{BOOK_CODES, BOOK_KEYS};
use crate::bible::resolver::{parse, MatchKind, ParsedQuery};

use super::tokens::{Kind, Token};

/// Words the phrase may hold that the resolver's fold does not drop: Slovak
/// case forms of "list" / "kniha" / "evanjelium" ("v prvom liste Korinťanom").
const INNER_FILLERS: &[&str] = &[
    "liste",
    "listu",
    "listom",
    "listoch",
    "knihe",
    "knihu",
    "knihou",
    "evanjeliu",
    "evanjelia",
    "evanjeliom",
];

/// Keys of the name table that are everyday words in English or Slovak.
const COMMON_WORD_KEYS: &[&str] = &[
    "act", "sam", "son", "mal", "nam", "sud", "lev", "par", "per", "pet", "pete", "mar", "nar",
    "pro", "ros", "kin", "kis", "kig", "king", "kral", "zid", "joe", "jam", "jame", "tim", "phil",
    "sol", "song", "kaz", "kol", "kor", "kra", "luk", "lam", "mat", "num", "numb", "obd", "pis",
    "tes", "rim", "est", "dan", "gen", "col", "gal", "rom", "rev", "heb", "eph", "hos", "mic",
    "nah", "hab", "hag", "zep", "zac", "tit", "jud", "ams", "sma", "ptr", "pies", "plac", "pris",
    "sos", "sof", "ezd", "jon",
];

/// A book found in the tokens: where it is and what the resolver read.
#[derive(Debug, Clone)]
pub(super) struct FoundBook {
    /// Token range `[first, end)` of the phrase.
    pub(super) first: usize,
    pub(super) end: usize,
    /// The resolver's reading of the phrase (no chapter/verse part yet).
    pub(super) query: ParsedQuery,
}

/// The longest phrase starting at `index` that names a book, if any:
/// an optional ordinal (`1`, `first`, `prvom`) and 1–4 words.
pub(super) fn book_at(tokens: &[Token], index: usize) -> Option<FoundBook> {
    let (ordinal, words_from) = match tokens.get(index)?.kind {
        Kind::Num {
            value,
            ordinal,
            digits,
        } if (1..=3).contains(&value) => {
            // A digit numbers a book only right before its name; a spoken
            // cardinal ("one Corinthians") never does.
            if !(ordinal || digits) {
                return None;
            }
            // `2. Korinťanom`: the dot right after the digit is the ordinal's.
            let num_end = tokens[index].end;
            let dotted = tokens
                .get(index + 1)
                .is_some_and(|dot| dot.kind == Kind::Stop && dot.start == num_end);
            (Some(value), index + 1 + usize::from(dotted && digits))
        }
        Kind::Word(_) => (None, index),
        _ => return None,
    };
    let words: Vec<&str> = tokens[words_from..]
        .iter()
        .take(4)
        .map_while(Token::word)
        .collect();
    (1..=words.len()).rev().find_map(|len| {
        let kept: Vec<&str> = words[..len]
            .iter()
            .copied()
            .filter(|w| !INNER_FILLERS.contains(w))
            .collect();
        let text = match ordinal {
            Some(n) => format!("{n} {}", kept.join(" ")),
            None => kept.join(" "),
        };
        let query = parse(&text);
        accepted(&query, ordinal.is_some()).then(|| FoundBook {
            first: index,
            end: words_from + len,
            query,
        })
    })
}

fn accepted(query: &ParsedQuery, has_ordinal: bool) -> bool {
    let Some(best) = query.candidates.first() else {
        return false;
    };
    // The best book must be one the phrase names EXACTLY (a Slovak "Marka"
    // ranks above the English "Mark" as a prefix of the same book: fine).
    // The resolver keeps one candidate per book (its best form), so the
    // exact form is looked up in the resolver's own table.
    let exact = best.kind == MatchKind::Exact
        || BOOK_KEYS.iter().any(|(key, _, index, _)| {
            *key == query.key && BOOK_CODES.get(usize::from(*index)) == Some(&best.code.as_str())
        });
    if !exact || query.key.len() < 3 {
        return false;
    }
    if !has_ordinal && COMMON_WORD_KEYS.contains(&query.key.as_str()) {
        return false;
    }
    // A typed ordinal must fit the book (`2 John`, never `4 John`); without
    // one a numbered book is its first ("Corinthians" = 1 Corinthians).
    best.penalty <= 1 && (!has_ordinal || best.penalty == 0)
}
