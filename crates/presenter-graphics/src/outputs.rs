//! Outputs: each one address for OBS (`/stream/{slug}`).

use presenter_api::stream::outputs::{NewOutput, OutputEdit};
use presenter_core::{LiveEvent, StreamOutputDef, StreamOutputSummary};
use presenter_persistence::Repository;

use crate::changes::Changes;
use crate::nameplates::Nameplates;
use crate::COMPANIONS_OUTPUT;

#[derive(Clone)]
pub struct Outputs {
    repository: Repository,
    changes: Changes,
    nameplates: Nameplates,
}

impl Outputs {
    pub(crate) fn new(repository: Repository, changes: Changes, nameplates: Nameplates) -> Self {
        Self {
            repository,
            changes,
            nameplates,
        }
    }

    pub async fn list(&self) -> anyhow::Result<Vec<StreamOutputSummary>> {
        self.repository.list_stream_outputs().await
    }

    /// With its scenes in this preset, and what of them is on air. `None` = the
    /// preset on air.
    pub async fn read(&self, slug: &str, preset: Option<i64>) -> anyhow::Result<StreamOutputDef> {
        self.repository.load_output_def_for(slug, preset).await
    }

    pub async fn add(&self, new: NewOutput) -> anyhow::Result<StreamOutputSummary> {
        let repository = self.repository.clone();
        let store = async move { repository.create_stream_output(&new.slug, &new.name).await };
        self.changes.of_scenes(store).await
    }

    pub async fn edit(&self, slug: &str, edit: OutputEdit) -> anyhow::Result<StreamOutputSummary> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        let store = async move {
            let (name, default) = (edit.name.as_deref(), edit.default_transition_ms);
            let (base, overlay) = (edit.base_transition_ms, edit.overlay_transition_ms);
            let edited = repository.edit_stream_output(&slug, name, default, base, overlay);
            edited.await
        };
        self.changes.of_scenes(store).await
    }

    /// Its plate goes with it, so that it does not come back on an output made
    /// later under this name.
    pub async fn delete(&self, slug: &str) -> anyhow::Result<()> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        let nameplates = self.nameplates.clone();
        let change = async move {
            repository.delete_stream_output(&slug).await?;
            let mut told: Vec<LiveEvent> = nameplates.forget(&slug).into_iter().collect();
            if slug == COMPANIONS_OUTPUT {
                // An editor that is still on another deleted output would ask for
                // its list, and there is none.
                told.push(LiveEvent::StreamNameplatesChanged { output: slug });
            }
            Ok(((), told))
        };
        self.changes.make(change).await
    }
}
