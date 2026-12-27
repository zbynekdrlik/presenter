//! Which chapters a translation has and how long they are.

use std::collections::HashMap;

use presenter_api::study::reading::ChapterPlace;
use presenter_core::bible::{canonical_book_by_number, BibleBookChapterSummary};

/// The chapters of one translation, by book number.
pub(super) struct Structure {
    books: HashMap<u16, (String, Vec<(u16, u16)>)>,
}

impl Structure {
    pub(super) fn new(summaries: &[BibleBookChapterSummary]) -> Self {
        let mut books: HashMap<u16, (String, Vec<(u16, u16)>)> = HashMap::new();
        for summary in summaries {
            let Some(number) = summary.book_number else {
                continue;
            };
            books
                .entry(number)
                .or_insert_with(|| (summary.book.clone(), Vec::new()))
                .1
                .push((summary.chapter, summary.verse_count));
        }
        Self { books }
    }

    pub(super) fn name(&self, book: u16) -> Option<&str> {
        self.books.get(&book).map(|(name, _)| name.as_str())
    }

    pub(super) fn verse_count(&self, book: u16, chapter: u16) -> Option<u16> {
        let (_, chapters) = self.books.get(&book)?;
        let found = chapters.iter().find(|(number, _)| *number == chapter)?;
        Some(found.1)
    }

    pub(super) fn last_place(&self, book: u16) -> Option<(u16, u16)> {
        let (_, chapters) = self.books.get(&book)?;
        chapters.iter().copied().max()
    }

    /// The chapters before and after `(book, chapter)`, which need not exist.
    pub(super) fn neighbours(
        &self,
        book: u16,
        chapter: u16,
    ) -> (Option<ChapterPlace>, Option<ChapterPlace>) {
        let mut places: Vec<(u16, u16)> = self
            .books
            .iter()
            .flat_map(|(number, (_, chapters))| chapters.iter().map(|c| (*number, c.0)))
            .collect();
        places.sort_unstable();
        let split = places.partition_point(|place| *place < (book, chapter));
        let prev = split.checked_sub(1).map(|at| places[at]);
        let next = places[split..]
            .iter()
            .copied()
            .find(|place| *place > (book, chapter));
        (place_of(prev), place_of(next))
    }
}

fn place_of(place: Option<(u16, u16)>) -> Option<ChapterPlace> {
    let (book, chapter) = place?;
    Some(ChapterPlace {
        book_code: canonical_book_by_number(book)?.code.to_string(),
        chapter,
    })
}
