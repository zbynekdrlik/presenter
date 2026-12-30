//! The AI of this server: the provider as it is set up now, and the book its
//! paid calls are written in (#1137).

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Local;
use presenter_ai::{
    Ai, AiInUse, CallRecord, HealthCache, Paid, Provider, ProviderConfig, SpendBook,
};
use presenter_api::assistant::AiSettingsChange;
use presenter_persistence::{AiCall, AiSpend, Repository, SettingsAuditSource};

use super::{AiSettings, AI_SETTINGS};
use crate::state::AppState;

pub(crate) struct AiService {
    repository: Repository,
    environment: ProviderConfig,
    calls: Arc<CallRecord>,
    pub(crate) health: Arc<HealthCache>,
}

impl AiService {
    pub(crate) fn new(repository: Repository, environment: ProviderConfig) -> Self {
        let book = Arc::new(PaidCalls(repository.clone()));
        Self {
            repository,
            environment,
            calls: Arc::new(CallRecord::kept_in(book)),
            health: Arc::default(),
        }
    }

    /// What the settings page keeps.
    pub(crate) async fn stored(&self) -> anyhow::Result<AiSettings> {
        let stored = self.repository.setting(&AI_SETTINGS).await?;
        Ok(stored.unwrap_or_else(|| Provider::default().into()))
    }

    /// What `ask` does not name stays; an empty key takes the key away. The next
    /// question of the chat goes by it.
    pub(crate) async fn change(&self, ask: AiSettingsChange, actor: &str) -> anyhow::Result<()> {
        let mut settings = self.stored().await?;
        if let Some(address) = ask.api_url {
            settings.api_url = address;
        }
        if let Some(key) = ask.api_key {
            settings.api_key = Some(key).filter(|key| !key.is_empty());
        }
        if let Some(model) = ask.model {
            settings.model = model;
        }
        let by = SettingsAuditSource::HttpSetter;
        let settings = self
            .repository
            .change_setting(&AI_SETTINGS, &settings, by, actor, || ());
        settings.await
    }

    /// By month and purpose, from the month `since` (`YYYY-MM`).
    pub(crate) async fn spent_since(&self, since: &str) -> anyhow::Result<Vec<AiSpend>> {
        self.repository.ai_spend(since).await
    }
}

#[async_trait]
impl AiInUse for AiService {
    /// The environment wins here and only here: what is stored or shown is
    /// [`Self::stored`], so that a save on the settings page never writes the
    /// environment's address or key down (#679).
    async fn now(&self) -> anyhow::Result<Ai> {
        let stored = Provider::from(self.stored().await?);
        let provider = self.environment.over(stored);
        Ok(Ai::new(provider, Arc::clone(&self.calls)))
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
            provider_id: None,
        };
        self.0.add_ai_calls(&[call]).await?;
        Ok(())
    }
}

impl AppState {
    /// Who is asked now.
    pub(crate) async fn ai(&self) -> anyhow::Result<Ai> {
        self.ai_service().now().await
    }
}
