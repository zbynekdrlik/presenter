//! The one way a sermon is stored (#851 spec §7.5): the slides made from its
//! text, both in ONE transaction and only at the revision the sermon was read
//! at, then the pages are told and one line is logged.

use std::time::{Duration, Instant};

use chrono::NaiveDate;
use presenter_core::matching::followed;
use presenter_core::{BiblePresentationId, BiblePresentationSlide};
use presenter_kit::Refusal;
use presenter_persistence::{RepositoryError, SermonRecord, SermonWrite};

use super::{Sermons, LOG_TARGET};
use crate::{slides_changed, Writer};

/// No sermon has so many; a held Enter key would.
const MAX_SLIDES: usize = 1_000;

pub(super) struct Committed {
    pub(super) slides: usize,
    /// For the preacher: the NLT gave no second language.
    pub(super) warnings: Vec<String>,
}

/// One `presenter::bible::sermon` line (spec §13).
pub(super) struct Line<'a> {
    pub(super) op: &'static str,
    pub(super) sermon: BiblePresentationId,
    pub(super) revision: i64,
    pub(super) places: usize,
    pub(super) slides: usize,
    pub(super) by: &'a Writer,
    pub(super) took: Duration,
    pub(super) warning: Option<&'a str>,
}

impl Line<'_> {
    pub(super) fn log(&self) {
        tracing::info!(
            target: LOG_TARGET,
            op = self.op,
            sermon_id = %self.sermon,
            revision = self.revision,
            places = self.places,
            slides = self.slides,
            author = self.by.author(),
            client_ip = self.by.client_ip.as_str(),
            ms = u64::try_from(self.took.as_millis()).unwrap_or(u64::MAX),
            warning = self.warning.unwrap_or("-"),
            "sermon write"
        );
    }
}

/// Every slide gets the id of the stored one it is, moved or reworded too, so
/// what the tablet or the console selected survives an edit elsewhere.
fn keep_ids(slides: &mut [BiblePresentationSlide], stored: &[BiblePresentationSlide]) {
    fn seen(slide: &BiblePresentationSlide) -> [&str; 3] {
        [
            slide.main.value(),
            &slide.main_reference,
            slide.secondary.value(),
        ]
    }
    let new: Vec<_> = slides.iter().map(seen).collect();
    let old: Vec<_> = stored.iter().map(seen).collect();
    let was = followed(&new, &old);
    for (slide, was) in slides.iter_mut().zip(was) {
        if let Some(stored) = was.and_then(|index| stored.get(index)) {
            slide.id = stored.id;
        }
    }
}

fn is_conflict(err: &anyhow::Error) -> bool {
    let err = err.downcast_ref::<RepositoryError>();
    matches!(err, Some(RepositoryError::Conflict(_)))
}

impl Sermons {
    /// `sermon` with its new title, date, second language and text; a conflict
    /// when somebody has written since its revision.
    pub(super) async fn commit(
        &self,
        op: &'static str,
        sermon: SermonRecord,
        by: &Writer,
    ) -> anyhow::Result<Committed> {
        let started = Instant::now();
        let id = sermon.id;
        let reading = self.read_text(&sermon).await?;
        let stored = self.held(id).await?.slides;
        let mut made = self.make_slides(&sermon, &reading, &stored).await?;
        if made.slides.len() > MAX_SLIDES {
            let refusal = format!("Kázeň môže mať najviac {MAX_SLIDES} slajdov");
            return Err(Refusal::unfit(refusal).into());
        }
        // Nobody asked for the server's own write and nobody would see its
        // warning: it never stores slides with a line missing.
        if by.is_server() {
            if let Some(warning) = made.warnings.first() {
                anyhow::bail!("{warning}");
            }
        }
        keep_ids(&mut made.slides, &stored);
        let write = SermonWrite {
            expected_revision: sermon.revision,
            title: sermon.title,
            service_date: sermon.service_date,
            secondary_translation_code: sermon.secondary_translation_code,
            text: sermon.text,
            slides: made.slides,
        };
        let revision = self.repository.save_sermon_change(id, &write).await?;
        (self.tell)(slides_changed(id));
        let line = Line {
            op,
            sermon: id,
            revision,
            places: reading.document.places.len(),
            slides: write.slides.len(),
            by,
            took: started.elapsed(),
            warning: made.warnings.first().map(String::as_str),
        };
        line.log();
        Ok(Committed {
            slides: write.slides.len(),
            warnings: made.warnings,
        })
    }

    /// The slides of the text it has now, whatever its revision.
    pub(super) async fn remake_newest(
        &self,
        id: BiblePresentationId,
        by: &Writer,
    ) -> anyhow::Result<Committed> {
        self.commit("regenerate", self.load(id).await?, by).await
    }

    /// The slides of every sermon dated `today` or later divided anew, for a
    /// new character limit (spec §7.4). One that somebody writes just now is
    /// tried once more; one that fails is logged and the others go on.
    pub(crate) async fn divide_again_from(&self, today: NaiveDate) {
        let ids = match self.repository.sermon_ids_from(today).await {
            Ok(ids) => ids,
            Err(err) => {
                tracing::warn!(
                    target: LOG_TARGET,
                    error = %err,
                    "character limit changed: future sermons not listed"
                );
                return;
            }
        };
        let by = Writer::server();
        let mut slides = 0;
        for id in &ids {
            let done = match self.remake_newest(*id, &by).await {
                Err(err) if is_conflict(&err) => self.remake_newest(*id, &by).await,
                done => done,
            };
            match done {
                Ok(committed) => slides += committed.slides,
                Err(err) => tracing::warn!(
                    target: LOG_TARGET,
                    sermon_id = %id,
                    error = %err,
                    "character limit changed: sermon not regenerated"
                ),
            }
        }
        tracing::info!(
            target: LOG_TARGET,
            sermons = ids.len(),
            slides,
            "character limit changed: future sermons regenerated"
        );
    }
}
