//! The chapters the study page has read lately: going back shows them at once.

use std::collections::VecDeque;

use presenter_api::study::reading::Chapter;

/// The last chapters kept in memory (spec §6.3).
const CACHED_CHAPTERS: usize = 30;

/// The most recently read chapters by [`super::study::chapter_key`].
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
