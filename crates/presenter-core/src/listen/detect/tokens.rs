//! Spoken text → tokens (#852 C4, spec §7.1): words (folded: no marks,
//! lowercase), numbers, the separators a reference uses, and sentence stops.
//! ASR digits pass straight through; spoken numbers are turned into numbers
//! by [`super::numbers`] afterwards. Every token keeps its byte span in the
//! sentence, so the card can quote what was heard around it.

use crate::bible::resolver::fold_book_text;

/// One piece of a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kind {
    /// A word, folded (`Korinťanom` → `korintanom`).
    Word(String),
    /// A number; `ordinal` = said or written as an ordinal (`tretia`,
    /// `first`, `1.` before a word), which can number a book; `digits` =
    /// written as digits by the ASR (a spoken "two" is not).
    Num {
        value: u16,
        ordinal: bool,
        digits: bool,
    },
    /// `:` between a chapter and a verse.
    Colon,
    /// `,` (Slovak `3,16`, or a pause).
    Comma,
    /// `-`, `–`, `through`, `to`, `až` between two verses.
    Range,
    /// `.` `;` `?` `!`: the end of a sentence part — a number after it never
    /// belongs to a book before it.
    Stop,
    /// A translation's name (`King James`): neither a book nor a number
    /// around it belongs to a reference. Carries its short label (`KJV`,
    /// #1042: the interpreter's place shows which translation was read).
    Barrier(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub(super) kind: Kind,
    /// Byte span in the sentence.
    pub(super) start: usize,
    pub(super) end: usize,
}

impl Token {
    pub(super) fn word(&self) -> Option<&str> {
        match &self.kind {
            Kind::Word(word) => Some(word),
            _ => None,
        }
    }
}

/// Fold one word the way the resolver folds a book name, keeping only
/// letters and digits (`Žalm` → `zalm`, `Korinťanom` → `korintanom`).
pub(super) fn fold_word(word: &str) -> String {
    let folded = fold_book_text(&format!("x{word}"));
    // The `x` keeps a spelled ordinal (`prvý`) and a filler (`list`) from
    // being taken apart by the book fold; it is dropped again here.
    folded
        .key
        .strip_prefix('x')
        .unwrap_or(&folded.key)
        .to_string()
}

/// Lex a sentence. Unknown characters (quotes, brackets) are skipped.
pub(super) fn lex(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_ascii_digit() {
            let mut value: u16 = 0;
            let mut end = start;
            while let Some(&(at, d)) = chars.peek() {
                let Some(digit) = d.to_digit(10) else { break };
                let digit = u16::try_from(digit).unwrap_or(0);
                value = value.saturating_mul(10).saturating_add(digit);
                end = at + d.len_utf8();
                chars.next();
            }
            // `16. verš`, `13. kapitola`: a digit, a dot, a space, a LOWER-case
            // letter. Before a capital ("3. Verse 16", "2. Korinťanom") the
            // dot stays a Stop; `books::book_at` reads `2.` + a book across it.
            let ordinal = text[end..].starts_with('.')
                && text[end + 1..].starts_with(char::is_whitespace)
                && text[end + 1..].trim_start().starts_with(char::is_lowercase);
            if ordinal {
                chars.next();
                end += 1;
            }
            tokens.push(Token {
                kind: Kind::Num {
                    value,
                    ordinal,
                    digits: true,
                },
                start,
                end,
            });
        } else if c.is_alphabetic() {
            let mut end = start;
            while let Some(&(at, w)) = chars.peek() {
                // `Korinťanom`, `Jánov` and an apostrophe inside a word.
                if !(w.is_alphabetic() || is_mark(w) || w == '\'' || w == '’') {
                    break;
                }
                end = at + w.len_utf8();
                chars.next();
            }
            let raw = text[start..end].trim_end_matches(['\'', '’']);
            let folded = fold_word(raw);
            if !folded.is_empty() {
                tokens.push(Token {
                    kind: Kind::Word(folded),
                    start,
                    end,
                });
            }
        } else {
            chars.next();
            let kind = match c {
                ':' => Some(Kind::Colon),
                ',' => Some(Kind::Comma),
                '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' => Some(Kind::Range),
                '.' | ';' | '?' | '!' => Some(Kind::Stop),
                _ => None,
            };
            if let Some(kind) = kind {
                tokens.push(Token {
                    kind,
                    start,
                    end: start + c.len_utf8(),
                });
            }
        }
    }
    tokens
}

