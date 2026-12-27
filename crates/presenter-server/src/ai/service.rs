//! The AI of this server: the provider as it is set up now, and the book its
//! paid calls are written in (#1137).

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Local;
use presenter_ai::{Ai, CallRecord, HealthCache, Paid, Provider, SpendBook};
use presenter_persistence::{AiCall, Repository};

use super::{AiSettings, AI_SETTINGS};
use crate::state::AppState;

/// What lasts between the calls.
#[derive(Clone)]
pub(crate) struct AiService {
    pub(crate) calls: Arc<CallRecord>,
    pub(crate) health: Arc<HealthCache>,
}

impl AiService {
    pub(crate) fn new(repository: Repository) -> Self {
        Self {
            calls: Arc::new(CallRecord::kept_in(Arc::new(PaidCalls(repository)))),
            health: Arc::default(),
        }
    }
}

struct PaidCalls(Repository);

#[async_trait]
impl SpendBook for PaidCalls {
    async fn keep(&self, paid: Paid) -> anyhow::Result<()> {
        let call = AiCall {
            at: Local::now().to_rfc3339(),
            purpose: paid.purpose,
            model: paid.model,
            prompt_tokens: paid.prompt_tokens.map(i64::from),
            completion_tokens: paid.completion_tokens.map(i64::from),
            cost_usd: paid.cost_usd,
        };
        Ok(self.0.add_ai_call(&call).await?)
    }
}

impl AppState {
    /// Who is asked now. The environment wins here and only here: what is
    /// stored or shown is `stored_ai_settings`, so that a save on the settings
    /// page never writes the environment's address or key down (#679).
    pub(crate) async fn ai(&self) -> anyhow::Result<Ai> {
        let stored = Provider::from(self.stored_ai_settings().await?);
        let provider = self.ai_config().provider.over(stored);
        Ok(Ai::new(provider, Arc::clone(&self.ai_service().calls)))
    }

    pub(crate) async fn stored_ai_settings(&self) -> anyhow::Result<AiSettings> {
        let stored = self.repository().setting(&AI_SETTINGS).await?;
        Ok(stored.unwrap_or_else(|| Provider::default().into()))
    }
}
