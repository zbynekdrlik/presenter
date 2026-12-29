//! Everything under "Pripravené", the sermons too. Here and nowhere else is
//! decided which of the two a presentation is: a sermon's slides are made from
//! its text, so their change goes into the text (#1150); a plain one is read,
//! changed and stored whole.

use std::sync::Arc;

use presenter_api::bible::console::BibleSlide;
use presenter_api::bible::prepared::{
    NewSlide, NewSlides, Prepared, PreparedRow, Repacked, RepackedPresentation, SlideText,
};
use presenter_core::{
    BiblePresentation, BiblePresentationId, BiblePresentationSlide, BibleSlideId, LiveEvent,
};
use presenter_kit::Refusal;
use presenter_persistence::{Repository, RepositoryError};
use presenter_scripture::slide_limit;
use tokio::sync::Mutex;

use crate::compose::repack_bible_slides;
use crate::sermons::Sermons;
use crate::slide::{answered, stored, words};
use crate::{no_slide, slides_changed, Tell, Writer, NO_PRESENTATION};

const LOG_TARGET: &str = "presenter::bible::prepared";

#[derive(Clone)]
pub struct Presentations {
    repository: Repository,
    sermons: Sermons,
    tell: Tell,
    /// One change of a plain presentation's slides at a time, so two made at
    /// once are both kept (#1150).
    turn: Arc<Mutex<()>>,
}

fn prepared(held: BiblePresentation) -> Prepared {
    Prepared {
        id: held.id,
        name: held.name,
        slides: held.slides.into_iter().map(answered).collect(),
        sermon_date: held.sermon_date,
    }
}

fn place_of(slides: &[BiblePresentationSlide], id: BibleSlideId) -> Result<usize, Refusal> {
    let at = slides.iter().position(|slide| slide.id == id);
    at.ok_or_else(no_slide)
}

fn all_stored(new: Vec<NewSlide>) -> Result<Vec<BiblePresentationSlide>, Refusal> {
    new.into_iter().map(stored).collect()
}

fn is_gone(err: &anyhow::Error) -> bool {
    let err = err.downcast_ref::<RepositoryError>();
    matches!(err, Some(RepositoryError::NotFound(_)))
}

fn log_write(op: &'static str, id: Option<BiblePresentationId>, by: &Writer) {
    let id = id.map_or_else(|| "-".to_string(), |id| id.to_string());
    tracing::info!(
        target: LOG_TARGET,
        op,
        presentation_id = id.as_str(),
        author = by.author(),
        client_ip = by.client_ip.as_str(),
        "prepared write"
    );
}

impl Presentations {
    pub(crate) fn new(repository: Repository, sermons: Sermons, tell: Tell) -> Self {
        Self {
            repository,
            sermons,
            tell,
            turn: Arc::default(),
        }
    }

    /// The active ones in the operator's order, or the archive (#874).
    ///
    /// # Errors
    /// The database could not be read.
    pub async fn list(&self, archived: bool) -> anyhow::Result<Vec<PreparedRow>> {
        let rows = if archived {
            let rows = self.repository.list_archived_bible_presentation_summaries();
            rows.await?
        } else {
            self.repository.list_bible_presentation_summaries().await?
        };
        let rows = rows.into_iter().map(|row| PreparedRow {
            id: row.id,
            name: row.name,
            slide_count: row.slide_count,
            sermon_date: row.sermon_date,
        });
        Ok(rows.collect())
    }

    /// # Errors
    /// The database could not be read.
    pub async fn find(&self, id: BiblePresentationId) -> anyhow::Result<Option<Prepared>> {
        Ok(self
            .repository
            .fetch_bible_presentation(id)
            .await?
            .map(prepared))
    }

    /// A plain one with `slides`, or none of it.
    ///
    /// # Errors
    /// A text is too long, or it could not be stored.
    pub async fn add(
        &self,
        name: &str,
        slides: Vec<NewSlide>,
        by: &Writer,
    ) -> anyhow::Result<Prepared> {
        let slides = all_stored(slides)?;
        let added = self.repository.create_bible_presentation(name).await?;
        self.written("create", added.id, by);
        let change = |held: &mut Vec<_>| {
            *held = slides;
            Ok(())
        };
        let (filled, ()) = self.change_slides(added.id, ("add", by), change).await?;
        Ok(prepared(filled))
    }

