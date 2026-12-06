//! #1039: "Použiť aj na prezentácie" — re-pack every active plain Bible
//! presentation to a character limit after the owner changed it. Archived
//! presentations and sermons are skipped (a sermon regenerates itself on a
//! limit change, #851 P3). Each changed presentation is stored in ONE
//! transaction (`replace_bible_presentation_slides`) and publishes
//! `BibleSlidesChanged`; the slide on the wall is not re-shown.

use presenter_persistence::RepositoryError;
use serde::Serialize;
use tracing::info;

use super::slides::repack_bible_slides;
use super::AppState;

/// One presentation's result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RepackedPresentation {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) slides_before: usize,
    pub(crate) slides_after: usize,
    pub(crate) changed: bool,
}

/// The whole run: the limit used and every presentation looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RepackReport {
    pub(crate) character_limit: u32,
    pub(crate) presentations: Vec<RepackedPresentation>,
}

impl AppState {
    /// Re-pack the active plain presentations to `limit` (the caller checks
    /// it). A presentation deleted meanwhile is left out; an operator edit
    /// landing between the read and the write of one presentation is
    /// overwritten (accepted: a deliberate one-click action, seconds long).
    pub(crate) async fn repack_bible_presentations(
        &self,
        limit: u32,
    ) -> anyhow::Result<RepackReport> {
        let summaries = self.repository.list_bible_presentation_summaries().await?;
        let mut presentations = Vec::new();
        for summary in summaries.into_iter().filter(|s| s.sermon_date.is_none()) {
            let Some(presentation) = self.repository.fetch_bible_presentation(summary.id).await?
            else {
                continue; // deleted meanwhile
            };
            let slides_before = presentation.slides.len();
            let repacked = repack_bible_slides(&presentation.slides, limit);
            let slides_after = repacked.slides.len();
            if repacked.changed {
                let stored = self
                    .replace_bible_presentation_slides(presentation.id, repacked.slides)
                    .await;
                if let Err(err) = stored {
                    if is_not_found(&err) {
                        info!(
                            target: "presenter::bible::prepared",
                            presentation_id = %presentation.id,
                            "bible presentation deleted during the re-pack, skipped"
                        );
                        continue;
                    }
                    return Err(err);
                }
            }
            info!(
                target: "presenter::bible::prepared",
                presentation_id = %presentation.id,
                name = %presentation.name,
                character_limit = limit,
                slides_before,
                slides_after,
                changed = repacked.changed,
                "bible presentation re-packed"
            );
            presentations.push(RepackedPresentation {
                id: presentation.id.to_string(),
                name: presentation.name,
                slides_before,
                slides_after,
                changed: repacked.changed,
            });
        }
        Ok(RepackReport {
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
