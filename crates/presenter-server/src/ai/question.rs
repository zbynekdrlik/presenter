//! A question with one answer, for the pages that keep the answer.

use presenter_ai::{Ai, AiError, Answer, Question};

use super::OUT_OF_CREDIT;

/// Why there is no answer. The real cause is in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    OutOfCredit,
    Failed,
    /// The AI answered, and the answer cannot be used.
    Unusable,
}

/// What the page says.
pub(crate) struct Words {
    pub(crate) failed: &'static str,
    pub(crate) unusable: &'static str,
}

impl NoAnswer {
    pub(crate) fn told(self, words: &Words) -> &'static str {
        match self {
            Self::OutOfCredit => OUT_OF_CREDIT,
            Self::Failed => words.failed,
            Self::Unusable => words.unusable,
        }
    }
}

/// The answer as `read` understands it.
pub(crate) async fn ask<T, E: std::fmt::Display>(
    ai: &Ai,
    question: Question<'_>,
    read: impl FnOnce(Answer) -> Result<T, E>,
) -> Result<T, NoAnswer> {
    let purpose = question.purpose().to_string();
    let answer = ai.ask(question).await.map_err(|err| {
        tracing::warn!(target: "presenter::ai", purpose, "the AI did not answer: {err:#}");
        match err {
            AiError::OutOfCredit { .. } => NoAnswer::OutOfCredit,
            AiError::TooLong | AiError::Failed(_) => NoAnswer::Failed,
        }
    })?;
    read(answer).map_err(|err| {
        tracing::warn!(target: "presenter::ai", purpose, "the AI's answer cannot be used: {err:#}");
        NoAnswer::Unusable
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::test_support::ai_at;
    use presenter_ai::Limits;
    use presenter_kit::capture::Capture;
    use serde_json::json;
    use std::time::Duration;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// What comes for the provider's `status` and `text`, and the lines in the
    /// log.
    async fn asked(status: u16, text: &str) -> (Result<u32, NoAnswer>, Vec<String>) {
        let capture = Capture::install();
        let server = MockServer::start().await;
        let body = json!({
            "choices": [{ "message": { "content": text }, "finish_reason": "stop" }],
            "error": { "message": text }
        });
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let question = Question {
            messages: &[],
            shape: json!({ "json_schema": { "name": "number" } }),
            web: None,
            limits: Limits {
                max_tokens: 10,
                timeout: Duration::from_secs(5),
            },
        };
        let read = |answer: Answer| answer.text.parse::<u32>();
        let answer = ask(&ai_at(server.uri()), question, read).await;
        let lines = capture.events("presenter::ai").into_iter();
        let lines = lines.filter(|line| line.field("purpose").is_some());
        let lines = lines.filter_map(|line| line.field("message").map(str::to_string));
        (answer, lines.collect())
    }

    #[tokio::test]
    async fn the_cause_is_in_the_log_and_the_page_gets_its_sentence() {
        assert_eq!(asked(200, "7").await, (Ok(7), Vec::new()));
        for (status, text, why) in [
            (200, "x7", NoAnswer::Unusable),
            (200, "", NoAnswer::Unusable),
            (500, "overloaded", NoAnswer::Failed),
            (400, "prompt is too long", NoAnswer::Failed),
            (402, "Insufficient credits", NoAnswer::OutOfCredit),
        ] {
            let (answer, lines) = asked(status, text).await;
            assert_eq!(answer, Err(why), "{status} {text}");
            assert_eq!(lines.len(), 1, "{lines:?}");
        }
        let (_, lines) = asked(500, "overloaded").await;
        assert!(lines[0].contains("500") && lines[0].contains("overloaded"));
        let words = Words {
            failed: "zlyhalo",
            unusable: "nepoužiteľné",
        };
        assert_eq!(NoAnswer::Failed.told(&words), "zlyhalo");
        assert_eq!(NoAnswer::Unusable.told(&words), "nepoužiteľné");
        assert_eq!(NoAnswer::OutOfCredit.told(&words), OUT_OF_CREDIT);
    }
}
