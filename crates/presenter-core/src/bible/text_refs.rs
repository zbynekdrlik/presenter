//! Bible references inside a running text (#1100): `Joz 9:3, 9`, `1 Krn 6:60`,
//! `2Sam 2:12–16`, `Joz 10:1–12, 10:28`. The study reader makes them tappable.
//!
//! Only a reference with a colon counts, and only behind a name the resolver
//! knows, so a year, a time or a scale never becomes a link.

use serde::{Deserialize, Serialize};

use super::resolver::names_table::{BOOK_CODES, BOOK_KEYS};
use super::resolver::{fold_book_text, parse, MatchKind};

/// The longest chapter and verse numbers of any book (Psalm 150, 119:176).
const MAX_CHAPTER: u16 = 150;
const MAX_VERSE: u16 = 176;
/// A book's name has at most this many words ("Skutky svätých apoštolov").
const MAX_NAME_WORDS: usize = 3;

/// One reference: where it stands in the text (byte offsets) and what it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRef {
    pub start: usize,
    pub end: usize,
    /// Where the numbers start, behind the book's name; `start` for a
    /// reference without a name of its own (the `9` of `Joz 9:3, 9`).
    pub numbers: usize,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    pub verse_end: Option<u16>,
}

/// A reference the reader can open: the words `start..end` (byte offsets) of a
/// text, and the passage in the numbering of the translation being read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextLink {
    pub start: usize,
    pub end: usize,
    /// What to show instead of those words, where the numbers differ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
}

/// The links of a place's article, per section and per piece of news.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArticleLinks {
    #[serde(default)]
    pub sections: Vec<Vec<TextLink>>,
    #[serde(default)]
    pub news: Vec<Vec<TextLink>>,
}

/// A stretch of a text: plain words, or a link's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkPiece<'a> {
    Text(&'a str),
    Link(&'a str, &'a TextLink),
}

/// The stretch `from..to` of `text`, cut at its links. A link that does not fit
/// the text (another edition of it) is left out, never a panic.
#[must_use]
pub fn link_pieces<'a>(
    text: &'a str,
    links: &'a [TextLink],
    (from, to): (usize, usize),
) -> Vec<LinkPiece<'a>> {
    let mut pieces = Vec::new();
    let mut at = from;
    for link in links {
        if link.start < at || link.end > to {
            continue;
        }
        let (Some(before), Some(words)) =
            (text.get(at..link.start), text.get(link.start..link.end))
        else {
            continue;
        };
        if !before.is_empty() {
            pieces.push(LinkPiece::Text(before));
        }
        pieces.push(LinkPiece::Link(words, link));
        at = link.end;
    }
    if let Some(rest) = text.get(at..to).filter(|rest| !rest.is_empty()) {
        pieces.push(LinkPiece::Text(rest));
    }
    pieces
}

/// The number at `at`: its value and its end.
fn number(text: &str, at: usize) -> Option<(u16, usize)> {
    let len = text[at..].bytes().take_while(u8::is_ascii_digit).count();
    let value = text[at..at + len].parse().ok()?;
    Some((value, at + len))
}

fn skip_spaces(text: &str, at: usize) -> usize {
    at + text[at..].len() - text[at..].trim_start().len()
}

/// The book whose name ends right before `end`: its code and where the name
/// starts, the longest known name first.
fn book_before(text: &str, end: usize) -> Option<(String, usize)> {
    let name_end = text[..end].trim_end().len();
    let mut starts = Vec::new();
    let mut at = name_end;
    while starts.len() < MAX_NAME_WORDS {
        let head = text[..at].trim_end_matches('.');
        let word = head
            .char_indices()
            .rev()
            .take_while(|(_, c)| c.is_alphabetic())
            .last();
        let Some((start, _)) = word else { break };
        starts.push(start);
        at = text[..start].trim_end().len();
        if at == start {
            break;
        }
    }
    let named = |start: usize| {
        // A name starts with a capital: `je 10:30` and `i Jn` hold none.
        if !text[start..].starts_with(char::is_uppercase) {
            return None;
        }
        let numbered = ordinal_before(text, start).and_then(|from| {
            let best = parse(&text[from..name_end]).candidates.into_iter().next()?;
            Some((best.code, from))
        });
        numbered.or_else(|| Some((whole_name(&text[start..name_end])?, start)))
    };
    let (code, from) = starts.iter().rev().find_map(|start| named(*start))?;
    // `V Mt`: the resolver skips small words, the link leaves them out.
    let short = starts
        .iter()
        .filter_map(|start| named(*start))
        .find(|(same, _)| *same == code);
    Some(short.unwrap_or((code, from)))
}

