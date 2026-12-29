//! The AI provider: an address that speaks OpenAI's chat completions (both
//! churches use OpenRouter). Every call goes through [`Ai`], so what it cost,
//! how long it took and how it ended are kept whoever asks. What is asked and
//! what the answer means is the caller's. Soniox, whom the listening, the reading
//! aloud and the talks ask by themselves, tells its prices in [`SonioxLog`].

mod ask;
mod call;
mod health;
mod provider;
mod record;
mod redact;
mod soniox_log;
mod status;
#[cfg(test)]
mod tests;
pub mod told;

pub use ask::{Answer, Cited, Question, WebSearch};
pub use call::{
    AiError, Choice, Completion, Limits, Refusal, Reply, ReplyMessage, ToolCall, ToolFunction,
    Usage,
};
pub use health::{Health, HealthCache};
pub use provider::{Provider, ProviderConfig};
pub use record::{CallRecord, Paid, SpendBook};
pub use soniox_log::{Charged, SonioxLog};
pub use status::Status;

use std::sync::Arc;

use async_trait::async_trait;

/// The provider as it is set up now, and where its calls are remembered.
#[derive(Clone)]
pub struct Ai {
    provider: Provider,
    record: Arc<CallRecord>,
    purpose: Option<&'static str>,
}

impl Ai {
    pub fn new(provider: Provider, record: Arc<CallRecord>) -> Self {
        Self {
            provider,
            record,
            purpose: None,
        }
    }

    /// Its calls are for `purpose`, whatever they ask.
    pub fn only_for(mut self, purpose: &'static str) -> Self {
        self.purpose = Some(purpose);
        self
    }

    pub fn model(&self) -> &str {
        &self.provider.model
    }
}

/// The AI as it is set up at this moment. The owner changes the setting while
/// the server runs, so what asks now and then holds this and never an [`Ai`].
// See `SpendBook`.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait AiInUse: Send + Sync {
    async fn now(&self) -> anyhow::Result<Ai>;
}
