//! A sermon's slides are made from its text (#1150): one slide is changed in
//! the text (`slides.rs`), the whole set cannot be replaced (the AI's
//! correction of a presentation it made).

use presenter_core::BiblePresentationId;
use presenter_persistence::RepositoryError;

use super::super::AppState;

pub(super) const SERMON_SLIDES_REFUSAL: &str =
    "Toto je kázeň: mení sa jej text alebo jednotlivé slajdy, nie všetky naraz";

impl AppState {
    /// 409 (`RepositoryError::Conflict`, central mapping) when the presentation
    /// is a sermon.
    pub(crate) async fn refuse_if_sermon(
        &self,
        presentation_id: BiblePresentationId,
    ) -> anyhow::Result<()> {
        if self.repository.is_sermon(presentation_id).await? {
            return Err(RepositoryError::Conflict(SERMON_SLIDES_REFUSAL).into());
        }
        Ok(())
    }
}
