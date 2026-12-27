use presenter_persistence::StoredSetting;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use tokio::{
    net::TcpListener,
    sync::{oneshot, Mutex},
    task::JoinHandle,
};
use tracing::{debug, error, info};

use super::AppState;

pub(crate) const COMPANION_ENABLED: StoredSetting<Switch> =
    StoredSetting::text("feature.companion.enabled");
pub(crate) const COMPANION_PORT: StoredSetting<u16> = StoredSetting::text("feature.companion.port");
pub(crate) const DEFAULT_COMPANION_PORT: u16 = 18_175;

/// On or off, stored as `1` or `0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Switch(pub(crate) bool);

impl fmt::Display for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0 { "1" } else { "0" })
    }
}

impl FromStr for Switch {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        presenter_kit::parse_bool_flag(value)
            .map(Self)
            .ok_or("neither on nor off")
    }
}

#[derive(Clone, Default)]
pub(crate) struct CompanionServerManager {
    handle: Arc<Mutex<Option<CompanionServerHandle>>>,
}

pub(crate) struct CompanionServerHandle {
    pub(crate) port: u16,
    pub(crate) shutdown: Option<oneshot::Sender<()>>,
    pub(crate) join: JoinHandle<()>,
}

impl CompanionServerManager {
    /// #771: whether a Companion websocket server is currently held (bound and
    /// not finished). The validate-mode probe boot must never reach the
    /// `reconfigure` bind, so this stays `false` there even when the DB setting
    /// enables Companion — the regression test asserts exactly that. Test-only
    /// (sole caller is `AppState::companion_server_running`), so `#[cfg(test)]`
    /// keeps it off the non-test build's `dead_code` gate.
    #[cfg(test)]
    pub(crate) async fn is_running(&self) -> bool {
        matches!(self.handle.lock().await.as_ref(), Some(h) if !h.join.is_finished())
    }

    pub(crate) async fn reconfigure(
        &self,
        state: AppState,
        enabled: bool,
        port: u16,
    ) -> anyhow::Result<()> {
        if !enabled {
            self.stop().await;
            return Ok(());
        }

        {
            let guard = self.handle.lock().await;
            if let Some(existing) = guard.as_ref() {
                if existing.port == port && !existing.join.is_finished() {
                    return Ok(());
                }
            }
        }

        // Attempt to bind before tearing down the current server so we can surface errors without
        // losing the previous listener when switching ports.
        let listener = TcpListener::bind(("0.0.0.0", port)).await.map_err(|err| {
            anyhow::anyhow!("failed to bind Companion websocket on port {port}: {err}")
        })?;

        let mut guard = self.handle.lock().await;
        if let Some(existing) = guard.take() {
            existing.shutdown().await;
        }

        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let router = crate::companion::build_router(state.clone());
        let join = tokio::spawn(async move {
            let shutdown = async {
                let _ = shutdown_rx.await;
            };
            let server = axum::serve(listener, router);
            info!(port, "Companion websocket server listening");
            let result = server.with_graceful_shutdown(shutdown).await;
            if let Err(err) = result {
                error!(?err, port, "Companion websocket server exited with error");
            } else {
                debug!(port, "Companion websocket server stopped");
            }
        });

        *guard = Some(CompanionServerHandle {
            port,
            shutdown: Some(shutdown_tx),
            join,
        });

        Ok(())
    }

    pub(crate) async fn stop(&self) {
        let mut guard = self.handle.lock().await;
        if let Some(handle) = guard.take() {
            handle.shutdown().await;
        }
    }
}

impl CompanionServerHandle {
    pub(crate) async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Err(err) = self.join.await {
            error!(
                ?err,
                port = self.port,
                "Companion websocket task join error"
            );
        }
    }
}
