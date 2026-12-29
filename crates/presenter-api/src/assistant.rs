//! The AI assistant: its chat, its settings, whether it answers and what the AI
//! of the whole house costs.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

crate::endpoints! {
    /// The answer is a stream (`text/event-stream`): the data of every event is
    /// one [`Step`], the last one `Response` or `Error`.
    Say = Post "/ai/chat" (ask: Said) => Step;
    /// Empty for a conversation the server does not have (new, or long unused).
    ReadConversation = Get "/ai/conversation" (ask: WhichConversation) => Conversation;
    ClearConversation = Post "/ai/clear" (ask: WhichConversation);
    ReadAiSettings = Get "/ai/settings" () => AiSettings;
    ChangeAiSettings = Put "/ai/settings" (ask: AiSettingsChange);
    ReadAiStatus = Get "/ai/status" () => AiStatus;
    /// With `?own=1` the answer is one [`SiteSpend`], of the asked server alone:
    /// what the servers ask each other.
    ReadSpend = Get "/ai/spend" () => Spend;
}

/// 8–64 characters of `[A-Za-z0-9_-]`. Every browser has its own conversation
/// (#1076): two people who prepare presentations never see or steer each other's.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ConversationId(String);

impl ConversationId {
    /// `None` for anything that is not a valid id.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let valid = (8..=64).contains(&text.len()) && text.chars().all(allowed);
        valid.then(|| Self(text.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 8 characters, for log lines.
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.0[..8]
    }
}

impl TryFrom<String> for ConversationId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or("conversationId is 8-64 characters of A-Z, a-z, 0-9, '-' or '_'")
    }
}

impl From<Uuid> for ConversationId {
    fn from(id: Uuid) -> Self {
        Self(id.to_string())
    }
}

impl From<ConversationId> for String {
    fn from(id: ConversationId) -> Self {
        id.0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub message: String,
    pub conversation_id: ConversationId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhichConversation {
    pub conversation_id: ConversationId,
}

/// What the assistant is doing, as it does it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Step {
    ToolStart {
        tool: String,
    },
    ToolDone(ToolAction),
    Response {
        response: String,
        actions: Vec<ToolAction>,
    },
    Error {
        message: String,
    },
}

/// One thing the assistant did for an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAction {
    pub tool: String,
    pub result_preview: String,
    /// Nothing came of it: the assistant was told so and may try again.
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub messages: Vec<Message>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Speaker,
    pub content: String,
    pub actions: Vec<ToolAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    User,
    Assistant,
}

impl Speaker {
    /// As it is on the wire and in the page's classes.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

/// What is stored; a site's `PRESENTER_AI_*` variables win over it and are not told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub api_url: String,
    /// The key itself never leaves the server.
    pub api_key_set: bool,
    pub model: String,
    pub system_prompt_extra: Option<String>,
}

/// What is left out stays as it is; an empty `api_key` removes the key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettingsChange {
    pub api_url: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub system_prompt_extra: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub connected: bool,
    pub error: Option<String>,
    /// The AI answers, only its last call failed: `error` says why (#784).
    pub last_call_failed: bool,
    /// Does the backend have the model of the settings (#661)? Said apart from
    /// `connected`, because only a wrong model fails a deploy (#675); `true`
    /// when its list could not be read.
    pub model_valid: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spend {
    pub here: SiteSpend,
    /// `None` = not reached, or its version has no overview yet.
    pub other: Option<SiteSpend>,
    pub development: Option<SiteSpend>,
}

/// One server's spending.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteSpend {
    /// `SNV`, `PP`, `DEV`; `None` where no deploy named it.
    pub site: Option<String>,
    pub rows: Vec<PurposeSpend>,
    /// What the provider charged the development's key this month (UTC).
    pub key_month_usd: Option<f64>,
    /// The newest prices of the voice service (Soniox) are missing in the sums:
    /// its log could not be read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lacks_voice: bool,
}

/// The calls of one purpose in one month.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PurposeSpend {
    /// `YYYY-MM`.
    pub month: String,
    pub purpose: String,
    pub calls: i64,
    pub usd: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uuid_is_a_conversation_id_and_junk_is_not() {
        let id = ConversationId::from(Uuid::max());
        assert_eq!(ConversationId::parse(id.as_str()), Some(id));
        for junk in ["short", "has space1", "čísla-123", &"a".repeat(65)] {
            assert_eq!(ConversationId::parse(junk), None, "{junk}");
        }
    }

    #[test]
    fn a_question_needs_its_conversation() {
        let said = |text| serde_json::from_str::<Said>(text);
        assert!(said(r#"{"message":"Ahoj","conversationId":"browser-a"}"#).is_ok());
        assert!(said(r#"{"message":"Ahoj"}"#).is_err());
        assert!(said(r#"{"message":"Ahoj","conversationId":"a b"}"#).is_err());
    }

    #[test]
    fn a_step_says_its_kind() {
        let step: Step = serde_json::from_str(r#"{"type":"toolStart","tool":"find"}"#).unwrap();
        assert_eq!(
            step,
            Step::ToolStart {
                tool: "find".into()
            }
        );
        let speaker = serde_json::to_value(Speaker::Assistant).unwrap();
        assert_eq!(speaker, Speaker::Assistant.word());
    }
}
