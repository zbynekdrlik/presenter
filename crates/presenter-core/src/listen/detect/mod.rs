//! Spoken Bible references → verse suggestions (#852 C4 v1, spec §7.1, §7.3,
//! §22.8). Pure: the server feeds every CLOSED transcript sentence of every
//! transcribed mic into one [`Detector`] together with the two structures it
//! resolves against, and keeps the [`suggestions::SuggestionList`] the
//! operator's console shows.
//!
//! - Numbers per word, any language ([`numbers`]); ASR digits pass through.
//! - A book = an exact phrase of the A resolver's name table ([`books`]);
//!   translation names ("King James", NIV …) are never a book ([`tokens`]).
//! - The chapter/verse part ([`spec`]); a bare `<book> <n> <n>` = chapter +
//!   verse; a book without numbers ("the book of Acts") is no card.
//! - Per mic, 2 minutes: the last book + chapter, for "verse five" / "piaty
//!   verš" / "chapter four" (low confidence).
//! - Slovak (`sk`, `cs`) speech resolves against the MAIN translation, every
//!   other language against eng-kjv's numbering; an impossible reference
//!   drops. §7.3: a KJV-numbered reference whose chapter differs in the main
//!   translation carries [`Detection::numbering_may_differ`].

mod books;
mod numbers;
mod spec;
pub mod suggestions;
mod tokens;

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::bible::resolver::{resolve, BookRef, ParsedQuery, RawSpec, Resolution, Versification};

use self::books::{book_at, FoundBook};
use self::spec::{spec_at, starts_relative, Spec};
use self::tokens::{lex, mask_translations, Token};

/// How long a mic's last book + chapter carries a relative reference.
pub const MEMORY_WINDOW_SECS: i64 = 120;
/// Characters of the heard text a card quotes around the reference.
const HEARD_CHARS: usize = 90;

/// How sure a suggestion is (spec §7.2): two mics agree = high, one mic =
/// medium, a relative reference ("verse five") = low.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// One closed sentence of one mic's transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardSentence {
    pub mic_id: String,
    pub text: String,
    /// The sentence's language from the transcript (`en`, `sk` …).
    pub language: Option<String>,
    pub at: DateTime<Utc>,
}

/// The structures a reference is resolved against.
#[derive(Debug, Clone, Copy)]
pub struct Structures<'a> {
    /// The main (Slovak) translation: Slovak speech and every card's book name.
    pub main: &'a Versification,
    /// eng-kjv: the numbering of every other language (an empty one = main).
    pub english: &'a Versification,
}

/// One reference heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub mic_id: String,
    /// The book as the MAIN translation names it.
    pub book: BookRef,
    pub chapter: u16,
    pub verse_start: Option<u16>,
    pub verse_end: Option<u16>,
    pub confidence: Confidence,
    /// The words around the reference, as transcribed (`…turn with me to
    /// John 3:16…`).
    pub heard: String,
    /// The reference's own words as transcribed (`Luke chapter 24, from
    /// verse 38`; #1042): what the interpreter's transcript underlines. Only
    /// the part in this sentence when a carried "N." sentence was joined.
    pub said: String,
    pub language: Option<String>,
    /// §7.3: read in KJV numbering and the main translation's chapter has
    /// another verse count (or no such chapter / verse).
    pub numbering_may_differ: bool,
    /// The translation named with it in the same sentence (`NIV`, `KJV`;
    /// #1042): the nearest name after the reference, else before it — never
    /// one past another reference.
    pub translation: Option<String>,
    pub at: DateTime<Utc>,
}

/// What a mic said last: the book (as read) and the chapter.
#[derive(Debug, Clone)]
struct Memory {
    book: ParsedQuery,
    chapter: Option<u16>,
    at: DateTime<Utc>,
}

/// A sentence that ended with a standalone number and its dot, kept to be
/// read with the mic's next one.
#[derive(Debug, Clone)]
struct Carried {
    text: String,
    at: DateTime<Utc>,
}

/// The per-mic state of the detection. `Clone`: an open sentence is probed
/// on a copy, so the real memory and carry see only closed sentences (#1042).
#[derive(Debug, Default, Clone)]
pub struct Detector {
    memory: BTreeMap<String, Memory>,
    carried: BTreeMap<String, Carried>,
}

