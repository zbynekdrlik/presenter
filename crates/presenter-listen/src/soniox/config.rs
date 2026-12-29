//! The Soniox env settings (#852 C3-3, plan Decision 1), read once at
//! startup: the key ([`Given`]; none = "Chýba kľúč"),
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

use crate::Given;
use presenter_kit::{Account, Env};

use super::wire::{config_message, SonioxConfig, DEFAULT_MODEL, DEFAULT_URL};

const MODEL_VAR: &str = "PRESENTER_LISTEN_SONIOX_MODEL";
const URL_VAR: &str = "PRESENTER_LISTEN_SONIOX_URL";
const ENDPOINT_DELAY_VAR: &str = "PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS";
const TRANSLATION_VAR: &str = "PRESENTER_LISTEN_SONIOX_TRANSLATION";

#[derive(Clone, PartialEq, Eq)]
pub struct SonioxEnv {
    pub url: String,
    pub account: Option<Account>,
    pub model: String,
    pub endpoint_delay_ms: Option<u32>,
    /// The one-way translation into Slovak is asked for (#852).
    pub translate: bool,
}

impl SonioxEnv {
    pub(crate) fn read(env: &Env, given: &Given) -> Self {
        Self {
            url: env.text_or(URL_VAR, DEFAULT_URL),
            account: given.soniox.clone(),
            model: env.text_or(MODEL_VAR, DEFAULT_MODEL),
            endpoint_delay_ms: env.parsed(ENDPOINT_DELAY_VAR),
            translate: env.flag(TRANSLATION_VAR).unwrap_or(true),
        }
    }

    pub fn key(&self) -> Option<&str> {
        self.account.as_ref().map(|account| account.key.0.as_str())
    }

    /// The start message of a connection: the one the sessions and the
    /// provider check (#852 C7a) both send, each under its own name.
    pub fn start_message(&self, purpose: &str, context: ContextTerms) -> String {
        let account = self.account.as_ref();
        config_message(&SonioxConfig {
            call_name: account.map(|account| account.call_name(purpose)),
            model: self.model.clone(),
            context,
            endpoint_delay_ms: self.endpoint_delay_ms,
            translate: self.translate,
        })
    }
}

impl std::fmt::Debug for SonioxEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = if self.account.is_some() {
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
