//! One call: OpenAI's `chat/completions` as OpenRouter and a local server
//! speak it.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use anyhow::Context;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::provider::http;
use crate::redact::without_credentials;
use crate::Ai;

/// Why there is no reply.
#[derive(Debug, thiserror::Error)]
pub enum AiError {
    /// The caller's own limit or the provider's. The operator never sees the
    /// provider's words for it (#665).
    #[error("Rozhovor je už pridlhý, AI ho neprijme. Vymaž ho a začni nový.")]
    TooLong,
    /// Nothing more can be paid (#1133).
    #[error(transparent)]
    OutOfCredit(Refusal),
    /// It answered a question, and the caller could not read the answer.
    #[error("odpoveď AI sa nedá použiť: {0}")]
    Unusable(String),
    #[error(transparent)]
    Failed(#[from] anyhow::Error),
}

/// The provider's no in its own words, for the log and the status.
#[derive(Debug, thiserror::Error)]
#[error("AI odpovedala chybou {status}: {body}")]
pub struct Refusal {
    pub status: StatusCode,
    pub body: String,
}

/// The cap of the reply and how long it is waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_tokens: u32,
    pub timeout: Duration,
}

/// What is sent, beside the model.
#[derive(Debug, Clone)]
pub struct Completion<'a> {
    pub messages: &'a [Value],
    /// The model may answer with a call of one of them.
    pub tools: Option<&'a [Value]>,
    /// The shape of the answer, as a JSON schema.
    pub response_format: Option<Value>,
    /// For a local model only, e.g. `{"enable_thinking": false}`: with thinking
    /// on, llama.cpp does not hold the shape (its #20345).
    pub chat_template_kwargs: Option<Value>,
    /// Nobody looks at the clock: it may go by the model's cheapest line (#1213).
    pub can_wait: bool,
    pub limits: Limits,
}

impl<'a> Completion<'a> {
    pub fn of(messages: &'a [Value], limits: Limits) -> Self {
        Self {
            messages,
            tools: None,
            response_format: None,
            chat_template_kwargs: None,
            can_wait: false,
            limits,
        }
    }

    /// What it is for: the name of the answer's shape, else `chat`.
    fn purpose(&self) -> &str {
        let shape = self.response_format.as_ref();
        let name = shape.and_then(|shape| shape.pointer("/json_schema/name"));
        name.and_then(Value::as_str).unwrap_or("chat")
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) struct Request<'a> {
    model: Cow<'a, str>,
    messages: &'a [Value],
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<&'a [Value]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<&'static str>,
    /// Always sent: a reply without a cap can fill the whole conversation.
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<&'a Value>,
    /// What the call is for: OpenRouter's accounting groups by it (#1213).
    /// A fixed word, never who asks or what. Another provider may refuse a
    /// field it does not know.
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<&'a str>,
    /// OpenRouter asks one provider for all calls with the same word. Another
    /// one would read the beginning of a chat at the full price.
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
pub struct Reply {
    pub choices: Vec<Choice>,
    /// `None` = the provider did not say, which is not zero.
    #[serde(default)]
    pub usage: Option<Usage>,
    /// Which of the model's lines answered: `flex` costs half of `default`.
    #[serde(default)]
    pub(crate) service_tier: Option<String>,
}

/// Each count on its own may be missing.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub total_tokens: Option<u32>,
    /// In USD, when the provider says (OpenRouter does).
    pub cost: Option<f64>,
    pub(crate) prompt_tokens_details: Option<PromptTokens>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PromptTokens {
    /// Of a beginning read a while ago, paid at a tenth.
    pub(crate) cached_tokens: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct Choice {
    pub message: ReplyMessage,
    /// `length` = cut off at the cap.
    pub finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReplyMessage {
    pub content: Option<String>,
    #[serde(default)]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(default)]
    pub reasoning_content: Option<String>,
    #[serde(default)]
    pub(crate) annotations: Option<Vec<Annotation>>,
}

/// Only `url_citation` is read: what a web search cites (#1089).
#[derive(Debug, Deserialize)]
pub(crate) struct Annotation {
    #[serde(rename = "type", default)]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) url_citation: Option<UrlCitation>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UrlCitation {
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) title: String,
}

#[derive(Debug, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub call_type: String,
    pub function: ToolFunction,
}

#[derive(Debug, Deserialize)]
pub struct ToolFunction {
    pub name: String,
    pub arguments: String,
}

pub(crate) const LOG: &str = "presenter::ai";

/// An error page of a provider can be long: only this much of it is kept.
const KEPT_CHARS: usize = 2000;

/// How a provider says that the request is too long.
const TOO_LONG: [&str; 4] = [
    "prompt is too long",
    "context_length",
    "maximum context length",
    "too many tokens",
];

impl Refusal {
    fn new(status: StatusCode, body: &str) -> Self {
        let body = without_credentials(body).chars().take(KEPT_CHARS).collect();
        Self { status, body }
    }

