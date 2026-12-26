//! Where the price of every answered call goes (#1137). The settings a call
//! gets from `resolve_effective_settings` carry the log, so a new caller is
//! counted without doing anything.

use chrono::Local;
use presenter_persistence::{AiCall, Repository};

/// The purpose of the call a deploy makes to check the AI.
pub(crate) const DEPLOY_CHECK: &str = "deploy_check";

#[derive(Clone)]
pub struct SpendLog {
    repository: Repository,
    /// Overrides what the call itself says it is for.
    purpose: Option<&'static str>,
}

impl std::fmt::Debug for SpendLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpendLog")
            .field("purpose", &self.purpose)
            .finish_non_exhaustive()
    }
}

/// What the provider said about one answered call.
pub(crate) struct Charged<'a> {
    pub(crate) purpose: String,
    pub(crate) model: &'a str,
    pub(crate) prompt_tokens: Option<u32>,
    pub(crate) completion_tokens: Option<u32>,
    pub(crate) cost_usd: Option<f64>,
}

impl SpendLog {
    pub(crate) fn new(repository: Repository) -> Self {
        Self {
            repository,
            purpose: None,
        }
    }

    pub(crate) fn only_for(mut self, purpose: &'static str) -> Self {
        self.purpose = Some(purpose);
        self
    }

    /// Keeps the call. A row that cannot be written never fails the answer
    /// that was paid for.
    pub(crate) async fn keep(&self, charged: Charged<'_>) {
        let call = AiCall {
            at: Local::now().to_rfc3339(),
            purpose: self.purpose.map_or(charged.purpose, str::to_string),
            model: charged.model.to_string(),
            prompt_tokens: charged.prompt_tokens.map(i64::from),
            completion_tokens: charged.completion_tokens.map(i64::from),
            cost_usd: charged.cost_usd,
        };
        if let Err(err) = self.repository.add_ai_call(&call).await {
            tracing::warn!(target: "presenter::ai::spend", ?err, purpose = %call.purpose, "AI call not stored");
        }
    }
}
