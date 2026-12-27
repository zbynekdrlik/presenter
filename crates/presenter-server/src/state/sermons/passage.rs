//! The Bible's own text of one verse range, as a sermon takes it in (#851
//! spec §7.1). The NLT is never stored as a sermon's text.

use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::sermon::{translation_short_code, Place, SourceVerse, MAX_ITEM_VERSES};
use presenter_core::BibleTranslation;
use presenter_scripture::is_remote;

use super::super::AppState;
use super::SermonRefusal;

/// One contiguous verse range of one chapter, as a request names it. A
/// cross-chapter selection is one range per chapter (the client splits it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerseRange {
    pub(crate) translation: String,
    pub(crate) book_code: String,
    pub(crate) chapter: u16,
    pub(crate) verse_start: u16,
    pub(crate) verse_end: u16,
}

/// May a translation be one that is read over the internet and never stored?
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Online {
    /// As the second language: its lines are made with the slides.
    Allowed,
    Refused,
}

impl AppState {
    /// The installed translation a request names, else 422.
    pub(super) async fn sermon_translation(
        &self,
        named: &str,
        online: Online,
    ) -> anyhow::Result<BibleTranslation> {
        let found = self.scripture.find_translation(named).await?;
        // The NLT is refused as such also where the site does not offer it.
        let code = found.as_ref().map_or(named, |found| &found.code);
        if online == Online::Refused && is_remote(code) {
            let refusal = "NLT sa do kázne neukladá — vyber iný preklad";
            return Err(SermonRefusal::new(refusal).into());
        }
        let missing = || SermonRefusal::new(format!("Preklad {named} nie je nainštalovaný"));
        Ok(found.ok_or_else(missing)?)
    }

    /// The place of `range` and its verses; 422 with a Slovak message for an
    /// invalid range, more than 60 verses, the NLT, an unknown translation or
    /// book, or verses the translation lacks.
    pub(super) async fn sermon_passage(
        &self,
        range: &VerseRange,
    ) -> anyhow::Result<(Place, Vec<SourceVerse>)> {
        check_range(range)?;
        let translation = self
            .sermon_translation(&range.translation, Online::Refused)
            .await?;
        let canon = canonical_book_by_code(&range.book_code)
            .ok_or_else(|| SermonRefusal::new(format!("Neznáma kniha {}", range.book_code)))?;
        let at = canon.verses(range.chapter, (range.verse_start, range.verse_end));
        let rows = self.scripture.verses(&translation.code, &at).await?;
        let complete = rows
            .first()
            .is_some_and(|first| first.reference.verse_start == range.verse_start)
            && rows
                .last()
                .is_some_and(|last| last.reference.verse_end == range.verse_end)
            && rows
                .windows(2)
                .all(|pair| pair[1].reference.verse_start == pair[0].reference.verse_end + 1);
        let place = rows.first().filter(|_| complete).and_then(|first| {
            Place::new(
                &first.reference.book,
                canon.code,
                range.chapter,
                (range.verse_start, range.verse_end),
                &translation.code,
            )
        });
        let Some(place) = place else {
            let short = translation_short_code(&translation.code);
            let (chapter, start, end) = (range.chapter, range.verse_start, range.verse_end);
            return Err(SermonRefusal::new(format!(
                "{} {chapter}:{start}-{end} nie je celé v preklade {short}",
                canon.code
            ))
            .into());
        };
        let verses = rows.into_iter().map(|row| SourceVerse {
            verse: row.reference.verse_start,
            text: row.text,
        });
        Ok((place, verses.collect()))
    }
}

fn check_range(range: &VerseRange) -> Result<(), SermonRefusal> {
    if range.chapter == 0 || range.verse_start == 0 || range.verse_end < range.verse_start {
        return Err(SermonRefusal::new("Neplatný rozsah veršov"));
    }
    if range.verse_end - range.verse_start >= MAX_ITEM_VERSES {
        return Err(SermonRefusal::new(format!(
            "Naraz sa dá pridať najviac {MAX_ITEM_VERSES} veršov"
        )));
    }
    Ok(())
}
