//! The other devices of the hall: the Resolume hosts and the Android displays.

use std::collections::HashMap;

use presenter_api::devices::displays::AndroidStageDisplayStatusSnapshot;
use presenter_core::missing;
use presenter_core::{
    AndroidStageDisplay, AndroidStageDisplayDraft, AndroidStageDisplayId, ResolumeHost,
    ResolumeHostDraft, ResolumeHostId,
};

use super::AppState;
use crate::resolume::ResolumeConnectionSnapshot;

impl AppState {
    // Resolume methods
    pub async fn list_resolume_hosts(&self) -> anyhow::Result<Vec<ResolumeHost>> {
        self.repository.list_resolume_hosts().await
    }

    pub async fn resolume_status_snapshot(
        &self,
    ) -> HashMap<ResolumeHostId, ResolumeConnectionSnapshot> {
        self.resolume_registry.snapshot().await
    }

    pub async fn resolume_status_for(&self, id: ResolumeHostId) -> ResolumeConnectionSnapshot {
        self.resolume_registry.snapshot_for(id).await
    }

    pub async fn test_resolume_host_connection(
        &self,
        id: ResolumeHostId,
    ) -> anyhow::Result<crate::resolume::TestConnectionResult> {
        let host = self.resolume_host_by_id(id).await?;
        crate::resolume::test_connection(&host).await
    }

    /// #808: operator-requested composition refetch for one host (the worker
    /// no longer re-reads the composition on a timer). Unknown host → 404.
    pub(crate) async fn refresh_resolume_mapping(
        &self,
        id: ResolumeHostId,
    ) -> anyhow::Result<crate::resolume::MappingRefreshResult> {
        self.resolume_host_by_id(id).await?;
        Ok(self.resolume_registry.refresh_mapping(id).await)
    }

    async fn resolume_host_by_id(&self, id: ResolumeHostId) -> anyhow::Result<ResolumeHost> {
        self.repository
            .list_resolume_hosts()
            .await?
            .into_iter()
            .find(|h| h.id == id)
            // #608: typed refusal (#584/#586 pattern) — the router downcasts to
            // `RepositoryError` and maps `NotFound` to 404 instead of a bare 500.
            .ok_or_else(|| {
                anyhow::Error::from(presenter_persistence::RepositoryError::NotFound(
                    missing::WALL,
                ))
            })
    }