fn is_mark(c: char) -> bool {
    unicode_normalization::char::is_combining_mark(c)
}

/// Translation names (spec §22.8): "King James", "Amplified (classic)",
/// NKJV / NIV / ESV / NLT / "the Message" — never a book, never a number's
/// book. Each entry is a run of folded words and the short label the
/// interpreter's place shows (#1042); the longest match wins (the list is
/// ordered longest first within a family).
const TRANSLATION_NAMES: &[(&[&str], &str)] = &[
    (&["new", "king", "james", "version"], "NKJV"),
    (&["new", "king", "james"], "NKJV"),
    (&["king", "james", "version"], "KJV"),
    (&["king", "james"], "KJV"),
    (&["amplified", "classic"], "AMPC"),
    (&["amplified", "bible"], "AMP"),
    (&["amplified"], "AMP"),
    (&["new", "international", "version"], "NIV"),
    (&["english", "standard", "version"], "ESV"),
    (&["new", "living", "translation"], "NLT"),
    (&["new", "american", "standard"], "NASB"),
    (&["the", "message"], "MSG"),
    (&["passion", "translation"], "TPT"),
    (&["nkjv"], "NKJV"),
    (&["kjv"], "KJV"),
    (&["niv"], "NIV"),
    (&["esv"], "ESV"),
    (&["nlt"], "NLT"),
    (&["nasb"], "NASB"),
    (&["amp"], "AMP"),
    (&["tpt"], "TPT"),
];

/// Names that are also everyday words ("the message of the cross", "an
/// amplified voice"): still a barrier, but a LABEL only when the words around
/// say it is a translation (review of #1042) — see [`names_a_translation`].
const EVERYDAY_NAMES: &[&[&str]] = &[&["the", "message"], &["amplified"], &["amp"]];
/// A word right before the name (past one "the") that makes it a translation.
const BEFORE_A_TRANSLATION: &[&str] = &["in", "from", "per", "using"];
/// A word right after the name that makes it a translation.
const AFTER_A_TRANSLATION: &[&str] = &["translation", "version", "bible", "paraphrase", "classic"];

/// An everyday-word name at `index..end` names a translation here: "in the
/// Message", "from the Amplified", "the Message translation".
fn names_a_translation(tokens: &[Token], index: usize, end: usize) -> bool {
    let mut before = index.checked_sub(1).and_then(|at| tokens.get(at));
    if before.and_then(Token::word) == Some("the") {
        before = index.checked_sub(2).and_then(|at| tokens.get(at));
    }
    let before = before
        .and_then(Token::word)
        .is_some_and(|word| BEFORE_A_TRANSLATION.contains(&word));
    let after = tokens
        .get(end)
        .and_then(Token::word)
        .is_some_and(|word| AFTER_A_TRANSLATION.contains(&word));
    before || after
}

/// Replace every translation name by one [`Kind::Barrier`] carrying its
/// label (an empty label: an everyday word, see [`EVERYDAY_NAMES`]).
pub(super) fn mask_translations(tokens: Vec<Token>) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let matched = TRANSLATION_NAMES.iter().find(|(name, _)| {
            name.iter().enumerate().all(|(offset, want)| {
                tokens
                    .get(index + offset)
                    .and_then(Token::word)
                    .is_some_and(|word| word == *want)
            })
        });
        match matched {
            Some((name, label)) => {
                let last = index + name.len() - 1;
                let everyday = EVERYDAY_NAMES.contains(name);
                let label = if everyday && !names_a_translation(&tokens, index, last + 1) {
                    ""
                } else {
                    label
                };
                out.push(Token {
                    kind: Kind::Barrier(label),
                    start: tokens[index].start,
                    end: tokens[last].end,
                });
                index = last + 1;
            }
            None => {
                out.push(tokens[index].clone());
                index += 1;
            }
        }
    }
    out
}
