//! How a translation numbers its verses against the KJV (#1052, #1053): the
//! tables of the places and of the cross-references number like the KJV.

use std::collections::HashMap;
use std::sync::Arc;

use presenter_core::bible::kjv_numbering::{BookCounts, Mapped};
use presenter_core::bible::places::PlaceVerse;
use presenter_core::bible::resolver::Versification;
use tokio::sync::RwLock;

use crate::{structure_source, Scripture, STRUCTURE};

/// A translation's numbering against the KJV's, from both translations' verse
/// counts.
pub struct Numbering {
    kjv: Versification,
    other: Versification,
}

/// Those built so far, by the translation's code.
pub(crate) type Numberings = RwLock<HashMap<String, Kept>>;

/// Holds while both modules' import digests do.
pub(crate) struct Kept {
    digests: (Option<String>, Option<String>),
    numbering: Arc<Numbering>,
}

impl Scripture {
    /// `None` = nothing to map: no translation, or one numbering like the KJV
    /// (the KJV itself, the NLT on its structure). Built once per translation
    /// and kept while the import digests hold (a re-import with other counts
    /// rebuilds it), so a page turn costs two key lookups, not two scans of
    /// every verse.
    pub async fn numbering(&self, translation: &str) -> anyhow::Result<Option<Arc<Numbering>>> {
        if translation.trim().is_empty() || structure_source(translation) == STRUCTURE {
            return Ok(None);
        }
        let repository = &self.repository;
        let digests = (
            repository.get_bible_source_digest(translation).await?,
            repository.get_bible_source_digest(STRUCTURE).await?,
        );
        if let Some(kept) = self.numberings.read().await.get(translation) {
            if kept.digests == digests {
                return Ok(Some(Arc::clone(&kept.numbering)));
            }
        }
        let numbering = Arc::new(Numbering {
            other: self.versification(translation).await?,
            kjv: self.versification(STRUCTURE).await?,
        });
        tracing::info!(translation, "KJV numbering map built");
        let kept = Kept {
            digests,
            numbering: Arc::clone(&numbering),
        };
        let mut numberings = self.numberings.write().await;
        numberings.insert(translation.to_string(), kept);
        Ok(Some(numbering))
    }
}

impl Numbering {
    #[cfg(any(test, feature = "test-helpers"))]
    pub fn new(kjv: Versification, other: Versification) -> Self {
        Self { kjv, other }
    }

    fn counts<'a>(&'a self, book_code: &'a str) -> Option<BookCounts<'a>> {
        Some(BookCounts {
            book_code,
            kjv: &self.kjv.book(book_code)?.verse_counts,
            other: &self.other.book(book_code)?.verse_counts,
        })
    }

    /// The verses of a sheet as the translation numbers them; one with no
    /// counterpart (a book or chapter the translation lacks) keeps the KJV's
    /// number.
    pub fn renumber_all(&self, verses: Vec<PlaceVerse>) -> Vec<PlaceVerse> {
        let renumber = |verse: PlaceVerse| {
            let at = (verse.chapter, verse.verse);
            match self.clamped(&verse.book_code, at) {
                Some(found) => PlaceVerse {
                    chapter: found.chapter,
                    verse: found.verse,
                    verse_end: found.verse_end,
                    ..verse
                },
                None => verse,
            }
        };
        verses.into_iter().map(renumber).collect()
    }

    /// A KJV verse as the translation numbers it, never clamped (#1053): `None`
    /// where no count places it, so a reader showing its text falls back to the
    /// KJV instead of a neighbour.
    pub fn exact(&self, book_code: &str, at: (u16, u16)) -> Option<Mapped> {
        self.counts(book_code)?.kjv_to_other_exact(at)
    }

    /// A KJV verse as the translation numbers it, clamped to its chapter where
    /// no count places it (a range's end: the right chapter at least).
    pub fn clamped(&self, book_code: &str, at: (u16, u16)) -> Option<Mapped> {
        self.counts(book_code)?.kjv_to_other(at)
    }

    /// A verse of the translation in the KJV's numbering, the dataset's.
    pub fn kjv_place(&self, book_code: &str, at: (u16, u16)) -> (u16, u16) {
        self.counts(book_code)
            .and_then(|counts| counts.other_to_kjv(at))
            .unwrap_or(at)
    }
}