    /// # Errors
    /// There is none, or it could not be stored.
    pub async fn rename(
        &self,
        id: BiblePresentationId,
        name: &str,
        by: &Writer,
    ) -> anyhow::Result<()> {
        self.repository.rename_bible_presentation(id, name).await?;
        self.written("rename", id, by);
        Ok(())
    }

    /// # Errors
    /// There is none, or it could not be deleted.
    pub async fn delete(&self, id: BiblePresentationId, by: &Writer) -> anyhow::Result<()> {
        if self.repository.is_sermon(id).await? {
            return self.sermons.delete(id, by).await;
        }
        self.repository.delete_bible_presentation(id).await?;
        self.written("delete", id, by);
        Ok(())
    }

    /// `ids` are all the active ones; another set is a stale view (409).
    ///
    /// # Errors
    /// The view is stale, or the order could not be stored.
    pub async fn order(&self, ids: &[BiblePresentationId], by: &Writer) -> anyhow::Result<()> {
        self.repository.reorder_bible_presentations(ids).await?;
        // It names no single one, so nothing with slides in hand reads again.
        (self.tell)(LiveEvent::BibleSlidesChanged {
            presentation_id: String::new(),
        });
        log_write("order", None, by);
        Ok(())
    }

    /// # Errors
    /// There is none, or it could not be stored.
    pub async fn archive(&self, id: BiblePresentationId, by: &Writer) -> anyhow::Result<()> {
        self.repository.archive_bible_presentation(id).await?;
        self.written("archive", id, by);
        Ok(())
    }

    /// Back from the archive.
    ///
    /// # Errors
    /// There is none, or it could not be stored.
    pub async fn restore(&self, id: BiblePresentationId, by: &Writer) -> anyhow::Result<()> {
        self.repository.restore_bible_presentation(id).await?;
        self.written("restore", id, by);
        Ok(())
    }

    /// Also empty slides (#1150). A sermon takes them into its text.
    ///
    /// # Errors
    /// There is no such presentation or slide, a text is too long, or a sermon
    /// cannot hold the verses.
    pub async fn add_slides(
        &self,
        id: BiblePresentationId,
        new: NewSlides,
        by: &Writer,
    ) -> anyhow::Result<Prepared> {
        let after = new.after;
        let added = all_stored(new.slides)?;
        if self.repository.is_sermon(id).await? {
            let longer = self.sermons.add_slides(id, after, &added, by).await?;
            return Ok(prepared(longer));
        }
        let change = |slides: &mut Vec<_>| {
            let at = match after {
                Some(after) => place_of(slides, after)? + 1,
                None => slides.len(),
            };
            slides.splice(at..at, added);
            Ok(())
        };
        let (longer, ()) = self.change_slides(id, ("add", by), change).await?;
        Ok(prepared(longer))
    }

    /// The slides in the order of `named`. An unknown one is ignored, one that
    /// is not named stays at the end: it was added meanwhile.
    ///
    /// # Errors
    /// There is no such presentation, or it could not be stored.
    pub async fn order_slides(
        &self,
        id: BiblePresentationId,
        named: &[BibleSlideId],
        by: &Writer,
    ) -> anyhow::Result<Prepared> {
        if self.repository.is_sermon(id).await? {
            return Ok(prepared(self.sermons.order_slides(id, named, by).await?));
        }
        let place = |slide: &BiblePresentationSlide| {
            let at = named.iter().position(|id| *id == slide.id);
            at.unwrap_or(named.len())
        };
        let change = |slides: &mut Vec<_>| {
            slides.sort_by_key(place);
            Ok(())
        };
        let (ordered, ()) = self.change_slides(id, ("reorder", by), change).await?;
        Ok(prepared(ordered))
    }

    /// Which verses the slide holds stays as it was. Of a sermon's slide only
    /// the main text is taken, the rest is computed.
    ///
    /// # Errors
    /// There is no such slide, the text is too long, or it could not be stored.
    pub async fn edit_slide(
        &self,
        (id, slide): (BiblePresentationId, BibleSlideId),
        text: SlideText,
        by: &Writer,
    ) -> anyhow::Result<BibleSlide> {
        if self.repository.is_sermon(id).await? {
            let written = self.sermons.write_slide((id, slide), &text.bible_main, by);
            return Ok(answered(written.await?));
        }
        let main = words(text.bible_main)?;
        let secondary = words(text.bible_translation)?;
        let change = |slides: &mut Vec<BiblePresentationSlide>| {
            let at = place_of(slides, slide)?;
            let held = &mut slides[at];
            held.main = main;
            held.main_reference = text.bible_main_reference;
            held.secondary = secondary;
            held.secondary_reference = text.bible_translation_reference;
            Ok(at)
        };
        let (mut held, at) = self.change_slides(id, ("write_slide", by), change).await?;
        Ok(answered(held.slides.swap_remove(at)))
    }

