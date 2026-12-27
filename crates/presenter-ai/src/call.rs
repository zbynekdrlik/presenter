//! One call: OpenAI's `chat/completions` as OpenRouter and a local server
//! speak it.

use std::time::{Duration, Instant};

use anyhow::Context;
use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Ai;

/// Why there is no reply.
#[derive(Debug, thiserror::Error)]
pub enum AiError {
    /// The caller's own limit or the provider's. The operator never sees the
    /// provider's words for it (#665).
    #[error(
        "The conversation grew too large to send, even after trimming older tool results. \
         Click \"Clear\" to reset the AI conversation, then try again."
    )]
    TooLong,
    /// Nothing more can be paid (#1133). In the provider's words, for the log
    /// and the status.
    #[error("AI API returned {status}: {body}")]
    OutOfCredit { status: StatusCode, body: String },
    #[error(transparent)]
    Failed(#[from] anyhow::Error),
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
    pub limits: Limits,
}

impl<'a> Completion<'a> {
    pub fn of(messages: &'a [Value], limits: Limits) -> Self {
        Self {
            messages,
            tools: None,
            response_format: None,
            chat_template_kwargs: None,
            limits,
        }
    }

    /// What it is for: the name of the answer's shape, else `chat`.
    fn purpose(&self) -> &str {
        let shape = self.response_format.as_ref();
        shape.and_then(name_of).unwrap_or("chat")
    }
}

pub(crate) fn name_of(shape: &Value) -> Option<&str> {
    shape.pointer("/json_schema/name")?.as_str()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
struct Request<'a> {
    model: &'a str,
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
}

#[derive(Debug, Deserialize)]
pub struct Reply {
    pub choices: Vec<Choice>,
    /// `None` = the provider did not say, which is not zero.
    #[serde(default)]
    pub usage: Option<Usage>,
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

const LOG: &str = "presenter::ai";

/// The log gets a provider's error page only up to here.
const LOGGED_CHARS: usize = 2000;

/// How a provider says that the request is too long.
const TOO_LONG: [&str; 4] = [
    "prompt is too long",
    "context_length",
    "maximum context length",
    "too many tokens",
];

impl AiError {
    fn of_refusal(status: StatusCode, body: String) -> Self {
        let said = body.to_lowercase();
        if TOO_LONG.iter().any(|words| said.contains(words)) {
            Self::TooLong
        } else if refused_for_money(status, &said) {
            Self::OutOfCredit { status, body }
        } else {
            Self::Failed(anyhow::anyhow!("AI API returned {status}: {body}"))
        }
    }
}

/// OpenRouter answers 402 for an empty account, and 403 for a used-up
/// workspace budget or key limit.
fn refused_for_money(status: StatusCode, said: &str) -> bool {
    status == StatusCode::PAYMENT_REQUIRED
        || (status == StatusCode::FORBIDDEN
            && (said.contains("budget") || said.contains("limit exceeded")))
}

impl Ai {
    /// A turn of a conversation. Every failure is remembered for the status: a
    /// chat that does not answer is an AI that does not work.
    pub async fn complete(&self, completion: Completion<'_>) -> Result<Reply, AiError> {
        let reply = self.send(completion).await;
        match &reply {
            Ok(_) => self.record.answered(),
            Err(err) => self.record.failed(&format!("{err:#}")),
        }
        reply
    }

    pub(crate) async fn send(&self, completion: Completion<'_>) -> Result<Reply, AiError> {
        let url = self.provider.url("chat/completions");
        if let Err(err) = self.provider.check_key() {
            tracing::error!(target: LOG, url, "AI chat completion blocked: {err}");
            return Err(err.into());
        }
        let request = Request {
            model: &self.provider.model,
            messages: completion.messages,
            tools: completion.tools,
            tool_choice: completion.tools.map(|_| "auto"),
            max_tokens: completion.limits.max_tokens,
            response_format: completion.response_format.as_ref(),
            chat_template_kwargs: completion.chat_template_kwargs.as_ref(),
        };
        let started = Instant::now();
        // A client of its own: a paid question must not go out on a kept
        // connection the provider has just closed.
        let response = self
            .provider
            .request(&Client::new(), Method::POST, "chat/completions")
            .json(&request)
            .timeout(completion.limits.timeout)
            .send()
            .await
            .inspect_err(|err| {
                tracing::error!(target: LOG, error = %err, url, "AI provider request failed to send (network/timeout)");
            })
            .context("failed to reach AI API")?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_else(|_| "no body".into());
            let logged: String = body.chars().take(LOGGED_CHARS).collect();
            tracing::error!(target: LOG, %status, body = %logged, url, "AI provider chat completion request failed");
            return Err(AiError::of_refusal(status, body));
        }
        let reply: Reply = response
            .json()
            .await
            .context("failed to parse AI API response")?;
        let purpose = self.purpose.unwrap_or_else(|| completion.purpose());
        let finish = reply
            .choices
            .first()
            .and_then(|c| c.finish_reason.as_deref());
        let how = (started.elapsed(), finish);
        self.record
            .charge(purpose.to_string(), self.model(), reply.usage.as_ref(), how)
            .await;
        Ok(reply)
    }
}