/// The book `name` is a whole name or abbreviation of, never a mere beginning
/// of one. The resolver ranks for typing, where `Gen` begins `Genesis`; here
/// the abbreviation itself counts. Of the one-letter ones only `Ž`.
fn whole_name(name: &str) -> Option<String> {
    let best = parse(name).candidates.into_iter().next()?;
    let key = fold_book_text(name).key;
    let listed = (key.len() > 1 || name == "Ž")
        && BOOK_KEYS.iter().any(|row| {
            row.0 == key
                && row.3 & 0x0F == 0
                && BOOK_CODES.get(usize::from(row.2)) == Some(&best.code.as_str())
        });
    (listed || best.kind == MatchKind::Exact).then_some(best.code)
}

/// Another chapter's mark (`10:2`), not a sentence's colon (`4:13: Ježiš`).
fn chapter_mark(tail: &str) -> bool {
    tail.strip_prefix(':')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// `12 rokov`: the number counts something, it is no verse.
fn counts_a_noun(tail: &str) -> bool {
    let word = tail.trim_start_matches(['.', ' ', '\u{a0}']);
    tail.len() != word.len()
        && word.starts_with(char::is_alphabetic)
        && !["a ", "i ", "aj "].iter().any(|and| word.starts_with(and))
}

/// Where the `1` of `1 Krn`, `1. Krn` or `1Krn` stands, before a name at `start`.
fn ordinal_before(text: &str, start: usize) -> Option<usize> {
    let head = text[..start].trim_end();
    let head = head.strip_suffix('.').unwrap_or(head);
    let digit = head
        .chars()
        .next_back()
        .filter(|c| ('1'..='5').contains(c))?;
    let from = head.len() - digit.len_utf8();
    let own = !head[..from]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, ':' | '-' | '\u{2013}'));
    own.then_some(from)
}

/// `-5` / `–5` / ` – 5` behind a verse: the range's end and where it stops. A range
/// into another chapter (`9:3-10:2`) stays at its first verse.
fn range_end(text: &str, at: usize, verse: u16) -> Option<(u16, usize)> {
    let dash = skip_spaces(text, at);
    let rest = text[dash..].strip_prefix(['-', '\u{2013}'])?;
    let start = skip_spaces(text, text.len() - rest.len());
    let (last, end) = number(text, start)?;
    let tail = &text[end..];
    let spaced = dash != at;
    let own = !chapter_mark(tail) && !(spaced && counts_a_noun(tail));
    (own && last > verse && last <= MAX_VERSE).then_some((last, end))
}

/// `, 9` behind a reference: one more verse of the same chapter. The number of
/// a counted noun (`, 12 rokov`) or of the next book (`, 2 Sam`) is none.
fn more_verse(text: &str, at: usize, after: u16) -> Option<(u16, usize, usize)> {
    let rest = text[at..].strip_prefix([',', '.', ';'])?;
    let behind = text.len() - rest.len();
    let start = skip_spaces(text, behind);
    if text[at..].starts_with('.') && start != behind {
        return None;
    }
    let (verse, end) = number(text, start)?;
    let tail = &text[end..];
    let own = !chapter_mark(tail) && !tail.starts_with(char::is_alphabetic) && !counts_a_noun(tail);
    (verse > after && verse <= MAX_VERSE && own).then_some((verse, start, end))
}

/// Every reference in `text`, in reading order.
#[must_use]
pub fn text_refs(text: &str) -> Vec<TextRef> {
    let mut found: Vec<TextRef> = Vec::new();
    for (colon, _) in text.match_indices(':') {
        let digits = text[..colon]
            .bytes()
            .rev()
            .take_while(u8::is_ascii_digit)
            .count();
        let numbers = colon - digits;
        let Some((chapter, _)) = number(text, numbers) else {
            continue;
        };
        let Some((verse, mut end)) = number(text, colon + 1) else {
            continue;
        };
        if !(1..=MAX_CHAPTER).contains(&chapter) || !(1..=MAX_VERSE).contains(&verse) {
            continue;
        }
        let (book_code, start) = match book_before(text, numbers) {
            Some(book) => book,
            None => match found.last() {
                // `Joz 10:1–12, 10:28`: the book goes on.
                Some(last) if text.get(last.end..numbers).is_some_and(goes_on) => {
                    (last.book_code.clone(), numbers)
                }
                _ => continue,
            },
        };
        let mut push = |start, numbers, verse, end: usize| {
            let range = range_end(text, end, verse);
            let end = range.map_or(end, |(_, stop)| stop);
            found.push(TextRef {
                start,
                end,
                numbers,
                book_code: book_code.clone(),
                chapter,
                verse,
                verse_end: range.map(|(last, _)| last),
            });
            (range.map_or(verse, |(last, _)| last), end)
        };
        let mut last;
        (last, end) = push(start, numbers, verse, end);
        while let Some((verse, start, stop)) = more_verse(text, end, last) {
            (last, end) = push(start, start, verse, stop);
        }
    }
    found
}

/// What may stand between two references of one book.
fn goes_on(between: &str) -> bool {
    matches!(between.trim(), "," | ";" | "a" | "i" | "aj") && between.len() > 1
}

#[cfg(test)]
#[path = "text_refs_tests.rs"]
mod tests;