    pub async fn create_resolume_host(
        &self,
        draft: ResolumeHostDraft,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<ResolumeHost> {
        let actor = actor.to_string();
        self.change_resolume_hosts(move |repository| async move {
            repository
                .create_resolume_host(&draft, source, &actor)
                .await
        })
        .await
    }

    pub async fn update_resolume_host(
        &self,
        id: ResolumeHostId,
        draft: ResolumeHostDraft,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<ResolumeHost> {
        let actor = actor.to_string();
        self.change_resolume_hosts(move |repository| async move {
            repository
                .update_resolume_host(id, &draft, source, &actor)
                .await
        })
        .await
    }

    pub async fn delete_resolume_host(
        &self,
        id: ResolumeHostId,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<()> {
        let actor = actor.to_string();
        self.change_resolume_hosts(move |repository| async move {
            repository.delete_resolume_host(id, source, &actor).await
        })
        .await
    }

    pub(super) async fn sync_resolume_hosts(&self) -> anyhow::Result<()> {
        self.change_resolume_hosts(|_| async { Ok(()) }).await
    }

    /// #1009: `write`, the read of the list after it and the update of the
    /// workers, as one ordered task (`ResolumeRegistry::change_hosts`).
    async fn change_resolume_hosts<T, F, Fut>(&self, write: F) -> anyhow::Result<T>
    where
        F: FnOnce(presenter_persistence::Repository) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        // #483: wire the DB-backed per-push audit writer before any host worker
        // is spawned, so each push persists a `resolume_push_audit` row and the
        // cross-host perceived-latency line is emitted. Idempotent: only the
        // first call spawns the writer task.
        self.resolume_registry
            .attach_audit_writer(self.repository.clone());
        let repository = self.repository.clone();
        let save = move || async move {
            let saved = write(repository.clone()).await?;
            Ok((saved, repository.list_resolume_hosts().await?))
        };
        self.resolume_registry.change_hosts(save).await
    }

    // Android stage methods
    pub async fn list_android_stage_displays(&self) -> anyhow::Result<Vec<AndroidStageDisplay>> {
        self.repository.list_android_stage_displays().await
    }

    pub async fn android_stage_status_snapshot(
        &self,
    ) -> HashMap<AndroidStageDisplayId, AndroidStageDisplayStatusSnapshot> {
        self.android_stage_registry.snapshot().await
    }

    pub async fn android_stage_status_for(
        &self,
        id: AndroidStageDisplayId,
    ) -> AndroidStageDisplayStatusSnapshot {
        self.android_stage_registry.snapshot_for(id).await
    }

    pub async fn create_android_stage_display(
        &self,
        draft: AndroidStageDisplayDraft,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<AndroidStageDisplay> {
        let display = self
            .repository
            .create_android_stage_display(&draft, source, actor)
            .await?;
        self.sync_android_stage_displays().await?;
        self.reannounce_live_stage_clients().await; // #1062
        Ok(display)
    }

    pub async fn update_android_stage_display(
        &self,
        id: AndroidStageDisplayId,
        draft: AndroidStageDisplayDraft,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<AndroidStageDisplay> {
        let display = self
            .repository
            .update_android_stage_display(id, &draft, source, actor)
            .await?;
        self.sync_android_stage_displays().await?;
        self.reannounce_live_stage_clients().await; // #1062
        Ok(display)
    }

    pub async fn delete_android_stage_display(
        &self,
        id: AndroidStageDisplayId,
        source: presenter_persistence::SettingsAuditSource,
        actor: &str,
    ) -> anyhow::Result<()> {
        self.repository
            .delete_android_stage_display(id, source, actor)
            .await?;
        self.sync_android_stage_displays().await
    }

    pub async fn launch_now_android_stage_display(
        &self,
        id: AndroidStageDisplayId,
    ) -> anyhow::Result<()> {
        self.android_stage_registry.launch_now(id).await
    }

    pub(super) async fn sync_android_stage_displays(&self) -> anyhow::Result<()> {
        let displays = self.repository.list_android_stage_displays().await?;
        self.android_stage_registry.set_displays(displays).await;
        Ok(())
    }

    /// Populate + launch the Android stage displays. Called ONCE at startup from
    /// `main` AFTER the HTTP listener is bound (#423), not during `from_config`:
    /// firing the launcher before the server is serving made the on-device
    /// `am start` hit a connection-refused, the TV showed the browser error
    /// page, and the #419 foreground-aware keep-alive then skipped the relaunch
    /// forever (the browser was foreground on the error page). Triggering it once
    /// the listener is up means the startup launch always lands on a serving
    /// server, so a deploy/restart never strands a display.
    pub async fn start_android_stage_displays(&self) -> anyhow::Result<()> {
        self.sync_android_stage_displays().await
    }
}

#[cfg(test)]
mod resolume_save_tests;

#[cfg(test)]
mod tests {
    use crate::state::AppState;
    use presenter_core::ResolumeHostDraft;
    use presenter_persistence::SettingsAuditSource;

    /// #483: `sync_resolume_hosts` must load hosts from the DB and register them
    /// in the registry (and wire the audit writer). Guards against the body being
    /// short-circuited away (mutation: `-> Ok(())`).
    #[tokio::test]
    async fn sync_resolume_hosts_registers_hosts_from_db() {
        let state = AppState::in_memory().await.expect("state");
        // Registry starts empty (no resolume hosts seeded).
        assert!(state.resolume_status_snapshot().await.is_empty());

        let draft = ResolumeHostDraft::new("Arena", "127.0.0.1", 8090);
        state
            .repository()
            .create_resolume_host(&draft, SettingsAuditSource::HttpSetter, "test")
            .await
            .expect("create host");

        state.sync_resolume_hosts().await.expect("sync");

        assert_eq!(
            state.resolume_status_snapshot().await.len(),
            1,
            "sync must register the host that exists in the DB"
        );
    }
}
