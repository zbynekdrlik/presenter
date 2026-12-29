//! Composition presets (#1022) — the `AppState` side: persist through the
//! repository, then tell every client. A preset list change publishes
//! [`LiveEvent::StreamPresetsChanged`]; a switch also publishes, for EVERY
//! output, `StreamConfigChanged` (the def's scene set changed, the output page
//! refetches it) and `StreamState` (the new look). A scene-reference change
//! (fork / reshare / unlink) is a config write on its output.

use super::AppState;
use crate::live::LiveEvent;
use presenter_core::{StreamPresetSummary, StreamSceneDef};

impl AppState {
    async fn publish_presets_changed(&self) -> anyhow::Result<()> {
        let active = self.repository.active_stream_preset().await?;
        self.live_hub.publish(LiveEvent::StreamPresetsChanged {
            active_preset_id: Some(active.id),
        });
        Ok(())
    }

    pub(crate) async fn stream_create_preset(
        &self,
        name: &str,
        from: Option<i64>,
    ) -> anyhow::Result<StreamPresetSummary> {
        let preset = self.repository.create_stream_preset(name, from).await?;
        self.publish_presets_changed().await?;
        Ok(preset)
    }

    pub(crate) async fn stream_rename_preset(
        &self,
        preset_id: i64,
        name: &str,
    ) -> anyhow::Result<StreamPresetSummary> {
        let preset = self
            .repository
            .rename_stream_preset(preset_id, name)
            .await?;
        self.publish_presets_changed().await?;
        Ok(preset)
    }

    pub(crate) async fn stream_delete_preset(&self, preset_id: i64) -> anyhow::Result<()> {
        self.repository.delete_stream_preset(preset_id).await?;
        self.publish_presets_changed().await
    }

    /// Switch every output to `preset_id` (Companion + the editor's
    /// "Prepnúť"). Returns the active preset.
    pub(crate) async fn stream_switch_preset(
        &self,
        preset_id: i64,
    ) -> anyhow::Result<StreamPresetSummary> {
        let slugs = self.repository.switch_stream_preset(preset_id).await?;
        for slug in &slugs {
            self.stream_config_write_notify(slug).await?;
            self.publish_stream_state(slug).await?;
        }
        if !slugs.is_empty() {
            self.publish_presets_changed().await?;
        }
        self.repository.active_stream_preset().await
    }

    pub(crate) async fn stream_fork_scene(
        &self,
        preset_id: i64,
        scene_id: i64,
    ) -> anyhow::Result<StreamSceneDef> {
        let (scene, slug) = self
            .repository
            .fork_stream_scene(preset_id, scene_id)
            .await?;
        self.stream_config_write_notify(&slug).await?;
        self.publish_stream_state(&slug).await?;
        Ok(scene)
    }

    pub(crate) async fn stream_reshare_scene(
        &self,
        preset_id: i64,
        scene_id: i64,
    ) -> anyhow::Result<()> {
        let slug = self
            .repository
            .reshare_stream_scene(preset_id, scene_id)
            .await?;
        self.stream_config_write_notify(&slug).await?;
        self.publish_stream_state(&slug).await?;
        Ok(())
    }

    pub(crate) async fn stream_unlink_scene(
        &self,
        preset_id: i64,
        scene_id: i64,
    ) -> anyhow::Result<()> {
        let slug = self
            .repository
            .unlink_stream_scene(preset_id, scene_id)
            .await?;
        self.stream_config_write_notify(&slug).await?;
        self.publish_stream_state(&slug).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_core::SceneKind;

    #[tokio::test]
    async fn switch_publishes_config_state_and_presets_for_every_output() {
        let state = AppState::in_memory().await.unwrap();
        let repo = state.repository();
        repo.create_stream_output("t-psw", "T").await.unwrap();
        let base = repo
            .create_stream_scene_in("t-psw", "pre", SceneKind::Base, None)
            .await
            .unwrap();
        state
            .stream_activate_scene("t-psw", Some(base.id))
            .await
            .unwrap();
        let first = repo.active_stream_preset().await.unwrap();
        let other = state
            .stream_create_preset("Iný", Some(first.id))
            .await
            .unwrap();
        let mut rx = state.live_hub().subscribe();

        let active = state.stream_switch_preset(other.id).await.unwrap();
        assert_eq!(active.id, other.id);
        let (mut config, mut shown, mut presets) = (false, false, false);
        while let Ok(event) = rx.try_recv() {
            match event {
                LiveEvent::StreamConfigChanged { output, .. } if output == "t-psw" => config = true,
                LiveEvent::StreamState {
                    output,
                    active_scene_id,
                    ..
                } if output == "t-psw" => {
                    assert_eq!(active_scene_id, Some(base.id));
                    shown = true
                }
                LiveEvent::StreamPresetsChanged { active_preset_id } => {
                    assert_eq!(active_preset_id, Some(other.id));
                    presets = true
                }
                _ => {}
            }
        }
        assert!(config && shown && presets);
        // The cached show state follows the switch.
        assert_eq!(
            state
                .stream_show_state("t-psw")
                .await
                .unwrap()
                .active_scene_id,
            Some(base.id)
        );
    }

    #[tokio::test]
    async fn creating_a_preset_publishes_only_the_list() {
        let state = AppState::in_memory().await.unwrap();
        let mut rx = state.live_hub().subscribe();
        state.stream_create_preset("Nový", None).await.unwrap();
        let mut seen = Vec::new();
        while let Ok(event) = rx.try_recv() {
            seen.push(event);
        }
        assert!(matches!(
            seen.as_slice(),
            [LiveEvent::StreamPresetsChanged { .. }]
        ));
    }
}
