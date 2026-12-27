//! A sermon as it is answered: its text, the places of the text with what may
//! be done with them, and the stored slides with their place.

use presenter_api::bible::sermons::{Sermon, SermonPlace, SermonSlide};
use presenter_core::bible::running_text::Side;
use presenter_core::bible::sermon::{
    item_label, source_text, Place, SermonSlides, MAX_ITEM_VERSES,
};
use presenter_core::{BiblePresentationId, BiblePresentationSlide};
use presenter_persistence::{NeighbourVerse, SermonRecord};

use super::reading::{PlaceBible, Reading};
use super::{Sermons, LOG_TARGET};

impl Sermons {
    /// None = no sermon has this id.
    ///
    /// # Errors
    /// The database could not be read.
    pub async fn find(&self, id: BiblePresentationId) -> anyhow::Result<Option<Sermon>> {
        let Some(sermon) = self.repository.fetch_sermon(id).await? else {
            return Ok(None);
        };
        let stored = self.held(id).await?.slides;
        let reading = self.read_text(&sermon).await?;
        let mut places = Vec::with_capacity(reading.places.len());
        for index in 0..reading.places.len() {
            places.extend(self.place(&reading, index).await?);
        }
        let texts: Vec<&str> = stored.iter().map(|slide| slide.main.value()).collect();
        let slides = SermonSlides::new(reading.document, &reading.shown, &texts);
        let of_place = slides.map_or_else(
            || {
                tracing::warn!(
                    target: LOG_TARGET,
                    sermon_id = %id,
                    "the stored slides were not made from the sermon's text"
                );
                vec![None; stored.len()]
            },
            |slides| slides.places(),
        );
        Ok(Some(Sermon {
            secondary_missing: secondary_missing(&sermon, &stored),
            slides: stored
                .into_iter()
                .zip(of_place)
                .map(|(slide, place)| slide_of(slide, place))
                .collect(),
            id,
            title: sermon.title,
            service_date: sermon.service_date,
            author_email: sermon.author_email,
            default_translation: sermon.default_translation_code,
            secondary_translation: sermon.secondary_translation_code,
            revision: sermon.revision,
            text: sermon.text,
            places,
            warnings: Vec::new(),
        }))
    }

    async fn place(&self, reading: &Reading, index: usize) -> anyhow::Result<Option<SermonPlace>> {
        let (Some(place), Some(bible), Some(suffix)) = (
            reading.document.places.get(index),
            reading.places.get(index),
            reading.shown.places.get(index),
        ) else {
            return Ok(None);
        };
        let before = self.neighbour_of(place, bible, Side::Before).await?;
        let after = self.neighbour_of(place, bible, Side::After).await?;
        let code = &bible.translation.code;
        let text = reading.document.place_text(index);
        let (verse_start, verse_end) = place.verses;
        Ok(Some(SermonPlace {
            label: item_label(&bible.book, place.chapter, suffix, code),
            translation: bible.readable.then(|| code.clone()),
            book_code: place.book_code.to_string(),
            chapter: place.chapter,
            verse_start,
            verse_end,
            verse_before: before.map(|verse| verse.verse_start),
            verse_after: after.map(|verse| verse.verse_start),
            bible_text: text == source_text(place.verses, &bible.verses),
        }))
    }

    /// The verse right beside a place, when its chapter has one and the place
    /// may still grow.
    pub(super) async fn neighbour_of(
        &self,
        place: &Place,
        bible: &PlaceBible,
        side: Side,
    ) -> anyhow::Result<Option<NeighbourVerse>> {
        if !bible.readable {
            return Ok(None);
        }
        let (start, end) = place.verses;
        let chapter = (place.book_code, place.chapter);
        let found = self
            .scripture
            .neighbour(&bible.translation.code, chapter, place.verses, side)
            .await?;
        Ok(found.filter(|verse| {
            let adjacent = match side {
                Side::Before => verse.verse_end.checked_add(1) == Some(start),
                Side::After => end.checked_add(1) == Some(verse.verse_start),
            };
            adjacent && end.max(verse.verse_end) - start.min(verse.verse_start) < MAX_ITEM_VERSES
        }))
    }
}

fn slide_of(slide: BiblePresentationSlide, place: Option<usize>) -> SermonSlide {
    SermonSlide {
        id: slide.id,
        place,
        main_text: slide.main.value().to_string(),
        main_reference: slide.main_reference,
        secondary_text: slide.secondary.value().to_string(),
        secondary_reference: slide.secondary_reference,
    }
}

/// Whether a slide lacks the sermon's second language: the outage's warning is
/// gone after the write's answer, this survives a reload and another device. A
/// slide in that very translation never carries the line.
fn secondary_missing(sermon: &SermonRecord, slides: &[BiblePresentationSlide]) -> bool {
    let Some(code) = sermon.secondary_translation_code.as_deref() else {
        return false;
    };
    slides.iter().any(|slide| {
        let place = slide.metadata.as_ref();
        slide.secondary.is_empty()
            && place.is_some_and(|place| !place.translation_code.eq_ignore_ascii_case(code))
    })
}
