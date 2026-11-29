//! Spoken numbers → numbers (#852 C4, spec §7.1), chosen per WORD, never per
//! mic: a wrong-language mic still detects. English cardinals ("one hundred
//! nineteen", "twenty three") and the book ordinals first / second / third;
//! Slovak cardinals and ordinals 1–199 in every case and gender ("tretia",
//! "šestnásty", "v trinástej", "dvadsiaty prvý", "stodevätnásty"). "three
//! sixteen" stays two numbers (a unit never takes a teen), which is how a
//! chapter and a verse are said.

use super::tokens::{Kind, Token};

const EN_UNITS: &[(&str, u16)] = &[
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
];

const EN_TEENS: &[(&str, u16)] = &[
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
];

const EN_TENS: &[(&str, u16)] = &[
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
];

/// Ordinals that number a book ("first Corinthians").
const EN_ORDINALS: &[(&str, u16)] = &[("first", 1), ("second", 2), ("third", 3)];

/// Slovak cardinals (folded), units.
const SK_UNITS: &[(&str, u16)] = &[
    ("jeden", 1),
    ("jedna", 1),
    ("jedno", 1),
    ("jednu", 1),
    ("dva", 2),
    ("dve", 2),
    ("tri", 3),
    ("styri", 4),
    ("pat", 5),
    ("sest", 6),
    ("sedem", 7),
    ("osem", 8),
    ("devat", 9),
];

/// Teens: the cardinal (`šestnásť` → `sestnast`) is also the ordinal stem.
const SK_TEENS: &[(&str, u16)] = &[
    ("desat", 10),
    ("jedenast", 11),
    ("dvanast", 12),
    ("trinast", 13),
    ("strnast", 14),
    ("patnast", 15),
    ("sestnast", 16),
    ("sedemnast", 17),
    ("osemnast", 18),
    ("devatnast", 19),
];

const SK_TENS: &[(&str, u16)] = &[
    ("dvadsat", 20),
    ("tridsat", 30),
    ("styridsat", 40),
    ("patdesiat", 50),
    ("sestdesiat", 60),
    ("sedemdesiat", 70),
    ("osemdesiat", 80),
    ("devatdesiat", 90),
];

/// Ordinal stems (folded); a word is a stem plus one of [`SK_ENDINGS`].
const SK_ORDINAL_UNITS: &[(&str, u16)] = &[
    ("prv", 1),
    ("druh", 2),
    ("tret", 3),
    ("stvrt", 4),
    ("piat", 5),
    ("siest", 6),
    ("siedm", 7),
    ("osm", 8),
    ("deviat", 9),
];

const SK_ORDINAL_TEENS: &[(&str, u16)] = &[
    ("desiat", 10),
    ("jedenast", 11),
    ("dvanast", 12),
    ("trinast", 13),
    ("strnast", 14),
    ("patnast", 15),
    ("sestnast", 16),
    ("sedemnast", 17),
    ("osemnast", 18),
    ("devatnast", 19),
];

const SK_ORDINAL_TENS: &[(&str, u16)] = &[
    ("dvadsiat", 20),
    ("tridsiat", 30),
    ("styridsiat", 40),
    ("patdesiat", 50),
    ("sestdesiat", 60),
    ("sedemdesiat", 70),
    ("osemdesiat", 80),
    ("devatdesiat", 90),
];

/// Case and gender endings of a Slovak ordinal (hard `pekný` and soft
/// `cudzí`, folded): `tretí tretieho tretiemu tretom tretím tretia tretej
/// tretiu treťou tretie …`.
const SK_ENDINGS: &[&str] = &[
    "y", "i", "eho", "ieho", "emu", "iemu", "om", "ym", "im", "a", "ia", "ej", "u", "iu", "ou",
    "e", "ie", "ych", "ich", "ymi", "imi",
];

/// `stý` and its cases; never `sté` (folded `ste` = "you are").
const SK_HUNDREDTH: &[&str] = &[
    "sty", "steho", "stemu", "stom", "stym", "sta", "stej", "stu", "stou",
];

fn table(words: &[(&str, u16)], word: &str) -> Option<u16> {
    words.iter().find(|(w, _)| *w == word).map(|(_, v)| *v)
}

/// A stem from `stems` plus a Slovak ordinal ending.
fn stem_ordinal(stems: &[(&str, u16)], word: &str) -> Option<u16> {
    stems.iter().find_map(|(stem, value)| {
        let ending = word.strip_prefix(stem)?;
        SK_ENDINGS.contains(&ending).then_some(*value)
    })
}

/// A Slovak ordinal in one word: 1–99 below a hundred, or `sto` + one
/// (`stodevätnásty`, `stodvadsiaty`) and `stý` itself.
fn sk_ordinal_word(word: &str) -> Option<u16> {
    if SK_HUNDREDTH.contains(&word) {
        return Some(100);
    }
    if let Some(rest) = word.strip_prefix("sto").filter(|rest| !rest.is_empty()) {
        return sk_ordinal_below_100(rest).map(|value| 100 + value);
    }
    sk_ordinal_below_100(word)
}