/// A carried sentence is joined to the next one only within this.
pub const CARRY_WINDOW_SECS: i64 = 10;

/// `… 2.` / `… 28.`: a standalone 1–3 digit number and its dot — maybe a
/// Slovak ordinal cut off from its word ("2. Korinťanom", "28. verš") by
/// the transcript's sentence end.
fn ends_with_number_dot(text: &str) -> bool {
    let Some(before) = text.trim_end().strip_suffix('.') else {
        return false;
    };
    let number = before.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = before.len() - number.len();
    (1..=3).contains(&digits) && (number.is_empty() || number.ends_with(char::is_whitespace))
}

impl Detector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every reference in one closed sentence, in the order said.
    pub fn detect(
        &mut self,
        sentence: &HeardSentence,
        structures: Structures<'_>,
    ) -> Vec<Detection> {
        let (joined, boundary) = self.join_carried(sentence);
        let sentence = &joined;
        let tokens = mask_translations(numbers::spoken_numbers(lex(&sentence.text)));
        let slovak = is_slovak(sentence.language.as_deref());
        let structure = if slovak || structures.english.books().is_empty() {
            structures.main
        } else {
            structures.english
        };
        let mut found = Vec::new();
        let mut index = 0;
        while index < tokens.len() {
            if let Some(book) = book_at(&tokens, index) {
                index = self.absolute(sentence, &tokens, &book, structure, &mut found);
                continue;
            }
            if starts_relative(&tokens, index) {
                if let Some(spec) = spec_at(&tokens, index) {
                    if let Some(detection) =
                        self.relative(sentence, &tokens, index, spec, structure)
                    {
                        found.push(detection);
                    }
                    index = spec.end.max(index + 1);
                    continue;
                }
            }
            index += 1;
        }
        let mut kept: Vec<Hit> = found
            .into_iter()
            // A reference wholly inside the carried part was heard with it.
            .filter(|hit| hit.span.1 > boundary)
            .filter_map(|mut hit| {
                finish(&mut hit, structures, structure, slovak)?;
                Some(hit)
            })
            .collect();
        // Only the references kept take a translation's name.
        name_translations(&tokens, &mut kept);
        kept.into_iter()
            .map(|hit| hit.into_detection(sentence, boundary))
            .collect()
    }

    /// The sentence, after the mic's carried one when that ended with "N."
    /// less than [`CARRY_WINDOW_SECS`] before; this one is carried when it
    /// ends that way itself. A reference the carried part held is heard
    /// again only when it runs into this sentence.
    /// The second value = the byte where this sentence starts in the text.
    fn join_carried(&mut self, sentence: &HeardSentence) -> (HeardSentence, usize) {
        let carried = self
            .carried
            .remove(&sentence.mic_id)
            .filter(|c| sentence.at - c.at <= Duration::seconds(CARRY_WINDOW_SECS));
        if ends_with_number_dot(&sentence.text) {
            self.carried.insert(
                sentence.mic_id.clone(),
                Carried {
                    text: sentence.text.clone(),
                    at: sentence.at,
                },
            );
        }
        match carried {
            Some(carried) => {
                let head = carried.text.trim_end();
                let joined = HeardSentence {
                    text: format!("{head} {}", sentence.text.trim_start()),
                    ..sentence.clone()
                };
                (joined, head.len() + 1)
            }
            None => (sentence.clone(), 0),
        }
    }

    /// A book and maybe its chapter/verse; the token index to go on from.
    fn absolute(
        &mut self,
        sentence: &HeardSentence,
        tokens: &[Token],
        book: &FoundBook,
        structure: &Versification,
        found: &mut Vec<Hit>,
    ) -> usize {
        let spec = spec_at(tokens, book.end);
        let chapter = spec.and_then(|s| s.chapter);
        self.memory.insert(
            sentence.mic_id.clone(),
            Memory {
                book: book.query.clone(),
                chapter,
                at: sentence.at,
            },
        );
        let Some(spec) = spec.filter(|s| s.chapter.is_some()) else {
            // "the book of Acts": a book without a chapter, no card.
            return book.end;
        };
        if let Some(hit) = bind(&book.query, spec, structure) {
            found.push(Hit {
                confidence: Confidence::Medium,
                span: (tokens[book.first].start, tokens[spec.end - 1].end),
                ..hit
            });
        }
        spec.end
    }

    /// "verse five", "piaty verš", "chapter four" after an earlier book of
    /// the same mic, within [`MEMORY_WINDOW_SECS`].
    fn relative(
        &mut self,
        sentence: &HeardSentence,
        tokens: &[Token],
        index: usize,
        spec: Spec,
        structure: &Versification,
    ) -> Option<Hit> {
        let memory = self.memory.get_mut(&sentence.mic_id)?;
        if sentence.at - memory.at > Duration::seconds(MEMORY_WINDOW_SECS) {
            return None;
        }
        let chapter = spec.chapter.or(memory.chapter)?;
        memory.chapter = Some(chapter);
        memory.at = sentence.at;
        let spec = Spec {
            chapter: Some(chapter),
            ..spec
        };
        let hit = bind(&memory.book, spec, structure)?;
        Some(Hit {
            confidence: Confidence::Low,
            span: (tokens[index].start, tokens[spec.end - 1].end),
            ..hit
        })
    }
}

