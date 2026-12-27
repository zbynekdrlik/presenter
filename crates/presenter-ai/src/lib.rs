//! The AI provider: an address that speaks OpenAI's chat completions (both
//! churches use OpenRouter). Every call goes through [`Ai`], so what it cost,
//! how long it took and how it ended are kept whoever asks. What is asked and
//! what the answer means is the caller's.

mod ask;
mod call;
mod health;
mod provider;
mod record;
mod redact;
mod status;
#[cfg(test)]
mod tests;

pub use ask::{Answer, Cited, Question, WebSearch};
pub use call::{
    AiError, Choice, Completion, Limits, Refusal, Reply, ReplyMessage, ToolCall, ToolFunction,
    Usage,
};
pub use health::{Health, HealthCache};
pub use provider::{Provider, ProviderConfig};
pub use record::{CallRecord, Paid, SpendBook};
pub use status::Status;

use std::sync::Arc;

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
