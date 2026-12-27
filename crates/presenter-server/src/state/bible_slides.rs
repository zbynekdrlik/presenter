//! The changes of a Bible presentation's slides for [`AppState`]. Everything
//! here takes a sermon too (#1150): its slides are changed in its text
//! (`sermons/`). A plain presentation is read, changed and stored whole, one
//! change at a time, so two made at once are both kept.

use presenter_core::slide::BibleSlideMetadata;
use presenter_core::{
    BiblePresentation, BiblePresentationId, BiblePresentationSlide, BibleSlideId, SlideText,
};
use presenter_persistence::RepositoryError;

use super::sermons::SermonOrigin;
use super::AppState;
use crate::live::LiveEvent;

const NO_PRESENTATION: RepositoryError = RepositoryError::NotFound("bible presentation not found");
const NO_SLIDE: RepositoryError = RepositoryError::NotFound("slide not found in presentation");

fn place_of(slides: &[BiblePresentationSlide], id: BibleSlideId) -> anyhow::Result<usize> {
    let at = slides.iter().position(|slide| slide.id == id);
    Ok(at.ok_or(NO_SLIDE)?)
}

impl AppState {
    /// One change of a plain presentation's slides, stored in one transaction.
    /// A change that leaves them as they were writes nothing. The slides come
    /// back numbered in their order.
    pub(crate) async fn change_bible_slides<T>(
        &self,
        id: BiblePresentationId,
        change: impl FnOnce(&mut Vec<BiblePresentationSlide>) -> anyhow::Result<T>,
    ) -> anyhow::Result<(BiblePresentation, T)> {
        let _one_at_a_time = self.bible.slides_write.lock().await;
        let held = self.repository.fetch_bible_presentation(id).await?;
        let mut held = held.ok_or(NO_PRESENTATION)?;
        let before = held.slides.clone();
        let done = change(&mut held.slides)?;
        for (slide, order) in held.slides.iter_mut().zip(0..) {
            slide.order = order;
        }
        if held.slides != before {
            self.repository
                .replace_bible_presentation_slides(id, &held.slides)
                .await?;
            self.live_hub.publish(LiveEvent::BibleSlidesChanged {
                presentation_id: id.to_string(),
            });
        }
        Ok((held, done))
    }

    /// Replace every slide of a plain Bible presentation (#939: the AI corrects
    /// the presentation it made instead of creating another). A sermon refuses
    /// first — its slides are made from its text.
    pub async fn replace_bible_presentation_slides(
        &self,
        id: BiblePresentationId,
        slides: Vec<BiblePresentationSlide>,
    ) -> anyhow::Result<()> {
        self.refuse_if_sermon(id).await?;
        self.change_bible_slides(id, |held| {
            *held = slides;
            Ok(())
        })
        .await?;
        Ok(())
    }

    pub async fn append_bible_presentation_slides(
        &self,
        id: BiblePresentationId,
        new_slides: Vec<BiblePresentationSlide>,
    ) -> anyhow::Result<BiblePresentation> {
        self.add_bible_slides(id, None, new_slides, &SermonOrigin::unattributed())
            .await
    }

    /// Add slides after `after` (None = at the end), also empty ones; `origin`
    /// labels the write when the presentation is a sermon.
    pub(crate) async fn add_bible_slides(
        &self,
        id: BiblePresentationId,
        after: Option<BibleSlideId>,
        new_slides: Vec<BiblePresentationSlide>,
        origin: &SermonOrigin,
    ) -> anyhow::Result<BiblePresentation> {
        if self.repository.is_sermon(id).await? {
            return self.add_to_sermon(id, after, &new_slides, origin).await;
        }
        let (stored, ()) = self
            .change_bible_slides(id, |slides| {
                let at = match after {
                    Some(after) => place_of(slides, after)? + 1,
                    None => slides.len(),
                };
                slides.splice(at..at, new_slides);
                Ok(())
            })
            .await?;
        Ok(stored)
    }

    pub async fn delete_bible_slide(
        &self,
        presentation_id: BiblePresentationId,
        slide_id: BibleSlideId,
    ) -> anyhow::Result<BiblePresentation> {
        if self.repository.is_sermon(presentation_id).await? {
            return self
                .delete_sermon_slide(presentation_id, slide_id, &SermonOrigin::unattributed())
                .await;
        }
        let (stored, _deleted) = self
            .change_bible_slides(presentation_id, |slides| {
                let at = place_of(slides, slide_id)?;
                Ok(slides.remove(at))
            })
            .await?;
        Ok(stored)
    }

    /// The slides in the order of `slide_ids`. An unknown one is ignored, one
    /// that is not named stays at the end: it was added meanwhile.
    pub async fn reorder_bible_slides(
        &self,
        presentation_id: BiblePresentationId,
        slide_ids: Vec<BibleSlideId>,
    ) -> anyhow::Result<BiblePresentation> {
        if self.repository.is_sermon(presentation_id).await? {
            return self
                .reorder_sermon_slides(presentation_id, &slide_ids, &SermonOrigin::unattributed())
                .await;
        }
        let place = |slide: &BiblePresentationSlide| {
            let named = slide_ids.iter().position(|id| *id == slide.id);
            named.unwrap_or(slide_ids.len())
        };
        let (stored, ()) = self
            .change_bible_slides(presentation_id, |slides| {
                slides.sort_by_key(place);
                Ok(())
            })
            .await?;
        Ok(stored)
    }

    pub async fn update_bible_slide(
        &self,
        presentation_id: BiblePresentationId,
        slide_id: BibleSlideId,
        main_text: String,
        main_reference: String,
        secondary_text: String,
        secondary_reference: String,
        metadata: Option<BibleSlideMetadata>,
    ) -> anyhow::Result<BiblePresentationSlide> {
        if self.repository.is_sermon(presentation_id).await? {
            let origin = SermonOrigin::unattributed();
            return self
                .write_sermon_slide(presentation_id, slide_id, &main_text, &origin)
                .await;
        }
        let main =
            SlideText::new(main_text).map_err(|err| anyhow::anyhow!("invalid main text: {err}"))?;
        let secondary = SlideText::new(secondary_text)
            .map_err(|err| anyhow::anyhow!("invalid secondary text: {err}"))?;
        let (_, written) = self
            .change_bible_slides(presentation_id, |slides| {
                let at = place_of(slides, slide_id)?;
                slides[at] = BiblePresentationSlide {
                    main,
                    main_reference,
                    secondary,
                    secondary_reference,
                    metadata,
                    ..slides[at].clone()
                };
                Ok(slides[at].clone())
            })
            .await?;
        Ok(written)
    }
}
