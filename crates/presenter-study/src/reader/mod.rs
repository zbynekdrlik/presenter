//! What the study page reads: a chapter with what can be tapped in it, a word of
//! the original and where else it stands, the passages that go with a verse, the
//! sheets of places, people and things, a reading plan (#851).

mod cross_references;
#[cfg(test)]
mod crossref_numbering_tests;
mod plan;
mod sheets;
mod structure;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use presenter_api::study::reading::{Chapter, ChapterAsk, Verse};
use presenter_api::study::words::{BookCount, Occurrence, Occurrences, Word};
use presenter_core::bible::is_remote;
use presenter_core::bible::places::PlaceLanguage;
use presenter_core::bible::{canonical_book_by_code, BibleBookCanonical, BookScope, VerseMarkup};
use presenter_kit::Refusal;
use presenter_persistence::Repository;
use presenter_scripture::{Numbering, Scripture, KJV};

use self::structure::Structure;
use crate::tables::{verse_marks, VerseMarks};

/// Strong's numbers live in the KJV only.
const STRONGS_TRANSLATION: &str = KJV;

/// Cheap to clone.
#[derive(Clone)]
pub struct Reader {
    repository: Repository,
    scripture: Scripture,
}

/// How a translation numbers its verses beside the KJV; `None` = the same, or
/// nobody said which translation is read.
pub(crate) async fn numbering(
    scripture: &Scripture,
    translation: Option<&str>,
) -> anyhow::Result<Option<Arc<Numbering>>> {
    match translation {
        Some(translation) => scripture.numbering(translation).await,
        None => Ok(None),
    }
}

impl Reader {
    pub(crate) fn new(repository: Repository, scripture: Scripture) -> Self {
        Self {
            repository,
            scripture,
        }
    }

    async fn book(&self, translation: &str, code: &str) -> anyhow::Result<BibleBookCanonical> {
        let no_such = || Refusal::not_there("Preklad alebo kniha neexistuje");
        let book = canonical_book_by_code(code).ok_or_else(no_such)?;
        let translations = self.scripture.translations().await?;
        if translations.iter().any(|known| known.code == translation) {
            Ok(book)
        } else {
            Err(no_such().into())
        }
    }

    /// No such translation or book is refused. A chapter the translation lacks
    /// (a partial translation, Malachi 4 in the SEB) has no verses, so the
    /// reader can say why and move on.
    pub async fn chapter(&self, ask: &ChapterAsk) -> anyhow::Result<Chapter> {
        let (translation, chapter) = (ask.translation.as_str(), ask.chapter);
        let canon = self.book(translation, &ask.book_code).await?;
        let summaries = self.scripture.chapters(translation).await?;
        let structure = Structure::new(&summaries);
        let (prev, next) = structure.neighbours(canon.number, chapter);
        let book = structure
            .name(canon.number)
            .unwrap_or(canon.english_name)
            .to_string();
        let verse_count = structure.verse_count(canon.number, chapter).unwrap_or(0);
        let verses = if verse_count == 0 {
            Vec::new()
        } else {
            self.verses(translation, canon, chapter, verse_count)
                .await?
        };
        Ok(Chapter {
            translation: translation.to_string(),
            book_code: canon.code.to_string(),
            book_number: canon.number,
            book,
            chapter,
            verse_count,
            prev,
            next,
            verses,
        })
    }

    async fn verses(
        &self,
        translation: &str,
        canon: BibleBookCanonical,
        chapter: u16,
        verse_count: u16,
    ) -> anyhow::Result<Vec<Verse>> {
        // Only a translation with place forms needs the KJV's numbering.
        let numbering = match PlaceLanguage::of_translation(translation) {
            Some(_) => self.scripture.numbering(translation).await?,
            None => None,
        };
        let mut markup: HashMap<u16, VerseMarkup> = if is_remote(translation) {
            HashMap::new()
        } else {
            self.repository
                .bible_chapter_markup(translation, canon.code, chapter)
                .await?
                .into_iter()
                .collect()
        };
        let whole = canon.verses(chapter, (1, verse_count));
        let passages = self.scripture.verses(translation, &whole).await?;
        Ok(passages
            .into_iter()
            .map(|passage| {
                let verse = passage.reference.verse_start;
                // The place table numbers like the KJV (#1052).
                let (kjv_chapter, kjv_verse) =
                    numbering.as_deref().map_or((chapter, verse), |numbering| {
                        numbering.kjv_place(canon.code, (chapter, verse))
                    });
                let at = (canon.code, kjv_chapter, kjv_verse);
                let VerseMarks {
                    places,
                    people,
                    things,
                } = verse_marks(translation, at, &passage.text);
                Verse {
                    verse,
                    text: passage.text,
                    markup: markup.remove(&verse),
                    places,
                    people,
                    things,
                }
            })
            .collect())
    }

    /// `strongs` in its normal form.
    pub async fn word(&self, strongs: &str) -> anyhow::Result<Word> {
        let entry = self.repository.bible_lexicon_entry(strongs).await?;
        let entry = entry.ok_or_else(|| Refusal::not_there("Heslo v slovníku neexistuje"))?;
        let occurrence_count = self
            .repository
            .bible_strongs_verse_count(STRONGS_TRANSLATION, strongs, BookScope::All)
            .await?;
        Ok(Word {
            strongs: entry.strongs,
            lemma: entry.lemma,
            transliteration: entry.transliteration,
            pronunciation: entry.pronunciation,
            definition: entry.definition,
            derivation: entry.derivation,
            kjv_renderings: entry.kjv_renderings,
            related: entry.related,
            occurrence_count,
        })
    }

    /// One page of a scope. `per_book` always counts the whole Bible: the
    /// scope chips show it whichever scope is chosen.
    pub async fn occurrences(
        &self,
        strongs: &str,
        scope: BookScope,
        offset: u32,
        limit: u32,
    ) -> anyhow::Result<Occurrences> {
        let repository = &self.repository;
        let total = repository
            .bible_strongs_verse_count(STRONGS_TRANSLATION, strongs, scope)
            .await?;
        let per_book = repository
            .bible_strongs_book_counts(STRONGS_TRANSLATION, strongs)
            .await?;
        let verses = repository
            .bible_strongs_verses(STRONGS_TRANSLATION, strongs, scope, offset, limit)
            .await?;
        Ok(Occurrences {
            strongs: strongs.to_string(),
            total,
            per_book: per_book
                .into_iter()
                .map(|(book_code, count)| BookCount { book_code, count })
                .collect(),
            items: verses
                .into_iter()
                .map(|verse| Occurrence {
                    book_code: verse.book_code,
                    book: verse.book,
                    chapter: verse.chapter,
                    verse: verse.verse,
                    text: verse.text,
                    markup: verse.markup,
                })
                .collect(),
        })
    }
}
