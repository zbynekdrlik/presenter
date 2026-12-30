//! The Bible's own text of one verse range, as a sermon takes it in (#851
//! spec §7.1). The NLT is never stored as a sermon's text.

use presenter_api::bible::sermons::SermonPassage;
use presenter_core::bible::canonical_book_by_code;
use presenter_core::bible::is_remote;
use presenter_core::bible::sermon::{translation_short_code, Place, SourceVerse, MAX_ITEM_VERSES};
use presenter_core::BibleTranslation;
use presenter_kit::Refusal;

use super::Sermons;

/// May a translation be one that is read over the internet and never stored?
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Online {
    /// As the second language: its lines are made with the slides.
    Allowed,
    Refused,
}

impl Sermons {
    /// The installed translation a request names.
    pub(super) async fn translation(
        &self,
        named: &str,
        online: Online,
    ) -> anyhow::Result<BibleTranslation> {
        let found = self.scripture.find_translation(named).await?;
        // The NLT is refused as such also where the site does not offer it.
        let code = found.as_ref().map_or(named, |found| &found.code);
        if online == Online::Refused && is_remote(code) {
            let refusal = "NLT sa do kázne neukladá — vyber iný preklad";
            return Err(Refusal::unfit(refusal).into());
        }
        let missing = || Refusal::unfit(format!("Preklad {named} nie je nainštalovaný"));
        Ok(found.ok_or_else(missing)?)
    }

    /// The place that is asked for and its verses; a refusal for an
    /// invalid range, more than 60 verses, the NLT, an unknown translation or
    /// book, or verses the translation lacks.
    pub(super) async fn passage(
        &self,
        asked: &SermonPassage,
    ) -> anyhow::Result<(Place, Vec<SourceVerse>)> {
        check(asked)?;
        let translation = self
            .translation(&asked.translation, Online::Refused)
            .await?;
        let canon = canonical_book_by_code(&asked.book_code)
            .ok_or_else(|| Refusal::unfit(format!("Neznáma kniha {}", asked.book_code)))?;
        let at = canon.verses(asked.chapter, (asked.verse_start, asked.verse_end));
        let rows = self.scripture.verses(&translation.code, &at).await?;
        let complete = rows
            .first()
            .is_some_and(|first| first.reference.verse_start == asked.verse_start)
            && rows
                .last()
                .is_some_and(|last| last.reference.verse_end == asked.verse_end)
            && rows
                .windows(2)
                .all(|pair| pair[1].reference.verse_start == pair[0].reference.verse_end + 1);
        let place = rows.first().filter(|_| complete).and_then(|first| {
            Place::new(
                &first.reference.book,
                canon.code,
                asked.chapter,
                (asked.verse_start, asked.verse_end),
                &translation.code,
            )
        });
        let Some(place) = place else {
            let short = translation_short_code(&translation.code);
            let (chapter, start, end) = (asked.chapter, asked.verse_start, asked.verse_end);
            return Err(Refusal::unfit(format!(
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

fn check(asked: &SermonPassage) -> Result<(), Refusal> {
    if asked.chapter == 0 || asked.verse_start == 0 || asked.verse_end < asked.verse_start {
        return Err(Refusal::unfit("Neplatný rozsah veršov"));
    }
    if asked.verse_end - asked.verse_start >= MAX_ITEM_VERSES {
        return Err(Refusal::unfit(format!(
            "Naraz sa dá pridať najviac {MAX_ITEM_VERSES} veršov"
        )));
    }
    Ok(())
}
