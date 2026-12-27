//! The study page's reads (#851 D4, spec §11): a chapter with its markup, a
//! Strong's entry, the verses of a number, the cross-references of a verse.
//!
//! Cross-references never call a remote API: a list of ten would spend ten of
//! the NLT's 500 daily requests and fail whole with it, so the NLT reads the
//! KJV's text and says so. A verse a translation does not have comes from the
//! KJV (`fallback_translation`): clamping it would show another verse (Joel
//! 2:28 is 3:1 in the SEB, whose chapter 2 ends at 27). Only the KJV's own
//! gaps (3 John 15) stay inside the chapter.
//!
//! The cross-references number like the KJV (#1053): the verse asked and every
//! verse listed go through the reader's `study_places::Numbering`, so SEB Joel
//! 4:8 asks KJV Joel 3:8 and KJV Joel 2:28 shows as SEB Joel 3:1. Only a verse
//! with no exact counterpart falls back to the KJV.

use std::collections::HashMap;

use presenter_api::study::reading::{
    Chapter, ChapterAsk, ChapterPlace, CrossReference, CrossReferences, CrossReferencesAsk, Verse,
};
use presenter_api::study::words::{BookCount, Occurrence, Occurrences, Word};
use presenter_core::bible::places::PlaceLanguage;
use presenter_core::bible::{
    self, canonical_book_by_code, canonical_book_by_number, BibleBookCanonical,
    BibleBookChapterSummary, BookScope, VerseMarkup,
};

use super::super::study_people::{verse_marks, VerseMarks};
use super::super::study_places::Numbering;
use super::super::AppState;
use crate::bible_remote::{self, STRUCTURE_TRANSLATION_CODE};

/// Strong's numbers live in the KJV only.
const STRONGS_TRANSLATION: &str = STRUCTURE_TRANSLATION_CODE;
const MAX_CROSS_REFERENCES: usize = 500;

/// The chapters of one translation, by book number.
struct Structure {
    books: HashMap<u16, (String, Vec<(u16, u16)>)>,
}

