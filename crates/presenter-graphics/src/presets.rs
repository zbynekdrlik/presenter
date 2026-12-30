//! Presets: which scenes all outputs show (#1022). A new one links the scenes of
//! another; a forked scene is a copy of its own.

use std::future::Future;

use presenter_api::stream::presets::NewPreset;
use presenter_core::{LiveEvent, StreamPresetSummary, StreamSceneDef};
use presenter_persistence::{Repository, StreamOutputNow};

use crate::changes::{on_air, scenes_changed, Changes};

#[derive(Clone)]
pub struct Presets {
    repository: Repository,
    changes: Changes,
}

fn list_changed(active: i64) -> LiveEvent {
    LiveEvent::StreamPresetsChanged {
        active_preset_id: Some(active),
    }
}

/// The scenes of an output are others now, and so may be what is on air.
fn other_scenes(now: &StreamOutputNow) -> [LiveEvent; 2] {
    [scenes_changed(now), on_air(&now.slug, &now.shown)]
}

impl Presets {
    pub(crate) fn new(repository: Repository, changes: Changes) -> Self {
        Self {
            repository,
            changes,
        }
    }

    pub async fn list(&self) -> anyhow::Result<Vec<StreamPresetSummary>> {
        self.repository.list_stream_presets().await
    }

    pub async fn add(&self, new: NewPreset) -> anyhow::Result<StreamPresetSummary> {
        let repository = self.repository.clone();
        self.list_is_another(async move {
            let made = repository.create_stream_preset(&new.name, new.from_preset_id);
            made.await
        })
        .await
    }

    pub async fn rename(&self, preset: i64, name: &str) -> anyhow::Result<StreamPresetSummary> {
        let (repository, name) = (self.repository.clone(), name.to_string());
        self.list_is_another(async move { repository.rename_stream_preset(preset, &name).await })
            .await
    }

    pub async fn delete(&self, preset: i64) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        self.list_is_another(async move { repository.delete_stream_preset(preset).await })
            .await
    }

    /// Every output shows it from now.
    pub async fn switch(&self, preset: i64) -> anyhow::Result<StreamPresetSummary> {
        let repository = self.repository.clone();
        let change = async move {
            let (active, outputs) = repository.switch_stream_preset(preset).await?;
            let mut told: Vec<LiveEvent> = outputs.iter().flat_map(other_scenes).collect();
            if !outputs.is_empty() {
                told.push(list_changed(active.id));
            }
            Ok((active, told))
        };
        self.changes.make(change).await
    }

    /// A linked scene gets a copy of its own in this preset.
    pub async fn fork(&self, preset: i64, scene: i64) -> anyhow::Result<StreamSceneDef> {
        let repository = self.repository.clone();
        self.scenes_are_others(async move { repository.fork_stream_scene(preset, scene).await })
            .await
    }

    /// The own copy goes, the original is linked again.
    pub async fn reshare(&self, preset: i64, scene: i64) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        self.scenes_are_others(async move {
            Ok(((), repository.reshare_stream_scene(preset, scene).await?))
        })
        .await
    }

    pub async fn unlink(&self, preset: i64, scene: i64) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        self.scenes_are_others(async move {
            Ok(((), repository.unlink_stream_scene(preset, scene).await?))
        })
        .await
    }

    async fn list_is_another<T: Send + 'static>(
        &self,
        store: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let repository = self.repository.clone();
        let change = async move {
            // It stays the same one, and a read that fails after the write would
            // leave the write untold.
            let active = repository.active_stream_preset().await?.id;
            Ok((store.await?, vec![list_changed(active)]))
        };
        self.changes.make(change).await
    }

    async fn scenes_are_others<T: Send + 'static>(
        &self,
        store: impl Future<Output = anyhow::Result<(T, StreamOutputNow)>> + Send + 'static,
    ) -> anyhow::Result<T> {
        let change = async move {
            let (answer, now) = store.await?;
            Ok((answer, other_scenes(&now).to_vec()))
        };
        self.changes.make(change).await
    }
}
