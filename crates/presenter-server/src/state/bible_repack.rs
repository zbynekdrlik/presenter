//! #1039: "Použiť aj na prezentácie" — re-pack every active plain Bible
//! presentation to a character limit after the owner changed it. Archived
//! presentations and sermons are skipped (a sermon regenerates itself on a
//! limit change, #851 P3). Each changed presentation is stored in ONE
//! transaction (`replace_bible_presentation_slides`) and publishes
//! `BibleSlidesChanged`; the slide on the wall is not re-shown.

use presenter_api::bible::prepared::{Repacked, RepackedPresentation};
use presenter_persistence::RepositoryError;
use tracing::info;

use super::slides::repack_bible_slides;
use super::AppState;

impl AppState {
    /// Re-pack the active plain presentations to `limit` (the caller checks
    /// it). A presentation deleted meanwhile is left out.
    pub(crate) async fn repack_bible_presentations(&self, limit: u32) -> anyhow::Result<Repacked> {
        let summaries = self.repository.list_bible_presentation_summaries().await?;
        let mut presentations = Vec::new();
        for summary in summaries.into_iter().filter(|s| s.sermon_date.is_none()) {
            let stored = self
                .change_bible_slides(summary.id, |slides| {
                    let before = slides.len();
                    let repacked = repack_bible_slides(slides, limit);
                    if repacked.changed {
                        *slides = repacked.slides;
                    }
                    Ok((before, repacked.changed))
                })
                .await;
            let (presentation, (slides_before, changed)) = match stored {
                Ok(stored) => stored,
                Err(err) if is_not_found(&err) => {
                    info!(
                        target: "presenter::bible::prepared",
                        presentation_id = %summary.id,
                        "bible presentation deleted during the re-pack, skipped"
                    );
                    continue;
                }
                Err(err) => return Err(err),
            };
            let slides_after = presentation.slides.len();
            info!(
                target: "presenter::bible::prepared",
                presentation_id = %presentation.id,
                name = %presentation.name,
                character_limit = limit,
                slides_before,
                slides_after,
                changed,
                "bible presentation re-packed"
            );
            presentations.push(RepackedPresentation {
                id: presentation.id,
                name: presentation.name,
                slides_before,
                slides_after,
                changed,
            });
        }
        Ok(Repacked {
            character_limit: limit,
            presentations,
        })
    }
}

fn is_not_found(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<RepositoryError>(),
        Some(RepositoryError::NotFound(_))
    )
}
