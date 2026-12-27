//! The Soniox env settings (#852 C3-3, plan Decision 1), read once at
//! startup: `PRESENTER_LISTEN_SONIOX_API_KEY` (unset = "Chýba kľúč"),
//! `PRESENTER_LISTEN_SONIOX_MODEL` (default [`DEFAULT_MODEL`]),
//! `PRESENTER_LISTEN_SONIOX_URL` (default [`DEFAULT_URL`]; tests point it at
//! a mock, `ws://` allowed) and `PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS`
//! (unset = endpoint detection off, the measured config; any whole number,
//! 0 included, turns it on, clamped to 500–3000 ms) and
//! `PRESENTER_LISTEN_SONIOX_TRANSLATION` (#852: the one-way translation into
//! Slovak in the same stream, ON unless `off` / `0` / `false` / `no`; an
//! unknown value keeps it on with a WARN — it can be switched off when it
//! costs too much). An empty or whitespace-only value counts as unset.
//! `Debug` never prints the key.

use presenter_core::listen::context::ContextTerms;

use crate::config::{Env, Shared};

use super::wire::{config_message, SonioxConfig, DEFAULT_MODEL, DEFAULT_URL};

const MODEL_VAR: &str = "PRESENTER_LISTEN_SONIOX_MODEL";
const URL_VAR: &str = "PRESENTER_LISTEN_SONIOX_URL";
const ENDPOINT_DELAY_VAR: &str = "PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS";
const TRANSLATION_VAR: &str = "PRESENTER_LISTEN_SONIOX_TRANSLATION";

#[derive(Clone, PartialEq, Eq)]
pub struct SonioxEnv {
    pub url: String,
    pub key: Option<String>,
    pub model: String,
    pub endpoint_delay_ms: Option<u32>,
    /// The one-way translation into Slovak is asked for (#852).
    pub translate: bool,
}

impl SonioxEnv {
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        Self {
            url: env.text(URL_VAR).unwrap_or_else(|| DEFAULT_URL.to_string()),
            key: shared.soniox_key.as_ref().map(|key| key.0.clone()),
            model: env
                .text(MODEL_VAR)
                .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            endpoint_delay_ms: env.parsed(ENDPOINT_DELAY_VAR),
            translate: env.flag(TRANSLATION_VAR).unwrap_or(true),
        }
    }

    /// The start message of a connection: the one the sessions and the
    /// provider check (#852 C7a) both send.
    pub fn start_message(&self, context: ContextTerms) -> String {
        config_message(&SonioxConfig {
            model: self.model.clone(),
            context,
            endpoint_delay_ms: self.endpoint_delay_ms,
            translate: self.translate,
        })
    }
}

impl std::fmt::Debug for SonioxEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = if self.key.is_some() {
            "<set>"
        } else {
            "<unset>"
        };
        f.debug_struct("SonioxEnv")
            .field("url", &self.url)
            .field("key", &key)
            .field("model", &self.model)
            .field("endpoint_delay_ms", &self.endpoint_delay_ms)
            .field("translate", &self.translate)
            .finish()
    }
}

#[cfg(test)]
mod tests;
