//! What there is and what it says: the translations, their chapters, verses
//! and the search. Only here is it decided whether the database or the NLT's
//! API is read (#826).

use presenter_core::bible::resolver::{
    resolve_book_name, resolve_translation_code, BookCandidate, Versification,
};
use presenter_core::bible::running_text::Side;
use presenter_core::bible::{BibleBookChapterSummary, BookScope, SearchOrder};
use presenter_core::missing;
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_persistence::{NeighbourVerse, RepositoryError};

use crate::nlt::{self, structure_source, KJV, LOG_TARGET};
use crate::Scripture;
use presenter_core::bible::{is_remote, NLT};

/// A typed name in a log line is cut here: it is client input.
const TYPED_NAME_MAX_CHARS: usize = 120;

/// The stored passages inside a reference, or the one that is exactly it.
#[derive(Clone, Copy)]
enum Which {
    Inside,
    Exactly,
}

impl Scripture {
    /// The installed translations, then the NLT: it needs the internet. It is
    /// there only with the KJV, the source of its books and chapters.
    pub async fn translations(&self) -> anyhow::Result<Vec<BibleTranslation>> {
        let mut translations = self.repository.list_bible_translations().await?;
        let mut codes = translations.iter().map(|one| one.code.as_str());
        if codes.any(|code| code.eq_ignore_ascii_case(KJV)) {
            translations.push(nlt::translation());
        }
        Ok(translations)
    }

    /// The translation a person or a page means: its code, or the short one if
    /// only one has it (`KJV`, `seb`, #850).
    pub async fn find_translation(&self, named: &str) -> anyhow::Result<Option<BibleTranslation>> {
        Ok(named_in(self.translations().await?, named))
    }

    /// The same for who cannot go on without it: `NotFound` (404).
    pub async fn translation(&self, named: &str) -> anyhow::Result<BibleTranslation> {
        let found = self.find_translation(named).await?;
        Ok(found.ok_or(RepositoryError::NotFound(missing::TRANSLATION))?)
    }

    /// The verses of `at`, one passage each, in order. A book code wins over
    /// the name; a name is first the translation's own, then whatever a person
    /// calls the book. What does not exist is left out. The NLT that cannot be
    /// read is an error carrying [`crate::RemoteBibleError`].
    pub async fn verses(
        &self,
        translation: &str,
        at: &BibleReference,
    ) -> anyhow::Result<Vec<BiblePassage>> {
        if is_remote(translation) {
            return self.nlt_verses(at).await;
        }
        self.stored(translation, at, Which::Inside).await
    }

    /// What is stored under the book as `at` gives it, or, for a name under
    /// which nothing is, under the book a person means by it.
    async fn stored(
        &self,
        translation: &str,
        at: &BibleReference,
        which: Which,
    ) -> anyhow::Result<Vec<BiblePassage>> {
        let given = with_code(at, at.given_code());
        let found = self.stored_under(translation, &given, which).await?;
        if given.book_code.is_some() || !found.is_empty() {
            return Ok(found);
        }
        let Some(meant) = resolve_book_name(&at.book) else {
            return Ok(found);
        };
        let other = with_code(at, Some(&meant.code));
        let found = self.stored_under(translation, &other, which).await?;
        if !found.is_empty() {
            log_typed_book(&at.book, &meant);
        }
        Ok(found)
    }

    async fn stored_under(
        &self,
        translation: &str,
        at: &BibleReference,
        which: Which,
    ) -> anyhow::Result<Vec<BiblePassage>> {
        let repository = &self.repository;
        match which {
            Which::Inside => repository.bible_passage_range(translation, at).await,
            Which::Exactly => {
                let one = repository.find_bible_passage(translation, at).await?;
                Ok(Vec::from_iter(one))
            }
        }
    }

    /// The one passage whose verses are exactly those of `at`. The NLT's
    /// passages are single verses, so several of them find none.
    pub async fn passage(
        &self,
        translation: &str,
        at: &BibleReference,
    ) -> anyhow::Result<Option<BiblePassage>> {
        if is_remote(translation) {
            if at.verse_start != at.verse_end {
                return Ok(None);
            }
            return Ok(self.nlt_verses(at).await?.into_iter().next());
        }
        let found = self.stored(translation, at, Which::Exactly).await?;
        Ok(found.into_iter().next())
    }