impl Structure {
    fn new(summaries: &[BibleBookChapterSummary]) -> Self {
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

    fn name(&self, book: u16) -> Option<&str> {
        self.books.get(&book).map(|(name, _)| name.as_str())
    }

    fn verse_count(&self, book: u16, chapter: u16) -> Option<u16> {
        let (_, chapters) = self.books.get(&book)?;
        let found = chapters.iter().find(|(number, _)| *number == chapter)?;
        Some(found.1)
    }

    fn last_place(&self, book: u16) -> Option<(u16, u16)> {
        let (_, chapters) = self.books.get(&book)?;
        chapters.iter().copied().max()
    }

    /// The chapters before and after `(book, chapter)`, which need not exist.
    fn neighbours(&self, book: u16, chapter: u16) -> (Option<ChapterPlace>, Option<ChapterPlace>) {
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

/// `Heb 11:1`, `Heb 11:1-3`, `Heb 11:39-12:2`, `2 Jn 1:13 - 3 Jn 1:2`.
fn range_label(book: &str, end_book: Option<&str>, start: (u16, u16), end: (u16, u16)) -> String {
    let (chapter, verse) = start;
    let (chapter_end, verse_end) = end;
    if let Some(end_book) = end_book {
        return format!("{book} {chapter}:{verse} - {end_book} {chapter_end}:{verse_end}");
    }
    if start == end {
        format!("{book} {chapter}:{verse}")
    } else if chapter == chapter_end {
        format!("{book} {chapter}:{verse}-{verse_end}")
    } else {
        format!("{book} {chapter}:{verse}-{chapter_end}:{verse_end}")
    }
}

/// A reference placed in one translation's chapters.
struct Placed {
    start: (u16, u16),
    end: (u16, u16),
    /// What the label shows: the row's own end when the range leaves the book.
    label_end: (u16, u16),
    end_book: Option<u16>,
}

/// Which start verses a structure accepts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StartVerse {
    /// A verse past the chapter's end is another translation's place.
    Exact,
    /// The last resort: keep a place inside the chapter.
    Clamped,
}

/// Keep a row's range inside the structure's chapters; the end of a range that
/// leaves the book is the book's last verse. `None`: the structure has no such
/// place.
fn place_reference(
    structure: &Structure,
    row: &bible::CrossReference,
    start_verse: StartVerse,
) -> Option<Placed> {
    let number = |value: i32| u16::try_from(value).ok();
    let book = number(row.to_book)?;
    let chapter = number(row.to_chapter)?;
    let count = structure.verse_count(book, chapter)?;
    let verse = number(row.to_verse)?;
    if verse > count && start_verse == StartVerse::Exact {
        return None;
    }
    let start = (chapter, verse.min(count));
    let row_end = (number(row.to_chapter_end)?, number(row.to_verse_end)?);
    let last = structure.last_place(book)?;
    if row.to_book_end != row.to_book {
        return Some(Placed {
            start,
            end: last,
            label_end: row_end,
            end_book: number(row.to_book_end),
        });
    }
    let end = if row_end.0 > last.0 {
        last
    } else {
        let count = structure.verse_count(book, row_end.0).unwrap_or(row_end.1);
        (row_end.0, row_end.1.min(count))
    };
    let end = end.max(start);
    Some(Placed {
        start,
        end,
        label_end: end,
        end_book: None,
    })
}

/// A KJV-numbered row as the translation numbers it (#1053): KJV Joel 2:28 =
/// SEB 3:1, KJV Ps 60:1 = SEB 60:1-3 (the title and the verse). `None` when the
/// start has no exact counterpart (no such chapter, or a verse a join or split
/// leaves no count to place): the caller reads the KJV then. Only the END is
/// clamped (in the translation's numbering, so a chapter a moved boundary
/// shifted is still the right one); with no counterpart at all it keeps the
/// KJV's numbers, which `place_reference` keeps inside the book.
fn renumbered(numbering: &Numbering, row: &bible::CrossReference) -> Option<bible::CrossReference> {
    let number = |value: i32| u16::try_from(value).ok();
    let code = |book: i32| Some(canonical_book_by_number(number(book)?)?.code);
    let start = (number(row.to_chapter)?, number(row.to_verse)?);
    let start = numbering.exact(code(row.to_book)?, start)?;
    let end = (number(row.to_chapter_end)?, number(row.to_verse_end)?);
    let end = code(row.to_book_end)
        .and_then(|book| {
            numbering
                .exact(book, end)
                .or_else(|| numbering.clamped(book, end))
        })
        .map_or(end, |found| {
            (found.chapter, found.verse_end.unwrap_or(found.verse))
        });
    Some(bible::CrossReference {
        to_chapter: i32::from(start.chapter),
        to_verse: i32::from(start.verse),
        to_chapter_end: i32::from(end.0),
        to_verse_end: i32::from(end.1),
        ..*row
    })
}

impl AppState {
    async fn knows_translation(&self, translation: &str) -> anyhow::Result<bool> {
        let translations = self.list_bible_translations().await?;
        Ok(translations.iter().any(|known| known.code == translation))
    }

    /// `None`: no such translation or book. A chapter the translation lacks
    /// (a partial translation, Malachi 4 in the SEB) has no verses, so the
    /// reader can say why and move on.
    pub(crate) async fn study_chapter(&self, ask: &ChapterAsk) -> anyhow::Result<Option<Chapter>> {
        let (translation, chapter) = (ask.translation.as_str(), ask.chapter);
        let Some(canon) = canonical_book_by_code(&ask.book_code) else {
            return Ok(None);
        };
        if !self.knows_translation(translation).await? {
            return Ok(None);
        }
        let summaries = self.bible_book_chapter_summaries(translation).await?;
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
            self.study_verses(translation, canon, &book, chapter, verse_count)
                .await?
        };
        Ok(Some(Chapter {
            translation: translation.to_string(),
            book_code: canon.code.to_string(),
            book_number: canon.number,
            book,
            chapter,
            verse_count,
            prev,
            next,
            verses,
        }))
    }

    async fn study_verses(
        &self,
        translation: &str,
        canon: BibleBookCanonical,
        book: &str,
        chapter: u16,
        verse_count: u16,
    ) -> anyhow::Result<Vec<Verse>> {
        // Only a translation with place forms needs the KJV's numbering.
        let numbering = match PlaceLanguage::of_translation(translation) {
            Some(_) => Numbering::load(self, translation).await?,
            None => None,
        };
        let mut markup: HashMap<u16, VerseMarkup> =
            if bible_remote::is_remote_translation(translation) {
                HashMap::new()
            } else {
                self.repository
                    .bible_chapter_markup(translation, canon.code, chapter)
                    .await?
                    .into_iter()
                    .collect()
            };
        let passages = self
            .bible_passage_range(translation, book, Some(canon.code), chapter, 1, verse_count)
            .await?;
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
    pub(crate) async fn study_word(&self, strongs: &str) -> anyhow::Result<Option<Word>> {
        let Some(entry) = self.repository.bible_lexicon_entry(strongs).await? else {
            return Ok(None);
        };
        let occurrence_count = self
            .repository
            .bible_strongs_verse_count(STRONGS_TRANSLATION, strongs, BookScope::All)
            .await?;
        Ok(Some(Word {
            strongs: entry.strongs,
            lemma: entry.lemma,
            transliteration: entry.transliteration,
            pronunciation: entry.pronunciation,
            definition: entry.definition,
            derivation: entry.derivation,
            kjv_renderings: entry.kjv_renderings,
            related: entry.related,
            occurrence_count,
        }))
    }

    /// One page of a scope. `per_book` always counts the whole Bible: the
    /// scope chips show it whichever scope is chosen.
    pub(crate) async fn study_occurrences(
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

    /// `None`: no such translation or book. A verse without references is an
    /// empty list.
    pub(crate) async fn study_cross_references(
        &self,
        ask: &CrossReferencesAsk,
    ) -> anyhow::Result<Option<CrossReferences>> {
        let translation = ask.translation.as_str();
        let limit = ask.limit.unwrap_or(10).clamp(1, MAX_CROSS_REFERENCES);
        let Some(canon) = canonical_book_by_code(&ask.book_code) else {
            return Ok(None);
        };
        if !self.knows_translation(translation).await? {
            return Ok(None);
        }
        // The table numbers like the KJV (#1053): ask with the KJV's verse.
        let numbering = Numbering::load(self, translation).await?;
        let (chapter, verse) = numbering
            .as_deref()
            .map_or((ask.chapter, ask.verse), |numbering| {
                numbering.kjv_place(canon.code, (ask.chapter, ask.verse))
            });
        let rows = self
            .repository
            .bible_cross_references_from(
                i32::from(canon.number),
                i32::from(chapter),
                i32::from(verse),
            )
            .await?;
        let total = rows.len();
        let reader = bible_remote::structure_source(translation);
        let own = Structure::new(&self.repository.bible_book_chapter_summaries(reader).await?);
        let kjv = Structure::new(
            &self
                .repository
                .bible_book_chapter_summaries(STRUCTURE_TRANSLATION_CODE)
                .await?,
        );
        let mut items = Vec::with_capacity(limit.min(total));
        for row in rows.iter().take(limit) {
            match self
                .study_crossref(translation, reader, (&own, numbering.as_deref()), &kjv, row)
                .await?
            {
                Some(item) => items.push(item),
                None => tracing::warn!(?row, "cross-reference outside the KJV — left out"),
            }
        }
        Ok(Some(CrossReferences { total, items }))
    }

    async fn study_crossref(
        &self,
        translation: &str,
        reader: &str,
        (own, numbering): (&Structure, Option<&Numbering>),
        kjv: &Structure,
        row: &bible::CrossReference,
    ) -> anyhow::Result<Option<CrossReference>> {
        let Some(book) = u16::try_from(row.to_book)
            .ok()
            .and_then(canonical_book_by_number)
        else {
            return Ok(None);
        };
        // The row in the reader's numbering; none = no exact counterpart there.
        let own_row = match numbering {
            Some(numbering) => renumbered(numbering, row),
            None => Some(*row),
        };
        let own_place = own_row.and_then(|row| place_reference(own, &row, StartVerse::Exact));
        let own_text = match &own_place {
            Some(place) => self.range_text(reader, book.code, place).await?,
            None => String::new(),
        };
        let (place, names, text, read_from) = match own_place {
            Some(place) if !own_text.is_empty() => (place, own, own_text, reader),
            _ => {
                let Some(place) = place_reference(kjv, row, StartVerse::Clamped) else {
                    return Ok(None);
                };
                let text = self
                    .range_text(STRUCTURE_TRANSLATION_CODE, book.code, &place)
                    .await?;
                (place, kjv, text, STRUCTURE_TRANSLATION_CODE)
            }
        };
        let name = names.name(book.number).unwrap_or(book.english_name);
        let end_name = place.end_book.map(|number| {
            names
                .name(number)
                .or(canonical_book_by_number(number).map(|end| end.english_name))
                .unwrap_or_default()
        });
        Ok(Some(CrossReference {
            label: range_label(name, end_name, place.start, place.label_end),
            book_code: book.code.to_string(),
            chapter: place.start.0,
            verse: place.start.1,
            chapter_end: place.end.0,
            verse_end: place.end.1,
            votes: row.votes,
            text,
            fallback_translation: (read_from != translation).then(|| read_from.to_string()),
        }))
    }

    /// The range's verses joined, across its chapters.
    async fn range_text(
        &self,
        reader: &str,
        book_code: &str,
        place: &Placed,
    ) -> anyhow::Result<String> {
        let mut parts = Vec::new();
        for chapter in place.start.0..=place.end.0 {
            let from = if chapter == place.start.0 {
                place.start.1
            } else {
                1
            };
            let to = if chapter == place.end.0 {
                place.end.1
            } else {
                u16::MAX
            };
            let passages = self
                .repository
                .bible_passage_range(reader, "", Some(book_code), chapter, from, to)
                .await?;
            parts.extend(passages.into_iter().map(|passage| passage.text));
        }
        Ok(parts.join(" "))
    }
}

#[cfg(test)]
mod crossref_numbering_tests;
#[cfg(test)]
mod tests;
