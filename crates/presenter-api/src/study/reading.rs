//! A chapter as the reader shows it, what refers to a verse, a reading plan.

use presenter_core::bible::people::PersonMention;
use presenter_core::bible::places::PlaceMention;
use presenter_core::bible::reading_plan::BoundPlan;
use presenter_core::bible::things::ThingMention;
use presenter_core::bible::VerseMarkup;
use serde::{Deserialize, Serialize};

crate::endpoints! {
    /// Every verse of a chapter with what can be tapped in it. No such
    /// translation or book is 404; a chapter the translation lacks has no verses.
    ReadChapter = Get "/bible/study/chapter" (ask: ChapterAsk) => Chapter;
    /// The passages that share a theme with a verse (OpenBible.info), the most voted first.
    ReadCrossReferences = Get "/bible/study/crossrefs" (ask: CrossReferencesAsk) => CrossReferences;
    /// A reading plan, every passage bound to an installed translation (#1067).
    ReadPlan = Get "/bible/study/plans/{id}" (at: String) => BoundPlan;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ChapterAsk {
    pub translation: String,
    pub book_code: String,
    pub chapter: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterPlace {
    pub book_code: String,
    pub chapter: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub translation: String,
    pub book_code: String,
    pub book_number: u16,
    /// The name this translation gives the book.
    pub book: String,
    pub chapter: u16,
    pub verse_count: u16,
    /// The chapters before and after, across the books' bounds.
    pub prev: Option<ChapterPlace>,
    pub next: Option<ChapterPlace>,
    pub verses: Vec<Verse>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verse {
    pub verse: u16,
    /// What a copy or a sermon takes.
    pub text: String,
    /// The segments of a verse with anything more than text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markup: Option<VerseMarkup>,
    /// The Bible places the verse names (#1048).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<PlaceMention>,
    /// The people it names (#1102).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<PersonMention>,
    /// The plants, metals, animals … it names (#1129).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub things: Vec<ThingMention>,
}

/// The most cross-references that one ask gets.
pub const MAX_CROSS_REFERENCES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CrossReferencesAsk {
    pub translation: String,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    /// None = the ten most voted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossReferences {
    pub total: usize,
    pub items: Vec<CrossReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossReference {
    pub label: String,
    pub book_code: String,
    pub chapter: u16,
    pub verse: u16,
    pub chapter_end: u16,
    pub verse_end: u16,
    pub votes: i32,
    pub text: String,
    /// Whose text this is, when the asked translation has none here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_translation: Option<String>,
}