fn sk_ordinal_below_100(word: &str) -> Option<u16> {
    stem_ordinal(SK_ORDINAL_UNITS, word)
        .or_else(|| stem_ordinal(SK_ORDINAL_TEENS, word))
        .or_else(|| stem_ordinal(SK_ORDINAL_TENS, word))
        .or_else(|| {
            // `dvadsiatyprvy` written as one word.
            SK_ORDINAL_TENS.iter().find_map(|(stem, tens)| {
                let rest = word.strip_prefix(stem)?;
                SK_ENDINGS.iter().find_map(|ending| {
                    let unit = rest.strip_prefix(ending)?;
                    stem_ordinal(SK_ORDINAL_UNITS, unit).map(|u| tens + u)
                })
            })
        })
}

/// A Slovak cardinal in one word: `sto`, `dvadsať`, `dvadsaťjeden`,
/// `stodvadsať`, `šestnásť`.
fn sk_cardinal_word(word: &str) -> Option<u16> {
    if word == "sto" {
        return Some(100);
    }
    if let Some(rest) = word.strip_prefix("sto").filter(|rest| !rest.is_empty()) {
        return sk_cardinal_below_100(rest).map(|value| 100 + value);
    }
    sk_cardinal_below_100(word)
}

fn sk_cardinal_below_100(word: &str) -> Option<u16> {
    table(SK_UNITS, word)
        .or_else(|| table(SK_TEENS, word))
        .or_else(|| table(SK_TENS, word))
        .or_else(|| {
            SK_TENS.iter().find_map(|(tens_word, tens)| {
                let unit = word.strip_prefix(tens_word)?;
                table(SK_UNITS, unit).map(|u| tens + u)
            })
        })
}

/// One parsed number: its value, whether it is an ordinal, words used.
struct Spoken {
    value: u16,
    ordinal: bool,
    used: usize,
}

/// The English cardinal starting at `words[0]`: `[unit hundred [and]]
/// (tens [unit] | teen | unit)`.
fn english(words: &[&str]) -> Option<Spoken> {
    let first = *words.first()?;
    if let Some(value) = table(EN_ORDINALS, first) {
        return Some(Spoken {
            value,
            ordinal: true,
            used: 1,
        });
    }
    let (mut value, mut used) = if first == "a" && words.get(1) == Some(&"hundred") {
        (1, 1)
    } else {
        let (below, used) = english_below_100(words)?;
        (below, used)
    };
    if words.get(used) == Some(&"hundred") && value < 10 {
        value *= 100;
        used += 1;
        let mut after = used;
        if words.get(after) == Some(&"and") {
            after += 1;
        }
        if let Some((rest, more)) = english_below_100(&words[after.min(words.len())..]) {
            value += rest;
            used = after + more;
        }
    }
    Some(Spoken {
        value,
        ordinal: false,
        used,
    })
}

fn english_below_100(words: &[&str]) -> Option<(u16, usize)> {
    let first = *words.first()?;
    if let Some(tens) = table(EN_TENS, first) {
        let unit = words.get(1).and_then(|next| table(EN_UNITS, next));
        return Some(match unit {
            Some(unit) => (tens + unit, 2),
            None => (tens, 1),
        });
    }
    table(EN_TEENS, first)
        .or_else(|| table(EN_UNITS, first))
        .map(|value| (value, 1))
}

/// The Slovak number starting at `words[0]`: an ordinal (`dvadsiaty prvý` =
/// two words), else a cardinal (`dvadsať jeden` = two words).
fn slovak(words: &[&str]) -> Option<Spoken> {
    let first = *words.first()?;
    if let Some(value) = sk_ordinal_word(first) {
        let unit = (value % 10 == 0 && value % 100 != 0 && value % 100 >= 20)
            .then(|| {
                words
                    .get(1)
                    .and_then(|next| stem_ordinal(SK_ORDINAL_UNITS, next))
            })
            .flatten();
        return Some(Spoken {
            value: value + unit.unwrap_or(0),
            ordinal: true,
            used: 1 + usize::from(unit.is_some()),
        });
    }
    let value = sk_cardinal_word(first)?;
    let unit = (value % 10 == 0 && value % 100 >= 20)
        .then(|| words.get(1).and_then(|next| table(SK_UNITS, next)))
        .flatten();
    Some(Spoken {
        value: value + unit.unwrap_or(0),
        ordinal: false,
        used: 1 + usize::from(unit.is_some()),
    })
}

/// Turn every run of number words into one [`Kind::Num`].
pub(super) fn spoken_numbers(tokens: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let words: Vec<&str> = tokens[index..]
            .iter()
            .take(6)
            .map_while(Token::word)
            .collect();
        let spoken = english(&words).or_else(|| slovak(&words));
        match spoken {
            Some(spoken) => {
                let last = index + spoken.used - 1;
                out.push(Token {
                    kind: Kind::Num {
                        value: spoken.value,
                        ordinal: spoken.ordinal,
                        digits: false,
                    },
                    start: tokens[index].start,
                    end: tokens[last].end,
                });
                index = last + 1;
            }
            None => {
                let mut token = tokens[index].clone();
                if let Kind::Word(word) = &token.kind {
                    if is_range_word(word) {
                        token.kind = Kind::Range;
                    }
                }
                out.push(token);
                index += 1;
            }
        }
    }
    out
}

/// "through", "to", "až" between two verses (the grammar decides whether a
/// range is meant: only after a verse).
fn is_range_word(word: &str) -> bool {
    matches!(word, "through" | "thru" | "to" | "till" | "until" | "az")
}
