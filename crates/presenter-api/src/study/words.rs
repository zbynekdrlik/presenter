//! The Hebrew and Greek words behind the text (Strong's numbers).

use presenter_core::bible::VerseMarkup;
use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// One word of the dictionary (`G4102`); 404 = this server has no such entry.
    ReadWord = Get "/bible/study/lexicon/{strongs}" (at: String) => Word;
    /// The verses that use a word, a page at a time.
    ReadOccurrences = Get "/bible/study/strongs/{strongs}" (at: String, ask: OccurrencesAsk) => Occurrences;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub strongs: String,
    pub lemma: String,
    pub transliteration: String,
    pub pronunciation: String,
    pub definition: String,
    pub derivation: String,
    pub kjv_renderings: String,
    pub related: Vec<String>,
    /// How many KJV verses use it.
    pub occurrence_count: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccurrencesAsk {
    /// None = the whole Bible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default)]
    pub offset: u32,
    /// None = the biggest page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `total` follows the scope, `per_book` is always the whole Bible.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Occurrences {
    pub strongs: String,
    pub total: u64,
    pub per_book: Vec<BookCount>,
    pub items: Vec<Occurrence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookCount {
    pub book_code: String,
    pub count: u64,
}

/// A verse with the word; its markup marks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    pub book_code: String,
    pub book: String,
    pub chapter: u16,
    pub verse: u16,
    pub text: String,
    pub markup: Option<VerseMarkup>,
}