fn is_slovak(language: Option<&str>) -> bool {
    matches!(language, Some("sk" | "cs"))
}

/// A reference before its final check.
#[derive(Debug, Clone)]
struct Hit {
    book: BookRef,
    chapter: u16,
    verses: Option<(u16, u16)>,
    confidence: Confidence,
    /// Byte span in the sentence.
    span: (usize, usize),
    numbering_may_differ: bool,
    translation: Option<&'static str>,
}

impl Hit {
    fn into_detection(self, sentence: &HeardSentence, boundary: usize) -> Detection {
        let (start, end) = self.span;
        let said = sentence
            .text
            .get(start.max(boundary)..end)
            .unwrap_or_default()
            .trim()
            .to_string();
        Detection {
            mic_id: sentence.mic_id.clone(),
            book: self.book,
            chapter: self.chapter,
            verse_start: self.verses.map(|(first, _)| first),
            verse_end: self.verses.map(|(_, last)| last),
            confidence: self.confidence,
            heard: heard_around(&sentence.text, self.span),
            said,
            language: sentence.language.clone(),
            numbering_may_differ: self.numbering_may_differ,
            translation: self.translation.map(str::to_string),
            at: sentence.at,
        }
    }
}

/// Bind a book + spec to `structure` through the resolver; `None` when the
/// chapter / verse does not exist there.
fn bind(book: &ParsedQuery, spec: Spec, structure: &Versification) -> Option<Hit> {
    let chapter = spec.chapter?;
    let raw = match spec.verses {
        Some((first, last)) => RawSpec::Verses {
            chapter,
            ranges: vec![(first, last)],
        },
        None => RawSpec::Chapter(chapter),
    };
    let query = ParsedQuery {
        spec: Some(raw),
        ..book.clone()
    };
    let passage = match resolve(&query, structure) {
        Resolution::Passage { passage, .. } => passage,
        Resolution::Ambiguous { default, .. } => default,
        _ => return None,
    };
    let segment = passage.segments.first()?;
    let verses = segment
        .verse_start
        .map(|first| (first, segment.verse_end.unwrap_or(first)));
    Some(Hit {
        book: passage.book,
        chapter: segment.chapter,
        verses,
        confidence: Confidence::Medium,
        span: (0, 0),
        numbering_may_differ: false,
        translation: None,
    })
}

/// The translation names of a sentence with their byte spans, in order.
fn translation_names(tokens: &[Token]) -> Vec<(usize, usize, &'static str)> {
    tokens
        .iter()
        .filter_map(|token| match token.kind {
            // an everyday word ("the message of …") names nothing
            self::tokens::Kind::Barrier(label) if !label.is_empty() => {
                Some((token.start, token.end, label))
            }
            _ => None,
        })
        .collect()
}

