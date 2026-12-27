//! A question with one answer of a known shape.

use serde_json::{json, Value};

use crate::call::{name_of, AiError, Completion, Limits, Reply};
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

impl Question<'_> {
    /// What it is for: the name of its shape.
    pub fn purpose(&self) -> &str {
        name_of(&self.shape).unwrap_or_default()
    }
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
    /// JSON of the asked shape, as the model wrote it: the caller checks it.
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
    /// Only an empty account is remembered for the status, and an answer makes
    /// it forgotten: one slow web search is not an AI that does not work
    /// (#1133).
    pub async fn ask(&self, question: Question<'_>) -> Result<Answer, AiError> {
        let tools = question.web.map(|web| [web.tool()]);
        let reply = self
            .send(Completion {
                tools: tools.as_ref().map(|tools| &tools[..]),
                response_format: Some(question.shape),
                ..Completion::of(question.messages, question.limits)
            })
            .await;
        match &reply {
            Ok(_) => self.record.answered(),
            Err(err @ AiError::OutOfCredit { .. }) => self.record.failed(&format!("{err:#}")),
            Err(_) => {}
        }
        reply.map(Answer::from)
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
