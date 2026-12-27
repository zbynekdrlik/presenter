//! The AI's settings from the environment. The deploy writes the address, the
//! key and the model (`/etc/presenter/ai.env`), so they win over the ones
//! stored on the settings page; an empty one leaves the stored one.

use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::time::Duration;

use super::agent_guard::DEFAULT_TURN_BUDGET_SECS;
use super::client::DEFAULT_MAX_TOKENS;
use super::context_budget::DEFAULT_CONTEXT_BUDGET_BYTES;
use super::{AiSettings, DEFAULT_AI_API_URL, DEFAULT_AI_MODEL};
use crate::config::Env;

/// A conversation left untouched between services must not keep growing toward
/// its next question.
const DEFAULT_IDLE_CLEAR_MINUTES: u64 = 30;

/// It has no `Debug`, because it holds the key.
#[derive(Clone)]
pub struct AiConfig {
    api_url: Option<String>,
    api_key: Option<String>,
    model: Option<String>,
    pub(crate) context_budget_bytes: usize,
    /// The cap of the provider's reply.
    pub max_tokens: u32,
    /// How long one turn of the agent may take.
    pub(crate) turn_budget: Duration,
    /// How long a conversation rests before its next question starts it anew.
    pub(crate) idle_clear: Duration,
    pub(crate) spend: SpendConfig,
}

/// Which server this is and where the development one answers.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpendConfig {
    pub(crate) site: Option<String>,
    pub(crate) development_url: Option<String>,
}

impl AiConfig {
    /// A limit of zero would switch the AI off, so it counts as not set.
    pub(crate) fn read(env: &Env) -> Self {
        let context_budget = env.parsed("PRESENTER_AI_CONTEXT_BUDGET_BYTES");
        let max_tokens = env.parsed("PRESENTER_AI_MAX_TOKENS");
        let turn_secs = env.parsed("PRESENTER_AI_TURN_BUDGET_SECS");
        let idle_minutes = env.parsed("PRESENTER_AI_IDLE_CLEAR_MINUTES");
        let idle_minutes = idle_minutes.map_or(DEFAULT_IDLE_CLEAR_MINUTES, NonZeroU64::get);
        Self {
            api_url: env.text("PRESENTER_AI_API_URL"),
            api_key: env.text("PRESENTER_AI_API_KEY"),
            model: env.text("PRESENTER_AI_MODEL"),
            context_budget_bytes: context_budget
                .map_or(DEFAULT_CONTEXT_BUDGET_BYTES, NonZeroUsize::get),
            max_tokens: max_tokens.map_or(DEFAULT_MAX_TOKENS, NonZeroU32::get),
            turn_budget: Duration::from_secs(
                turn_secs.map_or(DEFAULT_TURN_BUDGET_SECS, NonZeroU64::get),
            ),
            idle_clear: Duration::from_secs(idle_minutes.saturating_mul(60)),
            spend: SpendConfig::read(env),
        }
    }

    /// The settings while nothing is stored.
    pub(crate) fn settings(&self) -> AiSettings {
        let mut settings = AiSettings {
            api_url: DEFAULT_AI_API_URL.to_string(),
            api_key: None,
            model: DEFAULT_AI_MODEL.to_string(),
            system_prompt_extra: None,
            spend: None,
        };
        self.put_over(&mut settings);
        settings
    }

    /// For a call to the provider only: settings that will be stored or shown
    /// for editing must stay as they are stored.
    pub(crate) fn put_over(&self, settings: &mut AiSettings) {
        if let Some(url) = &self.api_url {
            settings.api_url.clone_from(url);
        }
        if self.api_key.is_some() {
            settings.api_key.clone_from(&self.api_key);
        }
        if let Some(model) = &self.model {
            settings.model.clone_from(model);
        }
    }
}

