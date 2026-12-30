//! What is on air on an output: one base scene, and the overlays over it. No
//! change of it is another revision of the output: its pages have the scenes and
//! only show others of them.

use std::future::Future;

use presenter_core::StreamShowState;
use presenter_persistence::{Repository, StreamOutputNow};

use crate::changes::{on_air, Changes};

#[derive(Clone)]
pub struct OnAir {
    repository: Repository,
    changes: Changes,
}

impl OnAir {
    pub(crate) fn new(repository: Repository, changes: Changes) -> Self {
        Self {
            repository,
            changes,
        }
    }

    pub async fn now(&self, slug: &str) -> anyhow::Result<StreamShowState> {
        self.repository.get_stream_show_state(slug).await
    }

    /// This base scene in place of the one before. `None` = no base scene.
    pub async fn show(&self, slug: &str, scene: Option<i64>) -> anyhow::Result<StreamShowState> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        self.store(async move { repository.set_active_scene(&slug, scene).await })
            .await
    }

    /// The base scene and the other overlays stay as they are.
    pub async fn overlay(
        &self,
        slug: &str,
        scene: i64,
        active: bool,
    ) -> anyhow::Result<StreamShowState> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        self.store(async move { repository.set_overlay_active(&slug, scene, active).await })
            .await
    }

    /// Off when it is on. Two presses at once are one there and one back.
    pub async fn toggle_overlay(&self, slug: &str, scene: i64) -> anyhow::Result<StreamShowState> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        self.store(async move {
            let shown = repository.get_stream_show_state(&slug).await?;
            let active = !shown.active_overlay_ids.contains(&scene);
            repository.set_overlay_active(&slug, scene, active).await
        })
        .await
    }

    /// Everything off.
    pub async fn clear(&self, slug: &str) -> anyhow::Result<StreamShowState> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        self.store(async move { repository.clear_stream_output(&slug).await })
            .await
    }

    async fn store(
        &self,
        store: impl Future<Output = anyhow::Result<StreamOutputNow>> + Send + 'static,
    ) -> anyhow::Result<StreamShowState> {
        let change = async move {
            let now = store.await?;
            let told = vec![on_air(&now.slug, &now.shown)];
            Ok((now.shown, told))
        };
        self.changes.make(change).await
    }
}
