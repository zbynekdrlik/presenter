//! A question with one answer of a known shape.

use std::fmt::Display;

use serde_json::{json, Value};

use crate::call::{AiError, Completion, Limits, Reply, LOG};
use crate::Ai;

pub struct Question<'a> {
    pub messages: &'a [Value],
    /// The answer's JSON schema (a `response_format`). Its name says what the
    /// call is for.
    pub shape: Value,
    /// The provider may look on the web before it answers.
    pub web: Option<WebSearch>,
    pub limits: Limits,
}

/// OpenRouter's own web search, which it runs and cites itself (#1089).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebSearch {
    pub results: u32,
    pub uses: u32,
}

impl WebSearch {
    fn tool(self) -> Value {
        json!({
            "type": "openrouter:web_search",
            "parameters": { "engine": "exa", "max_results": self.results, "max_uses": self.uses }
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    /// JSON of the asked shape, as the model wrote it.
    /// Empty when the model said nothing.
    pub text: String,
    pub cited: Vec<Cited>,
}

/// A page the web search cites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cited {
    pub title: String,
    pub url: String,
}

impl Ai {
    /// The answer as `read` understands it. It is written in the background, so
    /// it goes by the model's cheapest line.
    ///
    /// Of the failures only an empty account is remembered for the status, and
    /// an answer makes it forgotten: one slow web search is not an AI that does
    /// not work (#1133).
    pub async fn ask<T, E: Display>(
        &self,
        question: Question<'_>,
        read: impl FnOnce(Answer) -> Result<T, E>,
    ) -> Result<T, AiError> {
        let tools = question.web.map(|web| [web.tool()]);
        let completion = Completion {
            tools: tools.as_ref().map(|tools| &tools[..]),
            response_format: Some(question.shape),
            can_wait: true,
            ..Completion::of(question.messages, question.limits)
        };
        let reply = self.send(&completion).await;
        let answer = reply.and_then(|reply| {
            read(reply.into()).map_err(|err| {
                let err = AiError::Unusable(err.to_string());
                tracing::warn!(target: LOG, purpose = self.purpose(&completion), "{err}");
                err
            })
        });
        match &answer {
            Ok(_) => self.record.answered(),
            Err(err @ AiError::OutOfCredit(_)) => self.record.failed(&format!("{err:#}")),
            Err(_) => {}
        }
        answer
    }
}

impl From<Reply> for Answer {
    fn from(reply: Reply) -> Self {
        let Some(choice) = reply.choices.into_iter().next() else {
            return Self::default();
        };
        let annotations = choice.message.annotations.unwrap_or_default();
        Self {
            text: choice.message.content.unwrap_or_default(),
            cited: annotations
                .into_iter()
                .filter(|annotation| annotation.kind == "url_citation")
                .filter_map(|annotation| annotation.url_citation)
                .map(|cited| Cited {
                    title: cited.title.trim().to_string(),
                    url: cited.url.trim().to_string(),
                })
                .collect(),
        }
    }
}