impl SpendConfig {
    pub(crate) fn read(env: &Env) -> Self {
        Self {
            site: env.text("PRESENTER_SITE"),
            development_url: env.text("PRESENTER_AI_SPEND_DEV_URL"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(variables: &[(&str, &str)]) -> AiConfig {
        AiConfig::read(&Env::of(variables))
    }

    /// The row the churches' databases hold: the old bundled proxy.
    fn stored() -> AiSettings {
        AiSettings {
            api_url: "http://127.0.0.1:18787/v1".to_string(),
            api_key: Some("stored-key".to_string()),
            model: "claude-opus-4-6".to_string(),
            system_prompt_extra: None,
            spend: None,
        }
    }

    fn put_over_stored(variables: &[(&str, &str)]) -> (String, Option<String>, String) {
        let mut settings = stored();
        read(variables).put_over(&mut settings);
        (settings.api_url, settings.api_key, settings.model)
    }

    #[test]
    fn the_address_wins_over_the_stored_one() {
        let url = "https://openrouter.ai/api/v1";
        assert_eq!(
            put_over_stored(&[("PRESENTER_AI_API_URL", url)]),
            (url.to_string(), stored().api_key, stored().model)
        );
    }

    #[test]
    fn the_key_and_the_model_win_over_the_stored_ones() {
        assert_eq!(
            put_over_stored(&[
                ("PRESENTER_AI_API_KEY", "sk-or-secret"),
                ("PRESENTER_AI_MODEL", "google/gemini-3.8-flash"),
            ]),
            (
                stored().api_url,
                Some("sk-or-secret".to_string()),
                "google/gemini-3.8-flash".to_string()
            )
        );
    }

    #[test]
    fn a_missing_or_an_empty_value_leaves_the_stored_one() {
        let kept = (stored().api_url, stored().api_key, stored().model);
        assert_eq!(put_over_stored(&[]), kept);
        let empty = [
            ("PRESENTER_AI_API_URL", ""),
            ("PRESENTER_AI_API_KEY", ""),
            ("PRESENTER_AI_MODEL", ""),
        ];
        assert_eq!(put_over_stored(&empty), kept);
    }

    #[test]
    fn with_nothing_stored_the_environment_wins_over_the_defaults() {
        let settings = read(&[]).settings();
        assert_eq!(settings.api_url, "https://openrouter.ai/api/v1");
        assert_eq!(settings.api_key, None);
        assert_eq!(settings.model, "google/gemini-3.8-flash");
        let settings = read(&[
            ("PRESENTER_AI_API_URL", "http://127.0.0.1:1/v1"),
            ("PRESENTER_AI_API_KEY", "k"),
            ("PRESENTER_AI_MODEL", "m"),
        ])
        .settings();
        assert_eq!(settings.api_url, "http://127.0.0.1:1/v1");
        assert_eq!(settings.api_key.as_deref(), Some("k"));
        assert_eq!(settings.model, "m");
    }

    #[test]
    fn a_limit_is_a_number_above_zero_or_its_default() {
        let limits = |value: &str| {
            let config = read(&[
                ("PRESENTER_AI_CONTEXT_BUDGET_BYTES", value),
                ("PRESENTER_AI_MAX_TOKENS", value),
                ("PRESENTER_AI_TURN_BUDGET_SECS", value),
                ("PRESENTER_AI_IDLE_CLEAR_MINUTES", value),
            ]);
            (
                config.context_budget_bytes,
                config.max_tokens,
                config.turn_budget.as_secs(),
                config.idle_clear.as_secs(),
            )
        };
        for no_limit in ["", "0", "not-a-number"] {
            assert_eq!(limits(no_limit), (300_000, 8192, 90, 1800), "{no_limit}");
        }
        assert_eq!(limits(" 45 "), (45, 45, 45, 45 * 60));
    }

    #[test]
    fn an_absurd_idle_time_does_not_overflow() {
        let minutes = u64::MAX.to_string();
        let config = read(&[("PRESENTER_AI_IDLE_CLEAR_MINUTES", &minutes)]);
        assert_eq!(config.idle_clear, Duration::from_secs(u64::MAX));
    }
}
