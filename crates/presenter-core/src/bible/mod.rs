mod book_scope;
mod canonical;
pub mod chronology;
pub mod kjv_numbering;
pub mod markup;
pub mod measures;
pub mod people;
pub mod place_story;
#[cfg(test)]
mod place_story_tests;
pub mod places;
mod presentation;
pub mod reading_plan;
mod reference;
pub mod resolver;
pub mod running_text;
pub mod search;
mod search_order;
pub mod sermon;
mod study_sources;
pub mod text_refs;
pub mod things;
mod translation;
pub mod verse_text;
pub mod wall_order;
pub mod wall_tap;

pub use book_scope::BookScope;
pub use canonical::{
    canonical_book_by_code, canonical_book_by_name, canonical_book_by_number, BibleBookCanonical,
};
pub use markup::{normalize_strongs, MarkupSegment, SegmentKind, VerseMarkup};
pub use presentation::{BiblePresentation, BiblePresentationSlide, BiblePresentationSummary};
pub use reference::{BibleReference, BibleReferenceError};
pub use search::normalise_book_key;
pub use search_order::SearchOrder;
pub use study_sources::{CrossReference, LexiconEntry, StudySource};
pub use translation::{
    is_remote, BibleBookChapterSummary, BibleBroadcast, BibleIngestionBatch, BibleIngestionError,
    BiblePassage, BiblePreferences, BiblePreferencesDraft, BibleSlideOutput, BibleTranslation,
    CHARACTER_LIMIT_RANGE, NLT,
};

#[cfg(test)]
mod tests;
