//! The verse console: which Bibles there are, what is in them, and a passage
//! as the slides it would be shown on.

use serde::{Deserialize, Serialize};

use presenter_core::bible::SearchOrder;
use presenter_core::slide::SlideMetadata;
use presenter_core::{
    BiblePassage, BiblePreferences, BiblePreferencesDraft, BibleSlideId, BibleTranslation,
};

crate::endpoints! {
    ListTranslations = Get "/bible/translations" () => Vec<BibleTranslation>;
    ReadBooks = Get "/bible/books" (ask: BooksAsk) => Vec<Book>;
    /// Preferences and books in one answer (#850 S8): one after the other they
    /// cost a cold phone two turns in the browser's connection queue.
    StartConsole = Get "/bible/console-start" (ask: ConsoleAsk) => ConsoleStart;
    ReadPreferences = Get "/bible/preferences" () => BiblePreferences;
    SavePreferences = Put "/bible/preferences" (ask: BiblePreferencesDraft);
    SearchBible = Get "/bible/search" (ask: SearchAsk) => Vec<BiblePassage>;
    ResolvePassage = Post "/bible/resolve" (ask: PassageAsk) => PassageSlides;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BooksAsk {
    pub translation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub book: String,
    pub code: String,
    pub number: u16,
    pub chapters: Vec<BookChapter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookChapter {
    pub number: u16,
    pub verse_count: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleAsk {
    /// This browser's own main translation (#701), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleStart {
    pub preferences: BiblePreferences,
    /// Of which translation `books` are; both `null` when none is known or its
    /// books could not be read.
    pub books_translation: Option<String>,
    pub books: Option<Vec<Book>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchAsk {
    pub query: String,
    /// None = every translation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    /// None = 25.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// `ot`, `nt` or a book's code; None = the whole Bible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// None = the most relevant first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<SearchOrder>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageAsk {
    pub main_translation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_translation: Option<String>,
    pub book: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_code: Option<String>,
    pub chapter: u16,
    pub verse_start: u16,
    /// None = to the end of the chapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verse_end: Option<u16>,
    /// Every verse on slides of its own, each as it is when asked for alone:
    /// the chapter around a passage, to read and to pick from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verse_by_verse: bool,
    /// None = the one of the preferences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_limit: Option<u32>,
    /// What the operator typed (#850 B2a). The console resolves the reference
    /// in the browser, so this is the only way it reaches the journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// `touch` / `desktop`, for the journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageSlides {
    pub main_translation: BibleTranslation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_translation: Option<BibleTranslation>,
    pub slides: Vec<BibleSlide>,
    /// #826: the second translation could not be reached (the NLT is on the
    /// internet), so the slides carry the main text only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// One slide with verses, of a passage or of a prepared presentation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BibleSlide {
    pub id: BibleSlideId,
    pub order: u32,
    pub bible_main: String,
    pub bible_translation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<SlideMetadata>,
    pub bible_main_reference: String,
    pub bible_translation_reference: String,
}

impl BibleSlide {
    /// A pause between two topics: shown, it takes the verse off the wall (#1150).
    pub fn is_empty(&self) -> bool {
        [
            &self.bible_main,
            &self.bible_translation,
            &self.bible_main_reference,
            &self.bible_translation_reference,
        ]
        .iter()
        .all(|text| text.trim().is_empty())
    }
}
