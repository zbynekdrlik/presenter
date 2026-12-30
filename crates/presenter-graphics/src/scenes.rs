//! The scenes of an output and the elements drawn in them.

use std::future::Future;

use presenter_api::stream::scenes::{NewScene, SceneEdit, SceneOrder};
use presenter_core::{StreamElementDef, StreamElementProps, StreamSceneDef};
use presenter_persistence::{Repository, StreamOutputNow};

use crate::changes::Changes;
use crate::playback::Playback;

#[derive(Clone)]
pub struct Scenes {
    repository: Repository,
    changes: Changes,
    playback: Playback,
}

impl Scenes {
    pub(crate) fn new(repository: Repository, changes: Changes, playback: Playback) -> Self {
        Self {
            repository,
            changes,
            playback,
        }
    }

    pub async fn add(&self, slug: &str, new: NewScene) -> anyhow::Result<StreamSceneDef> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        let store = async move {
            let made = repository.create_stream_scene_in(&slug, &new.name, new.kind, new.preset_id);
            made.await
        };
        self.changes.of_scenes(store).await
    }

    pub async fn order(&self, slug: &str, order: SceneOrder) -> anyhow::Result<()> {
        let (repository, slug) = (self.repository.clone(), slug.to_string());
        let store = async move {
            let ordered = repository.set_scene_order_in(&slug, order.preset_id, order.ids);
            ordered.await
        };
        self.store(store).await
    }

    pub async fn edit(&self, scene: i64, edit: SceneEdit) -> anyhow::Result<StreamSceneDef> {
        let repository = self.repository.clone();
        let store = async move {
            let edited =
                repository.edit_stream_scene(scene, edit.name.as_deref(), edit.transition_ms);
            edited.await
        };
        self.changes.of_scenes(store).await
    }

    pub async fn delete(&self, scene: i64) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        self.store(async move { repository.delete_stream_scene(scene).await })
            .await
    }

    /// On top of the others.
    pub async fn add_element(
        &self,
        scene: i64,
        props: StreamElementProps,
    ) -> anyhow::Result<StreamElementDef> {
        let (repository, playback) = (self.repository.clone(), self.playback.clone());
        let store = async move {
            let _kept = playback.keep_for(&props, None).await?;
            repository.create_stream_element(scene, props).await
        };
        self.changes.of_scenes(store).await
    }

    /// From the back to the front.
    pub async fn order_elements(&self, scene: i64, ids: Vec<i64>) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        self.store(async move { repository.set_element_order(scene, ids).await })
            .await
    }

    pub async fn edit_element(
        &self,
        element: i64,
        props: StreamElementProps,
    ) -> anyhow::Result<StreamElementDef> {
        let (repository, playback) = (self.repository.clone(), self.playback.clone());
        let store = async move {
            let _kept = playback.keep_for(&props, Some(element)).await?;
            repository.update_stream_element(element, props).await
        };
        self.changes.of_scenes(store).await
    }

    pub async fn delete_element(&self, element: i64) -> anyhow::Result<()> {
        let repository = self.repository.clone();
        self.store(async move { repository.delete_stream_element(element).await })
            .await
    }

    /// A change without an answer.
    async fn store(
        &self,
        store: impl Future<Output = anyhow::Result<StreamOutputNow>> + Send + 'static,
    ) -> anyhow::Result<()> {
        let store = async move { Ok(((), store.await?)) };
        self.changes.of_scenes(store).await
    }
}