    /// OpenRouter answers 402 for an empty account, and 403 for a used-up
    /// workspace budget or key limit.
    fn is_for_money(&self) -> bool {
        self.status == StatusCode::PAYMENT_REQUIRED
            || (self.status == StatusCode::FORBIDDEN && self.says(&["budget", "limit exceeded"]))
    }

    fn says(&self, one_of: &[&str]) -> bool {
        let said = self.body.to_lowercase();
        one_of.iter().any(|words| said.contains(words))
    }
}

impl AiError {
    fn of(err: anyhow::Error) -> Self {
        match err.downcast::<Refusal>() {
            Ok(refusal) if refusal.says(&TOO_LONG) => Self::TooLong,
            Ok(refusal) if refusal.is_for_money() => Self::OutOfCredit(refusal),
            Ok(refusal) => Self::Failed(refusal.into()),
            Err(err) => Self::Failed(err),
        }
    }
}

impl Ai {
    /// A turn of a conversation. Every failure is remembered for the status: a
    /// chat that does not answer is an AI that does not work.
    pub async fn complete(&self, completion: Completion<'_>) -> Result<Reply, AiError> {
        let reply = self.send(&completion).await;
        match &reply {
            Ok(_) => self.record.answered(),
            Err(err) => self.record.failed(&format!("{err:#}")),
        }
        reply
    }

    /// The purpose a call is logged and paid under.
    pub(crate) fn purpose<'a>(&self, completion: &'a Completion<'_>) -> &'a str {
        self.purpose.unwrap_or_else(|| completion.purpose())
    }

    /// Every call goes through here: a reply is paid, a failure is one line in
    /// the log with its whole cause.
    pub(crate) async fn send(&self, completion: &Completion<'_>) -> Result<Reply, AiError> {
        let purpose = self.purpose(completion);
        let started = Instant::now();
        let reply = self.exchange(completion).await;
        let took = started.elapsed();
        match reply {
            Ok(reply) => {
                self.record
                    .charge(purpose, self.model(), took, &reply)
                    .await;
                Ok(reply)
            }
            Err(err) => {
                let url = self.provider.address.as_str();
                tracing::error!(target: LOG, purpose, url, took = ?took, "AI call failed: {err:#}");
                Err(AiError::of(err))
            }
        }
    }

    pub(crate) fn request<'a>(&'a self, completion: &'a Completion<'_>) -> Request<'a> {
        let purpose = self.purpose(completion);
        let for_openrouter = self.provider.is_openrouter().then_some(purpose);
        Request {
            model: self.provider.line(completion.can_wait),
            messages: completion.messages,
            tools: completion.tools,
            tool_choice: completion.tools.map(|_| "auto"),
            max_tokens: completion.limits.max_tokens,
            response_format: completion.response_format.as_ref(),
            chat_template_kwargs: completion.chat_template_kwargs.as_ref(),
            user: for_openrouter,
            session_id: for_openrouter.filter(|_| !completion.can_wait),
        }
    }

    async fn exchange(&self, completion: &Completion<'_>) -> anyhow::Result<Reply> {
        self.provider.check_key()?;
        // A client of its own: a paid question must not go out on a kept
        // connection the provider has just closed.
        let response = self
            .provider
            .request(
                &http().build().unwrap_or_default(),
                Method::POST,
                "chat/completions",
            )
            .json(&self.request(completion))
            .timeout(completion.limits.timeout)
            .send()
            .await
            .context("AI neodpovedá")?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_else(|_| "no body".into());
            return Err(Refusal::new(status, &body).into());
        }
        let reply = response.json().await;
        reply.context("odpoveď AI sa nedá prečítať")
    }
}
