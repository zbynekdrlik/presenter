//! The AI's settings from the environment.

use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::time::Duration;

use super::agent_guard::DEFAULT_TURN_BUDGET_SECS;
use super::context_budget::DEFAULT_CONTEXT_BUDGET_BYTES;
use crate::config::Shared;
use presenter_ai::ProviderConfig;
use presenter_kit::{Env, Peer};

/// The cap of one reply, so that none can fill the conversation (#665).
const DEFAULT_MAX_TOKENS: u32 = 8192;

/// A conversation left untouched between services must not keep growing toward
/// its next question.
const DEFAULT_IDLE_CLEAR_MINUTES: u64 = 30;

#[derive(Debug, Clone)]
pub struct AiConfig {
    pub(crate) provider: ProviderConfig,
    pub(crate) context_budget_bytes: usize,
    /// The cap of the provider's reply.
    pub max_tokens: u32,
    /// How long one turn of the agent may take.
    pub(crate) turn_budget: Duration,
    /// How long a conversation rests before its next question starts it anew.
    pub(crate) idle_clear: Duration,
    pub(crate) spend: SpendConfig,
}

/// The site name of the development server.
const DEVELOPMENT: &str = "DEV";

/// Which server this is and who else is asked what it spent.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpendConfig {
    pub(crate) site: Option<String>,
    pub(crate) other_hall: Option<Peer>,
    pub(crate) development: Option<Peer>,
}

impl AiConfig {
    /// A limit of zero would switch the AI off, so it counts as not set.
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        let context_budget = env.parsed("PRESENTER_AI_CONTEXT_BUDGET_BYTES");
        let max_tokens = env.parsed("PRESENTER_AI_MAX_TOKENS");
        let turn_secs = env.parsed("PRESENTER_AI_TURN_BUDGET_SECS");
        let idle_minutes = env.parsed("PRESENTER_AI_IDLE_CLEAR_MINUTES");
        let idle_minutes = idle_minutes.map_or(DEFAULT_IDLE_CLEAR_MINUTES, NonZeroU64::get);
        Self {
            provider: ProviderConfig::read(env),
            context_budget_bytes: context_budget
                .map_or(DEFAULT_CONTEXT_BUDGET_BYTES, NonZeroUsize::get),
            max_tokens: max_tokens.map_or(DEFAULT_MAX_TOKENS, NonZeroU32::get),
            turn_budget: Duration::from_secs(
                turn_secs.map_or(DEFAULT_TURN_BUDGET_SECS, NonZeroU64::get),
            ),
            idle_clear: Duration::from_secs(idle_minutes.saturating_mul(60)),
            spend: SpendConfig::read(env, shared),
        }
    }
}

impl SpendConfig {
    pub(crate) fn read(env: &Env, shared: &Shared) -> Self {
        let development = env.text("PRESENTER_AI_SPEND_DEV_URL");
        Self {
            site: env.text("PRESENTER_SITE"),
            other_hall: shared.peer(),
            development: development.as_deref().and_then(Peer::at),
        }
    }

    /// Its database is SNV's at every deploy, so the ledger there is not its own.
    pub(crate) fn is_development(&self) -> bool {
        self.site.as_deref() == Some(DEVELOPMENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(variables: &[(&str, &str)]) -> AiConfig {
        let env = Env::of(variables);
        AiConfig::read(&env, &Shared::read(&env))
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
