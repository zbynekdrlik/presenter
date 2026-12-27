//! What the sermon API answers (#851 spec §11 `SermonDetail`, #1150): the
//! sermon with its text, the places of the text with their computed label and
//! what may be done with them, and the stored slides with their place.

use chrono::NaiveDate;
use presenter_core::bible::running_text::Side;
use presenter_core::bible::sermon::{
    default_service_date, item_label, source_text, Place, SermonSlides, MAX_ITEM_VERSES,
};
use presenter_core::{BiblePresentationId, BiblePresentationSlide};
use presenter_persistence::{NeighbourVerse, SermonRecord, SermonSummary};

use super::super::AppState;
use super::reading::{PlaceBible, Reading};

/// One sermon as the editor, the console and the tablet read it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SermonDetail {
    pub(crate) sermon: SermonRecord,
    /// The places of the text, in the order of their lines.
    pub(crate) places: Vec<SermonPlaceView>,
    pub(crate) slides: Vec<SermonSlideView>,
    /// Warnings of the write that produced this answer (an unavailable NLT);
    /// empty on a read.
    pub(crate) warnings: Vec<String>,
    /// A slide lacks the sermon's secondary line: the outage's warning is gone
    /// after the write answer, this survives a reload and a second device.
    pub(crate) secondary_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SermonPlaceView {
    pub(crate) place: Place,
    /// "Hebrejom 11:1a (SEB)".
    pub(crate) label: String,
    /// `slk-seb`; None = it cannot be read here (not installed, the NLT).
    pub(crate) translation: Option<String>,
    /// The verses beside the place it may grow by.
    pub(crate) verse_before: Option<u16>,
    pub(crate) verse_after: Option<u16>,
    /// The words are the Bible's own, uncut.
    pub(crate) bible_text: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SermonSlideView {
    /// None = the preacher's own words, or an empty slide.
    pub(crate) place: Option<usize>,
    pub(crate) slide: BiblePresentationSlide,
}

/// The sermon list with the server's dates (the phone's clock never decides).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SermonList {
    pub(crate) today: NaiveDate,
    pub(crate) default_service_date: NaiveDate,
    pub(crate) sermons: Vec<SermonSummary>,
}

impl AppState {
    /// The sermon; `None` when `id` is no sermon.
    pub(crate) async fn sermon_detail(
        &self,
        id: BiblePresentationId,
    ) -> anyhow::Result<Option<SermonDetail>> {
        let Some(sermon) = self.repository.fetch_sermon(id).await? else {
            return Ok(None);
        };
        let stored = self.sermon_presentation(id).await?.slides;
        let reading = self.read_sermon_text(&sermon).await?;
        let mut places = Vec::with_capacity(reading.places.len());
        for index in 0..reading.places.len() {
            places.extend(self.place_view(&reading, index).await?);
        }
        let texts: Vec<&str> = stored.iter().map(|slide| slide.main.value()).collect();
        let of_place = SermonSlides::new(reading.document, &reading.shown, &texts).map_or_else(
            || {
                tracing::warn!(
                    target: "presenter::bible::sermon",
                    sermon_id = %id,
                    "the stored slides were not made from the sermon's text"
                );
                vec![None; stored.len()]
            },
            |slides| slides.places(),
        );
        let slides: Vec<SermonSlideView> = stored
            .into_iter()
            .zip(of_place)
            .map(|(slide, place)| SermonSlideView { place, slide })
            .collect();
        Ok(Some(SermonDetail {
            secondary_missing: secondary_missing(&sermon, &slides),
            sermon,
            places,
            slides,
            warnings: Vec::new(),
        }))
    }

    async fn place_view(
        &self,
        reading: &Reading,
        index: usize,
    ) -> anyhow::Result<Option<SermonPlaceView>> {
        let (Some(place), Some(bible), Some(suffix)) = (
            reading.document.places.get(index),
            reading.places.get(index),
            reading.shown.places.get(index),
        ) else {
            return Ok(None);
        };
        let number = |verse: NeighbourVerse| verse.verse_start;
        let (before, after) = (
            self.neighbour_of(place, bible, Side::Before).await?,
            self.neighbour_of(place, bible, Side::After).await?,
        );
        let code = &bible.translation.code;
        let text = reading.document.place_text(index);
        Ok(Some(SermonPlaceView {
            label: item_label(&bible.book, place.chapter, suffix, code),
            translation: bible.readable.then(|| code.clone()),
            verse_before: before.map(number),
            verse_after: after.map(number),
            bible_text: text == source_text(place.verses, &bible.verses),
            place: place.clone(),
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
            .repository
            .neighbour_verse(&bible.translation.code, chapter, place.verses, side)
            .await?;
        Ok(found.filter(|verse| {
            let adjacent = match side {
                Side::Before => verse.verse_end.checked_add(1) == Some(start),
                Side::After => end.checked_add(1) == Some(verse.verse_start),
            };
            adjacent && end.max(verse.verse_end) - start.min(verse.verse_start) < MAX_ITEM_VERSES
        }))
    }

    /// Every sermon plus `today` and the default service date.
    pub(crate) async fn list_sermons(&self, today: NaiveDate) -> anyhow::Result<SermonList> {
        Ok(SermonList {
            today,
            default_service_date: default_service_date(today),
            sermons: self.repository.list_sermon_summaries().await?,
        })
    }

    /// The sermons of `date` in full (`GET /bible/sermons/today`).
    pub(crate) async fn sermons_on(&self, date: NaiveDate) -> anyhow::Result<Vec<SermonDetail>> {
        let mut details = Vec::new();
        for id in self.repository.sermon_ids_on(date).await? {
            if let Some(detail) = self.sermon_detail(id).await? {
                details.push(detail);
            }
        }
        Ok(details)
    }
}

/// Whether a slide of another translation than the secondary has no line (a
/// slide in the secondary's own translation never carries one).
fn secondary_missing(sermon: &SermonRecord, slides: &[SermonSlideView]) -> bool {
    let Some(code) = sermon.secondary_translation_code.as_deref() else {
        return false;
    };
    slides.iter().any(|view| {
        view.slide.metadata.as_ref().is_some_and(|meta| {
            !meta.translation_code.eq_ignore_ascii_case(code) && view.slide.secondary.is_empty()
        })
    })
}