/// Give each hit (in the order said) the translation named next to it: the
/// first name after it and before the next hit, else the last name before it
/// and after the previous hit (#1042: "Luke 24:38, I'm reading from the NIV",
/// "in the King James, John 3:16").
fn name_translations(tokens: &[Token], hits: &mut [Hit]) {
    let names = translation_names(tokens);
    if names.is_empty() {
        return;
    }
    let spans: Vec<(usize, usize)> = hits.iter().map(|hit| hit.span).collect();
    // First the name after each reference; a name taken that way is never
    // also the name BEFORE the next one.
    let after: Vec<Option<usize>> = spans
        .iter()
        .enumerate()
        .map(|(index, span)| {
            let next_start = spans.get(index + 1).map_or(usize::MAX, |next| next.0);
            names
                .iter()
                .position(|(start, _, _)| *start >= span.1 && *start < next_start)
        })
        .collect();
    for (index, hit) in hits.iter_mut().enumerate() {
        let previous_end = index
            .checked_sub(1)
            .and_then(|before| spans.get(before))
            .map_or(0, |span| span.1);
        let before = names
            .iter()
            .enumerate()
            .rev()
            .find(|(name, (start, end, _))| {
                *end <= hit.span.0 && *start >= previous_end && !after.contains(&Some(*name))
            });
        let chosen = after[index]
            .and_then(|name| names.get(name))
            .or(before.map(|(_, name)| name));
        hit.translation = chosen.map(|(_, _, label)| *label);
    }
}

/// The first translation named in a text (`"I'm reading from the NIV."` →
/// `NIV`); a sentence that names one without a reference (#1042).
pub fn named_translation(text: &str) -> Option<&'static str> {
    translation_names(&mask_translations(numbers::spoken_numbers(lex(text))))
        .first()
        .map(|(_, _, label)| *label)
}

/// The main translation's name for the book and the §7.3 numbering check;
/// `None` drops a reference the main translation has no book for.
fn finish(
    hit: &mut Hit,
    structures: Structures<'_>,
    read_in: &Versification,
    slovak: bool,
) -> Option<()> {
    let main = structures.main.book(&hit.book.code)?;
    hit.book.name = main.name.clone();
    hit.book.number = main.number;
    let kjv_numbered = !slovak && !std::ptr::eq(read_in, structures.main);
    if kjv_numbered {
        let english = read_in
            .book(&hit.book.code)
            .and_then(|b| b.verse_count(hit.chapter));
        let here = main.verse_count(hit.chapter);
        let last = hit.verses.map(|(_, last)| last).unwrap_or(0);
        hit.numbering_may_differ = here != english || here.is_none_or(|count| last > count);
    }
    Some(())
}

/// The heard text around a byte span, cut at word bounds, `…` where cut.
fn heard_around(text: &str, (start, end): (usize, usize)) -> String {
    let text_len = text.len();
    let budget = HEARD_CHARS.saturating_sub(text[start..end].chars().count());
    let before_budget = budget / 2;
    let mut from = start;
    let mut taken = 0;
    for (at, _) in text[..start].char_indices().rev() {
        if taken >= before_budget {
            break;
        }
        from = at;
        taken += 1;
    }
    let mut to = end;
    taken = 0;
    for (at, c) in text[end..].char_indices() {
        if taken >= budget - before_budget {
            break;
        }
        to = end + at + c.len_utf8();
        taken += 1;
    }
    // Whole words only; a space may be wider than a byte (U+00A0, U+2009).
    if from > 0 {
        if let Some((at, space)) = text[from..start]
            .char_indices()
            .find(|(_, c)| c.is_whitespace())
        {
            from += at + space.len_utf8();
        }
    }
    if to < text_len {
        if let Some((at, _)) = text[end..to]
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
        {
            to = end + at;
        }
    }
    let core = text.get(from..to).unwrap_or(text).trim();
    let lead = if from > 0 { "…" } else { "" };
    let tail = if to < text_len { "…" } else { "" };
    format!("{lead}{core}{tail}")
}

/// Every token kind a test may want to name.
#[cfg(test)]
pub(crate) fn debug_tokens(text: &str) -> Vec<String> {
    use self::tokens::Kind;
    mask_translations(numbers::spoken_numbers(lex(text)))
        .into_iter()
        .map(|token| match token.kind {
            Kind::Word(word) => word,
            Kind::Num { value, ordinal, .. } => {
                if ordinal {
                    format!("#{value}.")
                } else {
                    format!("#{value}")
                }
            }
            Kind::Colon => ":".into(),
            Kind::Comma => ",".into(),
            Kind::Range => "-".into(),
            Kind::Stop => "|".into(),
            Kind::Barrier(_) => "<tr>".into(),
        })
        .collect()
}

#[cfg(test)]
mod tests;
