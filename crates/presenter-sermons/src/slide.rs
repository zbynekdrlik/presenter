//! A slide with verses, as the contract has it and as it is stored.

use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::NewSlide;
use presenter_core::slide::{SlideMetadata, SlideValidationError};
use presenter_core::{BiblePresentationSlide, BibleSlideId, SlideText};
use presenter_kit::Refusal;

pub(crate) fn answered(slide: BiblePresentationSlide) -> BibleSlide {
    BibleSlide {
        id: slide.id,
        order: slide.order,
        bible_main: slide.main.value().to_string(),
        bible_translation: slide.secondary.value().to_string(),
        metadata: slide.metadata.map(|of| SlideMetadata::new().with_bible(of)),
        bible_main_reference: slide.main_reference,
        bible_translation_reference: slide.secondary_reference,
    }
}

/// The place among the others is given when it is stored.
pub(crate) fn stored(new: NewSlide) -> Result<BiblePresentationSlide, Refusal> {
    Ok(BiblePresentationSlide {
        id: BibleSlideId::new(),
        order: 0,
        main: words(new.text.bible_main)?,
        main_reference: new.text.bible_main_reference,
        secondary: words(new.text.bible_translation)?,
        secondary_reference: new.text.bible_translation_reference,
        metadata: new.metadata.and_then(|all| all.bible),
    })
}

/// Words somebody wrote on one slide.
pub(crate) fn words(text: String) -> Result<SlideText, Refusal> {
    SlideText::new(text).map_err(|SlideValidationError::TextTooLong { limit }| {
        Refusal::unfit(format!("Jeden slajd môže mať najviac {limit} znakov"))
    })
}
