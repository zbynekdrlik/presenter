use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAction {
    pub tool: String,
    pub result_preview: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettingsResponse {
    pub api_url: String,
    pub api_key_set: bool,
    pub model: String,
    pub system_prompt_extra: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAiSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_prompt_extra: Option<String>,
}

/// Permissive fallback for the `#[serde(default = "default_true")]`
/// `model_valid` field so an OLDER server payload (before the field existed)
/// still deserializes cleanly — the #600 lesson.
fn default_true() -> bool {
    true
}

/// Backend-agnostic `/ai/status` response (#762 removed the bundled proxy +
/// Claude OAuth, so there is no `proxy` object and no `requiresClaudeAuth`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatusResponse {
    pub connected: bool,
    pub error: Option<String>,
    /// Whether the CONFIGURED model is present in the backend's model catalog
    /// (#661) — mirrors the server's `StatusResponse::model_valid`.
    #[serde(default = "default_true")]
    pub model_valid: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationMessage {
    pub role: String,
    pub content: String,
    pub actions: Vec<ToolAction>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationResponse {
    pub messages: Vec<ConversationMessage>,
}

/// SSE progress event from the streaming chat endpoint.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ProgressEvent {
    ToolStart {
        tool: String,
    },
    ToolDone {
        tool: String,
        preview: String,
    },
    Response {
        response: String,
        actions: Vec<ToolAction>,
    },
    Error {
        message: String,
    },
}

use super::ApiError;

pub async fn get_settings() -> Result<AiSettingsResponse, ApiError> {
    super::get_json("/ai/settings").await
}

pub async fn update_settings(settings: &UpdateAiSettings) -> Result<(), ApiError> {
    super::put_no_content("/ai/settings", settings).await
}

pub async fn clear_conversation() -> Result<(), ApiError> {
    let body = serde_json::json!({ "conversationId": conversation_id() });
    super::post_no_content("/ai/clear", &body).await
}

pub async fn check_status() -> Result<AiStatusResponse, ApiError> {
    super::get_json("/ai/status").await
}

pub async fn get_conversation() -> Result<ConversationResponse, ApiError> {
    // The id is `[A-Za-z0-9_-]` only (`is_conversation_id`): nothing to encode.
    super::get_json(&format!(
        "/ai/conversation?conversationId={}",
        conversation_id()
    ))
    .await
}

/// `localStorage` key of this browser's AI conversation id (#1076).
const CONVERSATION_KEY: &str = "aiConversationId";

thread_local! {
    /// The id used when the browser cannot store one (private mode, blocked
    /// site data): one conversation per page load.
    static PAGE_CONVERSATION_ID: String = uuid::Uuid::new_v4().to_string();
}

/// This browser's AI conversation id (#1076): every browser has its OWN
/// conversation on the server, so two people preparing presentations at the
/// same time never see — or change — each other's turns. Kept in
/// `localStorage` (a reload keeps the history); storage access never throws
/// (`state::session`), and without storage the id lives as long as the page.
pub fn conversation_id() -> String {
    if let Some(id) = crate::state::session::get_persistent(CONVERSATION_KEY) {
        if is_conversation_id(&id) {
            return id;
        }
    }
    let id = PAGE_CONVERSATION_ID.with(Clone::clone);
    crate::state::session::set_persistent(CONVERSATION_KEY, &id);
    id
}

/// The server's rule for an id: 8–64 characters of `[A-Za-z0-9_-]`.
fn is_conversation_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::is_conversation_id;

    #[test]
    fn a_uuid_is_a_conversation_id_and_junk_is_not() {
        assert!(is_conversation_id("0f8e9a2c-4b1d-4e7f-9a3b-1c2d3e4f5a6b"));
        assert!(!is_conversation_id("short"));
        assert!(!is_conversation_id("has space1"));
        assert!(!is_conversation_id(&"a".repeat(65)));
    }
}

/// The calls of one purpose in one month (#1137).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiSpendRow {
    /// `YYYY-MM`.
    pub month: String,
    pub purpose: String,
    pub calls: i64,
    pub usd: f64,
}

/// One server's spending.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSiteSpend {
    pub site: Option<String>,
    pub rows: Vec<AiSpendRow>,
    /// The month's sum of the development's key.
    pub key_month_usd: Option<f64>,
}

/// `GET /ai/spend`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiSpendOverview {
    pub here: AiSiteSpend,
    pub other: Option<AiSiteSpend>,
    pub development: Option<AiSiteSpend>,
}

pub async fn get_spend() -> Result<AiSpendOverview, ApiError> {
    super::get_json("/ai/spend").await
}