    /// # Errors
    /// There is no such slide, or it could not be stored.
    pub async fn delete_slide(
        &self,
        (id, slide): (BiblePresentationId, BibleSlideId),
        by: &Writer,
    ) -> anyhow::Result<Prepared> {
        if self.repository.is_sermon(id).await? {
            let shorter = self.sermons.delete_slide((id, slide), by).await?;
            return Ok(prepared(shorter));
        }
        let change = |slides: &mut Vec<_>| Ok(slides.remove(place_of(slides, slide)?));
        let (shorter, _) = self.change_slides(id, ("delete_slide", by), change).await?;
        Ok(prepared(shorter))
    }

    /// Other slides instead of all it has: the AI corrects the presentation it
    /// made (#939). Not a sermon's, its text would be lost.
    ///
    /// # Errors
    /// It is a sermon, there is no such presentation, or a text is too long.
    pub async fn replace_slides(
        &self,
        id: BiblePresentationId,
        new: Vec<NewSlide>,
        by: &Writer,
    ) -> anyhow::Result<Prepared> {
        if self.repository.is_sermon(id).await? {
            let words = "Toto je kázeň: mení sa jej text alebo jednotlivé slajdy, nie všetky naraz";
            return Err(Refusal::unfit(words).into());
        }
        let new = all_stored(new)?;
        let change = |slides: &mut Vec<_>| {
            *slides = new;
            Ok(())
        };
        let (replaced, ()) = self.change_slides(id, ("replace", by), change).await?;
        Ok(prepared(replaced))
    }

    /// The text of every active plain one divided to `character_limit` (#1039,
    /// "Použiť aj na prezentácie"); a sermon does it by itself. The slide on the
    /// wall is not shown again.
    ///
    /// # Errors
    /// The limit is refused ([`slide_limit`]), or one could not be read or
    /// stored; those before it stay divided.
    pub async fn divide_again(
        &self,
        character_limit: u32,
        by: &Writer,
    ) -> anyhow::Result<Repacked> {
        let character_limit = slide_limit(character_limit)?;
        let rows = self.repository.list_bible_presentation_summaries().await?;
        let mut presentations = Vec::new();
        for row in rows.into_iter().filter(|row| row.sermon_date.is_none()) {
            let change = |slides: &mut Vec<_>| {
                let before = slides.len();
                let divided = repack_bible_slides(slides, character_limit);
                if divided.changed {
                    *slides = divided.slides;
                }
                Ok((before, divided.changed))
            };
            let done = self.change_slides(row.id, ("divide", by), change).await;
            let (held, (slides_before, changed)) = match done {
                Err(err) if is_gone(&err) => continue,
                done => done?,
            };
            presentations.push(RepackedPresentation {
                id: held.id,
                name: held.name,
                slides_before,
                slides_after: held.slides.len(),
                changed,
            });
        }
        tracing::info!(
            target: LOG_TARGET,
            character_limit,
            presentations = presentations.len(),
            changed = presentations.iter().filter(|one| one.changed).count(),
            "presentations divided again"
        );
        Ok(Repacked {
            character_limit,
            presentations,
        })
    }

    fn written(&self, op: &'static str, id: BiblePresentationId, by: &Writer) {
        (self.tell)(slides_changed(id));
        log_write(op, Some(id), by);
    }

    /// One change of a plain presentation's slides, stored in one transaction.
    /// A change that leaves them as they were writes nothing. The slides come
    /// back numbered in their order.
    async fn change_slides<T>(
        &self,
        id: BiblePresentationId,
        (op, by): (&'static str, &Writer),
        change: impl FnOnce(&mut Vec<BiblePresentationSlide>) -> anyhow::Result<T>,
    ) -> anyhow::Result<(BiblePresentation, T)> {
        let _one_at_a_time = self.turn.lock().await;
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
            self.written(op, id, by);
        }
        Ok((held, done))
    }
}

#[cfg(test)]
mod tests;
