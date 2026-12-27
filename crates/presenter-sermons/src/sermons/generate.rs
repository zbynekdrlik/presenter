//! The slides of a sermon's text (#851 spec §7.4, #1150). Every block of it is
//! composed on its own: verses as the console's are (`compose_passage`), the
//! preacher's own words and an empty slide as one slide each. The secondary
//! line carries the FULL verses of the kept verse numbers in the sermon's
//! secondary translation, labelled with the secondary book and plain numbers;
//! an unavailable NLT gives slides without the line plus a warning, never a
//! failed write, and a line stored earlier stays. NLT text stored this way is
//! bounded to the sermon's verses, like what the operator adds from the console.

use std::collections::HashMap;

use futures_util::future::join_all;
use presenter_core::bible::sermon::{
    item_label, verse_suffix, Place, RenderedVerse, ShownBlock, VerseMark, MAX_ITEM_VERSES,
};
use presenter_core::bible::verse_text::{metadata_verse_numbers, read_verse_text, KnownVerses};
use presenter_core::slide::SlideValidationError;
use presenter_core::{
    BiblePassage, BiblePresentationSlide, BibleReference, BibleSlideId, BibleTranslation, SlideText,
};
use presenter_kit::Refusal;
use presenter_persistence::SermonRecord;

use super::reading::{PlaceBible, Reading};
use super::Sermons;
use crate::compose::{compose_passage, Labels, Named, Verses};
use crate::passages::SecondVerses;

/// The slides of a whole sermon, in the order of its text.
pub(super) struct Made {
    pub(super) slides: Vec<BiblePresentationSlide>,
    /// For the preacher: a secondary translation is unavailable.
    pub(super) warnings: Vec<String>,
}

/// The secondary rows of one place's whole range, and the warning when the
/// translation was unavailable. The full range is asked even when an edge verse
/// is struck: the remote cache keys on the range, so an edit stays a cache hit.
#[derive(Debug, Default)]
struct PlaceSecondary {
    verses: SecondVerses,
    warning: Option<String>,
}

type StoredVerse = (String, u16, u16);

/// Everything the slides of one place are made with.
struct PlaceSlides<'a> {
    place: &'a Place,
    bible: &'a PlaceBible,
    secondary: Option<&'a BibleTranslation>,
    lookup: &'a PlaceSecondary,
    stored: &'a HashMap<StoredVerse, BiblePassage>,
    character_limit: u32,
}

impl Sermons {
    /// The slides of the sermon's text under the current character limit;
    /// `stored` are the slides it has. Lookups run at once: a sermon of ten
    /// places must not ask a slow remote API ten times in a row while its
    /// revision stays open.
    pub(super) async fn make_slides(
        &self,
        sermon: &SermonRecord,
        reading: &Reading,
        stored: &[BiblePresentationSlide],
    ) -> anyhow::Result<Made> {
        let character_limit = self.scripture.preferences().await?.character_limit;
        let translations = self.scripture.translations().await?;
        let secondary = sermon
            .secondary_translation_code
            .as_deref()
            .map(|code| translation_or_code(&translations, code));
        let secondary = secondary.as_ref();
        let places = 0..reading.document.places.len();
        let lookups = join_all(places.map(|place| self.place_secondary(reading, place, secondary)))
            .await
            .into_iter()
            .collect::<anyhow::Result<Vec<_>>>()?;
        let mut held = HashMap::new();
        if let Some(translation) =
            secondary.filter(|_| lookups.iter().any(|lookup| lookup.warning.is_some()))
        {
            // An outage must not take away an English line prepared earlier.
            for slide in stored {
                stored_lines(slide, translation, &mut held)?;
            }
        }
        let mut made = Made {
            slides: Vec::new(),
            warnings: Vec::new(),
        };
        for block in reading.shown.blocks.iter().flatten() {
            let (place, verses, suffix) = match block {
                ShownBlock::Empty => {
                    made.slides.push(own_slide("")?);
                    continue;
                }
                ShownBlock::Own(text) => {
                    made.slides.push(own_slide(text)?);
                    continue;
                }
                ShownBlock::Verses {
                    place,
                    verses,
                    suffix,
                } => (*place, verses, suffix),
            };
            let (Some(named), Some(bible), Some(lookup)) = (
                reading.document.places.get(place),
                reading.places.get(place),
                lookups.get(place),
            ) else {
                continue;
            };
            let slides = PlaceSlides {
                place: named,
                bible,
                secondary,
                lookup,
                stored: &held,
                character_limit,
            };
            let slides = slides.of_block(verses, suffix, &mut made.warnings)?;
            made.slides.extend(slides);
        }
        Ok(made)
    }

