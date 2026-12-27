// `agent`, `bible_validator` and `tools` are `pub`: the #680 `ai_eval` binary (a
// crate root of its own) drives the real loop, tools and validator.
pub mod agent;
pub(crate) mod agent_guard;
pub mod bible_validator;
pub mod config;
pub(crate) mod context_budget;
pub(crate) mod conversations;
pub(crate) mod question;
pub(crate) mod service;
pub(crate) mod tool_defs;
pub mod tools;

#[cfg(test)]
mod agent_budget_tests;
#[cfg(test)]
mod agent_usage_tests;
#[cfg(test)]
pub(crate) mod test_support;

use presenter_ai::{AiError, Provider};
use presenter_persistence::StoredSetting;
use serde::{Deserialize, Serialize};

/// The audit says who changed what and when, and must not be a second place the
/// API key could leak from: it shows only whether a key is set, as
/// `GET /ai/settings` does.
pub(crate) const AI_SETTINGS: StoredSetting<AiSettings> = StoredSetting::json("ai-settings")
    .audited_as(|settings| {
        serde_json::json!({
            "apiUrl": settings.api_url,
            "apiKeySet": settings.api_key.as_ref().is_some_and(|key| !key.is_empty()),
            "model": settings.model,
            "systemPromptExtra": settings.system_prompt_extra,
        })
    });

/// What the settings page keeps, as it is stored. Who is really asked says
/// `AppState::ai`: the environment wins over this row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub api_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    pub model: String,
    #[serde(default)]
    pub system_prompt_extra: Option<String>,
}

impl From<Provider> for AiSettings {
    fn from(provider: Provider) -> Self {
        Self {
            api_url: provider.address,
            api_key: provider.key.map(|key| key.0),
            model: provider.model,
            system_prompt_extra: None,
        }
    }
}

impl From<AiSettings> for Provider {
    fn from(stored: AiSettings) -> Self {
        Self::new(stored.api_url, stored.api_key, stored.model)
    }
}

/// A single message in the OpenAI chat format.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: String,
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCallMessage>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Human-readable summary of a tool result. Only set on role="tool"
    /// messages. This field is in-memory / internal state only and is
    /// NEVER sent to the LLM. The wire format built in `agent.rs` explicitly
    /// reads only the 5 other fields, so adding fields here cannot leak.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ToolCallMessage {
    pub id: String,
    #[serde(rename = "type")]
    pub call_type: String,
    pub function: ToolCallFunction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallFunction {
    pub name: String,
    pub arguments: String,
}

/// What a reader is told when the AI account is empty: trying again cannot
/// help (#1133).
pub(crate) const OUT_OF_CREDIT: &str =
    "Na účte AI došiel kredit. Nové texty sa vytvoria až po jeho dobití, uložené fungujú ďalej.";

/// What the operator reads when a chat turn fails. A conversation that is too
/// long has its own advice in the error (#665).
pub(crate) fn told_to_operator(err: &anyhow::Error) -> String {
    match err.downcast_ref::<AiError>() {
        Some(AiError::OutOfCredit { .. }) => OUT_OF_CREDIT.to_string(),
        Some(err) => err.to_string(),
        None => err.to_string(),
    }
}
