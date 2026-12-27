//! A sermon's text read with the Bible beside it (#1150). The words on the
//! wall are the preacher's; the Bible's own text of every place only says how
//! its book is called and which verses are cut (`16a`).

use presenter_core::bible::sermon::{
    translation_short_code, Document, Place, ShownDocument, SourceVerse,
};
use presenter_core::BibleTranslation;
use presenter_persistence::SermonRecord;

use super::super::AppState;
use crate::bible_remote::is_remote_translation;

pub(super) struct Reading {
    pub(super) document: Document,
    /// Beside `document.places`, one for one.
    pub(super) places: Vec<PlaceBible>,
    pub(super) shown: ShownDocument,
}

/// What the Bible has of a place.
pub(super) struct PlaceBible {
    /// The one its line names, or the sermon's own.
    pub(super) translation: BibleTranslation,
    /// Whether it can be read here: installed, and not over the internet.
    pub(super) readable: bool,
    /// The book as the translation names it, else as it was typed.
    pub(super) book: String,
    /// Empty when there is nothing to read.
    pub(super) verses: Vec<SourceVerse>,
}

impl AppState {
    pub(super) async fn read_sermon_text(&self, sermon: &SermonRecord) -> anyhow::Result<Reading> {
        let document = Document::read(&sermon.text);
        let installed = self.list_bible_translations().await?;
        let mut places = Vec::with_capacity(document.places.len());
        for place in &document.places {
            places.push(self.bible_of(place, sermon, &installed).await?);
        }
        let sources: Vec<Vec<SourceVerse>> =
            places.iter().map(|place| place.verses.clone()).collect();
        let shown = document.shown(&sources);
        Ok(Reading {
            document,
            places,
            shown,
        })
    }

    async fn bible_of(
        &self,
        place: &Place,
        sermon: &SermonRecord,
        installed: &[BibleTranslation],
    ) -> anyhow::Result<PlaceBible> {
        let named = translation_of(place, &sermon.default_translation_code, installed);
        let mut bible = PlaceBible {
            readable: named.is_some_and(|named| !is_remote_translation(&named.code)),
            translation: named.cloned().unwrap_or_else(|| {
                let code = place
                    .translation
                    .as_deref()
                    .unwrap_or(&sermon.default_translation_code);
                BibleTranslation::new(code, code, "")
            }),
            book: place.book.clone(),
            verses: Vec::new(),
        };
        if !bible.readable {
            return Ok(bible);
        }
        let rows = self
            .bible_passage_range(
                &bible.translation.code,
                &place.book,
                Some(place.book_code),
                place.chapter,
                place.verses.0,
                place.verses.1,
            )
            .await?;
        if let Some(first) = rows.first() {
            bible.book.clone_from(&first.reference.book);
        }
        bible.verses = rows
            .into_iter()
            .map(|row| SourceVerse {
                verse: row.reference.verse_start,
                text: row.text,
            })
            .collect();
        Ok(bible)
    }
}

/// The installed translation the line of `place` names by its short code: the
/// sermon's `own` one before another of the same name; without a code, `own`.
fn translation_of<'a>(
    place: &Place,
    own: &str,
    installed: &'a [BibleTranslation],
) -> Option<&'a BibleTranslation> {
    let own = installed
        .iter()
        .find(|translation| translation.code.eq_ignore_ascii_case(own));
    let Some(short) = place.translation.as_deref() else {
        return own;
    };
    let named =
        |translation: &&BibleTranslation| translation_short_code(&translation.code) == short;
    own.filter(|own| named(own))
        .or_else(|| installed.iter().find(named))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_code_names_the_sermons_own_translation_first() {
        let installed = [
            BibleTranslation::new("ces-bkr", "Kralická", "cs"),
            BibleTranslation::new("slk-bkr", "Iná", "sk"),
            BibleTranslation::new("slk-seb", "Ekumenický", "sk"),
        ];
        let code = |line: &str, own: &str| {
            let place = Place::read(line).expect("a place");
            translation_of(&place, own, &installed).map(|found| found.code.clone())
        };
        assert_eq!(code("Ján 3:16", "slk-seb").as_deref(), Some("slk-seb"));
        assert_eq!(
            code("Ján 3:16 (BKR)", "slk-seb").as_deref(),
            Some("ces-bkr")
        );
        assert_eq!(
            code("Ján 3:16 (BKR)", "slk-bkr").as_deref(),
            Some("slk-bkr")
        );
        assert_eq!(code("Ján 3:16 (XYZ)", "slk-seb"), None);
        assert_eq!(code("Ján 3:16", "slk-gone"), None);
    }
}