    /// The secondary verses of a place; nothing for a place without slides or
    /// when the secondary is the place's own translation: its full verse under
    /// the cut one would put the words he took out back on the wall.
    async fn place_secondary(
        &self,
        reading: &Reading,
        index: usize,
        secondary: Option<&BibleTranslation>,
    ) -> anyhow::Result<PlaceSecondary> {
        let shown = reading
            .shown
            .blocks
            .iter()
            .flatten()
            .any(|block| matches!(block, ShownBlock::Verses { place, .. } if *place == index));
        let (Some(translation), Some(place), Some(bible), true) = (
            secondary,
            reading.document.places.get(index),
            reading.places.get(index),
            shown,
        ) else {
            return Ok(PlaceSecondary::default());
        };
        if translation
            .code
            .eq_ignore_ascii_case(&bible.translation.code)
        {
            return Ok(PlaceSecondary::default());
        }
        // A typed place may name more verses than there are.
        let last = bible.verses.last().map_or_else(
            || place.verses.0.saturating_add(MAX_ITEM_VERSES - 1),
            |last| last.verse,
        );
        let at = BibleReference {
            verse_end: place.verses.1.min(last).max(place.verses.0),
            ..place.reference()
        };
        let (verses, warning) = self.passages.second_verses(translation, &at).await?;
        Ok(PlaceSecondary { verses, warning })
    }
}

/// A slide of the preacher's own words; none = an empty slide.
fn own_slide(text: &str) -> anyhow::Result<BiblePresentationSlide> {
    Ok(BiblePresentationSlide {
        id: BibleSlideId::new(),
        order: 0,
        main: SlideText::new(text).map_err(too_long)?,
        main_reference: String::new(),
        secondary: SlideText::from_stored_unchecked(""),
        secondary_reference: String::new(),
        metadata: None,
    })
}

fn too_long(SlideValidationError::TextTooLong { limit }: SlideValidationError) -> Refusal {
    Refusal::unfit(format!(
        "Jeden slajd môže mať najviac {limit} znakov — oddeľ text prázdnym riadkom"
    ))
}

/// Adds the `"{verse}. {text}"` lines of `slide`'s secondary text to `stored`,
/// when the slide was made with `translation`.
fn stored_lines(
    slide: &BiblePresentationSlide,
    translation: &BibleTranslation,
    stored: &mut HashMap<StoredVerse, BiblePassage>,
) -> anyhow::Result<()> {
    let Some(meta) = slide.metadata.as_ref() else {
        return Ok(());
    };
    let (Some(code), Some(number)) = (meta.book_code.as_deref(), meta.book_number) else {
        return Ok(());
    };
    let same_translation = meta
        .secondary_translation_code
        .as_deref()
        .is_some_and(|stored_code| stored_code.eq_ignore_ascii_case(&translation.code));
    let chapter = meta.chapter;
    let book = slide
        .secondary_reference
        .rsplit_once(&format!(" {chapter}:"))
        .map(|(book, _)| book);
    let (true, Some(book)) = (same_translation, book) else {
        return Ok(());
    };
    let verses = metadata_verse_numbers(meta);
    for line in stored_verse_lines(slide.secondary.value(), &verses) {
        let key = (code.to_string(), chapter, line.verse);
        // #1026: a split verse's later parts continue the part already read.
        let text = match stored.get(&key) {
            Some(earlier) if line.continues => format!("{} {}", earlier.text, line.text),
            _ => line.text,
        };
        let reference =
            BibleReference::new_with_code(book, code, number, chapter, line.verse, line.verse)?;
        stored.insert(key, BiblePassage::new(reference, translation.clone(), text));
    }
    Ok(())
}

/// One `"{verse}. {text}"` verse of a stored slide text.
#[derive(Debug, PartialEq, Eq)]
struct StoredLine {
    verse: u16,
    text: String,
    /// `16b. `, `16c. `, ...: a later part of a verse split over the limit
    /// (#1026), continuing the part before it.
    continues: bool,
}

/// The verses of a stored slide's TRANSLATION text: one per line (before
/// #1039) or joined by one space, read in the order of `verses` (the slide's
/// metadata; a translation may lack one of them) so a number with a dot
/// inside a verse never starts one (`read_verse_text`).
/// A text that is not verses throughout reads as none: the server writes
/// these slides itself, so that is no stored sermon line.
fn stored_verse_lines(text: &str, verses: &[u32]) -> Vec<StoredLine> {
    read_verse_text(text, KnownVerses::MaySkip(verses))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|segment| {
            Some(StoredLine {
                verse: u16::try_from(segment.number).ok()?,
                continues: !segment.letter.is_empty() && segment.letter != "a",
                text: segment.text,
            })
        })
        .collect()
}

