//! Companion (Bitfocus) integration state owned by [`AppState`].
//!
//! Groups the four Companion-related fields that were previously inline on
//! `AppState`:
//!
//! - `token`: optional shared auth token for the Companion websocket
//! - `enabled`: runtime feature flag (atomic, hot-swappable via settings)
//! - `port`: runtime listen port (atomic, hot-swappable via settings)
//! - `server`: the running websocket server handle manager
//!
//! Pure relocation: the atomics and the server-manager handle keep their exact
//! types and semantics, so the load/store ordering (`Ordering::SeqCst`) and the
//! reconfigure/rollback flow in `AppState::set_companion_settings` are
//! unchanged.

use std::num::NonZeroU16;
use std::sync::{
    atomic::{AtomicBool, AtomicU16, Ordering},
    Arc,
};

use presenter_persistence::Repository;

use super::companion::{
    CompanionServerManager, COMPANION_FEATURE_KEY, COMPANION_PORT_KEY, DEFAULT_COMPANION_PORT,
};
use crate::config::{parse_bool_flag, Env};

/// What the environment says. Both overrides go into the stored settings.
pub(crate) struct CompanionConfig {
    pub(crate) token: Option<String>,
    pub(crate) enabled_override: Option<bool>,
    pub(crate) port_override: Option<u16>,
}

impl CompanionConfig {
    pub(crate) fn read(env: &Env) -> Self {
        let port = env.parsed::<NonZeroU16>("PRESENTER_COMPANION_PORT");
        Self {
            // As it stands: an empty token still refuses a client that sends one.
            token: env.raw("PRESENTER_COMPANION_TOKEN").map(str::to_string),
            enabled_override: env.flag("PRESENTER_COMPANION_ENABLED"),
            port_override: port.map(NonZeroU16::get),
        }
    }
}

/// Owns the Companion integration's runtime state.
///
/// `Clone` shares the atomics and the server handle (all `Arc`-backed),
/// matching the previous inline semantics on `AppState`.
#[derive(Clone)]
pub(crate) struct CompanionManager {
    /// Optional shared auth token for the Companion websocket.
    pub(crate) token: Option<String>,
    /// Runtime feature flag — hot-swappable via settings.
    pub(crate) enabled: Arc<AtomicBool>,
    /// Runtime listen port — hot-swappable via settings.
    pub(crate) port: Arc<AtomicU16>,
    /// The running websocket server handle manager.
    pub(crate) server: CompanionServerManager,
}

impl CompanionManager {
    /// What the environment says; [`Self::restore`] adds what is stored.
    pub(crate) fn new(config: &CompanionConfig) -> Self {
        let enabled = config.enabled_override.unwrap_or(false);
        let port = config.port_override.unwrap_or(DEFAULT_COMPANION_PORT);
        Self {
            token: config.token.clone(),
            enabled: Arc::new(AtomicBool::new(enabled)),
            port: Arc::new(AtomicU16::new(port)),
            server: CompanionServerManager::default(),
        }
    }

    /// The stored settings, and over them what the environment says, which is
    /// stored too.
    pub(crate) async fn restore(
        &self,
        repo: &Repository,
        config: &CompanionConfig,
    ) -> anyhow::Result<()> {
        let enabled = match config.enabled_override {
            Some(enabled) => {
                repo.set_app_setting(COMPANION_FEATURE_KEY, if enabled { "1" } else { "0" })
                    .await?;
                enabled
            }
            None => repo
                .get_app_setting(COMPANION_FEATURE_KEY)
                .await?
                .and_then(|value| parse_bool_flag(&value))
                .unwrap_or(false),
        };

        let stored_port = repo.get_app_setting(COMPANION_PORT_KEY).await?;
        let stored_port = stored_port
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|port| *port >= 1);
        let port = config.port_override.or(stored_port);
        let port = port.unwrap_or(DEFAULT_COMPANION_PORT);
        if config.port_override.is_some() || stored_port.is_none() {
            repo.set_app_setting(COMPANION_PORT_KEY, &port.to_string())
                .await?;
        }

        self.enabled.store(enabled, Ordering::SeqCst);
        self.port.store(port, Ordering::SeqCst);
        Ok(())
    }
}
