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

use super::wire::{config_message, SonioxConfig, DEFAULT_MODEL, DEFAULT_URL};

pub const KEY_VAR: &str = "PRESENTER_LISTEN_SONIOX_API_KEY";
pub const MODEL_VAR: &str = "PRESENTER_LISTEN_SONIOX_MODEL";
pub const URL_VAR: &str = "PRESENTER_LISTEN_SONIOX_URL";
pub const ENDPOINT_DELAY_VAR: &str = "PRESENTER_LISTEN_SONIOX_ENDPOINT_DELAY_MS";
pub const TRANSLATION_VAR: &str = "PRESENTER_LISTEN_SONIOX_TRANSLATION";

#[derive(Clone, PartialEq, Eq)]
pub struct SonioxEnv {
    pub url: String,
    pub key: Option<String>,
    pub model: String,
    pub endpoint_delay_ms: Option<u32>,
    /// The one-way translation into Slovak is asked for (#852).
    pub translate: bool,
}

/// `PRESENTER_LISTEN_SONIOX_TRANSLATION`: unset = on; `off` / `0` / `false` /
/// `no` (any case) = off; `on` / `1` / `true` / `yes` = on; anything else = on
/// with a WARN.
fn translation_on(value: Option<&str>) -> bool {
    let Some(value) = value else {
        return true;
    };
    match value.to_ascii_lowercase().as_str() {
        "off" | "0" | "false" | "no" => false,
        "on" | "1" | "true" | "yes" => true,
        _ => {
            tracing::warn!(
                target: "presenter::listen::asr",
                variable = TRANSLATION_VAR,
                value,
                "not on / off, the translation stays on"
            );
            true
        }
    }
}

impl SonioxEnv {
    pub fn from_env() -> Self {
        Self::from_vars(|name| std::env::var(name).ok())
    }

    /// The settings from a variable lookup (the process env in production).
    /// An endpoint delay that is not a whole number is ignored with a WARN
    /// (endpoint detection stays off).
    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> Self {
        let read = |name: &str| {
            get(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let endpoint_delay_ms = read(ENDPOINT_DELAY_VAR).and_then(|value| {
            let parsed = value.parse::<u32>().ok();
            if parsed.is_none() {
                tracing::warn!(
                    target: "presenter::listen::asr",
                    variable = ENDPOINT_DELAY_VAR,
                    value = value.as_str(),
                    "not a whole number of ms, endpoint detection stays off"
                );
            }
            parsed
        });
        Self {
            url: read(URL_VAR).unwrap_or_else(|| DEFAULT_URL.to_string()),
            key: read(KEY_VAR),
            model: read(MODEL_VAR).unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            endpoint_delay_ms,
            translate: translation_on(read(TRANSLATION_VAR).as_deref()),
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
