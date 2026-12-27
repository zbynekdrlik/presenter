//! The one write path of a sermon (#851 spec §7.5): generate the slides from
//! its text, store text + slides in ONE transaction guarded by the expected
//! revision, publish `BibleSlidesChanged`, log one INFO line.

use std::time::{Duration, Instant};

use chrono::NaiveDate;
use presenter_core::matching::followed;
use presenter_core::{BiblePresentationId, BiblePresentationSlide};
use presenter_persistence::{RepositoryError, SermonRecord, SermonWrite};

use super::super::AppState;
use super::{SermonOp, SermonOrigin, SermonRefusal};
use crate::live::LiveEvent;

/// No sermon has so many; a held Enter key would.
const MAX_SLIDES: usize = 1_000;

/// What a committed write produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommittedSermon {
    pub(crate) slide_count: usize,
    /// Operator-facing warnings of the generation (an unavailable NLT).
    pub(crate) warnings: Vec<String>,
}

/// The new state of one sermon, computed in memory before the commit.
pub(crate) struct SermonChange<'a> {
    pub(crate) op: SermonOp,
    pub(crate) origin: &'a SermonOrigin,
    pub(crate) expected_revision: i64,
    /// The sermon with its new title, date, secondary translation and text.
    pub(crate) sermon: SermonRecord,
}

/// The fields of one `presenter::bible::sermon` line (spec §13).
pub(super) struct SermonLine<'a> {
    pub(super) op: SermonOp,
    pub(super) sermon_id: BiblePresentationId,
    pub(super) revision: i64,
    pub(super) places: usize,
    pub(super) slides: usize,
    pub(super) origin: &'a SermonOrigin,
    pub(super) elapsed: Duration,
    pub(super) warning: Option<&'a str>,
}

impl<'a> SermonLine<'a> {
    /// A line for a write outside `commit_sermon` (create, delete): revision 0,
    /// no places or slides until the caller fills them in.
    pub(super) fn new(
        op: SermonOp,
        sermon_id: BiblePresentationId,
        origin: &'a SermonOrigin,
        started: Instant,
    ) -> Self {
        Self {
            op,
            sermon_id,
            revision: 0,
            places: 0,
            slides: 0,
            origin,
            elapsed: started.elapsed(),
            warning: None,
        }
    }
}

pub(super) fn log_sermon_write(line: &SermonLine<'_>) {
    tracing::info!(
        target: "presenter::bible::sermon",
        op = line.op.as_str(),
        sermon_id = %line.sermon_id,
        revision = line.revision,
        places = line.places,
        slides = line.slides,
        author = line.origin.author.as_deref().unwrap_or("-"),
        client_ip = line.origin.client_ip.as_str(),
        ms = u64::try_from(line.elapsed.as_millis()).unwrap_or(u64::MAX),
        warning = line.warning.unwrap_or("-"),
        "sermon write"
    );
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
    matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::Conflict(_))
    )
}

impl AppState {
    /// Generate, store (409 when `expected_revision` is stale), publish, log.
    pub(crate) async fn commit_sermon(
        &self,
        change: SermonChange<'_>,
    ) -> anyhow::Result<CommittedSermon> {
        let started = Instant::now();
        let id = change.sermon.id;
        let reading = self.read_sermon_text(&change.sermon).await?;
        let stored = self.sermon_presentation(id).await?.slides;
        let mut generated = self
            .generate_sermon_slides(&change.sermon, &reading, &stored)
            .await?;
        if generated.slides.len() > MAX_SLIDES {
            return Err(
                SermonRefusal::new(format!("Kázeň môže mať najviac {MAX_SLIDES} slajdov")).into(),
            );
        }
        // The server's own pass never stores slides with a line missing: the
        // operator did not ask for this write and nobody would see the warning.
        if change.origin.is_system() {
            if let Some(warning) = generated.warnings.first() {
                anyhow::bail!("{warning}");
            }
        }
        keep_ids(&mut generated.slides, &stored);
        let write = SermonWrite {
            expected_revision: change.expected_revision,
            title: change.sermon.title,
            service_date: change.sermon.service_date,
            secondary_translation_code: change.sermon.secondary_translation_code,
            text: change.sermon.text,
            slides: generated.slides,
        };
        let revision = self.repository.save_sermon_change(id, &write).await?;
        self.live_hub.publish(LiveEvent::BibleSlidesChanged {
            presentation_id: id.to_string(),
        });
        log_sermon_write(&SermonLine {
            op: change.op,
            sermon_id: id,
            revision,
            places: reading.document.places.len(),
            slides: write.slides.len(),
            origin: change.origin,
            elapsed: started.elapsed(),
            warning: generated.warnings.first().map(String::as_str),
        });
        Ok(CommittedSermon {
            slide_count: write.slides.len(),
            warnings: generated.warnings,
        })
    }

    /// Generate the slides of the sermon's CURRENT text again, at its current
    /// revision.
    pub(super) async fn regenerate_current(
        &self,
        id: BiblePresentationId,
        origin: &SermonOrigin,
    ) -> anyhow::Result<CommittedSermon> {
        let sermon = self.load_sermon(id).await?;
        self.commit_sermon(SermonChange {
            op: SermonOp::Regenerate,
            origin,
            expected_revision: sermon.revision,
            sermon,
        })
        .await
    }

    /// Spec §7.4: a new character limit regenerates the slides of every
    /// sermon dated `today` or later (a few rows), retrying once on a revision
    /// conflict. A failure is a WARN and never fails the preference write.
    pub(crate) async fn regenerate_future_sermons(&self, today: NaiveDate) {
        let ids = match self.repository.sermon_ids_from(today).await {
            Ok(ids) => ids,
            Err(err) => {
                tracing::warn!(
                    target: "presenter::bible::sermon",
                    error = %err,
                    "character limit changed: future sermons not listed"
                );
                return;
            }
        };
        let origin = SermonOrigin::system();
        let mut slides = 0;
        for id in &ids {
            let first = self.regenerate_current(*id, &origin).await;
            let result = match first {
                Err(err) if is_conflict(&err) => self.regenerate_current(*id, &origin).await,
                other => other,
            };
            match result {
                Ok(committed) => {
                    slides += committed.slide_count;
                    for warning in &committed.warnings {
                        tracing::warn!(
                            target: "presenter::bible::sermon",
                            sermon_id = %id,
                            warning = warning.as_str(),
                            "character limit changed: sermon regenerated with a warning"
                        );
                    }
                }
                Err(err) => tracing::warn!(
                    target: "presenter::bible::sermon",
                    sermon_id = %id,
                    error = %err,
                    "character limit changed: sermon not regenerated"
                ),
            }
        }
        tracing::info!(
            target: "presenter::bible::sermon",
            sermons = ids.len(),
            slides,
            "character limit changed: future sermons regenerated"
        );
    }
}
