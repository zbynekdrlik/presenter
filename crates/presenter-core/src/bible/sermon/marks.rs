//! Word marks: how a sermon item was edited before #1111. The preacher struck
//! and emphasized single words (`edits_json`, token indices per verse). Only the
//! migration that makes one text of a sermon (#1150) reads them: an item stored
//! with marks becomes the text that says the same ([`text_of_marks`]), so its
//! slides stay what they were:
//!
//! - the end cut of the last verse of a run loses its trailing `, ; : – —` or
//!   standalone spaced ` - `; a start cut on the first verse of a run is bare;
//! - a cut the label cannot express (an inner verse, the inner edge of a run's
//!   first or last verse, one verse cut at both ends) gets a leading `… `
//!   and/or a trailing ` …`, never a trailing ellipsis after `. ! ?` (also
//!   when only closing quotes or brackets follow it: `.)`, `!“`, `?»`);
//! - a gap with kept words on both sides reads ` … `;
//! - a wholly struck verse is left out;
//! - an emphasized word is `#word#`.

use super::label::{label_marks, EdgeCuts, VerseMark};
use super::SourceVerse;
use crate::bible::running_text::passage_text;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The marks of one verse: indices of its whitespace-parted words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerseMarks {
    #[serde(default)]
    pub deleted: Vec<u16>,
    #[serde(default)]
    pub emphasized: Vec<u16>,
}

/// An item's marks keyed by verse number
/// (`edits_json`: `{"1":{"deleted":[7,8],"emphasized":[0]}}`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WordMarks(pub BTreeMap<u16, VerseMarks>);

const END_CUT_TRIM: &[char] = &[',', ';', ':', '–', '—'];

/// Closing quotes and brackets that may follow a sentence end (`.)`, `.”`,
/// `!“`, `?»`, `.'`, `.’`, `.]`); Slovak quotes close with `“`, `‘` or `«`.
const CLOSING_MARKS: &[char] = &[')', ']', '"', '\'', '”', '“', '’', '‘', '»', '«'];

/// One verse with its kept tokens, before its place in a run is known.
struct KeptVerse {
    cuts: EdgeCuts,
    body: String,
}

/// The running text that reads as `source` did with these marks; `None` when
/// nothing was marked (the Bible's own text), empty when every word was struck.
#[must_use]
pub fn text_of_marks(source: &[SourceVerse], marks: &WordMarks) -> Option<String> {
    let marked = |verse: &VerseMarks| !verse.deleted.is_empty() || !verse.emphasized.is_empty();
    let (first, last) = (source.first()?, source.last()?);
    if !marks.0.values().any(marked) {
        return None;
    }
    let kept: Vec<KeptVerse> = source
        .iter()
        .filter_map(|verse| keep_verse(verse, marks.0.get(&verse.verse)))
        .collect();
    let edges: Vec<EdgeCuts> = kept.iter().map(|verse| verse.cuts).collect();
    let lines: Vec<(u16, String)> = kept
        .iter()
        .zip(&label_marks(&edges))
        .map(|(verse, mark)| (verse.cuts.verse, finish_text(verse, mark)))
        .collect();
    Some(passage_text((first.verse, last.verse), &lines))
}

fn keep_verse(source: &SourceVerse, marks: Option<&VerseMarks>) -> Option<KeptVerse> {
    let tokens: Vec<&str> = source.text.split_whitespace().collect();
    let deleted: BTreeSet<u16> = marks
        .map(|marks| marks.deleted.iter().copied().collect())
        .unwrap_or_default();
    let emphasized: BTreeSet<u16> = marks
        .map(|marks| marks.emphasized.iter().copied().collect())
        .unwrap_or_default();
    let mut body = String::new();
    let mut gap = false;
    for (index, token) in tokens.iter().enumerate() {
        let index = u16::try_from(index).unwrap_or(u16::MAX);
        if deleted.contains(&index) {
            gap = !body.is_empty();
            continue;
        }
        if !body.is_empty() {
            body.push_str(if gap { " … " } else { " " });
        }
        if emphasized.contains(&index) {
            body.push_str(&hashtagged(token));
        } else {
            body.push_str(token);
        }
        gap = false;
    }
    if body.is_empty() {
        return None;
    }
    let last = u16::try_from(tokens.len().saturating_sub(1)).unwrap_or(u16::MAX);
    Some(KeptVerse {
        cuts: EdgeCuts {
            verse: source.verse,
            start: deleted.contains(&0),
            end: deleted.contains(&last),
        },
        body,
    })
}

/// `#word#`, its closing punctuation outside, so an end cut still trims it.
fn hashtagged(token: &str) -> String {
    let word = token.trim_end_matches(|c: char| !c.is_alphanumeric());
    if word.is_empty() {
        return token.to_string();
    }
    format!("#{word}#{}", token.strip_prefix(word).unwrap_or_default())
}

fn finish_text(verse: &KeptVerse, mark: &VerseMark) -> String {
    let mut text = if verse.cuts.end {
        trim_end_cut(&verse.body)
    } else {
        verse.body.clone()
    };
    if verse.cuts.start && !mark.start_cut {
        text = format!("… {text}");
    }
    if verse.cuts.end && !mark.end_cut && !ends_a_sentence(&text) {
        text = format!("{text} …");
    }
    text
}

/// `. ! ?` at the end, also when only closing quotes or brackets follow it
/// ("koniec.)", "sem!“", "si?»").
fn ends_a_sentence(text: &str) -> bool {
    text.trim_end_matches(CLOSING_MARKS)
        .ends_with(['.', '!', '?'])
}

/// The body without its trailing `, ; : – —` or standalone spaced `-` (and the
/// spaces they leave); unchanged when nothing else would remain. A hyphen
/// attached to a word ("Bar-Jona", "nad-") stays.
fn trim_end_cut(body: &str) -> String {
    let mut text = body;
    loop {
        let trimmed = trim_end_once(text);
        if trimmed.len() == text.len() {
            break;
        }
        text = trimmed;
    }
    if text.is_empty() {
        body.to_string()
    } else {
        text.to_string()
    }
}

/// One trimming step: the trailing `, ; : – —` and spaces, then a trailing
/// standalone `-` token (ROH and SEVP write the dash as a spaced hyphen).
fn trim_end_once(text: &str) -> &str {
    let trimmed = text.trim_end_matches(END_CUT_TRIM).trim_end();
    trimmed.strip_suffix(" -").map_or(trimmed, str::trim_end)
}
