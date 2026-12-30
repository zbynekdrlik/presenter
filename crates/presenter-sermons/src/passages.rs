//! A passage of the Bible as the slides it would be shown on. Nothing is
//! stored: the console shows them and the operator picks.

use std::collections::HashMap;

use presenter_api::bible::console::{PassageAsk, PassageSlides};
use presenter_core::{BiblePassage, BibleReference, BibleTranslation};
use presenter_scripture::{slide_limit, RemoteBibleError, Scripture};

use crate::compose::{compose_each_verse, compose_passage, Named, Verses};
use crate::slide::answered;

/// The internet did not give the text of the second language (the NLT).
const SECOND_MISSING: &str = "NLT nedostupné, druhý preklad chýba";

/// By the verse number.
pub(crate) type SecondVerses = HashMap<u16, BiblePassage>;

#[derive(Clone)]
pub struct Passages {
    scripture: Scripture,
}

impl Passages {
    pub(crate) fn new(scripture: Scripture) -> Self {
        Self { scripture }
    }

    /// Without an end verse a whole chapter is asked for ("neh 4") and each
    /// slide names the verses on it, so a shown verse never reads
    /// "Nehemiáš 4:1-23" (#1028); with one every slide names the passage.
    ///
    /// # Errors
    /// The main translation is not installed or cannot be read, or the limit
    /// is refused ([`slide_limit`]).
    pub async fn resolve(&self, ask: &PassageAsk) -> anyhow::Result<PassageSlides> {
        let main = self.scripture.translation(&ask.main_translation).await?;
        let second = match ask.secondary_translation.as_deref() {
            Some(named) => self.scripture.find_translation(named).await?,
            None => None,
        };
        let last = match ask.verse_end {
            Some(end) => end,
            None => self.last_verse(&main, ask).await?,
        };
        let at = BibleReference {
            book: ask.book.trim().to_string(),
            book_code: ask.book_code.clone(),
            book_number: None,
            chapter: ask.chapter,
            verse_start: ask.verse_start,
            verse_end: last.max(ask.verse_start),
        };
        let named = match ask.verse_end {
            Some(_) => Named::Passage(at.verse_start, at.verse_end),
            None => Named::EachSlide,
        };
        let character_limit = match ask.character_limit {
            Some(limit) => slide_limit(limit)?,
            None => self.scripture.preferences().await?.character_limit,
        };
        let verses = self.scripture.verses(&main.code, &at).await?;
        let (second_verses, warning) = match &second {
            Some(second) => {
                let first = verses.first();
                let same_book = BibleReference {
                    book_code: first.and_then(|verse| verse.reference.book_code.clone()),
                    ..at
                };
                self.second_verses(second, &same_book).await?
            }
            None => (HashMap::new(), None),
        };
        let of = Verses {
            translation: &main,
            verses: &verses,
            second: second.as_ref(),
            second_verses: &second_verses,
        };
        let slides = if ask.verse_by_verse {
            compose_each_verse(&of, character_limit)?
        } else {
            compose_passage(&of, named, character_limit)?
        };
        Ok(PassageSlides {
            slides: slides.into_iter().map(answered).collect(),
            main_translation: main,
            secondary_translation: second,
            warning,
        })
    }

    /// The verses of the second language, and the warning when the internet
    /// gave none (the NLT, #826): the main text still loads during a service.
    /// Any other error is one.
    pub(crate) async fn second_verses(
        &self,
        translation: &BibleTranslation,
        at: &BibleReference,
    ) -> anyhow::Result<(SecondVerses, Option<String>)> {
        let verses = match self.scripture.verses(&translation.code, at).await {
            Ok(verses) => verses,
            Err(err) => {
                let remote = err.downcast::<RemoteBibleError>()?;
                tracing::warn!(
                    target: "presenter::bible::passages",
                    translation = %translation.code,
                    error = %remote,
                    "secondary Bible translation unavailable — loading the main text only"
                );
                return Ok((HashMap::new(), Some(SECOND_MISSING.to_string())));
            }
        };
        let by_number = verses
            .into_iter()
            .map(|verse| (verse.reference.verse_start, verse));
        Ok((by_number.collect(), None))
    }

    /// The end of the chapter; an unknown one ends where it starts.
    async fn last_verse(
        &self,
        translation: &BibleTranslation,
        ask: &PassageAsk,
    ) -> anyhow::Result<u16> {
        let code = ask.book_code.as_deref().map(str::trim);
        let code = code.filter(|code| !code.is_empty());
        let chapters = self.scripture.chapters(&translation.code).await?;
        let chapter = chapters.iter().find(|one| {
            one.chapter == ask.chapter
                && match code {
                    Some(code) => {
                        let stored = one.book_code.as_deref();
                        stored.is_some_and(|stored| stored.eq_ignore_ascii_case(code))
                    }
                    None => one.book.eq_ignore_ascii_case(ask.book.trim()),
                }
        });
        Ok(chapter.map_or(ask.verse_start, |chapter| chapter.verse_count))
    }
}

#[cfg(test)]
mod tests;