    /// The nearest verse the translation has on one side of `verses`; `None` at
    /// the chapter's end and for the NLT, which has no text here.
    pub async fn neighbour(
        &self,
        translation: &str,
        chapter: (&str, u16),
        verses: (u16, u16),
        side: Side,
    ) -> anyhow::Result<Option<NeighbourVerse>> {
        self.repository
            .neighbour_verse(translation, chapter, verses, side)
            .await
    }

    /// Words in the installed translations, or in one of them. The NLT has no
    /// text here to search, so it finds nothing.
    pub async fn search(
        &self,
        translation: Option<&str>,
        query: &str,
        (scope, order): (BookScope, SearchOrder),
        limit: u32,
    ) -> anyhow::Result<Vec<BiblePassage>> {
        if translation.is_some_and(is_remote) {
            tracing::debug!(target: LOG_TARGET, translation, "the NLT cannot be searched");
            return Ok(Vec::new());
        }
        self.repository
            .search_bible_passages_cross(translation, query, (scope, order), limit)
            .await
    }

    /// The chapters of a translation in the Bible's order. The NLT's are the
    /// KJV's with its own longer ones; nothing is asked over the internet.
    pub async fn chapters(
        &self,
        translation: &str,
    ) -> anyhow::Result<Vec<BibleBookChapterSummary>> {
        let source = structure_source(translation);
        let chapters = self.repository.bible_book_chapter_summaries(source).await?;
        if is_remote(translation) {
            return Ok(nlt::structure(chapters));
        }
        Ok(chapters)
    }

    /// The same as the resolver of typed places reads it.
    pub async fn versification(&self, translation: &str) -> anyhow::Result<Versification> {
        let chapters = self.chapters(translation).await?;
        Ok(Versification::from_chapter_summaries(&chapters))
    }

    /// What the translation calls the book of `at`; the NLT calls it as the KJV
    /// does ("Psalms", "1 John"), so nothing is asked over the internet. `None`
    /// when it does not have the first verse or cannot be read.
    pub async fn book_name(&self, translation: &str, at: &BibleReference) -> Option<String> {
        let source = structure_source(translation);
        let first = BibleReference {
            verse_end: at.verse_start,
            ..at.clone()
        };
        match self.stored(source, &first, Which::Inside).await {
            Ok(verses) => Some(verses.into_iter().next()?.reference.book),
            Err(err) => {
                tracing::warn!(
                    target: "presenter::bible::name",
                    translation = source,
                    book = %at.book,
                    error = %err,
                    "the book's name cannot be read — another name of it is shown"
                );
                None
            }
        }
    }

    async fn nlt_verses(&self, at: &BibleReference) -> anyhow::Result<Vec<BiblePassage>> {
        let Some(book) = at.canonical_book() else {
            tracing::debug!(target: LOG_TARGET, book = %at.book, code = ?at.book_code, "NLT: unknown book, no verses");
            return Ok(Vec::new());
        };
        let verses = self.nlt.fetch_verses(book.code, at).await?;
        if verses.is_empty() {
            return Ok(Vec::new());
        }
        let name = self.book_name(NLT, &book.verses(1, (1, 1))).await;
        let name = name.unwrap_or_else(|| book.english_name.to_string());
        Ok(nlt::passages(&verses, &name, book))
    }
}

/// The one of `translations` that `named` means.
fn named_in(translations: Vec<BibleTranslation>, named: &str) -> Option<BibleTranslation> {
    let codes: Vec<&str> = translations.iter().map(|one| one.code.as_str()).collect();
    let code = resolve_translation_code(named, &codes)?;
    translations.into_iter().find(|one| one.code == code)
}

fn with_code(at: &BibleReference, code: Option<&str>) -> BibleReference {
    BibleReference {
        book_code: code.map(str::to_string),
        ..at.clone()
    }
}

/// One line when a typed name was not the translation's own (`zid` → HEB).
fn log_typed_book(name: &str, meant: &BookCandidate) {
    let name: String = name.chars().take(TYPED_NAME_MAX_CHARS).collect();
    tracing::info!(
        target: "presenter::bible::name",
        name = name.as_str(),
        code = meant.code.as_str(),
        r#match = ?meant.kind,
        "bible book name resolved"
    );
}