impl PlaceSlides<'_> {
    /// The slides of `shown`, the verses of one block.
    fn of_block(
        &self,
        shown: &[RenderedVerse],
        suffix: &str,
        warnings: &mut Vec<String>,
    ) -> anyhow::Result<Vec<BiblePresentationSlide>> {
        let (second_verses, second_label) = match self.secondary {
            Some(translation) => self.kept_secondary(translation, shown, warnings),
            None => (HashMap::new(), None),
        };
        let translation = &self.bible.translation;
        let of = Verses {
            translation,
            verses: &self.passages(shown)?,
            second: self.secondary.filter(|_| second_label.is_some()),
            second_verses: &second_verses,
        };
        let (book, chapter) = (&self.bible.book, self.place.chapter);
        let labels = Labels {
            main: item_label(book, chapter, suffix, &translation.code),
            second: second_label,
        };
        Ok(compose_passage(&of, Named::As(labels), self.character_limit).map_err(too_long)?)
    }

    /// The secondary verses of the KEPT verse numbers and their plain label. A
    /// verse an outage hides comes from `stored`; the warning stays only when
    /// one is still missing.
    fn kept_secondary(
        &self,
        translation: &BibleTranslation,
        shown: &[RenderedVerse],
        warnings: &mut Vec<String>,
    ) -> (SecondVerses, Option<String>) {
        let kept: Vec<u16> = shown.iter().map(|verse| verse.verse).collect();
        let mut verses = self.lookup.verses.clone();
        verses.retain(|verse, _| kept.contains(verse));
        if let Some(warning) = &self.lookup.warning {
            for verse in &kept {
                let key = (self.place.book_code.to_string(), self.place.chapter, *verse);
                if let Some(passage) = self.stored.get(&key) {
                    verses.entry(*verse).or_insert_with(|| passage.clone());
                }
            }
            let missing = kept.iter().any(|verse| !verses.contains_key(verse));
            if missing && !warnings.contains(warning) {
                warnings.push(warning.clone());
            }
        }
        let marks: Vec<VerseMark> = kept
            .iter()
            .copied()
            .filter(|verse| verses.contains_key(verse))
            .map(VerseMark::plain)
            .collect();
        let Some(book) = verses.values().next().map(|p| p.reference.book.clone()) else {
            return (HashMap::new(), None);
        };
        let label = item_label(
            &book,
            self.place.chapter,
            &verse_suffix(&marks),
            &translation.code,
        );
        (verses, Some(label))
    }

    /// The shown verses as passages for the composer, one per kept verse.
    fn passages(&self, shown: &[RenderedVerse]) -> anyhow::Result<Vec<BiblePassage>> {
        let mut passages = Vec::with_capacity(shown.len());
        for verse in shown {
            let reference = BibleReference::new_with_code(
                self.bible.book.as_str(),
                self.place.book_code,
                self.place.book_number,
                self.place.chapter,
                verse.verse,
                verse.verse,
            )?;
            passages.push(BiblePassage::new(
                reference,
                self.bible.translation.clone(),
                verse.text.clone(),
            ));
        }
        Ok(passages)
    }
}

/// The installed translation, or a bare stand-in when it was removed after the
/// sermon was written (spec §5.7).
fn translation_or_code(translations: &[BibleTranslation], code: &str) -> BibleTranslation {
    translations
        .iter()
        .find(|translation| translation.code.eq_ignore_ascii_case(code))
        .cloned()
        .unwrap_or_else(|| BibleTranslation::new(code, code, ""))
}

#[cfg(test)]
mod stored_line_tests {
    use super::{stored_verse_lines, StoredLine};

    fn line(verse: u16, text: &str, continues: bool) -> StoredLine {
        StoredLine {
            verse,
            text: text.to_string(),
            continues,
        }
    }

    #[test]
    fn plain_verse_lines_are_read_one_per_verse() {
        assert_eq!(
            stored_verse_lines("1. First.\n2. Second.", &[]),
            vec![line(1, "First.", false), line(2, "Second.", false)]
        );
        assert_eq!(
            stored_verse_lines("x. no verse\nnot a line", &[]),
            Vec::new()
        );
    }

    #[test]
    fn space_joined_verses_are_read_in_the_order_of_the_slide_verses() {
        // #1039: one space between verses; verse 2 is struck from the text,
        // the slide's metadata names 1 and 3; the "3. " after punctuation
        // starts verse 3, the one after a word is text.
        assert_eq!(
            stored_verse_lines("1. Faith is 3. the substance. 3. Through faith.", &[1, 3]),
            vec![
                line(1, "Faith is 3. the substance.", false),
                line(3, "Through faith.", false)
            ]
        );
    }

    #[test]
    fn a_later_part_of_a_split_verse_continues_the_verse() {
        assert_eq!(
            stored_verse_lines("16a. For God so loved", &[]),
            vec![line(16, "For God so loved", false)]
        );
        assert_eq!(
            stored_verse_lines("16b. the world.", &[]),
            vec![line(16, "the world.", true)]
        );
    }
}
