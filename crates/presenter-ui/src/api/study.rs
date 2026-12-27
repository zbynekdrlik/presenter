//! The study page's reads that more than one of its parts makes (#851). The
//! others are asked where they are shown, with [`call`].

use std::collections::VecDeque;

use presenter_api::study::reading::{Chapter, ChapterAsk, ReadChapter};
use presenter_api::study::sheets::Reader;
use presenter_api::study::stories::{
    ReadPlaceArticle, ReadPlaceCaptions, ReadThingArticle, ReadThingCaptions, StartPlaceArticle,
    StartPlaceCaptions, StartThingArticle, StartThingCaptions, Story, StoryAsk,
};
use presenter_core::bible::place_story::{CaptionTexts, PlaceArticle};

use super::call::call;
use super::ApiError;

/// The last chapters kept in memory (spec §6.3).
const CACHED_CHAPTERS: usize = 30;

/// A chapter with no verses = this translation does not have it. A failure
/// carries the server's message ("NLT nedostupné…").
pub async fn load_chapter(
    translation: &str,
    book_code: &str,
    chapter: u16,
) -> Result<Chapter, ApiError> {
    let ask = ChapterAsk {
        translation: translation.to_string(),
        book_code: book_code.to_string(),
        chapter,
    };
    call(ReadChapter, (), ask).await
}

/// The most recently read chapters by [`crate::state::study::chapter_key`].
#[derive(Debug, Default)]
pub struct ChapterCache {
    chapters: VecDeque<(String, Chapter)>,
}

impl ChapterCache {
    /// A chapter read again counts as the newest.
    pub fn get(&mut self, key: &str) -> Option<Chapter> {
        let index = self.chapters.iter().position(|(held, _)| held == key)?;
        let entry = self.chapters.remove(index)?;
        let text = entry.1.clone();
        self.chapters.push_back(entry);
        Some(text)
    }

    pub fn put(&mut self, key: String, text: Chapter) {
        self.chapters.retain(|(held, _)| *held != key);
        self.chapters.push_back((key, text));
        if self.chapters.len() > CACHED_CHAPTERS {
            self.chapters.pop_front();
        }
    }
}

/// Whose article and Slovak texts are asked for: a place, or a thing (#1129).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Place(String),
    Thing(String),
}

impl Subject {
    pub async fn read_article(&self, reader: &str) -> Result<Story<PlaceArticle>, ApiError> {
        let ask = Reader::of(reader);
        match self {
            Self::Place(id) => call(ReadPlaceArticle, id.clone(), ask).await,
            Self::Thing(id) => call(ReadThingArticle, id.clone(), ask).await,
        }
    }

    /// Make (or, `update`, remake) the article; answers at once.
    pub async fn start_article(
        &self,
        reader: &str,
        update: bool,
    ) -> Result<Story<PlaceArticle>, ApiError> {
        let ask = StoryAsk {
            translation: Some(reader.to_string()),
            update,
        };
        match self {
            Self::Place(id) => call(StartPlaceArticle, id.clone(), ask).await,
            Self::Thing(id) => call(StartThingArticle, id.clone(), ask).await,
        }
    }

    pub async fn read_captions(&self) -> Result<CaptionTexts, ApiError> {
        match self {
            Self::Place(id) => call(ReadPlaceCaptions, id.clone(), ()).await,
            Self::Thing(id) => call(ReadThingCaptions, id.clone(), ()).await,
        }
    }

    /// Bring the ones still missing; answers at once.
    pub async fn start_captions(&self) -> Result<CaptionTexts, ApiError> {
        match self {
            Self::Place(id) => call(StartPlaceCaptions, id.clone(), ()).await,
            Self::Thing(id) => call(StartThingCaptions, id.clone(), ()).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(book: &str) -> Chapter {
        Chapter {
            book: book.to_string(),
            ..Chapter::default()
        }
    }

    #[test]
    fn the_cache_keeps_the_30_newest_and_a_read_renews_a_chapter() {
        let mut cache = ChapterCache::default();
        for number in 0..30 {
            cache.put(format!("k{number}"), chapter("Ján"));
        }
        assert!(cache.get("k0").is_some());
        cache.put("k30".to_string(), chapter("Ján"));
        assert!(cache.get("k0").is_some(), "renewed by the read");
        assert!(cache.get("k1").is_none(), "the oldest left");
    }

    #[test]
    fn the_same_chapter_put_twice_is_one_entry() {
        let mut cache = ChapterCache::default();
        cache.put("k".to_string(), chapter("a"));
        cache.put("k".to_string(), chapter("b"));
        assert_eq!(cache.get("k").expect("cached").book, "b");
        assert_eq!(cache.chapters.len(), 1);
    }
}
